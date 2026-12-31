# AGENTS.md

kusage is a Rust CLI. It reads local Kiro CLI session files (the v3 store, or v2 with `--store v2`) and prints a usage report: one screen, every table (`--all`) or `--json`. It has no network access and no unsafe code.

## Read first
- `docs/CONTEXT.md`: code map with `file:line` refs. Re-verify the refs if HEAD is past the commit it names.
- `docs/KIRO-V3-STORAGE.md`: the Kiro v3 on-disk format. Every claim has a confidence tag.
- `docs/UPGRADE-BACKLOG.md`: prioritized work (P0–P5). Work is tracked as GitHub issues in the milestone "Kiro v3 support".

## Commands
```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```
MSRV: see `rust-version` in Cargo.toml.

## Code rules
- Keep `aggregate.rs`, `trend.rs`, `window.rs` and `render.rs` in `src/` pure. Put format-specific parsing in the loader and model modules.
- Parse leniently: unknown fields and event types must not fail a session. Count skipped files and lines.
- For v3, the screens match those of a peer version of kusage byte for byte, and the maintainer compares the two.
- One issue per PR.

## Privacy
Kiro session traces contain customer data.
- kusage outputs metrics only: never message text, tool args, tool output, or workspace paths beyond the project label. Titles only with `--titles`, and in the v2 JSON.
- Pass all text from session files through `style::clean` (or `fit`) before it goes to the terminal.
- To inspect a real store, read its structure only, with jq. Do not open trace files directly:
  `jq -c '[paths(scalars) as $p | "\($p|map(tostring)|join(".")):\(getpath($p)|type)"]' <file>`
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
