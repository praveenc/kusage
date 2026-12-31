---
name: verify
description: Prove that kusage works - format, lint, tests, build, user flows, random v2 and v3 stores, and a recount of the real Kiro store. Use after any change to the source, the README flags or the checks, and before calling work done.
---

Run it from anywhere in the repo. It takes about 20 seconds, or a minute after a clean checkout. It needs Rust, Python 3.11 or later, and Linux or macOS.

```sh
python3 .claude/skills/verify/verify.py               # after every change
python3 .claude/skills/verify/verify.py --self-test   # after changing a check: plants known bugs, 1 to 2 minutes more
```

It prints one line for each step, and exits 0 only when none fails. `SKIP` says what could not run, and why.

| Step | Question |
| --- | --- |
| fmt, clippy, test, build | Does the code hold together, without `unsafe`? |
| size | Is the binary still small? |
| flows | Does everything in [FEATURES.md](FEATURES.md) work for a user, on both stores? |
| properties | On random and damaged stores: is every number and bar right, do v2 and v3 agree, does every line fit, does nothing private come out? |
| recount v3, v2 | Does it match a separate count of your real store? Prints counts and totals only |
| peer | Does another kusage that reads v3 draw the same screens? Runs only when `KUSAGE_PEER` is the path of one |

`expect.py` works out what the screens should say. It follows the README, not the Rust code: don't port code into it.

## The loop

1. If a feature changes, change its row in `FEATURES.md` and its flow first.
2. Make the change and run `verify.py`. To repeat one failure: `python3 .claude/skills/verify/properties.py target/release/kusage --seed N`. `flows.py` and `peer.py` run on their own too.
3. Fix the code, not the check. After three failed rounds, stop and ask.
4. Look at the output yourself: `kusage`, `--day yesterday`, `--all`. For a change of layout or color, use the `screenshot` skill.
5. When a bug got past the checks, add a check that finds it and a line in `mutants.py`, then run `--self-test`.

## Rules

- Never loosen a check or raise the size limit to pass. Ask the maintainer first, and say so in the pull request.
- Seeds are fixed, so a failure is never bad luck. For a deeper search, use `--seeds 2000`.
- A skipped recount means that nothing was compared with real files. Say so.
- When the recount differs, find out whether kusage or `recount.py` reads the format wrongly before you change either.
- `STALE` in the self-test means that the code of a planted bug has moved. Update its line in `mutants.py`.
