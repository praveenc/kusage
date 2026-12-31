---
name: perf
description: Measure time, peak memory and instructions of kusage on fixed invented v3 and v2 stores, and compare two builds. Use after a change to loading, parsing or dependencies, or when asked whether kusage got slower.
---

Run `verify` first: a wrong answer has no speed. Don't run `perf` next to a build. It takes about 10 seconds and needs a C compiler `cc`.

```sh
cargo build --release
python3 .claude/skills/perf/perf.py                # the current build
python3 .claude/skills/perf/perf.py OTHER_BINARY   # compared with another one
```

To build `main` or a tag as the other one, outside your working tree:

```sh
git worktree add /tmp/kusage-main main
cargo build --release --manifest-path /tmp/kusage-main/Cargo.toml   # then /tmp/kusage-main/target/release/kusage
git worktree remove --force /tmp/kusage-main
```

How to read it:

- Trust `M instr` first, then `peak MB`. They hardly vary. `n/a` means that the machine doesn't let users count instructions.
- `ms` is a median. A difference smaller than the gap between `fastest` and `slowest` is noise.
- Compare only rows of the same table. A v2 byte is not the same work as a v3 byte.
- When a number grows by more than a few percent, find the change that caused it, and say what it buys.
