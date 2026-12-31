"""Shared by the checks: invented Kiro stores, and running kusage on them.

A store is a list of plain dicts, so the same usage can be written as v3 and as v2. Credits are
multiples of 1/1024: their sums are exact in any order, so checks can use ==.
"""
import datetime as dt, fcntl, json, multiprocessing, os, pathlib, pty, re, select, struct, subprocess, tempfile, termios, time, unicodedata

UTC = dt.timezone.utc
SECRET = "CANARY-private-text"  # Message text, tool arguments and tool output. Must never come out.
TITLE = "TITLE"                 # Part of every title. Comes out only on request.
HOME = "/home/someone"          # Start of some workspace paths. Only the last two folders may come out.
CONTROL = re.compile("[\x00-\x09\x0b-\x1f\x7f-\x9f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]")
ALL_ROWS = ("--top", "1000000")


def today():
    """Today's UTC date. Close to midnight it waits, so that no check sees two different days."""
    left = 86400 - time.time() % 86400
    if left < 90:
        time.sleep(left + 1)
    return dt.datetime.now(UTC).date()


def at(day, seconds):
    return dt.datetime(day.year, day.month, day.day, tzinfo=UTC) + dt.timedelta(milliseconds=round(seconds * 1000))


def stamp(t, hours=0):
    """RFC 3339 with milliseconds. `hours` writes the same moment in another time zone."""
    local = t + dt.timedelta(hours=hours)
    return local.strftime("%Y-%m-%dT%H:%M:%S.") + f"{t.microsecond // 1000:03d}" + (f"{hours:+03d}:00" if hours else "Z")


def turn(end, credits, stop="end_turn", ms=1000, requests=1, tools=0, failed=0, denied=0, background=0.0, zone=0):
    """`stop` None is a turn with no end. Only v3 records `failed`, `denied` and `background`."""
    return dict(end=end, credits=credits, stop=stop, ms=ms, requests=requests, tools=tools, failed=failed, denied=denied,
                background=background, zone=zone)


def session(n, turns, path=f"{HOME}/acme/search", model="model-a", agent="builder", title=f"{TITLE} one"):
    return dict(id=f"sess_{n:08d}-0000-4000-8000-000000000000", turns=turns, path=path, model=model, agent=agent, title=title)


def random_store(rng, day, v3_only=False):
    """Up to 12 sessions over the last 400 days. `v3_only` adds unfinished turns and hostile text."""
    paths = [f"{HOME}/acme/search", f"{HOME}/acme/search/", "/srv/acme/search", r"C:\work\acme\tool", "/x/日本語/プロジェクト",
             "/x/y/" + "long-name-" * 9, "/x/acme/infra", None]
    models, agents = ["model-a", "model-b", "model-c", None], ["builder", "reviewer", None]
    if v3_only:
        paths += ["/solo", "/x/evil\x1b[31m\u202e/a\nb\u009b2J"]
        models.append("m\x1b]0;t\x07\u2066")
    used, out = set(), []
    reach = rng.choice([10, 60, 400])
    for n in range(rng.randint(0, 12)):
        turns = []
        for _ in range(rng.choice([0, 1, 1, 2, 3, 8])):
            # Distinct end times: the two stores break ties differently.
            while (when := (rng.choice([0, 1, 2, 6, 7, 8, 29, 30, rng.randint(0, reach)]), rng.randrange(86400))) in used:
                pass
            used.add(when)
            tools = rng.randint(0, 9)
            failed = rng.randint(0, tools)
            turns.append(turn(
                at(day - dt.timedelta(days=when[0]), when[1] + rng.randrange(1000) / 1000),
                [rng.choice([1, 512, 1024, rng.randrange(1, 90_000), rng.randrange(1, 9_000_000)]) / 1024 for _ in range(rng.choice([1, 1, 2]))],
                rng.choice(["end_turn"] * 5 + ["cancelled", "refusal", "max_tokens", "error", "a_new_reason"]),
                rng.randrange(4_000_000), rng.randint(0, 5), tools, failed, rng.randint(0, tools - failed),
                rng.choice([0, 0, rng.randrange(1, 5000) / 1024]), rng.choice([0, 0, 9, -5])))
        turns.sort(key=lambda t: t["end"])
        if v3_only and turns and rng.random() < 0.3:
            turns[-1]["stop"] = None
        out.append(session(n, turns, rng.choice(paths), rng.choice(models), rng.choice(agents), rng.choice([f"{TITLE} one", f"{TITLE} 日本語のタイトル", None])))
    return out


def lines_v3(s):
    """The events of one session, in the order Kiro writes them."""
    out, split, background = [], 0.0, 0.0
    for i, t in enumerate(s["turns"]):
        run = f"{s['id']}-t{i}"

        def add(kind, own=True, **payload):
            tag = {"executionId": run} if own else {}
            out.append(json.dumps({"id": f"e{len(out)}", "timestamp": stamp(t["end"], t["zone"]), "payload": {"type": kind, **tag, **payload}}, ensure_ascii=False))
        add("user", own=False, content=SECRET)
        add("turn_start", turnId=run)
        for k in range(t["tools"]):
            add("tool_call", toolCallId=f"c{k}", args={"path": SECRET})
            result = {"success": False} if k < t["failed"] else {"success": False, "status": "denied"} if k < t["failed"] + t["denied"] else {"success": True}
            add("tool_result", toolCallId=f"c{k}", output=SECRET, **result)
        # Running totals. A quarter went to a sub-agent.
        split, background = split + sum(t["credits"]), background + t["background"]
        add("session_metadata", own=False, key="creditSplit", executionId="", value={"main": split * 0.75, "delegated": split * 0.25, "auxiliary": background})
        add("assistant", content=SECRET)
        if t["stop"] is None:
            continue
        add("usage_summary", elapsedTime=t["ms"], requestIds=[f"r{k}" for k in range(t["requests"])],
            promptTurnSummaries=[{"unit": "credit", "usage": c} for c in t["credits"]] + [{"unit": "token", "usage": 1e6}])
        add("turn_end", stopReason=t["stop"])
    return out


def write_v3(root, store, bucket=lambda i: f"hash{i % 3}", change=lambda s, lines: lines):
    for i, s in enumerate(store):
        folder = pathlib.Path(root, "sessions", bucket(i), s["id"])
        folder.mkdir(parents=True)
        header = {"schemaVersion": "1.0.0", "id": s["id"], "title": s["title"]}
        if s["path"] is not None:
            header["workspacePaths"] = [s["path"]]
        if s["model"] is not None:
            header["modelId"] = s["model"]
        if s["agent"] is not None:
            header["agentMode"] = s["agent"]
        (folder / "session.json").write_text(json.dumps(header))
        (folder / "messages.jsonl").write_text("".join(l + "\n" for l in change(s, lines_v3(s))))
    return root


def write_v2(root, store):
    folder = pathlib.Path(root, "sessions", "cli")
    folder.mkdir(parents=True)
    reasons = {"end_turn": "UserTurnEnd", "cancelled": "Cancelled", "refusal": "ToolUseRejected", "max_tokens": "Error", "error": "Error"}
    for s in store:
        turns = [{"total_request_count": t["requests"], "builtin_tool_uses": t["tools"], "end_reason": reasons.get(t["stop"], t["stop"]),
                  "end_timestamp": stamp(t["end"], t["zone"]), "turn_duration": {"secs": t["ms"] // 1000, "nanos": t["ms"] % 1000 * 1_000_000},
                  "metering_usage": [{"value": c, "unit": "credit"} for c in t["credits"]] + [{"value": 1e6, "unit": "token"}], "result": SECRET} for t in s["turns"]]
        (folder / f"{s['id']}.json").write_text(json.dumps({
            "session_id": s["id"], "cwd": s["path"], "title": s["title"], "session_state": {
                "agent_name": s["agent"], "rts_model_state": {"model_info": {"model_id": s["model"]}},
                "conversation_metadata": {"user_turn_metadatas": turns}}}))
    return root


WRITERS = {"v3": write_v3, "v2": write_v2}


def damage(rng, root):
    """Break some files, as a crash or a new Kiro version could."""
    for path in sorted(pathlib.Path(root).glob("sessions/*/**/*.json*")):
        if rng.random() < 0.6:
            continue
        raw = path.read_bytes()
        cut = rng.randrange(len(raw) + 1)
        kind = rng.randrange(6)
        if kind == 0:
            raw = raw[:cut]
        elif kind == 1:
            raw = raw[:cut] + rng.choice([b"\n", b"\xff\x00", b"null", b"{}\n", b'"', b"[" * 50]) + raw[cut:]
        elif kind == 2:
            raw = re.sub(rb'"(elapsedTime|usage|value|secs|requestIds|promptTurnSummaries|metering_usage|stopReason)": ', rb'"\1": null, "x": ', raw, count=1)
        elif kind == 3:
            raw = re.sub(rb'"type": "turn_end"', b'"type": "from_the_future"', raw, count=1)
        elif kind == 4:
            lines = raw.splitlines(True)
            rng.shuffle(lines)
            raw = b"".join(lines)
        else:
            path.unlink()
            continue
        path.write_bytes(raw)


def clean_env(root, **more):
    """No setting of the caller may change a result. A `more` value of None unsets the variable."""
    env = {k: v for k, v in os.environ.items() if k not in ("NO_COLOR", "LC_ALL", "LC_CTYPE", "COLUMNS", "KIRO_HOME", "TZ")}
    env.update({"TERM": "xterm-256color", "LANG": "C.UTF-8", "KIRO_DIR": str(root), **more})
    return {k: v for k, v in env.items() if v is not None}


def run(binary, root, *args, **env):
    r = subprocess.run([binary, *args], capture_output=True, env=clean_env(root, **env), timeout=20)
    r.stdout, r.stderr = r.stdout.decode(), r.stderr.decode()
    return r


def report(binary, root, *args):
    r = run(binary, root, "--json", *args)
    assert r.returncode == 0, f"--json {args} exits {r.returncode}: {r.stderr}"
    return json.loads(r.stdout)


def show(binary, root, *args, width=80, **env):
    """What kusage draws on a terminal of this width."""
    main, side = pty.openpty()
    fcntl.ioctl(side, termios.TIOCSWINSZ, struct.pack("HHHH", 50, width, 0, 0))
    child = subprocess.Popen([binary, *args], stdout=side, stderr=subprocess.DEVNULL, env=clean_env(root, **env))
    # `side` stays open until all is read: macOS drops unread output when the last program closes it.
    out, deadline = b"", time.monotonic() + 20
    while True:
        done = child.poll() is not None  # Asked first, so that nothing written before the exit is missed.
        if select.select([main], [], [], 0 if done else 0.01)[0]:
            out += os.read(main, 65536)
        elif done:
            break
        elif time.monotonic() > deadline:
            child.kill()
            break
    os.close(main)
    os.close(side)
    code = child.wait(timeout=20)
    assert code == 0, f"{args} exits {code} on a terminal"
    return out.decode().replace("\r\n", "\n")


def bare(text):
    """`text` without colors."""
    return re.sub(r"\x1b\[[0-9;]*m", "", text)


def columns(line):
    """Terminal columns, counted without kusage's own table."""
    return sum(0 if unicodedata.combining(c) else 2 if unicodedata.east_asian_width(c) in "WF" else 1 for c in line)


def too_wide(text, width):
    return next((f"a line has {columns(l)} columns of {width}: {l!r}" for l in bare(text).splitlines() if columns(l) > width), None)


def each_seed(check, opt, what):
    """Run `check(seed)` for every seed, print what failed, and return the exit code."""
    global attempt

    def attempt(seed):
        try:
            check(seed)
        except Exception as e:
            return f"seed {seed}: {type(e).__name__}: {e}"
    seeds = [opt.seed] if opt.seed is not None else range(opt.seeds)
    # Processes, because the checks themselves take most of the time. "fork" lets them see `attempt`.
    with multiprocessing.get_context("fork").Pool(min(8, os.cpu_count() or 1)) as pool:
        problems = [p for p in pool.imap(attempt, seeds) if p]
    if problems:
        print("\n".join(p[:1500] for p in problems[:5]))
        print(f"{len(problems)} of {len(seeds)} seeds fail. Repeat one with --seed N; its stores are kept in {tempfile.gettempdir()}/kusage-*N.*")
        return 1
    print(f"{len(seeds)} {what}")
    return 0
