# kusage — codebase context (for future sessions)

> Repo: https://github.com/praveenc/kusage · snapshot **a49f576** (2026-07-03) · mapped 2026-12-16.
> Line refs are `file:line` at that commit. If `git log -1` shows a newer HEAD, re-verify refs before editing (`git diff a49f576 -- <file>`).
> Companion docs: `kusage/KIRO-V3-STORAGE.md` (what changed in Kiro v3 on disk), `kusage/UPGRADE-BACKLOG.md` (prioritized work).

> Update 2026-12-31: "Current code" below is up to date. The sections after it describe a49f576, before `src/normalized.rs` (#5), the v3 reader and the new screens. Use them only for the v2 format and for history.

## What it is
Rust CLI that reads **Kiro CLI v2** local session sidecar files and prints a one-shot ANSI usage dashboard (or JSON). Not a real TUI despite Cargo.toml:6 / main.rs:1-2 saying so. 1,744 lines total, no unsafe, no network.

## File map
| File | Lines | Role |
|---|---|---|
| Cargo.toml | 29 | crate `kusage` 0.1.0, edition 2021, rust-version 1.88 (fixed in #4); deps 17-23; release profile lto/strip/cgu=1 25-29 |
| src/main.rs | 79 | clap `Cli` 23-41; `main` 43-79 orchestrates load → aggregate → render/json |
| src/loader.rs | 75 | `sessions_dir` 22-28; `load_sessions` 36-66; `parse_session_file` 69-75 |
| src/model.rs | 272 | serde structs for v2 sidecar 17-130; accessors 132-173; tests + `SAMPLE` v2 fixture 176-271 |
| src/aggregate.rs | 539 | pure `&[Session] → Report`; `aggregate` 133-253; helpers 102-131, 255-355; tests 357-539 |
| src/render.rs | 276 | hand-rolled ANSI dashboard; `render` 30-39; sections 41-265; `truncate` 268-276 |
| src/output.rs | 117 | JSON DTOs 11-57; `status_str` 59-65; `to_json` 68-107 |
| src/style.rs | 102 | `ColorMode` 13-20 + `detect` 26-35 (NO_COLOR, TTY, COLORTERM); `Palette` 57-63; paint/bold/dim/pct_color 66-102 |
| README.md | 255 | features 7,24-26; v2-only note 10; MSRV badge 13; flags table 106-113; data path 206-219; tokens note 224-226 |

## Current code
Flow: `main.rs` parses the flags → `loader_v3.rs` (default) or `loader.rs` (`--store v2`) → `aggregate.rs` and `trend.rs` → `render.rs` or `output.rs`.

| File | Role |
|---|---|
| src/main.rs | flags, which days to cover, which screen, the empty message, notes on stderr |
| src/loader.rs | the sessions folder, `Loaded`/`LoadStats`, and the v2 store |
| src/loader_v3.rs | walks `sessions/<hash>/sess_*/`, never follows symlinks, skips `cli/` |
| src/model.rs | v2 file format and its adapter |
| src/model_v3.rs | `parse_header`, `parse_trace`: pure. `Slot`/`Fill` read JSON leniently, up to the first mistake in a line. `Assembly` turns events into turns: `read_split` (estimates, background credits), `settle` (real credits replace estimates) |
| src/normalized.rs | session types that both stores fill |
| src/window.rs | `--since` and `--day` values, UTC days |
| src/aggregate.rs | totals, rankings and session rows inside a `Span` |
| src/trend.rs | credits per day, the chart's bars, what is typical |
| src/style.rs | terminal detection, colors, widths, `clean`, ASCII |
| src/render.rs | `overview` and `full` |
| src/output.rs | JSON |

- The v3 rules and screens match those of a peer version of kusage, so that the two programs can be compared on the same store. This decides some details: ties round away from zero (`tenths`), `char_width` corrects `unicode-width`, v3 numbers are parsed exactly (`next_number`), and v3 sums go in folder order.
- The v2 JSON is byte-identical to that of 0.1.0, so its sums and ties keep their old order.
- `Summary` counts are `None` when the store doesn't record them. The screens show `n/a`, and JSON shows 0.
- Titles load only with `--titles`, or for the v2 JSON.

## At a49f576: CLI surface (main.rs:23-41, clap derive, no subcommands)
- `--since <DAYS>` (26-28) → cutoff `now_utc − N×24h` (49-53); rolling window, not calendar days; negatives unvalidated.
- `--top <N>` default 10 (30-32), clamped `.max(1)` at 55; truncates By Model / By Project / Recent, **not** By Day.
- `--json` (34-36) → `output::to_json`, early return 57-60 (no empty-state hint, no skipped count, no data dir).
- `--plain` (38-40) → `ColorMode::None`.
- Env: `KIRO_DIR` then `KIRO_HOME` (+`sessions/cli`) loader.rs:23-24 (KIRO_HOME undocumented in README); `NO_COLOR`, `COLORTERM` style.rs:27,31.

## End-to-end flow (default `kusage`)
1. `Cli::parse` main.rs:44
2. `loader::sessions_dir` main.rs:46 → loader.rs:22-28 (default `~/.kiro/sessions/cli`, via `dirs::home_dir`)
3. `loader::load_sessions` main.rs:47 → loader.rs:36-66: missing dir → `Ok(empty)` 37-39; flat non-recursive `read_dir` 44; `.json` filter 56; whole-file `serde_json::from_slice` 69-75; read/parse failures counted as `skipped` 59-62 (error detail discarded, 61)
4. `aggregate::aggregate(&sessions, since, top)` main.rs:55 → aggregate.rs:133-253
5. zero sessions → stderr hint mentioning only KIRO_DIR, exit main.rs:62-69
6. `ColorMode::detect` main.rs:71 → `render::render` main.rs:72 → banner, header, by-model, by-project, by-day, recent (render.rs:30-39)
7. skipped-file note to stderr main.rs:74-76

## Data model (model.rs) — v2 sidecar, all `Deserialize`, no rename/alias/flatten
- Leniency by design (doc 8-11): everything `Option`/`#[serde(default)]` **except `Session.session_id: String` (20)** — the only required field. No `deny_unknown_fields`. Whole module `#![allow(dead_code)]` (12).
- `Session` 17-39: session_id 20, cwd 22-23, created_at 25-26, updated_at 28-29, title 31-32, session_created_reason 34-35 ("user"/"subagent", unused), session_state 37-38
- `SessionState` 41-49: agent_name 43-44, conversation_metadata 45-46, rts_model_state 47-48
- `ModelInfo` 57-67: model_id 59-60, model_name 61-62, rate_multiplier 63-64, context_window_tokens 65-66 (last three unused)
- `UserTurnMetadata` 76-105: total_request_count 79-80, builtin_tool_uses 82-83 (no MCP), end_reason 85-86, end_timestamp 88-89, input/output_token_count 91-95 (always 0 in v2), context_usage_percentage 97-98 (unused), turn_duration `SecsNanos` 100-101, metering_usage 103-104
- `SecsNanos` 107-121, `MeteringEntry{value:f64, unit}` 123-130
- Accessors: `UserTurnMetadata::credits` 132-141 (filters `unit == "credit"` at 137); `Session::model_id` 145-154; `agent_name` 157-159; `turns` 162-168; `credits` 171-173
- Not modeled: messages, tool names, MCP calls, per-request model, traces/spans, $ cost.

## Aggregation (aggregate.rs) — the only consumer of model
- Touches only: `Session::{turns(), model_id(), cwd, title, session_id, updated_at, created_at}` and `UserTurnMetadata::{credits(), end_timestamp, end_reason, total_request_count, builtin_tool_uses, input/output_token_count, turn_duration}`. Good seam for a version-neutral adapter.
- `Status` 14-42; `from_end_reason` 26-33 maps UserTurnEnd/Cancelled/Error/ToolUseRejected; **unknown → Ok** (31)
- `Summary` 45-60, `GroupRow` 62-71, `DayRow` 73-79 (doc says oldest→newest but sort is newest-first at 241-242), `RecentRow` 81-90, `Report` 92-100
- `parse_ts` 102-105 RFC3339 only; `session_time` 107-118; `project_label` 120-131 (last 2 path parts, splits on `/` only → Windows bug at 125)
- Window filter closure 145-155, **duplicated** in `build_recent` 289-299; untimestamped turns dropped only when `--since` set (153)
- Main loop 172-226 accumulates summary + by_model (session-level model, 173) + by_project (174) + by_day (UTC dates, 199-215) via untyped tuples 168-170
- `rank_groups` 255-278 (HashMap order → non-deterministic ties); `build_recent` 280-355 (worst-turn status 319-328, delta_pct 330-338, title fallback 340-344)
- No pricing table / model mapping anywhere; credits come straight from Kiro metering. `time` feature `local-offset` enabled but unused (days are UTC).

## Rendering & output
- render.rs: fixed WIDTH 72 (13), BAR_WIDTH 16 (15); figlet banner 23-27; **"Kiro CLI (v2) usage" hard-coded at 49 and 106** (comment 102-103); header 99-166; "Tokens n/a (not reported by Kiro)" 155-162; `fmt_credits` 87-97; groups 168-196; days 198-222; recent 224-265; `truncate` counts chars not display width (268-276).
- output.rs: `JsonReport` 11-18 (summary/by_model/by_project/by_day/recent), `JsonSummary` 20-32 includes tokens + duration_secs not shown in TUI; RFC3339 `when` 102; **no schema/version field**.

## Tests & build health (verified 2026-12-16, cargo 1.97)
- `cargo build` clean (0 warnings), `cargo test` 15/15 pass (10 aggregate, 5 model), `clippy --all-targets` clean, `fmt --check` clean.
- No tests for loader, output, render, style, main.
- Fixtures encode v2 JSON shape: model.rs `SAMPLE` 181-225; aggregate.rs `make_session` 362-389 + `fixtures()` 391-412. Minimum valid file = `{"session_id":"x"}` (model.rs:255-262).
- MSRV 1.88, set by the locked `time` 0.3.53 (1.87 fails). CI checks it (`.github/workflows/ci.yml`).

## v2 coupling points (ranked by breakage risk if format changes)
1. Path `sessions/cli` loader.rs:24,27 → silent "no data"
2. Flat `read_dir` + `.json` filter loader.rs:44,56 → nested dirs / `.jsonl` silently ignored (not even counted as skipped)
3. One JSON doc = one Session loader.rs:72 → event logs need a new loader
4. Required `session_id` model.rs:20 → rename skips every file
5. No serde rename/alias → camelCase keys silently become None (0 credits, 0 turns) — **most dangerous silent failure**
6. Nesting `session_state.conversation_metadata.user_turn_metadatas` model.rs:37-73,162-168
7. Credits `metering_usage[].{value,unit}` + literal `"credit"` model.rs:104,126-129,137
8. Model path `session_state.rts_model_state.model_info.model_id` model.rs:145-154 → "(unknown)" aggregate.rs:173
9. Type assumptions that fail whole file: `turn_duration{secs,nanos}`, `u64` counts, `String` timestamps (epoch numbers would fail)
10. end_reason literals aggregate.rs:28-30
11. RFC3339 parse aggregate.rs:104
12. v2 labels render.rs:49,106; README 10,154,206-226; main.rs:4-6,63-66 doc/hint

## Known quirks / tech debt
- Subagent sessions (`session_created_reason:"subagent"`) counted as normal sessions; possible credit double-count if parent also rolls them up (unverified for v2). In v3 the parent's `usage_summary` already includes sub-agent cost and child traces carry no credits (see KIRO-V3-STORAGE.md).
- Model attribution is per-session (last model), wrong for mid-session model switches.
- Skipped-file reasons discarded; a `--verbose` would help v3 debugging.
- Timestamps parsed up to 4× per turn; `aggregate` is ~113 lines with mixed accumulators.
- README example misaligned at line 182; `--top 0→1` and By Day non-truncation undocumented.

## How to work in this repo
- `cargo test` is fast (~seconds); add fixtures as JSON strings in test modules (current pattern).
- Keep aggregate.rs pure; put format-specific parsing behind loader/model.
- Planned direction (see backlog): introduce `NormalizedSession`/`NormalizedTurn`, have v2 and v3 loaders produce it, switch aggregate.rs:12 import to it.
