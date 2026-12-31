<div align="center">

# kusage

**See how much you're using Kiro CLI, right from your terminal.**

A local, fast Rust CLI that turns [Kiro CLI](https://kiro.dev)'s session data into one screen: what your sessions cost in credits, compared with a typical week, and on which projects, agents and models.

> [!NOTE]
> `kusage` reads the **Kiro CLI v3** store. Add `--store v2` to read the **Kiro CLI v2** store. It shows one store at a time.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org)
[![Local only](https://img.shields.io/badge/network-none-brightgreen.svg)](#privacy)

</div>

---

## Why kusage

Kiro CLI tracks your usage locally, but there's no easy way to *see* it. `kusage` reads that local data and shows it on one screen, so you can answer questions like: how many credits did I burn this week, which model and project drove most of my usage, and did my recent sessions succeed?

Everything runs **locally**: no network calls, no telemetry, no writing back to Kiro's data.

## Install

`kusage` is a Rust CLI, so you need the Rust toolchain first. If you don't have it, install it from [rustup.rs](https://rustup.rs):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Then install `kusage`:

```bash
# The latest release
cargo install --git https://github.com/praveenc/kusage --tag v0.2.0 --locked

# Or from source
git clone https://github.com/praveenc/kusage
cd kusage
cargo install --path .
```

Either way you get a `kusage` binary on your `PATH`. Prefer not to install? Build a release binary and run it in place:

```bash
git clone https://github.com/praveenc/kusage
cd kusage
cargo build --release
./target/release/kusage
```

To update a source install later, pull and reinstall:

```bash
git pull
cargo install --path . --force
```

## Quick start

Just run it:

```bash
kusage
```

That shows the last 7 days, compared with your typical week. Here it is with invented data:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/overview-dark.png">
  <img src="docs/assets/overview-light.png" width="760" alt="The default kusage screen: 118 credits in 71 turns over the last 7 days, 52% above a typical week. Below that, a bar chart of credits per day, tables by project, agent and model, and the three biggest sessions, one unfinished, one failed and one cancelled.">
</picture>

<details>
<summary><strong>Everything, with <code>kusage --all</code></strong></summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/all-dark.png">
  <img src="docs/assets/all-light.png" width="760" alt="The kusage --all screen: totals, a bar chart of credits per week, tables by project, agent and model, the biggest and the most recent sessions, and every day with its credits and sessions.">
</picture>

</details>

## Everyday usage

`kusage` is a single command with a few flags. Combine them freely.

```bash
kusage --since 30        # the last 30 days, counting today
kusage --since 2026-12-01
kusage --day yesterday   # what one day was spent on
kusage --all             # every table and every day, for all time
kusage --all --since 30 --top 5
kusage --store v2        # the sessions of Kiro CLI v2
```

### All options

| Flag | Description | Default |
| --- | --- | --- |
| `--since <DAYS\|DATE>` | Cover DAYS calendar days, counting today (`7` or `7d`), or from a date to today | 7 days; all time with `--all` or `--json` |
| `--day <DATE>` | Cover one day: a date, `today` or `yesterday`. Not with `--since` | |
| `--all` | Every table and every day, instead of the one screen | off |
| `--top <N>` | Rows in each ranked table and session list of `--all` and `--json`. Days are never cut | `10` |
| `--json` | Print the report as JSON | off |
| `--plain` | Turn off colors | off |
| `--ascii` | Draw with ASCII characters only | off |
| `--titles` | Show session titles, which Kiro makes from your first prompt | off |
| `--store <v3\|v2>` | Which Kiro CLI session store to read | `v3` |
| `-h`, `--help`, `-V`, `--version` | Print help or the version | |

Days are UTC. Turns dated after today mean a wrong clock: the screens leave them out, and a note on stderr counts them.

### Scripting with `--json`

`--json` prints a stable, structured report you can pipe into other tools:

```bash
# Total credits over the last 30 days
kusage --since 30 --json | jq '.summary.credits'

# Your top model by credits
kusage --json | jq -r '.by_model[0].label'

# Credits per day as a TSV
kusage --json | jq -r '.by_day[] | [.date, .credits] | @tsv'
```

For v3, the report also has `summary.tool_failures`, `summary.tool_denials`, `summary.background_credits` (credits charged outside every turn, not part of `summary.credits`) and `source` (format versions, and what was left out). `recent[].title` is `null` for v3 unless you add `--titles`.

### Reading the screen

**Typical** is the median of the 4 windows of the same length before the one shown. For one day, it is the median of the 28 days before. Windows that start before your first usage don't count. "usually" is the average credits per turn in those windows. Today alone has no comparison, because it isn't over yet.

In the chart, each bar is one day; a longer window gets a bar for each week, or for each 30 days or more. A dot is a day with no usage. The peak is yellow, the days the report covers are bright, and the others are dim.

A comparison is green at 25% or more below typical, yellow at 25% or more above, and red from twice typical.

In the tables, share is the part of the credits in the window. The one screen shows at most 5 rows in each table and folds rows under 5% into "others". A session row ends with its number of turns, or with the first of these that applies:

| Note | Meaning |
| --- | --- |
| `✗ 2/30 failed` | 2 of its 30 turns ended in an error |
| `1/24 cancelled` | One turn was cancelled |
| `unfinished` | A turn has no end: it is still running, or Kiro stopped in the middle (v3 only) |

`--all` also shows totals. "Background" is credits charged outside every turn, "Failed" and "Denied" count tool calls. Kiro v2 records none of these, so they show as `n/a` with `--store v2`.

### Terminals

| What | When |
| --- | --- |
| Color | Output is a terminal, and there is no `--plain`, `TERM` is not `dumb`, and `NO_COLOR` is unset or empty |
| ASCII | `--ascii`, or the locale (`LC_ALL`, `LC_CTYPE`, `LANG`) is not UTF-8, or the terminal is `dumb` or `linux` |
| Width | The terminal's width, kept between 40 and 100 columns. 80 when the output is not a terminal |

Below 64 columns, the tables have no bars and the session lists have no notes.

## What changed since 0.1.0

These changes can break scripts:

- `kusage` reads the v3 store by default. Use `--store v2` for the old one.
- `--since N` covers UTC calendar days, today and the N-1 days before. It was the last N × 24 hours. This also applies to `--json` and to `--store v2`.
- Without flags, `kusage` shows the last 7 days on one screen. `--all` shows everything. The old dashboard and its banner are gone.
- Titles show only with `--titles`. The v2 JSON still has them, but a session without a title shows its project there, not its full path.
- The v2 JSON escapes every control character. Parsed values stay the same.
- Days are UTC in `--store v2` too, even when Kiro wrote a time with another offset.
- `--top 0` is refused. It used to mean 1.

The JSON for `--store v2` has the same shape as before.

## Contributing

Issues and pull requests are welcome. To work on `kusage`:

```bash
cargo build && cargo test                  # while you work
python3 .claude/skills/verify/verify.py    # before a pull request: every check, about 20 seconds
```

`verify` needs Python 3.11 or later, on Linux or macOS. It runs the format check, clippy, the tests and a release build, then tries every feature on invented v3 and v2 stores. If you use Kiro, it also recounts your own store and prints only counts and totals. [AGENTS.md](AGENTS.md) has the rules for the code.

---

## How it works

<details open>
<summary><strong>Where the data comes from</strong></summary>

Kiro CLI v3 stores each session as a folder, and v2 (`--store v2`) stores it as one file:

```
~/.kiro/sessions/<workspace-hash>/sess_<uuid>/{session.json,messages.jsonl}
~/.kiro/sessions/cli/<session-uuid>.json
```

They record credits, requests, tool calls, timing and how each turn ended. `kusage` reads these files **read-only** and adds them up. A v3 turn that has no final cost yet, such as one still running, gets an estimate from the session's running credit total. Cloud sessions are not stored on your machine, so `kusage` can't see them.

If your Kiro home lives somewhere else, point `kusage` at it with `KIRO_DIR` (or `KIRO_HOME`):

```bash
export KIRO_DIR=/path/to/your/.kiro   # kusage reads $KIRO_DIR/sessions
kusage
```

</details>

<details>
<summary><strong>Credits, not tokens</strong></summary>

Kiro reports cost as **credits** (each model has a rate multiplier). v3 has no token counts, and v2 has the fields but never fills them, so the screens leave tokens out.

</details>

<details>
<summary><strong>Privacy</strong></summary>

`kusage` is entirely local:

- No network calls, ever.
- No telemetry or analytics.
- Read-only: it never writes to Kiro's session data.

The only files it reads are your local Kiro session files. v3 traces hold your messages and tool output; `kusage` takes only metrics from them and never prints message text. Titles can hold private text, so the screens and the v3 JSON show them only with `--titles`. The v2 JSON always has titles.

</details>

<details>
<summary><strong>Scope</strong></summary>

- **In:** read-only local parsing, totals by project, agent, model, day and session, the two screens, and `--json`.
- **Not yet:** no network features, no telemetry, no watch/live mode, no export beyond `--json`.

Inspired by [ccusage](https://github.com/ccusage/ccusage) for the concept.

</details>

## License

[MIT](LICENSE) © Praveen Chamarthi
