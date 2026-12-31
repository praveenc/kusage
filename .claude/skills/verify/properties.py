"""Rules that must hold for any store, tried on random ones. `--seed N` repeats one, `--seeds N` tries more."""
import argparse, datetime as dt, hashlib, os, pathlib, random, re, shutil, sys, tempfile
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lab
from expect import DAY, Usage, chart, comparison, credits, label, plural, short, table
from lab import ALL_ROWS

ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("--seeds", type=int, default=80)
ap.add_argument("--seed", type=int)
opt = ap.parse_args()
BIN, TODAY = os.path.abspath(opt.binary), lab.today()
V3_ONLY = ("tool_failures", "tool_denials", "background_credits")


def equal(got, want, what):
    assert got == want, f"{what}: {got!r}, expected {want!r}"


def digest(root):
    h = hashlib.sha256()
    for p in sorted(pathlib.Path(root).rglob("*")):
        h.update(f"{p} {p.lstat().st_mtime_ns} {p.lstat().st_mode}".encode() + (p.read_bytes() if p.is_file() else b""))
    return h.hexdigest()


def check_json(r, u, v3, who):
    """The report against the usage it was made from."""
    s = r["summary"]
    ends = sorted(u.days)
    want = {"sessions": len(u.sessions), "turns": len(u.turns), "credits": u.credits, "tool_uses": u.count("tools"),
            "first_day": str(ends[0]) if ends else None, "last_day": str(ends[-1]) if ends else None,
            # An unfinished turn has no summary, so its requests and duration are unknown.
            "requests": sum(t["requests"] for t in u.turns if t["stop"])}
    if v3:
        want |= {"tool_failures": u.count("failed"), "tool_denials": u.count("denied"), "background_credits": u.count("background")}
    equal({k: s[k] for k in want}, want, f"{who} summary")
    seconds = sum(t["ms"] for t in u.turns if t["stop"]) / 1000
    assert s["duration_secs"] == seconds if v3 else abs(s["duration_secs"] - seconds) < 1e-6, f"{who} duration_secs {s['duration_secs']}, expected {seconds}"
    for name, key in (("by_project", "path"), ("by_model", "model")):
        equal([(g["label"], g["credits"], g["sessions"], g["turns"]) for g in r[name]], u.groups(key), f"{who} {name}")
        assert all(abs(g["pct"] - g["credits"] / u.credits * 100) < 1e-9 for g in r[name]), f"{who} {name} pct"
    equal([(d["date"], d["credits"]) for d in r["by_day"]], [(str(d), u.days[d]) for d in reversed(ends)], f"{who} by_day")
    equal([d["sessions"] for d in r["by_day"]], [sum(any(t["end"].date() == d for t in kept) for _, kept in u.sessions) for d in reversed(ends)], f"{who} by_day sessions")
    rows = u.recent()
    if v3 and who != "twin":
        assert all(x["title"] is None for x in r["recent"]), f"{who}: a title without --titles"
    equal([(x["credits"], x["status"], dt.datetime.fromisoformat(x["when"])) for x in r["recent"]], [row[:3] for row in rows], f"{who} recent")
    for x, older in zip(r["recent"], [row[0] for row in rows[1:]] + [None]):
        want = None if older is None else (x["credits"] - older) / older * 100
        assert x["delta_pct"] == want or abs(x["delta_pct"] - want) <= 1e-9 * max(1, abs(want)), f"{who} delta_pct"


def read_table(text, title):
    """The rows of one ranked table, as `table` gives them."""
    body = re.search(rf"^{title}\b.*\n((?:  .*\n)*)", text, re.M).group(1)
    return [re.fullmatch(r"  (.*?) +([\d,.]+|<0\.1) +(<?\d+%)  (.*)", l).groups() for l in body.splitlines()]


def check_screen(text, store, first, last, full, v3, who):
    """An 80-column screen in color against the usage it was made from."""
    u, plain = Usage(store, first, last), lab.bare(text)
    every = Usage(store)
    note, usual = comparison(store, first, last, TODAY)
    if full:
        na = lambda n: f"{n:,}" if v3 else "n/a"
        requests = sum(t["requests"] for t in u.turns if t["stop"])
        background = credits(u.count("background")) if v3 else "n/a"
        want = [credits(u.credits), background, f"{len(u.sessions):,}", f"{len(u.turns):,}", f"{requests:,}", f"{u.count('tools'):,}", na(u.count("failed")), na(u.count("denied"))]
        got = re.search(r"  Credits +(\S+) +Background +(\S+)\n  Sessions +(\S+) +Turns +(\S+)\n  Requests +(\S+) +Tool uses +(\S+)\n  Failed +(\S+) +Denied +(\S+)\n", plain)
        equal(list(got.groups()), want, f"{who} totals")
    else:
        head = f"{credits(u.credits)} credits", plural(len(u.turns), "turn"), f"{credits(u.credits / len(u.turns))} credits per turn"
        lines = plain.splitlines()
        equal(tuple(re.split(r"  +", lines[4])), head, f"{who} headline")
        length = (last - max(first, min(every.days))).days + 1
        a_day = f"{credits(len(u.turns) / length)} a day" if length > 1 else None
        equal([x for x in re.split(r"  +", lines[5].strip()) if x], [x for x in (note and note[0], a_day, usual) if x], f"{who} notes")
        if note and note[1]:
            assert f"\x1b[{note[1]}m{note[0]}\x1b[0m" in text, f"{who}: {note} has another color"
    drawn = chart(store, first, last, TODAY)
    if drawn:
        lines = plain.splitlines()
        top = next((i for i, l in enumerate(lines) if l.startswith("Credits per ")), len(lines))
        got = lines[top:top + len(drawn)]
        # ascii() shows what looks the same but isn't.
        wrong = next(((ascii(g), ascii(w)) for g, w in zip(got + [None] * len(drawn), drawn) if g != w), None)
        assert not wrong, f"{who} chart line: {wrong[0]}, expected {wrong[1]}"
    for title, key in (("By project", "path"), ("By agent", "agent"), ("By model", "model")):
        want = table(u.groups(key), u.credits, 3 if full else 5, 0 if full else 5)
        got = read_table(plain, title)
        # A long or hostile label is cut or cleaned, so only its numbers are compared.
        strange = lambda l: "…" in l or lab.CONTROL.search(l)
        equal([(None if strange(g[0]) or strange(w[0]) else g[0], *g[1:]) for g, w in zip(got, want)],
              [(None if strange(g[0]) or strange(w[0]) else w[0], *w[1:]) for g, w in zip(got, want)], f"{who} {title}")
        equal(len(got), len(want), f"{who} rows of {title}")
    for title, rows in [("Biggest sessions", u.biggest())] + ([("Recent sessions", u.recent())] if full else []):
        body = re.search(rf"^{title}.*\n((?:  .*\n)*)", plain, re.M).group(1)
        want = [f"{credits(r[0])}  {r[2].date() if full else short(r[2].date()).ljust(6)}  {r[3]}" for r in rows[:3]]
        equal([l[-len(w):] for l, w in zip(body.splitlines(), want)], want, f"{who} {title}")
        equal(len(body.splitlines()), len(want), f"{who} rows of {title}")
    if full:
        body, newer, want = re.search(r"^By day.*\n((?:  .*\n)*)", plain, re.M).group(1), None, []
        for d in sorted(u.days, reverse=True):
            if newer and (gap := (newer - d).days - 1):
                want.append(f"· {plural(gap, 'day')} without usage")
            n, newer = sum(any(t["end"].date() == d for t in kept) for _, kept in u.sessions), d
            halves = max(1, int(u.days[d] / max(u.days.values()) * 48.0 + 0.5))
            want.append(f"{d:%a} {d} {credits(u.days[d])} {'█' * (halves // 2) + '▌' * (halves % 2)} {plural(n, 'session')}")
        equal([" ".join(l.split()) for l in body.splitlines()], want, f"{who} By day")
    else:
        since = min(every.days)
        assert f"All time: {credits(every.credits)} credits in {plural(len(every.sessions), 'session')} since {short(since)}, {since.year}\n" in plain, f"{who} all-time line"


def safe(binary_args, root, v3):
    """Nothing private, and nothing that can control a terminal, comes out of any view."""
    for args in ([], ["--all"], ["--since", "400", "--titles"], ["--json"], ["--json", "--titles"]):
        r = lab.run(BIN, root, *binary_args, *args)
        equal(r.returncode, 0, f"exit code of {args}: {r.stderr}")
        out = r.stdout + r.stderr.replace(str(root), "")
        assert lab.SECRET not in out, f"{args} prints private text"
        assert lab.HOME not in out, f"{args} prints a full path"
        assert not lab.CONTROL.search(out), f"{args} prints a control character"
        if v3 or "--json" not in args:  # The v2 JSON has always had titles.
            assert "--titles" in args or lab.TITLE not in out, f"{args} prints a title"


def check(seed):
    rng = random.Random(seed)
    tmp = tempfile.mkdtemp(prefix=f"kusage-seed{seed}.")
    v3 = seed % 2 == 0
    kind = "v3" if v3 else "v2"
    pick = ["--store", kind]
    store = lab.random_store(rng, TODAY, v3_only=v3)
    root = lab.WRITERS[kind](f"{tmp}/a", store)
    before = digest(root)
    full = lab.report(BIN, root, *pick, *ALL_ROWS)
    if v3:
        equal(full.pop("source"), {"kiro_schema_versions": ["1.0.0"] if store else [], "empty_sessions": 0, "skipped_sessions": 0, "bad_lines": 0}, "source")
    check_json(full, Usage(store), v3, kind)

    # Any window, as JSON and as a screen. The time zone of the machine means nothing.
    every = Usage(store)
    for args, first, last in [([], None, None), (["--day", "yesterday"], TODAY - DAY, TODAY - DAY)] + [
            (["--since", str(n)], TODAY - DAY * (n - 1), TODAY) for n in (1, 7, 30, rng.randint(2, 420))] + [
            (["--day", str(d)], d, d) for d in rng.sample(sorted(every.days), min(2, len(every.days)))]:
        zone = {"TZ": rng.choice([None, "Asia/Tokyo", "America/Los_Angeles"])}
        who = f"{kind} {' '.join(args)}"
        if first:
            r = lab.report(BIN, root, *pick, *ALL_ROWS, *args)
            r.pop("source", None)
            check_json(r, Usage(store, first, last), v3, who)
        for view in ([], ["--all", "--top", "3"]):
            begin, end = (first, last) if first else (min(every.days, default=TODAY), TODAY) if view else (TODAY - 6 * DAY, TODAY)
            if Usage(store, begin, end).turns:
                check_screen(lab.show(BIN, root, *pick, *args, *view, **zone), store, begin, end, bool(view), v3, f"{who} {' '.join(view)}")

    # --top only cuts.
    n = rng.randint(1, 5)
    cut = lab.report(BIN, root, *pick, "--top", str(n))
    cut.pop("source", None)
    for name in ("by_model", "by_project", "recent"):
        want = full[name][:n]
        if name == "recent" and len(full[name]) > n:
            want[-1] = {**want[-1], "delta_pct": None}  # The next row is not there to compare with.
        equal(cut[name], want, f"--top {n} {name}")
    equal((cut["summary"], cut["by_day"]), (full["summary"], full["by_day"]), "--top changes the totals")

    # v2 and v3 written from the same usage give the same numbers and the same screens.
    if not v3:
        twin = lab.write_v3(f"{tmp}/twin", store)
        a, b = lab.report(BIN, root, *pick, "--titles", *ALL_ROWS), lab.report(BIN, twin, "--titles", *ALL_ROWS)
        check_json(b, Usage(store), True, "twin")
        order = [next(s for s in store if s["id"] == row[4]) for row in Usage(store).recent()]
        equal([x["title"] for x in b["recent"]], [s["title"] for s in order], "v3 titles")
        equal([x["title"] for x in a["recent"]], [s["title"] or (label(s["path"]) if s["path"] else s["id"]) for s in order], "v2 titles")
        for args in ([], ["--all"], ["--since", "90"]):
            a, b = (re.sub(r"(Background|Failed|Denied) +\S+", r"\1", lab.run(BIN, r, *p, *args).stdout) for r, p in ((root, pick), (twin, [])))
            equal(a, b, f"screens of the twins with {args}")
    # Folder names and the order of files mean nothing.
    else:
        moved = lab.report(BIN, lab.write_v3(f"{tmp}/b", rng.sample(store, len(store)), bucket=lambda i: f"z{-i % 5}"), *ALL_ROWS)
        moved.pop("source")
        equal(moved, full, "the order of files changes the report")
        noisy(rng, f"{tmp}/c", store, full)

    safe(pick, root, v3)
    equal(digest(root), before, "kusage changed the store")
    sizes(rng, root, pick)

    # A damaged store still gives a report that adds up.
    lab.damage(rng, root)
    r = lab.report(BIN, root, *pick, *ALL_ROWS)
    for name in ("by_model", "by_project", "by_day", "recent"):
        gap = r["summary"]["credits"] - sum(x["credits"] for x in r[name])
        if name == "by_day" and not v3:
            gap = min(gap, 0)  # A v2 turn can lose its date. Then it is in no day.
        assert abs(gap) < 1e-6 * max(1, r["summary"]["credits"]), f"damaged: {name} does not add up"
    safe(pick, root, v3)
    sizes(rng, root, pick)
    shutil.rmtree(tmp)


def noisy(rng, root, store, full):
    """Bad lines are counted, unknown events are not, and neither changes a number."""
    bad = [0]

    def change(s, lines):
        out = []
        for l in lines:
            if rng.random() < 0.3:
                bad[0] += 1
                out.append(rng.choice(['{"cut', "[]", "nonsense", '{"timestamp":"never","payload":{"type":"user"}}']))
            if rng.random() < 0.2:
                out.append(rng.choice(["", "  ", '{"id":"n","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"from_the_future","x":[1,{"y":null}]}}']))
            out.append(l)
        return out
    r = lab.report(BIN, lab.write_v3(root, store, change=change), *ALL_ROWS)
    equal(r.pop("source")["bad_lines"], bad[0], "bad lines")
    equal(r, full, "a bad or unknown line changes the report")


def sizes(rng, root, pick):
    """Every line fits, on terminals of any width. Narrow layouts change at 44 and 64 columns."""
    for width in [40, 43, 63, 64, rng.randint(41, 100), rng.randint(101, 200)]:
        args = rng.choice([[], ["--since", "30"], ["--since", "400"], ["--day", "yesterday"]]) + rng.choice([[], ["--all"], ["--all", "--top", "1"], ["--titles"]])
        problem = lab.too_wide(lab.show(BIN, root, *pick, *args, width=width), min(width, 100))
        assert not problem, f"{args} at {width}: {problem}"


sys.exit(lab.each_seed(check, opt, "random v3 and v2 stores keep every rule"))
