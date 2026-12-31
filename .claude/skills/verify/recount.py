"""Adds up the user's real store without kusage's code, and compares. Prints counts and totals only,
never a label. `recount.py BINARY v3|v2`. Exit code 77 means that there is nothing to count."""
import collections, datetime as dt, glob, json, os, re, subprocess, sys

BIN, KIND = sys.argv[1:]
ROOT = os.environ.get("KIRO_DIR") or os.environ.get("KIRO_HOME") or os.path.expanduser("~/.kiro")
MOMENT = lambda text: dt.datetime.fromisoformat(text).astimezone(dt.timezone.utc)


def number(x):
    return x if isinstance(x, (int, float)) and not isinstance(x, bool) else 0


def read_v3():
    """(project, model, turns, background credits, tool results that failed, denied) for each session."""
    for path in glob.glob(f"{ROOT}/sessions/*/sess_*/messages.jsonl"):
        try:
            with open(os.path.join(os.path.dirname(path), "session.json")) as f:
                header = json.load(f)
            assert header["id"] == os.path.basename(os.path.dirname(path))
        except (OSError, ValueError, KeyError, TypeError, AssertionError):
            continue
        turns, order, running, extra, background, failed, denied = {}, [], 0, 0, 0, 0, 0
        with open(path, "rb") as trace:
            for line in trace:
                try:
                    event = json.loads(line)
                    now, p = MOMENT(event["timestamp"]), event["payload"]
                    kind, run = p["type"], p.get("executionId")
                except (ValueError, KeyError, TypeError, AttributeError):
                    continue  # The cut-off last line of a live session.
                if kind in ("turn_start", "usage_summary", "turn_end") and isinstance(run, str) and run not in turns:
                    turns[run] = {"paid": None, "guess": 0, "end": now, "over": False}
                    order.append(run)
                if run in turns and not turns[run]["over"]:
                    turns[run]["end"] = max(turns[run]["end"], now)
                if kind == "turn_end":
                    turns[run].update(end=now, over=True)
                elif kind == "tool_result" and order:
                    denied += p.get("status") == "denied"
                    failed += p.get("status") != "denied" and p.get("success") is False
                elif kind == "session_metadata" and p.get("key") == "creditSplit":
                    value = p["value"] if isinstance(p.get("value"), dict) else {}
                    background += max(0, number(value.get("auxiliary")) - extra)
                    extra = number(value.get("auxiliary"))
                    total = number(value.get("main")) + number(value.get("delegated"))
                    if order and turns[order[-1]]["paid"] is None and total > running:
                        turns[order[-1]]["guess"] += total - running
                        if not turns[order[-1]]["over"]:
                            turns[order[-1]]["end"] = max(turns[order[-1]]["end"], now)
                    running = total
                elif kind == "usage_summary":
                    paid = [number(e.get("usage")) for e in p.get("promptTurnSummaries") or [] if e.get("unit") == "credit"]
                    if paid:
                        # What this turn cost beyond its own guess was guessed for the turns that started later.
                        rest = sum(paid) - turns[run]["guess"]
                        turns[run].update(paid=(turns[run]["paid"] or 0) + sum(paid), guess=0)
                        for later in order[order.index(run) + 1:]:
                            taken = max(0, min(rest, turns[later]["guess"]))
                            turns[later]["guess"] -= taken
                            rest -= taken
        paths = header.get("workspacePaths") or header.get("rootPaths") or [None]
        yield paths[0], header.get("modelId"), [(t["end"], (t["paid"] or 0) + t["guess"]) for t in turns.values()], background, failed, denied


def read_v2():
    for path in glob.glob(f"{ROOT}/sessions/cli/*.json"):
        try:
            with open(path) as f:
                s = json.load(f)
            state = s.get("session_state") or {}
            turns = [(MOMENT(t["end_timestamp"]) if t.get("end_timestamp") else None, sum(m["value"] for m in t.get("metering_usage", []) if m.get("unit") == "credit"))
                     for t in (state.get("conversation_metadata") or {}).get("user_turn_metadatas", [])]
        except (OSError, ValueError, KeyError, TypeError, AttributeError):
            continue
        yield s.get("cwd"), ((state.get("rts_model_state") or {}).get("model_info") or {}).get("model_id"), turns, 0, 0, 0


def recount():
    total = collections.Counter()
    tables = {k: collections.defaultdict(lambda: [0, 0.0]) for k in ("by_project", "by_model", "by_day")}

    def add(table, key, credits):
        tables[table][key][0] += 1
        tables[table][key][1] += credits
    for path, model, turns, background, failed, denied in {"v3": read_v3, "v2": read_v2}[KIND]():
        total["background_credits"] += background
        if not turns:
            continue
        credits = sum(c for _, c in turns)
        total.update(sessions=1, turns=len(turns), credits=credits, tool_failures=failed, tool_denials=denied)
        parts = [x for x in re.split(r"[/\\]", path or "") if x]
        add("by_project", "/".join(parts[-2:]) if parts else path or "(unknown)", credits)
        add("by_model", model or "(unknown)", credits)
        days = collections.Counter()
        for end, c in turns:
            if end:
                days[str(end.date())] += c
        for day, c in days.items():
            add("by_day", day, c)
    return total, tables


def ask():
    r = subprocess.run([BIN, "--store", KIND, "--json", "--top", "1000000"], capture_output=True, text=True)
    if r.returncode:
        sys.exit(f"kusage exits {r.returncode}")
    return json.loads(r.stdout)


def main():
    pattern = {"v3": "*/sess_*/messages.jsonl", "v2": "cli/*.json"}[KIND]
    if not glob.glob(f"{ROOT}/sessions/{pattern}"):
        print(f"no Kiro {KIND} sessions on this machine")
        return 77
    for _ in range(3):
        report = ask()
        total, tables = recount()
        if ask() == report:
            break
    else:
        print("a live session keeps changing the store. Run it again later")
        return 77
    near = lambda a, b: abs(a - b) <= 1e-6 * max(1, abs(b))
    bad = []
    for field in ("sessions", "turns", "credits") + (("background_credits", "tool_failures", "tool_denials") if KIND == "v3" else ()):
        if not near(report["summary"][field], total[field]):
            bad.append(f"{field}: {report['summary'][field]}, recounted {total[field]}")
    for name, want in tables.items():
        got = {r.get("label", r.get("date")): (r["sessions"], r["credits"]) for r in report[name]}
        if KIND == "v2" and name == "by_project":  # v2 labels keep the slash of a path with one part.
            got = {k.removeprefix("/"): v for k, v in got.items()}
        wrong = sum(k not in got or got[k][0] != n or not near(got[k][1], c) for k, (n, c) in want.items())
        if wrong or len(got) != len(want):
            bad.append(f"{name}: {wrong} wrong rows, {len(got)} rows, recounted {len(want)}")
    if bad:
        print("\n".join(bad))
        return 1
    print(f"{total['sessions']} sessions, {total['turns']} turns, {total['credits']:,.2f} credits, and every table match")
    return 0


try:
    sys.exit(main())
except Exception as e:  # A message could quote the store.
    sys.exit(f"recount.py failed: {type(e).__name__} on line {e.__traceback__.tb_next.tb_lineno if e.__traceback__.tb_next else e.__traceback__.tb_lineno}")
