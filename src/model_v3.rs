//! Parser for the Kiro CLI v3 `session.json` and `messages.jsonl`, and the
//! assembly of trace events into [`NormalizedTurn`]s. No file access.
//!
//! The format is undocumented (see docs/KIRO-V3-STORAGE.md), so unknown fields
//! and event types are skipped, and a field of the wrong type counts as
//! missing. Message text, tool arguments and tool output are never kept.

use std::borrow::Cow;
use std::fmt;
use std::io::{self, BufRead};

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;
use time::{OffsetDateTime, UtcOffset};

use crate::normalized::{parse_ts, Charge, NormalizedTurn, Status};

// ---------------------------------------------------------------------------
// Lenient JSON reading
// ---------------------------------------------------------------------------

/// A place to put a JSON value. A value that the place has no use for is
/// skipped and leaves it as it was.
trait Slot<'de> {
    /// Called first for every value, whatever its type.
    fn found(&mut self) {}
    fn text(&mut self, _text: Cow<'de, str>) {}
    fn boolean(&mut self, _boolean: bool) {}

    /// Read the value of one object member.
    fn member<A: MapAccess<'de>>(&mut self, _key: &str, map: &mut A) -> Result<(), A::Error> {
        map.next_value::<IgnoredAny>().map(drop)
    }

    /// Read one array element. Returns false after the last one.
    fn element<A: SeqAccess<'de>>(&mut self, seq: &mut A) -> Result<bool, A::Error> {
        Ok(seq.next_element::<IgnoredAny>()?.is_some())
    }
}

impl<'de> Slot<'de> for Option<Cow<'de, str>> {
    fn text(&mut self, text: Cow<'de, str>) {
        *self = Some(text);
    }
}

impl Slot<'_> for Option<bool> {
    fn boolean(&mut self, boolean: bool) {
        *self = Some(boolean);
    }
}

/// Fills a slot from any JSON value.
struct Fill<'a, S>(&'a mut S);

impl<'de, S: Slot<'de>> DeserializeSeed<'de> for Fill<'_, S> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de, S: Slot<'de>> Visitor<'de> for Fill<'_, S> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        self.0.found();
        Ok(())
    }

    fn visit_bool<E>(self, v: bool) -> Result<(), E> {
        self.0.found();
        self.0.boolean(v);
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        self.0.found();
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        self.0.found();
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        self.0.found();
        Ok(())
    }

    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<(), E> {
        self.0.found();
        self.0.text(Cow::Borrowed(v));
        Ok(())
    }

    fn visit_str<E>(self, v: &str) -> Result<(), E> {
        self.0.found();
        self.0.text(Cow::Owned(v.to_string()));
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        self.0.found();
        while self.0.element(&mut seq)? {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        self.0.found();
        let mut key: Option<Cow<str>> = None;
        while map.next_key_seed(Fill(&mut key))?.is_some() {
            self.0.member(key.as_deref().unwrap_or(""), &mut map)?;
        }
        Ok(())
    }
}

/// Read a number, or 0 when the value is of another type. Parses the digits here,
/// because by default `serde_json` can be off by the last bit, which shows when a
/// total is close to a rounding step.
fn next_number<'de, A: MapAccess<'de>>(map: &mut A) -> Result<f64, A::Error> {
    let number = map.next_value::<&RawValue>()?.get().parse();
    Ok(number.ok().filter(|n: &f64| n.is_finite()).unwrap_or(0.0))
}

/// Fill `slot` from `json` as far as it is valid. What comes before a mistake
/// or a cut-off end still counts, so the caller must check that the fields it
/// needs are there.
fn fill<'de>(json: &'de [u8], slot: &mut impl Slot<'de>) {
    let text = std::str::from_utf8(json)
        .or_else(|e| std::str::from_utf8(&json[..e.valid_up_to()]))
        .unwrap_or("");
    let mut de = serde_json::Deserializer::from_str(text);
    let _ = Fill(slot).deserialize(&mut de);
}

// ---------------------------------------------------------------------------
// session.json
// ---------------------------------------------------------------------------

/// The `session.json` fields that kusage uses. Empty text counts as missing.
#[derive(Debug, PartialEq)]
pub struct Header {
    pub id: String,
    /// Private: Kiro makes it from the first prompt.
    pub title: Option<String>,
    pub project_path: Option<String>,
    pub model: Option<String>,
    pub agent: Option<String>,
    pub effort: Option<String>,
    pub created: Option<OffsetDateTime>,
    pub updated: Option<OffsetDateTime>,
    pub schema: Option<String>,
}

#[derive(Default)]
struct RawHeader<'a> {
    id: Option<Cow<'a, str>>,
    title: Option<Cow<'a, str>>,
    workspace_paths: FirstText<'a>,
    root_paths: FirstText<'a>,
    model: Option<Cow<'a, str>>,
    agent: Option<Cow<'a, str>>,
    effort: Option<Cow<'a, str>>,
    created: Option<Cow<'a, str>>,
    updated: Option<Cow<'a, str>>,
    schema: Option<Cow<'a, str>>,
}

impl<'de> Slot<'de> for RawHeader<'de> {
    fn member<A: MapAccess<'de>>(&mut self, key: &str, map: &mut A) -> Result<(), A::Error> {
        let slot = match key {
            "id" => &mut self.id,
            "title" => &mut self.title,
            "modelId" => &mut self.model,
            "agentMode" => &mut self.agent,
            "effortLevel" => &mut self.effort,
            "createdAt" => &mut self.created,
            "lastModifiedAt" => &mut self.updated,
            "schemaVersion" => &mut self.schema,
            "workspacePaths" => return map.next_value_seed(Fill(&mut self.workspace_paths)),
            "rootPaths" => return map.next_value_seed(Fill(&mut self.root_paths)),
            _ => return map.next_value::<IgnoredAny>().map(drop),
        };
        map.next_value_seed(Fill(slot))
    }
}

/// The first element of an array, when it is text.
#[derive(Default)]
struct FirstText<'a> {
    seen: bool,
    text: Option<Cow<'a, str>>,
}

impl<'de> Slot<'de> for FirstText<'de> {
    fn element<A: SeqAccess<'de>>(&mut self, seq: &mut A) -> Result<bool, A::Error> {
        if self.seen {
            return Ok(seq.next_element::<IgnoredAny>()?.is_some());
        }
        self.seen = true;
        Ok(seq.next_element_seed(Fill(&mut self.text))?.is_some())
    }
}

/// Read `session.json`. `None` when it has no `id`.
pub fn parse_header(json: &[u8]) -> Option<Header> {
    let mut raw = RawHeader::default();
    fill(json, &mut raw);
    let owned = |text: Option<Cow<str>>| text.filter(|t| !t.is_empty()).map(Cow::into_owned);
    let time = |text: Option<Cow<str>>| text.as_deref().and_then(parse_utc);
    Some(Header {
        id: raw.id?.into_owned(),
        title: owned(raw.title),
        project_path: owned(raw.workspace_paths.text).or_else(|| owned(raw.root_paths.text)),
        model: owned(raw.model),
        agent: owned(raw.agent),
        effort: owned(raw.effort),
        created: time(raw.created),
        updated: time(raw.updated),
        schema: owned(raw.schema),
    })
}

// ---------------------------------------------------------------------------
// messages.jsonl
// ---------------------------------------------------------------------------

/// One line of the trace.
#[derive(Default)]
struct Line<'a> {
    timestamp: Option<Cow<'a, str>>,
    payload: Payload<'a>,
}

/// The payload fields that kusage uses, whatever the event type.
#[derive(Default)]
struct Payload<'a> {
    kind: Option<Cow<'a, str>>,
    execution_id: Option<Cow<'a, str>>,
    key: Option<Cow<'a, str>>,
    value: Value,
    success: Option<bool>,
    status: Option<Cow<'a, str>>,
    stop_reason: Option<Cow<'a, str>>,
    elapsed_ms: f64,
    requests: Count,
    credits: Entries,
}

/// `creditSplit`: running totals for the session.
#[derive(Default, Clone, Copy)]
struct Split {
    main: f64,
    delegated: f64,
    auxiliary: f64,
}

/// The `value` of a `session_metadata` event, if there is one. A value of
/// another type is an empty split.
#[derive(Default)]
struct Value(Option<Split>);

/// How many elements an array has.
#[derive(Default)]
struct Count(u64);

/// The credit entries of a `usage_summary`. `None` when there are none.
#[derive(Default)]
struct Entries(Option<f64>);

#[derive(Default)]
struct Entry<'a> {
    unit: Option<Cow<'a, str>>,
    usage: f64,
}

impl<'de> Slot<'de> for Line<'de> {
    fn member<A: MapAccess<'de>>(&mut self, key: &str, map: &mut A) -> Result<(), A::Error> {
        match key {
            "timestamp" => map.next_value_seed(Fill(&mut self.timestamp)),
            "payload" => map.next_value_seed(Fill(&mut self.payload)),
            _ => map.next_value::<IgnoredAny>().map(drop),
        }
    }
}

impl<'de> Slot<'de> for Payload<'de> {
    fn member<A: MapAccess<'de>>(&mut self, key: &str, map: &mut A) -> Result<(), A::Error> {
        let slot = match key {
            "type" => &mut self.kind,
            "executionId" => &mut self.execution_id,
            "key" => &mut self.key,
            "status" => &mut self.status,
            "stopReason" => &mut self.stop_reason,
            "value" => return map.next_value_seed(Fill(&mut self.value)),
            "success" => return map.next_value_seed(Fill(&mut self.success)),
            "elapsedTime" => {
                self.elapsed_ms = next_number(map)?;
                return Ok(());
            }
            "requestIds" => return map.next_value_seed(Fill(&mut self.requests)),
            "promptTurnSummaries" => return map.next_value_seed(Fill(&mut self.credits)),
            _ => return map.next_value::<IgnoredAny>().map(drop),
        };
        map.next_value_seed(Fill(slot))
    }
}

impl<'de> Slot<'de> for Value {
    fn found(&mut self) {
        self.0 = Some(Split::default());
    }

    fn member<A: MapAccess<'de>>(&mut self, key: &str, map: &mut A) -> Result<(), A::Error> {
        let split = self.0.get_or_insert_default();
        let slot = match key {
            "main" => &mut split.main,
            "delegated" => &mut split.delegated,
            "auxiliary" => &mut split.auxiliary,
            _ => return map.next_value::<IgnoredAny>().map(drop),
        };
        *slot = next_number(map)?;
        Ok(())
    }
}

impl<'de> Slot<'de> for Count {
    fn element<A: SeqAccess<'de>>(&mut self, seq: &mut A) -> Result<bool, A::Error> {
        let found = seq.next_element::<IgnoredAny>()?.is_some();
        self.0 += u64::from(found);
        Ok(found)
    }
}

impl<'de> Slot<'de> for Entries {
    fn element<A: SeqAccess<'de>>(&mut self, seq: &mut A) -> Result<bool, A::Error> {
        let mut entry = Entry::default();
        let found = seq.next_element_seed(Fill(&mut entry))?.is_some();
        if entry.unit.as_deref() == Some("credit") {
            *self.0.get_or_insert(0.0) += entry.usage.max(0.0);
        }
        Ok(found)
    }
}

impl<'de> Slot<'de> for Entry<'de> {
    fn member<A: MapAccess<'de>>(&mut self, key: &str, map: &mut A) -> Result<(), A::Error> {
        match key {
            "unit" => map.next_value_seed(Fill(&mut self.unit)),
            "usage" => {
                self.usage = next_number(map)?;
                Ok(())
            }
            _ => map.next_value::<IgnoredAny>().map(drop),
        }
    }
}

/// The turns and background charges of one trace.
#[derive(Debug, Default)]
pub struct Trace {
    pub turns: Vec<NormalizedTurn>,
    pub background: Vec<Charge>,
    /// Lines that were not valid events.
    pub bad_lines: u64,
}

/// Read a whole `messages.jsonl`. A bad line, such as the cut-off last line of
/// a live session, is counted and skipped. Fails only when reading fails.
pub fn parse_trace(mut trace: impl BufRead) -> io::Result<Trace> {
    let mut assembly = Assembly::default();
    let mut bad_lines = 0;
    let mut line = Vec::new();
    while trace.read_until(b'\n', &mut line)? > 0 {
        let blank = line
            .iter()
            .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
        if !blank && assembly.read_line(&line).is_none() {
            bad_lines += 1;
        }
        line.clear();
    }
    Ok(Trace {
        turns: assembly.turns.into_iter().map(Turn::finish).collect(),
        background: assembly.background,
        bad_lines,
    })
}

/// A turn while its trace is being read.
struct Turn {
    /// Kiro's `executionId`, which tags every event of the turn.
    id: String,
    end: OffsetDateTime,
    /// Whether the turn has its `turn_end`.
    closed: bool,
    status: Status,
    /// Credits from `usage_summary`.
    credits: f64,
    /// Growth of `creditSplit` while this was the newest turn. Stands in for a
    /// missing `usage_summary`.
    estimate: f64,
    /// Whether a `usage_summary` gave the real credits.
    metered: bool,
    elapsed_ms: u64,
    requests: u64,
    tool_calls: u64,
    tool_failures: u64,
    tool_denials: u64,
}

impl Turn {
    fn new(id: &str, at: OffsetDateTime) -> Turn {
        Turn {
            id: id.to_string(),
            end: at,
            closed: false,
            status: Status::Unfinished,
            credits: 0.0,
            estimate: 0.0,
            metered: false,
            elapsed_ms: 0,
            requests: 0,
            tool_calls: 0,
            tool_failures: 0,
            tool_denials: 0,
        }
    }

    /// Move the end of a turn that is still open to `at`.
    fn extend(&mut self, at: OffsetDateTime) {
        if !self.closed {
            self.end = self.end.max(at);
        }
    }

    fn finish(self) -> NormalizedTurn {
        NormalizedTurn {
            id: Some(self.id),
            duration_ms: Some(self.elapsed_ms),
            requests: Some(self.requests),
            tool_calls: Some(self.tool_calls),
            tool_failures: Some(self.tool_failures),
            tool_denials: Some(self.tool_denials),
            ..NormalizedTurn::new(self.credits + self.estimate, self.status, Some(self.end))
        }
    }
}

/// What the trace has said so far. `creditSplit` starts at zero when Kiro first
/// records it, which can be in the middle of an older session.
#[derive(Default)]
struct Assembly {
    turns: Vec<Turn>,
    background: Vec<Charge>,
    /// Latest `main + delegated`.
    split: f64,
    /// Latest `auxiliary`.
    auxiliary: f64,
}

impl Assembly {
    /// Read one event. `None` when the line lacks something its type needs.
    fn read_line(&mut self, line: &[u8]) -> Option<()> {
        let mut event = Line::default();
        fill(line, &mut event);
        let at = parse_utc(event.timestamp.as_deref()?)?;
        let p = event.payload;
        let kind = p.kind.as_deref()?;

        // Only the turn's own events extend it. A line with no id can belong to
        // the next turn, which may start days later.
        let owner = self.find(p.execution_id.as_deref().unwrap_or(""));
        if let Some(i) = owner {
            self.turns[i].extend(at);
        }
        // A tool event with an unknown id belongs to the newest turn.
        let tool_owner = owner.or(self.turns.len().checked_sub(1));

        match kind {
            "turn_start" => {
                self.find_or_start(p.execution_id.as_deref()?, at);
            }
            "session_metadata" if p.key.as_deref() == Some("creditSplit") => {
                self.read_split(p.value.0?, at);
            }
            "tool_call" => {
                if let Some(i) = tool_owner {
                    self.turns[i].tool_calls += 1;
                }
            }
            "tool_result" => {
                if let Some(i) = tool_owner {
                    if p.status.as_deref() == Some("denied") {
                        self.turns[i].tool_denials += 1;
                    } else if p.success == Some(false) {
                        self.turns[i].tool_failures += 1;
                    }
                }
            }
            "usage_summary" => {
                let i = self.find_or_start(p.execution_id.as_deref()?, at);
                // A float cast stops at the limits of u64, so negatives are 0.
                let elapsed_ms = p.elapsed_ms as u64;
                let turn = &mut self.turns[i];
                turn.elapsed_ms = turn.elapsed_ms.saturating_add(elapsed_ms);
                turn.requests += p.requests.0;
                // A cancelled turn can have a summary with no credits in it. Its
                // estimate stands.
                if let Some(credits) = p.credits.0 {
                    self.settle(i, credits);
                }
            }
            "turn_end" => {
                let i = self.find_or_start(p.execution_id.as_deref()?, at);
                let turn = &mut self.turns[i];
                turn.status = Status::from_v3_stop_reason(p.stop_reason.as_deref());
                turn.end = at;
                turn.closed = true;
            }
            _ => {}
        }
        Some(())
    }

    /// The turn with this id. Newest first, because that is nearly always it.
    fn find(&self, id: &str) -> Option<usize> {
        self.turns.iter().rposition(|t| t.id == id)
    }

    /// The turn with this id. An unknown id starts a turn, so its credits are
    /// never lost.
    fn find_or_start(&mut self, id: &str, at: OffsetDateTime) -> usize {
        self.find(id).unwrap_or_else(|| {
            self.turns.push(Turn::new(id, at));
            self.turns.len() - 1
        })
    }

    /// `auxiliary` credits are in no `usage_summary`. `main + delegated` is,
    /// once the turn ends; until then, its growth is the only record of what
    /// the turn has cost. A drop is not growth.
    fn read_split(&mut self, value: Split, at: OffsetDateTime) {
        if value.auxiliary > self.auxiliary {
            self.background.push(Charge {
                at,
                credits: value.auxiliary - self.auxiliary,
            });
        }
        self.auxiliary = value.auxiliary;

        let split = value.main + value.delegated;
        let growth = split - self.split;
        self.split = split;
        if let Some(newest) = self.turns.last_mut() {
            if growth > 0.0 && !newest.metered {
                newest.estimate += growth;
                newest.extend(at);
            }
        }
    }

    /// Replace a turn's estimate with real credits. While turns overlap, growth
    /// goes to the newest, so credits beyond this turn's own estimate come out
    /// of the turns that started after it.
    fn settle(&mut self, i: usize, credits: f64) {
        let turn = &mut self.turns[i];
        let mut rest = credits - turn.estimate;
        turn.credits += credits;
        turn.estimate = 0.0;
        turn.metered = true;
        for later in &mut self.turns[i + 1..] {
            if rest <= 0.0 {
                break;
            }
            let taken = rest.min(later.estimate);
            later.estimate -= taken;
            rest -= taken;
        }
    }
}

/// Parse a timestamp as UTC, so that its date is the UTC day. Refuses one with
/// no `T`, and times that don't fit in 64-bit nanoseconds (before 1677 or after
/// 2262).
fn parse_utc(text: &str) -> Option<OffsetDateTime> {
    if !matches!(text.as_bytes().get(10), Some(b'T' | b't')) {
        return None;
    }
    let at = parse_ts(text)?;
    i64::try_from(at.unix_timestamp_nanos()).ok()?;
    Some(at.to_offset(UtcOffset::UTC))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str = include_str!("../tests/fixtures/v3/plain-turn/messages.jsonl");
    const UNFINISHED: &str = include_str!("../tests/fixtures/v3/unfinished-turn/messages.jsonl");
    const PLAIN_HEADER: &str = include_str!("../tests/fixtures/v3/plain-turn/session.json");

    fn at(second: &str) -> Option<OffsetDateTime> {
        parse_ts(&format!("2026-12-19T08:57:{second}Z"))
    }

    /// A line in Kiro's envelope. `payload` goes inside the payload's braces.
    fn line(second: u32, payload: &str) -> String {
        format!(
            "{{\"id\":\"x\",\"timestamp\":\"2026-12-19T08:57:{second:02}.000Z\",\"payload\":{{{payload}}}}}\n"
        )
    }

    fn start(second: u32, id: &str) -> String {
        line(
            second,
            &format!(r#""type":"turn_start","executionId":"{id}""#),
        )
    }

    fn end(second: u32, id: &str, reason: &str) -> String {
        line(
            second,
            &format!(r#""type":"turn_end","stopReason":"{reason}","executionId":"{id}""#),
        )
    }

    fn usage(second: u32, id: &str, entries: &str) -> String {
        line(
            second,
            &format!(
                r#""type":"usage_summary","promptTurnSummaries":[{entries}],"elapsedTime":1500,"executionId":"{id}","requestIds":["a","b"]"#
            ),
        )
    }

    fn credit(n: f64) -> String {
        format!(r#"{{"unit":"credit","usage":{n}}}"#)
    }

    fn split(second: u32, main: f64, delegated: f64, auxiliary: f64) -> String {
        line(
            second,
            &format!(
                r#""type":"session_metadata","key":"creditSplit","value":{{"main":{main},"delegated":{delegated},"auxiliary":{auxiliary}}},"executionId":"""#
            ),
        )
    }

    fn parse(lines: &[String]) -> Trace {
        parse_trace(lines.concat().as_bytes()).unwrap()
    }

    fn credits(t: &Trace) -> Vec<f64> {
        t.turns.iter().map(|t| t.credits).collect()
    }

    #[test]
    fn real_finished_turn() {
        let t = parse_trace(PLAIN.as_bytes()).unwrap();
        assert_eq!((t.bad_lines, t.turns.len()), (0, 1));
        let turn = &t.turns[0];
        assert_eq!(
            turn.id.as_deref(),
            Some("e2deb01b-e13b-41b9-924a-de0ff114ea32")
        );
        assert_eq!(turn.status, Status::Ok);
        assert!((turn.credits - 0.013642802653399668).abs() < 1e-12);
        assert_eq!((turn.duration_ms, turn.requests), (Some(4403), Some(1)));
        assert_eq!(turn.end, at("09.095"));
        assert_eq!(t.background.len(), 1);
        assert!((t.background[0].credits - 0.0023954872305140965).abs() < 1e-12);
    }

    #[test]
    fn real_unfinished_turn_ends_at_its_last_event() {
        let t = parse_trace(UNFINISHED.as_bytes()).unwrap();
        assert_eq!(t.turns.len(), 1);
        assert_eq!(t.turns[0].status, Status::Unfinished);
        assert_eq!(t.turns[0].credits, 0.0);
        assert_eq!(t.turns[0].end, parse_ts("2026-12-19T09:44:31.186Z"));
        assert!((t.background[0].credits - 0.002484893731343284).abs() < 1e-12);
    }

    #[test]
    fn real_header() {
        let h = parse_header(PLAIN_HEADER.as_bytes()).unwrap();
        assert_eq!(h.id, "sess_618c5884-4c9f-4fd2-945a-9abd4ca73db3");
        assert_eq!(h.model.as_deref(), Some("qwen3-coder-next"));
        assert_eq!(h.agent.as_deref(), Some("vibe"));
        assert_eq!(h.project_path.as_deref(), Some("/redacted/project"));
        assert_eq!(h.schema.as_deref(), Some("1.0.0"));
        assert_eq!(h.updated, parse_ts("2026-12-19T08:57:09.107Z"));
    }

    #[test]
    fn header_needs_only_an_id() {
        let json = br#"{"id":"sess_1","modelId":null,"agentMode":7,"workspacePaths":[],"rootPaths":["/r/p","/q"]}"#;
        let h = parse_header(json).unwrap();
        assert_eq!((h.id.as_str(), h.model, h.agent), ("sess_1", None, None));
        assert_eq!(h.project_path.as_deref(), Some("/r/p"));
        for bad in [r#"{"modelId":"x"}"#, r#"{"id":5}"#, "not json", ""] {
            assert_eq!(parse_header(bad.as_bytes()), None);
        }
    }

    #[test]
    fn turn_end_sets_the_status() {
        for (reason, want) in [
            ("end_turn", Status::Ok),
            ("something_new", Status::Ok),
            ("cancelled", Status::Cancelled),
            ("error", Status::Error),
        ] {
            assert_eq!(
                parse(&[start(1, "a"), end(2, "a", reason)]).turns[0].status,
                want
            );
        }
    }

    #[test]
    fn tool_events_count_for_their_turn() {
        let result = |rest: &str| {
            line(
                3,
                &format!(r#""type":"tool_result","executionId":"a",{rest}"#),
            )
        };
        let t = parse(&[
            start(1, "a"),
            start(2, "b"),
            line(3, r#""type":"tool_call","executionId":"a""#),
            line(3, r#""type":"tool_call","executionId":"unknown""#),
            result(r#""success":true"#),
            result(r#""success":null"#),
            result(r#""success":false"#),
            result(r#""success":false,"status":"denied""#),
        ]);
        let a = &t.turns[0];
        assert_eq!(
            (a.tool_calls, a.tool_failures, a.tool_denials),
            (Some(1), Some(1), Some(1))
        );
        // An unknown id belongs to the newest turn.
        assert_eq!(t.turns[1].tool_calls, Some(1));
    }

    #[test]
    fn split_growth_estimates_a_turn_without_a_summary() {
        let t = parse(&[
            start(1, "a"),
            split(2, 2.0, 1.0, 0.0),
            usage(3, "a", &credit(3.0)),
            end(3, "a", "end_turn"),
            start(4, "b"),
            split(5, 4.0, 1.5, 0.25),
        ]);
        assert_eq!(credits(&t), [3.0, 2.5]);
        assert_eq!(t.turns[1].end, at("05"));
        assert_eq!(
            t.background,
            [Charge {
                at: at("05").unwrap(),
                credits: 0.25
            }]
        );
    }

    #[test]
    fn split_drop_is_not_growth() {
        let t = parse(&[
            start(1, "a"),
            split(2, 5.0, 0.0, 1.0),
            usage(3, "a", &credit(5.0)),
            start(4, "b"),
            split(5, 1.0, 0.0, 0.0),
            split(6, 1.5, 0.0, 0.25),
        ]);
        assert_eq!(credits(&t), [5.0, 0.5]);
        assert_eq!(t.background[1].credits, 0.25);
    }

    #[test]
    fn overlapping_turns_are_not_charged_twice() {
        // The growth for both turns went to `b`, the newest.
        let t = parse(&[
            start(1, "a"),
            split(2, 1.0, 0.0, 0.0),
            start(3, "b"),
            split(4, 6.0, 0.0, 0.0),
            usage(5, "a", &credit(4.0)),
        ]);
        assert_eq!(credits(&t), [4.0, 2.0]);
    }

    #[test]
    fn summary_without_credits_keeps_the_estimate() {
        for entries in ["", r#"{"unit":"token","usage":9}"#] {
            let t = parse(&[
                start(1, "a"),
                split(2, 5.0, 0.0, 0.0),
                usage(3, "a", entries),
                end(3, "a", "cancelled"),
            ]);
            assert_eq!(credits(&t), [5.0]);
            assert_eq!(t.turns[0].status, Status::Cancelled);
        }
    }

    #[test]
    fn null_and_missing_fields_are_zero() {
        let t = parse(&[
            start(1, "a"),
            line(
                2,
                r#""type":"usage_summary","executionId":"a","promptTurnSummaries":null,"elapsedTime":-3,"requestIds":["r"]"#,
            ),
            line(3, r#""type":"usage_summary","executionId":"a""#),
            usage(4, "a", r#"{"unit":"credit","usage":null}"#),
        ]);
        assert_eq!((t.bad_lines, credits(&t)), (0, vec![0.0]));
        assert_eq!(t.turns[0].requests, Some(3));
        assert_eq!(t.turns[0].duration_ms, Some(1500));
    }

    #[test]
    fn only_its_own_events_extend_an_open_turn() {
        let say = line(4, r#""type":"assistant","executionId":"a""#);
        let user = line(9, r#""type":"user","content":"x""#);
        let open = parse(&[start(1, "a"), say.clone(), user.clone()]);
        assert_eq!(open.turns[0].end, at("04"));
        let closed = parse(&[start(1, "a"), end(2, "a", "end_turn"), say, user]);
        assert_eq!(closed.turns[0].end, at("02"));
    }

    #[test]
    fn events_can_start_an_unknown_turn_but_not_repeat_one() {
        let t = parse(&[usage(1, "a", &credit(2.0)), start(2, "a"), start(3, "a")]);
        assert_eq!(credits(&t), [2.0]);
    }

    #[test]
    fn bad_lines_are_counted_and_skipped() {
        let good = start(1, "a");
        for bad in [
            "not json",
            "{}",
            "[]",
            r#"{"timestamp":"bad","payload":{"type":"x"}}"#,
            r#"{"timestamp":"2026-12-19 08:57:01Z","payload":{"type":"x"}}"#,
            r#"{"timestamp":"2026-12-19T08:57:01Z","payload":{"type":"turn_end"}}"#,
            r#"{"timestamp":"2026-12-19T08:57:01Z","payload":{"type":"turn_end","exec"#,
            r#"{"timestamp":"2026-12-19T08:57:01Z","payload":{"type":"session_metadata","key":"creditSplit","value":"#,
        ] {
            let text = format!("{good}{bad}\n\n  \r\n{}", end(2, "a", "end_turn"));
            let t = parse_trace(text.as_bytes()).unwrap();
            assert_eq!((t.bad_lines, t.turns.len()), (1, 1), "{bad}");
            assert_eq!(t.turns[0].status, Status::Ok);
        }
    }

    #[test]
    fn fields_before_a_cut_still_count() {
        let whole = usage(2, "a", "");
        let cut = whole.split(",\"requestIds\"").next().unwrap().to_string();
        let t = parse(&[start(1, "a"), cut]);
        assert_eq!((t.bad_lines, t.turns[0].duration_ms), (0, Some(1500)));
    }

    #[test]
    fn invalid_utf8_ends_a_line_early() {
        let mut text = start(1, "a").into_bytes();
        text.extend(b"{\"id\":\"\xff\",\"timestamp\":\"2026-12-19T08:57:02Z\"}\n");
        text.extend(end(3, "a", "end_turn").into_bytes());
        let t = parse_trace(text.as_slice()).unwrap();
        assert_eq!((t.bad_lines, t.turns[0].status), (1, Status::Ok));
    }

    #[test]
    fn times_are_utc() {
        let t = parse_utc("2026-12-19T23:30:00-05:00").unwrap();
        assert_eq!(t.date().to_string(), "2026-12-20");
        assert_eq!(parse_utc("0001-01-01T00:00:00Z"), None);
    }
}
