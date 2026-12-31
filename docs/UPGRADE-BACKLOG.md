# kusage v3 upgrade — backlog

> Draft 2026-12-16, **revised 2026-12-19** after the kiro-cli 3.12.0 store write-up, which mapped the on-disk layout and event names. Based on `kusage/CONTEXT.md` (code map at a49f576) and `kusage/KIRO-V3-STORAGE.md`. Ordered by dependency. Items marked ⚡ are independent and can go to parallel subagents.

## P0 — Unblock (narrowed: layout and event names are now known)
- [x] **Pin the jsonl envelope** (2026-12-19, kiro-cli 3.13.0): `{id, timestamp, payload{type,…}}`, ISO-8601 UTC ms. Fixtures `plain-turn`, `unfinished-turn` and `empty-session` are in `tests/fixtures/v3/`. Details are in KIRO-V3-STORAGE.md "Envelope and event schema".
- [ ] **Second sample pass** (the local store had none of these): record a session with a tool call, an approval prompt, a sub-agent delegation and a Ctrl-C cancel. Then add fixtures `sub-agent-turn`, `approval-wait` and `cancelled-turn`, and settle the remaining open items (stopReason values, null `usage`, the v2→v3 resume link).
- [x] ~~Is the on-disk usage row `usage_summary` with `promptTurnSummaries`?~~ Yes [OBSERVED-3.12].
- [x] ~~How are subagents stored, and do they double count?~~ Children write `sub-executions/<id>.jsonl` with no usage. The parent's `usage_summary` includes the child.
- [ ] Decide scope: disk is the primary source (now clearly viable). An optional `--account` flag would use ACP `_kiro/account/getUsage` for billing-cycle totals.

## P1 — Refactor to a version-neutral core (no behavior change; all 15 tests stay green)
Done in #5: `src/normalized.rs` holds the shared types; the v2 adapter is in `src/model.rs`. Line refs below are at a49f576.
- [x] Add a `normalized` module with `NormalizedSession { id, source: V2|V3, cwd, title, model_id, agent: Option, effort: Option, created, updated, turns }` and `NormalizedTurn { id/execution_id, end: Option<OffsetDateTime>, credits, status, duration, tool_calls, tool_failures, mcp_calls, sub_agents: Vec<name>, requests: Option, context_pct: Option, tokens: Option }`. Timestamps are parsed once, at load.
- [x] Move `Status::from_end_reason` (aggregate.rs:26-33) into the v2 adapter. Add a v3 mapping from stopReason.
- [x] Have `aggregate` take `&[NormalizedSession]` and change the import at aggregate.rs:12. Remove the duplicated window closure (145-155 vs 289-299). Replace the tuple maps (168-170) with accumulator structs so a By Agent group is a one-liner. Make rank ties deterministic (255-278).
- [x] ⚡ Turn the test fixtures into normalized builders (aggregate.rs:362-412). Keep the v2 JSON fixture only in the v2 loader tests (model.rs:181-225).
- [x] ⚡ Small fixes: DayRow doc vs sort (aggregate.rs:73 vs 241-242); `project_label` on Windows paths (125); `truncate` should use display width (render.rs:268-276).

## P2 — v3 loader
Done: v3 is the default store, read by `src/loader_v3.rs` and `src/model_v3.rs`. Still open: the `lastModifiedAt` early skip, MCP calls, sub-agent names and context %.
- [x] `loader::v3`: resolve `$KIRO_HOME|~/.kiro` + `/sessions`; walk `<16-hex>/sess_*/` and **exclude `sessions/cli/`** (the v2 store). Read `session.json` first and skip early:
  - a file over 1 MB, or one whose `id` is not the folder name
  - an unknown `schemaVersion` major (warn)
  - a `lastModifiedAt` before the `--since` cutoff, without opening the jsonl (big win on a 3 GB store)
  - "New Session" with no turns (on 3.13 such a folder has no `messages.jsonl` at all)
- [x] serde structs with `#[serde(rename_all = "camelCase")]` that tolerate unknown fields and unknown event types. Stream **only the parent `messages.jsonl`** with `BufReader::lines()`. Count bad lines, and tolerate a truncated final line (live sessions hold a lease in `~/.kiro/session-leases/`, but leases can be stale, with a dead pid).
- [x] Turn assembly keyed by `turn_start.executionId` (file order and timestamps are not monotonic; never sort rows by timestamp):
  - credits: sum `usage_summary.promptTurnSummaries[unit=="credit"].usage` per turn. **Also read the last `session_metadata` `creditSplit`** (`main+delegated+auxiliary`): auxiliary credits are in no `usage_summary` (~15% of the 3.13 sample), and unfinished turns have only `creditSplit`. Decide in P1 whether the session total or the per-turn sum is the headline figure; at minimum, show the gap as unattributed credits.
  - duration: `elapsedTime` ms
  - end time: the `turn_end` timestamp
  - status: `turn_end.stopReason`
  - tool calls: count `tool_call` rows; mark MCP via `_meta.kiro.serverName`
  - failures: count `tool_result.success==false` or `status=="denied"`
  - sub-agents: record `sub_agent_start.subAgentName`
  - context %: `session_metadata` with `key:"contextUsage"` → `value.usagePercentage`
  - a missing turn_end means running or stopped
- [x] Skip `snapshots/`, `publish.cursor` and `sub-executions/` by default. Open sub-executions only when per-agent tool stats are asked for, and never for credits.
- [x] Parse no message text, args or tool output beyond the fields above: traces hold customer data.
- [x] ⚡ Fixture tests from the P0 sample, plus synthetic edge cases: null usage, no turn_end, a truncated last line, a turn with a sub-agent, an `/agent` switch mid-session, a trailing-slash cwd.

## P3 — Dual-store and detection
- [ ] `--store auto|v2|v3|all` (`v2` and `v3` are done, `v3` is the default). `auto` means every store present; `sessions/cli` and the v3 buckets sit side by side under `~/.kiro/sessions/`. Tag each session with its source.
- [ ] **Dedupe v2 sessions that were resumed in v3** (migration creates a v3 copy). The link field is still unknown (3.13 sample had no v2 sessions; check `~/.kiro/session-relationships/`); without one, use a heuristic (same cwd, same title, and the v3 created time after the v2 updated time) and warn.
- [x] Keep `KIRO_DIR` as an override. Document `KIRO_HOME`.

## P4 — UX and output
- [ ] **New: By Agent section (done) and `--agent <name>` filter.** The agent comes from `agentMode`, with per-tool `_meta.kiro.agentMode` for `/agent` switches. Show work an agent did as a sub-agent (`subAgentName`) as "delegated turns" with no separate credit figure, because the cost stays on the parent turn.
- [ ] Optional v3-only metrics (`--detail`, or the JSON output only): tool failure rate, MCP calls by server, skill loads, approval wait time (row timestamps from `pending_interaction` to `interaction_resolved`), and effort level. Note that `elapsedTime` includes waits.
- [x] (labels are gone) Replace the "Kiro CLI (v2) usage" labels (render.rs:49,106) with the detected stores and versions.
- [ ] JSON: add `schema_version`, `data_dirs`, `skipped`, `sources`, and `kiro_schema_versions` (seen in `session.json.schemaVersion`). Treat it as a breaking change to `output.rs:11-57` and bump the kusage minor version.
- [ ] `--verbose`: print skip reasons, which today are discarded at loader.rs:61.
- [x] Update the empty-state hint (main.rs:62-69) to mention the v3 path, KIRO_HOME, and that **cloud sessions aren't on disk**.
- [x] Tokens row (gone): v3 never has tokens, so hide the row instead of showing "n/a" (render.rs:155-162). Consider a context-% stat instead.
- [x] README: update lines 10, 154, 206-226, and the flags table at 106-113. Add a privacy note: kusage reads traces that contain customer data but outputs only metrics.

## P5 — Housekeeping and nice-to-haves
- [ ] ⚡ Fix the MSRV: set Cargo.toml:5 and the README.md:13 badge to 1.88 (needed by the locked `time` 0.3.53), or pin older deps.
- [x] ⚡ Add tests for loader, output and style (none exist).
- [ ] Per-model credit multiplier display (v2 `rate_multiplier` is parsed but unused; v3 has it only via ACP).
- [ ] Optional ACP account mode: spawn `kiro-cli acp --agent-engine v3 --auth-method cli`, call `_kiro/account/getUsage`, and exit. It needs a signed-in Kiro and starts the user's MCP servers, so keep it opt-in.
- [ ] Parallel parse with rayon if the scan time matters (the write-up's Python script scans 3 GB in 1.3 s, so it probably doesn't).
- [ ] Cargo.toml:6 and main.rs:1-2 say "TUI": either make it a real TUI or reword.

## Suggested subagent split once P0 lands
1. P1 refactor (one agent, sequential, then review). 2. ⚡ P2 loader + fixture tests. 3. ⚡ P4 By Agent + output + README + MSRV. 4. A reviewer agent that hasn't seen the work runs `cargo test && cargo clippy --all-targets` and diffs the JSON output on v2 fixtures before and after the change.
