# AGENTS.md

kusage is a Rust CLI. It reads local Kiro CLI session files (the v3 store, or v2 with `--store v2`) and prints a usage report: one screen, every table (`--all`) or `--json`. It has no network access and no unsafe code.

## Read first
- `docs/CONTEXT.md`: code map and design decisions.
- `docs/KIRO-V3-STORAGE.md`: the Kiro v3 on-disk format. Every claim has a confidence tag.
- `docs/UPGRADE-BACKLOG.md`: prioritized work (P0–P5). Work is tracked as GitHub issues in the milestone "Kiro v3 support".

## Commands
```sh
cargo build && cargo test                      # while you work
python3 .claude/skills/verify/verify.py        # every check, about 20 seconds
```
Skills in `.claude/skills/` do the repeated work: `verify` (every check), `screenshot` (dark and light images from invented usage), `perf` (compares two builds). MSRV: see `rust-version` in Cargo.toml.

## Done means
- `verify` passes, with no `SKIP` that matters for the change, and you looked at the output.
- Never loosen a check to pass. Ask. After three failed rounds, stop and ask.
- A new or changed feature has its row in `.claude/skills/verify/FEATURES.md`, its flow and its README text.

## Code rules
- Keep `aggregate.rs`, `trend.rs`, `window.rs` and `render.rs` in `src/` pure. Put format-specific parsing in the loader and model modules.
- Parse leniently: unknown fields and event types must not fail a session. Count skipped files and lines.
- The JSON is a contract: only add fields. The v2 JSON keeps the shape and numbers of 0.1.0.
- Color is never the only signal. A new drawing character needs an entry in `to_ascii`. No line is wider than the terminal, from 40 columns up.
- A peer version of kusage draws the same v3 screens byte for byte. With `KUSAGE_PEER` set to its path, `verify` compares the two.
- One issue per PR.

## Easy to get wrong
- Days are UTC calendar days, whatever the time zone of the machine or of a timestamp. `--since 7` is today and the 6 days before.
- A v3 turn's credits come from `usage_summary`. `creditSplit` is a running total for the session, so its growth is only an estimate for a turn that has no summary yet.
- `auxiliary` in `creditSplit` is background credits. They are never part of `credits`, and count even without a turn in the window.
- Add up v3 durations as whole milliseconds. A sum of floats depends on the order of the files.
- "Typical" is a median of earlier windows, not an average.
- v2 has no background credits, failures or denials. Show `n/a`, never 0.
- v3 titles come from the user's first prompt.
- Tests can't show that kusage reads the format wrongly. The recount in `verify` can.

## Privacy
Kiro session traces contain customer data.
- kusage outputs metrics only: never message text, tool args, tool output, or workspace paths beyond the project label. Titles only with `--titles`. The one exception is the v2 JSON, which has always had titles.
- Pass all text from session files through `style::clean` (or `fit`) before it goes to the terminal, stderr included. JSON goes through `escape_unsafe`.
- To inspect a real store, read its structure only, with jq. Do not open trace files directly:
  `jq -c '[paths(scalars) as $p | "\($p|map(tostring)|join(".")):\(getpath($p)|type)"]' <file>`
- Tests, docs and images use invented names and numbers.
- Fixtures in `tests/fixtures/` keep keys, event types, enum values, numbers, booleans, timestamps and ids. Replace every other string with `"REDACTED"`, and workspace paths with `"/redacted/project"`.

## Git and PR conventions
- Name a branch by its type: `feat/`, `fix/`, `refactor/`, `docs/`, `test/` or `chore/`. Example: `feat/provider-selection`.
- Use Conventional Commits, e.g. `feat(providers): add a choice of active providers`. Keep the subject under 72 characters. Write the body in ASD-STE100.
- Do not add AI signatures: no `Co-authored-by` lines for an AI, no "Generated with" lines, no session links. The commit author is the person who submits the change.
- Never commit secrets or `.env` files.
- Open pull requests with `gh pr create`. Use these sections in the description:
  - **Summary**: what changes and why.
  - **Changes**: each file or area, and what changes in it.
  - **Tests**: the commands that you ran, with the results, and what you did not run.
  - **Notes**: decisions, limits and follow-up work.
- The maintainer merges with a merge commit, not a squash. Keep each commit whole: it must build and pass the tests.
