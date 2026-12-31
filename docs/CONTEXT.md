# kusage: codebase context

> Code map, checked 2026-12-31. For the format of the v3 store, see [KIRO-V3-STORAGE.md](KIRO-V3-STORAGE.md). For planned work, see [UPGRADE-BACKLOG.md](UPGRADE-BACKLOG.md).

## Flow
`main.rs` parses the flags → `loader_v3.rs` (default) or `loader.rs` (`--store v2`) → `aggregate.rs` and `trend.rs` → `render.rs` or `output.rs`.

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
| .claude/skills/verify | the checks: see its SKILL.md. `lab.py` makes invented stores in both formats |

## Decisions
- A peer version of kusage draws the same v3 screens, so that the two can be compared on one store. This decides some details: ties round away from zero (`tenths`), `char_width` corrects `unicode-width`, v3 numbers are parsed exactly (`next_number`), and v3 sums go in folder order.
- The v2 JSON has the shape and numbers of 0.1.0, so its sums and ties keep their old order. Three things differ: `by_day`, `first_day` and `last_day` are UTC days even when a timestamp has another offset, a session without a title shows its project instead of its full path, and control characters are escaped.
- `Summary` counts are `None` when the store doesn't record them. The screens show `n/a`, and JSON shows 0.
- Titles load only with `--titles`, or for the v2 JSON. There, a session without a title shows its project, or its id.
- A v2 turn without an end time counts only when the report has no start date. It is in no day.
- `--top` cuts the ranked tables and session lists, never the days.
- An unknown reason for the end of a turn counts as ok, in both stores.

## The v2 store
One JSON file for each session, `sessions/cli/<uuid>.json`. Only `session_id` is required. Every other field may be missing, but a wrong type makes kusage skip the file.

| What | Where |
|---|---|
| project, title | `cwd`, `title` |
| agent | `session_state.agent_name` |
| model | `session_state.rts_model_state.model_info.model_id` |
| turns | `session_state.conversation_metadata.user_turn_metadatas[]` |
| credits of a turn | `metering_usage[].value` where `unit` is `credit` |
| end, duration | `end_timestamp`, `turn_duration{secs,nanos}` |
| status | `end_reason`: `UserTurnEnd`, `Cancelled`, `Error`, `ToolUseRejected` |
| requests, tool uses | `total_request_count`, `builtin_tool_uses` (no MCP tools) |
| tokens | `input_token_count`, `output_token_count`: always 0 |

## Known limits
- The model is that of the session, so a switch in the middle counts for the last one.
- v2 sub-agent sessions (`session_created_reason: "subagent"`) count as normal sessions. Whether the parent also holds their credits is unknown. In v3 the parent holds them, and the child traces have none.
- A v2 session that was resumed in v3 is in both stores. kusage shows one store at a time.
- The reason for a skipped file is not shown.
- `verify` runs on Linux and macOS. On Windows, only the CI runs the unit tests.
