# Kiro v3 fixtures

Real sessions from kiro-cli 3.13.0 (`schemaVersion` 1.0.0, `dataModelVersion` 1), made with jq.
Keys, event types, enum values, numbers, booleans, timestamps and ids are as written by Kiro.
Every other string is `REDACTED`, and workspace paths are `/redacted/project`. See docs/KIRO-V3-STORAGE.md.

| Dir | Scenario |
|---|---|
| plain-turn | one finished turn: `usage_summary` and `turn_end` (`end_turn`), `session.json.status` `idle` |
| unfinished-turn | a turn with no `usage_summary` or `turn_end`, `status` `in_progress`. Only `creditSplit` carries credits |
| empty-session | "New Session" with `session.json` and no `messages.jsonl` |

Missing (no real sample yet): sub-agent turn, approval wait (`pending_interaction`), cancelled turn, `tool_call` and `tool_result`.
