"""End to end: does what a user does, on a small store with numbers worked out by hand. See FEATURES.md."""
import datetime as dt, json, os, pathlib, re, shutil, subprocess, sys, tempfile
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lab
from lab import at, session, turn

BIN = os.path.abspath(sys.argv[1])
HERE = pathlib.Path(__file__).resolve().parent
TODAY = lab.today()
ago = lambda n: TODAY - dt.timedelta(days=n)
TMP = tempfile.mkdtemp(prefix="kusage-flows.")

# 7 days: 4 + 3 = 7 credits, 3 turns. 30 days: + 8 (day 29) = 15. All time: + 16 (day 30) = 31.
STORE = [
    session(1, [turn(at(ago(0), 0), [2.5, 1.5], requests=3, tools=3, failed=1, denied=2, background=0.5, ms=60000)], title="TITLE one"),
    session(2, [turn(at(ago(1), 50), [2.0], "cancelled"), turn(at(ago(1), 86399.999), [1.0])], "/home/someone/acme/site", "model-b", "reviewer", "TITLE two"),
    session(3, [turn(at(ago(29), 0), [8.0], "refusal", background=0.25)], "/home/someone/acme/site", "model-b", title="TITLE three"),
    session(4, [turn(at(ago(30), 86399.999), [16.0])], "/home/someone/acme/old", "model-c", title="TITLE four"),
]
made = 0


def folder():
    global made
    made += 1
    return f"{TMP}/{made}"


def both(store):
    """(name, folder, flags) for the same usage in each store."""
    return [("v3", lab.write_v3(folder(), store), []), ("v2", lab.write_v2(folder(), store), ["--store", "v2"])]


MAIN = both(STORE)


def ok(root, *args, **env):
    r = lab.run(BIN, root, *args, **env)
    assert r.returncode == 0 and r.stderr == "", f"{args}: exit {r.returncode}, stderr {r.stderr!r}"
    return r.stdout


def has(text, *patterns):
    for p in patterns:
        assert re.search(p, text, re.M), f"/{p}/ is not in:\n{text}"


def lacks(text, *patterns):
    for p in patterns:
        assert not re.search(p, text, re.M), f"/{p}/ should not be in:\n{text}"


def overview():
    for _, root, pick in MAIN:
        out = ok(root, *pick)
        has(out, r"^kusage  last 7 days so far .* UTC$", r"^7\.0 credits +3 turns +2\.3 credits per turn$",
            r"^  acme/search +4\.0 +57%", r"^  acme/site +3\.0 +43%", r"^  reviewer +3\.0 +43%", r"^  model-b +3\.0 +43%",
            r"^  acme/site +3\.0 .*1/2 cancelled", r"^All time: 31 credits in 4 sessions since ")
        assert out.index("acme/search") < out.index("acme/site")
        lacks(out, "acme/old", "model-c")


def typical():
    # Weeks of 10, 10, 10 and 10 credits, then one of 20.
    for _, root, pick in both([session(n, [turn(at(ago(7 * n + 3), 5), [20.0 if n == 0 else 10.0])]) for n in range(5)]):
        has(ok(root, *pick), r"^20 credits", r"^2\.0× your typical week .* usually 10$")


def since():
    for _, root, pick in MAIN:
        for value, credits, turns in ((30, "15", 4), ("31d", "31", 5), (ago(29), "15", 4), (ago(30), "31", 5)):
            has(ok(root, *pick, "--since", str(value)), rf"^{credits} credits +{turns} turns")
        has(ok(root, *pick, "--since", "1"), r"today so far", r"^4\.0 credits +1 turn ")


def day():
    for _, root, pick in MAIN:
        for value in ("yesterday", str(ago(1))):
            out = ok(root, *pick, "--day", value)
            has(out, rf"^kusage  {ago(1):%A} ", r"^3\.0 credits +2 turns", r"^  acme/site +3\.0 +100%")
            lacks(out, "acme/search")
        has(ok(root, *pick, "--day", "today"), r"^4\.0 credits +1 turn ")


def all_():
    for kind, root, pick in MAIN:
        out = ok(root, *pick, "--all", "--top", "1")
        unknown = kind == "v2"
        has(out, r"^kusage  all time", r"Credits +31 +Background +" + ("n/a" if unknown else r"0\.8"), r"Sessions +4 +Turns +5$", r"Requests +7 +Tool uses +3$",
            "Failed +n/a +Denied +n/a$" if unknown else "Failed +1 +Denied +2$", r"^  acme/old +16 +52%", r"^  · 27 days without usage$")
        assert len(re.findall(r"^  \w{3} \d{4}-\d\d-\d\d ", out, re.M)) == 4, "not every day is listed"
        lacks(out, "acme/site", "model-a")


def json_():
    for kind, root, pick in MAIN:
        r = json.loads(ok(root, *pick, "--json"))
        s = r["summary"]
        assert (s["credits"], s["turns"], s["sessions"], s["requests"], s["tool_uses"], s["duration_secs"]) == (31.0, 5, 4, 7, 3, 64.0), s
        assert (s["first_day"], s["last_day"]) == (str(ago(30)), str(TODAY)), s
        assert [(g["label"], g["credits"]) for g in r["by_model"]] == [("model-c", 16.0), ("model-b", 11.0), ("model-a", 4.0)], r["by_model"]
        assert [(x["credits"], x["status"]) for x in r["recent"]] == [(4.0, "ok"), (3.0, "cancelled"), (8.0, "error"), (16.0, "ok")], r["recent"]
        extra = {"tool_failures": 1, "tool_denials": 2, "background_credits": 0.75} if kind == "v3" else {}
        assert {k: s.get(k) for k in ("tool_failures", "tool_denials", "background_credits") if k in s} == extra and ("source" in r) == (kind == "v3"), s
        assert json.loads(ok(root, *pick, "--json", "--since", "7", "--top", "1"))["by_project"][0]["label"] == "acme/search"


def titles():
    for kind, root, pick in MAIN:
        for args in ([], ["--all"], ["--json"]):
            if args != ["--json"] or kind == "v3":
                lacks(ok(root, *pick, *args), "TITLE")
            has(ok(root, *pick, *args, "--titles"), "TITLE one", "TITLE two")


def looks():
    for _, root, pick in MAIN:
        for view in ([], ["--all"]):
            show = lambda *args, **env: lab.show(BIN, root, *pick, *view, *args, **env)
            color = show()
            assert "\x1b[" in color, "no color on a terminal"
            for args, env in ((["--plain"], {}), ([], {"NO_COLOR": "1"})):
                assert show(*args, **env) == lab.bare(color), f"{args or env} changes more than color"
            assert show(NO_COLOR="") == color, "an empty NO_COLOR counts as set"
            assert ok(root, *pick, *view) == lab.bare(color), "a pipe changes more than color"
            ascii = show("--ascii")
            assert ascii.isascii() and "\x1b[" in ascii, "--ascii"
            for env in ({"TERM": "linux"}, {"LANG": "C"}, {"LC_ALL": "C"}, {"LC_ALL": "", "LC_CTYPE": "C"}):
                assert show(**env) == ascii, f"{env} is not like --ascii"
            assert show(TERM="dumb") == lab.bare(ascii), "TERM=dumb"
            narrow, wide = show("--plain", width=63), show("--plain", width=64)
            has(wide, r"\d%  █", "cancelled$")
            lacks(narrow, r"\d%  █", "cancelled")
            assert show(LANG=None) == show(LANG="en_US.utf8") == show(LANG="C", LC_ALL="C.UTF-8") == color, "a UTF-8 or unknown locale"


def status():
    root = lab.write_v3(folder(), STORE[1:3] + [session(9, [turn(at(ago(0), 1), [1.0]), turn(at(ago(0), 2), [2.0], None)])])
    has(ok(root, "--all"), "1/2 cancelled$", "✗ 1/1 failed$", " unfinished$")
    assert [(x["status"], x["credits"]) for x in json.loads(ok(root, "--json"))["recent"]] == [("unfinished", 3.0), ("cancelled", 3.0), ("error", 8.0)]


def overlap():
    # Turn b starts before a ends. The running total grows by 1 in a, then by 6 while b is the newest.
    # The summary of a says 5, so 4 of those 6 were for a, and b has cost 2 so far.
    def change(s, lines):
        event = lambda second, kind, run="", **more: json.dumps({"timestamp": lab.stamp(at(ago(0), second)), "payload": {"type": kind, "executionId": run, **more}})
        split = lambda second, main: event(second, "session_metadata", key="creditSplit", value={"main": main})
        spent = event(4, "usage_summary", "a", promptTurnSummaries=[{"unit": "credit", "usage": 5}])
        return [event(0, "turn_start", "a"), split(1, 1), event(2, "turn_start", "b"), split(3, 7), spent, event(5, "turn_end", "a", stopReason="end_turn")]
    r = json.loads(ok(lab.write_v3(folder(), [session(1, [])], change=change), "--json"))
    assert (r["summary"]["credits"], r["summary"]["turns"], r["recent"][0]["status"]) == (7.0, 2, "unfinished"), r


def store():
    root = lab.write_v3(folder(), STORE[:1])
    lab.write_v2(root, STORE[1:2])
    lab.write_v3(root, STORE[3:], bucket=lambda i: "cli")  # That folder belongs to v2, whatever is in it.
    has(ok(root), r"^4\.0 credits", "acme/search")
    assert ok(root) == ok(root, "--store", "v3")
    has(ok(root, "--store", "v2"), "acme/site")
    for args in ([], ["--store", "v2"]):
        assert json.loads(ok(root, *args, "--json"))["summary"]["sessions"] == 1, "both stores are counted"
    r = lab.run(BIN, MAIN[1][1])
    assert (r.returncode, r.stdout) == (0, "") and "Try --store v2" in r.stderr, r


def empty():
    for kind, root, pick in MAIN:
        r = lab.run(BIN, f"{TMP}/nowhere", *pick)
        assert (r.returncode, r.stdout) == (0, "") and f"No Kiro CLI {kind} usage found" in r.stderr and "Try --store" not in r.stderr, r
        assert json.loads(ok(f"{TMP}/nowhere", *pick, "--json"))["summary"]["turns"] == 0
        r = lab.run(BIN, root, *pick, "--day", str(ago(5)))
        assert (r.returncode, r.stdout) == (0, "") and f"Try --day {TODAY}" in r.stderr, r


def damaged():
    root = pathlib.Path(lab.write_v3(folder(), STORE, bucket=lambda i: f"h{i}"))
    one = [next(root.glob(f"sessions/h{i}/*")) for i in range(4)]
    with open(one[0] / "messages.jsonl", "a") as trace:
        trace.write('{"id":"x","timest')
    os.symlink(one[1], root / "sessions/h1/sess_link")
    (one[2] / "session.json").write_text("{")
    (one[3] / "messages.jsonl").unlink()  # Kiro makes such a folder for each unused session.
    shutil.copytree(one[0], root / "sessions/h9/sess_copy")
    header = json.loads((one[1] / "session.json").read_text())
    (one[1] / "session.json").write_text(json.dumps({**header, "schemaVersion": "2.0\x1b[2J"}))
    for args in ([], ["--json"]):
        r = lab.run(BIN, root, *args)
        assert r.returncode == 0 and "\x1b" not in r.stderr, r
        has(r.stderr, r"skipped 3 session", r"skipped 1 trace line", r"format 2\.0 .* is not one kusage knows")
    s = json.loads(r.stdout)
    assert (s["summary"]["credits"], s["source"]["empty_sessions"], s["source"]["skipped_sessions"], s["source"]["bad_lines"]) == (7.0, 1, 3, 1), s
    root = pathlib.Path(lab.write_v2(folder(), STORE))
    next(root.glob("sessions/cli/*3-*.json")).write_text("{")
    r = lab.run(BIN, root, "--store", "v2")
    has(r.stdout, "^7.0 credits")
    has(r.stderr, "skipped 1 session")


def future():
    for _, root, pick in both(STORE[:1] + [session(5, [turn(at(ago(-1), 0), [64.0])], "/x/acme/later")]):
        for args in ([], ["--all"]):
            r = lab.run(BIN, root, *pick, *args)
            has(r.stdout, "4.0")
            lacks(r.stdout, "acme/later", r"\b6[48]\b")
            has(r.stderr, r"left out 1 turn.* after today")
        assert json.loads(ok(root, *pick, "--json"))["summary"]["credits"] == 68.0


def home():
    for kind, root, pick in MAIN:
        other = lab.WRITERS[kind](f"{folder()}/.kiro", STORE[:1])
        credits = lambda **env: json.loads(ok("", *pick, "--json", **env))["summary"]["credits"]
        assert credits(KIRO_DIR=root, KIRO_HOME=other) == 31.0
        assert credits(KIRO_DIR="", KIRO_HOME=root) == credits(KIRO_DIR=None, KIRO_HOME=root) == 31.0
        assert credits(KIRO_DIR=None, KIRO_HOME="", HOME=os.path.dirname(other)) == 4.0


def refused():
    for _, root, pick in MAIN:
        for args in (["--since", "0"], ["--since", "soon"], ["--since", str(ago(-1))], ["--day", "2026-02-30"], ["--day", str(ago(-1))], ["--top", "0"],
                     ["--since", "3", "--day", "today"], ["--store", "v1"], ["--nope"], ["extra"]):
            r = lab.run(BIN, root, *pick, *args)
            assert r.returncode == 2 and r.stdout == "" and r.stderr.startswith("error: "), (args, r)


def help_():
    has(ok(MAIN[0][1], "--help"), "^Usage: kusage", "^Examples:")
    has(ok(MAIN[0][1], "--version"), r"^kusage \d+\.\d+\.\d+$")


def closed_pipe():
    for _, root, pick in MAIN:
        reader, writer = os.pipe()
        os.close(reader)  # Before kusage starts, so that its first write fails.
        r = subprocess.run([BIN, *pick, "--all"], stdout=writer, stderr=subprocess.PIPE, text=True, env=lab.clean_env(root))
        os.close(writer)
        assert r.returncode == 0 and r.stderr == "", r


FLOWS = {f.__name__.strip("_"): f for f in (overview, typical, since, day, all_, json_, titles, looks, status, overlap, store, empty, damaged, future,
                                            home, refused, help_, closed_pipe)}
problems = []


def same(a, b, what):
    if a != b:
        problems.append(f"{what} differ: {sorted(a ^ b)}")


features = (HERE / "FEATURES.md").read_text()
readme = (HERE.parents[2] / "README.md").read_text()
flags = lambda text: set(re.findall(r"--[a-z]+", text))
offered = flags(lab.run(BIN, MAIN[0][1], "--help").stdout.split("Examples:")[0])
same(set(re.findall(r"^\| (\w+) \| (?!Store)", features, re.M)), set(FLOWS), "FEATURES.md and flows.py")
same(flags("".join(re.findall(r"^\| \w+ \|.*", features, re.M))), offered, "the flags of FEATURES.md and --help")
same(flags("".join(re.findall(r"^\| `-.*?\|", readme, re.M))), offered, "the flags of README.md and --help")
for name, flow in FLOWS.items():
    try:
        flow()
    except Exception as e:
        problems.append(f"{name}: {type(e).__name__}: {e}")
if problems:
    print("\n".join(problems))
    print(f"stores kept in {TMP}")
    sys.exit(1)
shutil.rmtree(TMP)
print(f"{len(FLOWS)} user flows work")
