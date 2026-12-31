# Kiro CLI v2 → v3: where usage data lives

> Compiled 2026-12-16 and **revised 2026-12-19** with a write-up the user shared that maps the v3 store **as observed on kiro-cli 3.12.0** (screenshot in chat). Other sources: kiro.dev changelog and docs, community parsers (codeburn, kiro-cli-history), and the author's **local-llm-ui** repo @ 4ca4225. Line refs into local-llm-ui were each checked against the source.
> **P0 pass 2026-12-19:** checked against the author's own store on **kiro-cli 3.13.0**, structure only, via jq. It is a small sample: 3 v3 sessions (1 empty, 2 single-turn, both created by local-llm-ui over ACP on `qwen3-coder-next`) and no v2 sessions. Redacted fixtures are in `tests/fixtures/v3/`.
> Confidence tags: **[CONFIRMED]** = kiro.dev or code that runs against real Kiro; **[OBSERVED-3.13]** = the author's own store on 3.13.0 (P0 pass); **[OBSERVED-3.12]** = the 3.12.0 write-up; **[DOCS-LLU]** = local-llm-ui probe notes (3.4–3.8); **[REPORTED]** = third-party reverse-engineering; **[UNVERIFIED]** = still needs a real sample.
> The format is **undocumented**: kiro.dev only says sessions are saved every turn, per directory, under `~/.kiro/`. Recheck after each Kiro upgrade. `session.json.schemaVersion` (1.0.0 on 3.12 and 3.13; `dataModelVersion` 1 on 3.13) is the version signal to gate on.
> **What's still open** (none of these appear in the 3.13 sample):
> - the shapes of `tool_call`, `tool_result`, `sub_agent_start`/`sub_agent_complete`, `pending_interaction`/`interaction_resolved` and `steering_inclusion` (still only from the 3.12 write-up)
> - stopReason values other than `end_turn`
> - whether `usage_summary` `usage` can be null
> - how a v2 session resumed in v3 links to its copy (this machine has no v2 sessions; `session-relationships/` is a candidate)
> - `usage_summary.status` values other than `success`
> - whether `creditSplit` is session-cumulative across several turns (only seen within one turn; kusage reads it as cumulative)
> - `effortLevel` (absent with qwen3-coder-next)

## Timeline [CONFIRMED, kiro.dev/changelog/cli]
- 2.0.0 (2026-04-13): TUI default, headless `KIRO_API_KEY`, Windows 11.
- 2.8.0 (2026-06-17): V3 early access via `kiro-cli --v3`.
- 2.31 / 2.37 (Oct 2026): `KIRO_HOME` covers V3 config+state; adds `KIRO_AGENT_CONFIG_DIR`, `KIRO_RUNTIME_DIR`.
- **3.0.0 (2026-11-03): V3 default.** Adds `/sessions` and cloud sessions. **`kiro-cli --v2` still works.**
- 3.1.0 (2026-11-05): session credits in `/usage`.
- 3.10.3 (2026-12-14) is the last version on the changelog we read. **3.12.0** is the version the write-up observed.

## The `~/.kiro/` store on v3 [OBSERVED-3.12 unless tagged]
```
~/.kiro/
  sessions/                      # 3.0 GB in 414 workspace folders on the observed machine
    <16-hex>/                    # one folder per workspace DIRECTORY, not per agent
      sess_<uuid>/               # one session, whichever agent ran it
        session.json             # header: agent, model, workspace (rewritten as the session changes)
        messages.jsonl           # the trace: one event per line
        sub-executions/<subSessionId>.jsonl   # one file per sub-agent run
        snapshots/               # checkpoints for rewind
        publish.cursor           # sync position (byte offset)
        tool-outputs/            # [DOCS-LLU]
    cli/<uuid>.json, .jsonl      # the V2 store, kept separate from V3, which kusage reads with `--store v2`
    cli/sess_<id>.history        # [OBSERVED-3.13] V3 also writes plain-text prompt history here; the v2 `.json` filter already skips it
  session-index/<hash>.jsonl     # [OBSERVED-3.13] append-only op log, one file per bucket: {op: "add"|"remove", sessionPath, at: epoch ms}
  session-leases/sess_<id>.lease # [OBSERVED-3.13] JSON {v:1, pid, parentPid, instanceId, hostId, acquiredAt, token, clientName}
  session-relationships/         # [OBSERVED-3.13] only a .lock on this machine; purpose unknown (resume links? sub-agents?)
  workspace-roots/<hash>/permissions.yaml  # per-workspace trust and permission rules
  logs/<time>-<pid>/{kiro.log, mcp.log}    # process logs tagged with conversationId and turnId
```
- **Bucket hash:** the write-up calls it opaque and says to read `workspacePaths` instead. local-llm-ui derives it as `sha256(cwd).hex()[..16]` (server/kiro/session-files.ts:18), using the exact string with no normalization. Use `workspacePaths` for the project and treat the hash as an optional check only.
- **Session id:** `^sess_<uuid>$` (local-llm-ui src/utils/kiroChat.ts:16-18), equal to the folder name.
- **Leases:** files live in `~/.kiro/session-leases/`, not inside the session folder. A lease means the session may be live and mid-write, so tolerate a truncated last line. **Leases can be stale** [OBSERVED-3.13]: the one lease seen pointed at a dead pid, left by an ACP client. A lease alone doesn't prove a session is live.
- **Empty sessions** [OBSERVED-3.13]: a "New Session" folder can hold only `session.json`, with **no `messages.jsonl`**, no `modelId` and no `status`.
- **Logs:** observed at `~/.kiro/logs/`, while kiro.dev documents `$TMPDIR/kiro-log/`. These conflict. kusage doesn't need logs.
- **`KIRO_HOME`** replaces `~/.kiro` for V3 state [CONFIRMED].
- **Cloud sessions are not stored locally.** Only local sessions appear here.
- **Scale:** the 3 GB store was scanned in 1.3 s by the write-up's script. local-llm-ui saw 2,138 folders, most of them empty "New Session" ones [DOCS-LLU :222].

## `session.json` [OBSERVED-3.12]
| Field | Example / notes |
|---|---|
| `id` | `sess_98994abc-…` (= folder name) |
| `agentMode` | `reviewer`: the agent that **started** the session. The fastest way to select one agent's sessions |
| `modelId` | `claude-opus-4.8` (session level; no per-turn model) |
| `effortLevel` | `high` (absent on 3.13 with `qwen3-coder-next`: optional) |
| `workspacePaths` | `[launch dir]` (local-llm-ui falls back to `rootPaths[0]`); 3.13 writes both |
| `createdAt`, `lastModifiedAt` | ISO-8601 UTC with ms, e.g. `2026-12-19T08:57:04.445Z` [OBSERVED-3.13] |
| `schemaVersion` | `1.0.0` (3.12, 3.13) |
| `dataModelVersion` | `1` (number) [OBSERVED-3.13] |
| `title` | string; `"New Session"` until the first turn [OBSERVED-3.13] |
| `status` | `idle` or `in_progress`; absent on an empty session [OBSERVED-3.13] |
| `modelNamedBy` | `{modelId, by: "client"}` [OBSERVED-3.13] |
| also [OBSERVED-3.13] | config keys kusage can ignore: `autopilot`, `workflowLaunch`, `specWorkflow`, `memoryConfig`, `contextSnapshotModelDisplay`, `skillCatalogueContextWindow{modelId,tokens}`, `_meta.kiro.settings.*` |

## `messages.jsonl`: one turn, in order [OBSERVED-3.12]
1. `user`: your text
2. `turn_start`: carries **`executionId`**, which tags every later event of the turn (the turn grouping key)
3. `steering_inclusion`: hooks/steering context added
4. `assistant`: reasoning/reply
5. `tool_call`: `toolName`, `args` (MCP: `args.tool_id`), `_meta.kiro.serverName`, `_meta.kiro.agentMode` (correct after an `/agent` switch)
6. `pending_interaction` → `interaction_resolved`: an approval wait
7. `tool_result`: `success`; failures are `success:false` or `status:"denied"`
8. `session_metadata`: context %
9. **`usage_summary`**: `promptTurnSummaries[].usage` with `unit:"credit"`, plus `elapsedTime` (ms, **includes waits**)
10. `turn_end`: `stopReason`
- Sub-agents: `sub_agent_start` (`subAgentName`, `subSessionId`) and `sub_agent_complete` (`response`, `status`) appear in the parent trace.
- The on-disk `usage_summary.promptTurnSummaries` has the same shape as ACP `turn_completion` (local-llm-ui reply-meta.ts:112-121), which confirms the earlier guess.

### Envelope and event schema [OBSERVED-3.13]
- **Every line is `{id: string, timestamp: string, payload: object}`. The event type is `payload.type`.** `timestamp` is ISO-8601 UTC with ms (`2026-12-19T08:57:09.095Z`), which `time`'s RFC3339 parser accepts. Row `id` is a uuid, sometimes with a suffix (`-turn-start`, `-turn-end`, `-usage`, `-say`, `-complete`), or `context_snapshot_<uuid>` / `session_start_<sess_id>_<agentType>`.
- **Timestamps are not monotonic in file order.** `turn_end` is written after `usage_summary` and `session_event` but stamped ~5 ms earlier, and `agent_note` comes before `user` with a later stamp. Group by `executionId` and don't sort by line.
- **The 3.13 file order differs from the write-up's list.** One plain turn (no tools):
  `agent_note`, `user`, `turn_start`, `session_metadata`(creditSplit)×2, `assistant`, `session_metadata`(contextUsage), `usage_summary`, `session_event`, `turn_end`, `session_start`. `steering_inclusion` wasn't seen; `session_start.composition.steeringFiles` may replace it.

| `payload.type` | payload keys (type) |
|---|---|
| `agent_note` | `content` (str) |
| `user` | `content` (str); `_meta.kiro.peerPromptGeneration` (num), `_meta.kiro.userMessageTag` (`prompt_<uuid>`) |
| `turn_start` | `executionId`, `turnId` (uuid), `boundarySource` (`observed`), `userMessageTag` |
| `session_metadata` | `key` + `value` + `executionId`. `key:"creditSplit"` → `value{main, delegated, auxiliary}` (num, credits; `executionId` is `""`). `key:"contextUsage"` → `value{usagePercentage}` (num) |
| `assistant` | `content` (str), `operationType` (`Say`), `executionId`, `turnId`, `_meta.kiro.agentMode` |
| `usage_summary` | `promptTurnSummaries[]{unit:"credit", unitPlural:"credits", usage:num}`, `elapsedTime` (num, ms), `status` (`success`), `executionId`, `turnId`, `requestIds[]` (uuid) |
| `session_event` | `category` (`session_pause`), `context{executionId, turnId, status:"success"}` |
| `turn_end` | `stopReason` (`end_turn`), `executionId`, `turnId`, `boundarySource` (`observed`) |
| `session_start` | `agentType` (`default-v2`, a prompt template name, not the v2 store), `content` (system prompt), `composition{schema, contentChars, steeringFiles[]}`, `forcedRole` (bool), `messageId`. Written **after** the first turn |

- **Credits: `usage_summary` doesn't include everything.** `creditSplit` is a running total. In the plain turn, `main` (0.013643) equals `usage_summary.usage` exactly, but `auxiliary` (0.002395, charged before the reply; likely title or context generation) appears in no `usage_summary`. Summing only `usage_summary` undercounts this session by ~15%. An unfinished turn has `creditSplit` but no `usage_summary`. `delegated` is presumably sub-agent spend (0 here).
- An unfinished turn (fixture `unfinished-turn`) ends after `assistant`: no `usage_summary`, no `turn_end`, `session.json.status:"in_progress"`.

## Which line holds which number [OBSERVED-3.12]
| Want | Event | Field |
|---|---|---|
| Credits (per turn) | `usage_summary` | `promptTurnSummaries[].usage`, unit `credit` (= `creditSplit.main` delta) [OBSERVED-3.13] |
| Credits (session total incl. auxiliary) | last `session_metadata` with `key:"creditSplit"` | `value.main + delegated + auxiliary` [OBSERVED-3.13] |
| Context % | `session_metadata` `key:"contextUsage"` | `value.usagePercentage` [OBSERVED-3.13] |
| Turn duration | `usage_summary` | `elapsedTime` (ms, includes waits) |
| Tool calls | `tool_call` | `toolName`, or `args.tool_id` for MCP |
| MCP server | `tool_call` | `_meta.kiro.serverName` |
| Failures | `tool_result` | `success:false`; `status:"denied"` |
| Skill loads | `tool_call` | `disclose_context`, title "Loaded skill: …" |
| Approval waits | `pending_interaction` | timestamp until `interaction_resolved` |
| Sub-agents | `sub_agent_start` | `subAgentName`, `subSessionId` |
| Model | `session.json` | `modelId` |
| Agent | `session.json` / `tool_call` / `sub_agent_start` | `agentMode` / `_meta.kiro.agentMode` / `subAgentName` |

## Sub-agents: no double counting, but attribution needs care [OBSERVED-3.12]
- The child's trace goes to `sub-executions/<subSessionId>.jsonl` (its own `agentMode`, `assistant`, `tool_call`, `tool_result`, `steering_inclusion`) and has **no `usage_summary`**.
- The parent's `usage_summary` covers **the whole turn, child included**. In the example, a vibe→reviewer delegation cost 2.45 credits and took 14.6 s, all on the parent.
- So: sum credits from the parent `messages.jsonl` only. Per-agent reports must also count work an agent did as a sub-agent, by searching parent traces for `sub_agent_start.subAgentName`. That work has no separate credit figure.
- This replaces the old open question about subagent double counting. (v2 `session_created_reason:"subagent"` semantics are still unknown.)

## v3 over ACP (confirmed schema; heavyweight, optional)
- Start with `kiro-cli acp --agent-engine v3 --auth-method cli` (local-llm-ui server/kiro/harness.ts:40). It needs a signed-in Kiro and starts the user's MCP servers.
- `session/list`: all sessions, 14 MB, no paging (KIRO-PROVIDER.md:107). `session/load` without `noReplay` replays history with `replay:true` (KIRO-PROVIDER.md:109; replay.ts:137). It takes a lease, so call `session/close` afterwards (KIRO-PROVIDER.md:110,126).
- Events are `session_info_update` with `_meta.kiro.kind`: `turn_completion` (`promptTurnSummaries`, `elapsedTime`; reply-meta.ts:112-121), `turn_start`/`turn_end` (replay.ts:162,170), `context_usage` (reply-meta.ts:58), `session_usage` (fixture fake-kiro-acp.mjs:580,693).
- StopReason values are `end_turn|cancelled|max_tokens|max_turn_requests|refusal` (server/acp/types.ts:130). `end_turn` is confirmed on disk [OBSERVED-3.13]; the rest are [UNVERIFIED] on disk.
- No tokens anywhere (KIRO-PROVIDER.md:95).
- `_kiro/account/getUsage` returns billing-cycle totals with no session needed (harness.ts:43; src/utils/kiroUsage.ts:6-8,44,76-81).
- Now that the on-disk trace is mapped, **disk is the primary source**. ACP is useful only for account totals.

## Built-in alternatives [CONFIRMED]
`/usage` and a status-line "Session credits" segment (3.1+). There is no `kiro-cli usage` subcommand and no JSON usage export. V3 `/chat save` writes a zip. Enterprise OpenTelemetry reports daily aggregates only.

## Field mapping: kusage concept → v2 → v3 disk
| kusage concept | v2 sidecar | v3 disk |
|---|---|---|
| session id | `session_id` (uuid) | `session.json.id` (`sess_<uuid>`) |
| project / cwd | `cwd` | `workspacePaths[0]` |
| title | `title` | `title` (skip "New Session" with no turns) |
| model | `session_state.rts_model_state.model_info.model_id` | `modelId` |
| agent (new) | `session_state.agent_name` | `agentMode`; per-tool `_meta.kiro.agentMode`; `sub_agent_start.subAgentName` |
| turn grouping | array element | `turn_start.executionId` |
| per-turn credits | `metering_usage[unit=credit].value` | `usage_summary.promptTurnSummaries[unit=credit].usage` |
| turn end time | `end_timestamp` (RFC3339) | envelope `timestamp` on the `turn_end` row, ISO-8601 UTC ms [OBSERVED-3.13] |
| status | `end_reason` | `turn_end.stopReason`: `end_turn` [OBSERVED-3.13]; others from ACP types [UNVERIFIED on disk]; no `turn_end` = running or abandoned |
| duration | `turn_duration{secs,nanos}` | `usage_summary.elapsedTime` ms (includes approval waits) |
| request count | `total_request_count` | length of `usage_summary.requestIds` |
| tool uses | `builtin_tool_uses` (built-in only) | count of `tool_call` rows (MCP via `_meta.kiro.serverName`) |
| tool failures (new) | n/a | `tool_result.success:false`, `status:"denied"` |
| context % | `context_usage_percentage` | `session_metadata` `contextUsage.usagePercentage` [OBSERVED-3.13] |
| tokens | fields exist, always 0 | n/a |
| effort (new) | n/a | `effortLevel` |

## Gotchas
- **Double counting after migration [CONFIRMED]:** resuming a v2 session in v3 makes a v3 copy and leaves the original in `sessions/cli/`. Both stores sit under the same `~/.kiro/sessions/`, so an "all stores" scan will see both. The link field is unknown.
- Don't open `sub-executions/*.jsonl` for credits; they have none. Open them only for per-agent tool stats.
- Skip `snapshots/`, `publish.cursor`, `session-index/` and `workspace-roots/`. `sessions/cli/` is the v2 store, which only the v2 loader should read.
- `elapsedTime` includes approval waits, so it overstates model time.
- **Traces hold sensitive and customer content.** kusage must only ever emit metrics, never message text, args or tool output.
- stopReason → Status: end_turn → Ok; cancelled → Cancelled; refusal, max_tokens and max_turn_requests → Error (or a new Truncated status).

## Sources
User-shared write-up "Every session is a folder you can read" (observed on kiro-cli 3.12.0; it references an `examples/session_metrics.py` script) · kiro.dev: changelog/cli (2-0, 2-8, 2-31, 2-37, 3-0, 3-1, 3-10-3), docs/cli/v3/migration-guide, docs/cli/chat/session-management, docs/reference/settings, docs/reference/cli-commands, docs/reference/slash-commands, enterprise OpenTelemetry page · codeburn (github.com/getagentseal/codeburn) docs/providers/kiro.md, src/providers/kiro.ts · pypi kiro-cli-history · github.com/praveenc/local-llm-ui @ 4ca4225: docs/KIRO-PROVIDER.md, server/kiro/{harness,session-files,replay,reply-meta,usage}.ts, server/acp/types.ts, src/utils/{kiroUsage,kiroModels,kiroStatus,kiroChat}.ts, server/__tests__/fixtures/fake-kiro-acp.mjs
