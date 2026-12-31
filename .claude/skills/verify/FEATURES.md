# Feature map

What a user can do, and what must happen. `flows.py` has one function per row, named after the ID. It fails when a row, a function or a `--help` flag has no partner, or when the README lists other flags. Change this file first when a feature changes on purpose.

Rows marked "both" run on the v3 store and on the v2 store, made from the same usage.

| ID | Store | A user runs | And must see |
| --- | --- | --- | --- |
| overview | both | `kusage` | The last 7 UTC days: credits, turns, ranked project, agent and model, biggest sessions, the all-time line |
| typical | both | `kusage` with 5 weeks of history | The change from a typical week |
| since | both | `--since 30`, `30d` or a date | Today and the 29 days before, or that day and everything later |
| day | both | `--day yesterday`, `today` or a date | Only that day |
| all | both | `--all --top 1` | Every total, one row per ranked table, every day. v2 shows `n/a` for what it doesn't record |
| json | both | `--json` | Valid JSON for all time, with exact numbers |
| titles | both | `--titles` | Titles on the screen, and in the v3 JSON. Without the flag, only the v2 JSON has them |
| looks | both | `--plain`, `--ascii`, `NO_COLOR`, a pipe, a narrow terminal, other values of `TERM` and `LANG` | The same text without color, or only ASCII. No bars or notes below 64 columns |
| status | v3 | A cancelled, a failed and an unfinished turn | Each is named. An unfinished turn keeps its credits |
| overlap | v3 | A turn that starts before the last one ends | Each credit counts once |
| store | both | `--store v2`, or no flag | Only that store. v3 is the default. With only v2 sessions, a hint |
| empty | both | No Kiro folder, or no usage in the period | A hint on stderr, exit 0, and where the newest usage is |
| damaged | both | A broken file, a cut-off trace, a symlink, an unused session, a new format | The rest of the report, and a note of what was left out |
| future | both | A turn dated tomorrow | Not on the screens, with a note. It is in the JSON |
| home | both | `KIRO_DIR`, `KIRO_HOME`, or neither | The first one that is set and not empty, else `~/.kiro` |
| refused | both | A bad flag value | Exit 2, a reason, nothing on stdout |
| help | | `--help`, `--version` | Exit 0 |
| closed_pipe | both | `kusage --all \| head -1` | No error |
