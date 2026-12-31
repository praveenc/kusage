#!/usr/bin/env python3
"""Time, peak memory and instructions of kusage on fixed invented stores: `perf.py [OTHER_BINARY]`. See SKILL.md."""
import datetime as dt, os, pathlib, random, shutil, statistics, subprocess, sys, tempfile
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "verify"))
import lab

RUNS = 21
BINARY = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", HERE.parents[2] / "target")).resolve() / "release" / "kusage"


def usage(count):
    """The same every time, dates included, so that two runs months apart read the same bytes."""
    rng, first = random.Random(1), dt.date(2026, 1, 1)
    for n in range(count):
        day = first + dt.timedelta(days=rng.randrange(180))
        turns = [lab.turn(lab.at(day, 60 * k + rng.randrange(60)), [rng.randrange(1, 40_000) / 1024], ms=rng.randrange(90_000), requests=rng.randint(1, 5), tools=rng.randint(0, 8))
                 for k in range(rng.randint(1, 9))]
        yield lab.session(n, turns, f"/work/acme/app{n % 40}", f"model-{n % 6}", f"agent-{n % 5}")


def main():
    bins = {"current": str(BINARY)} | ({"other": os.path.abspath(sys.argv[1])} if sys.argv[1:] else {})
    for path in bins.values():
        if not os.access(path, os.X_OK):
            sys.exit(f"no program at {path}")
    cc = shutil.which("cc") or sys.exit("no C compiler `cc`")
    # 0.1.0 has no --store and reads only v2.
    stores = {b: "--store" in lab.run(p, "", "--help").stdout for b, p in bins.items()}
    with tempfile.TemporaryDirectory(prefix="kusage-perf.") as tmp:
        subprocess.run([cc, "-O2", "-o", f"{tmp}/meter", str(HERE / "meter.c")], check=True)
        many = list(usage(2000))
        # A real trace line holds a few KB of text, which kusage has to skip.
        text = lambda s, lines: [l.replace(lab.SECRET, "Lorem ipsum \\\"dolor\\\" sit\\n" * 200) for l in lines]
        work = [("start: --version", "", ["--version"], None),
                ("v3: 2,000 sessions with little text", lab.write_v3(f"{tmp}/many", many), ["--json"], "v3"),
                ("v3: 200 sessions with much text", lab.write_v3(f"{tmp}/text", many[:200], change=text), ["--json"], "v3"),
                ("v2: 2,000 sessions", lab.write_v2(f"{tmp}/v2", many), ["--json"], "v2")]
        if os.getloadavg()[0] > (os.cpu_count() or 1) / 4:
            print("note: this machine is busy, so the times mean less")
        for name, root, args, store in work:
            print(f"\n{name}\n{'':9}{'ms':>8}{'fastest':>9}{'slowest':>9}{'peak MB':>9}{'M instr':>9}")
            can = [b for b in bins if store != "v3" or stores[b]]
            command = {b: [f"{tmp}/meter", bins[b], *args, *(["--store", store] if store and stores[b] else [])] for b in can}
            seen = {b: [] for b in can}
            for i in range(RUNS + 1):  # The first run only fills the file cache. Taking turns spreads the noise.
                for b in can if i % 2 else can[::-1]:
                    code, *numbers = map(float, subprocess.run(command[b], capture_output=True, check=True, env=lab.clean_env(root)).stdout.split())
                    assert code == 0, f"{b} exits {code:.0f}"
                    if i:
                        seen[b].append(numbers)
            middle = {}
            for b, rows in seen.items():
                ms, kb, instr = zip(*rows)
                middle[b] = [statistics.median(x) for x in (ms, kb, instr)]
                print(f"{b:9}{middle[b][0]:8.1f}{min(ms):9.1f}{max(ms):9.1f}{middle[b][1] / 1024:9.1f}" + (f"{middle[b][2]:9.1f}" if middle[b][2] else f"{'n/a':>9}"))
            if len(can) == 2:
                change = [a / b - 1 if b else None for a, b in zip(middle["current"], middle["other"])]
                print("change   " + "".join(f"{x:+.1%}".rjust(w) if x is not None else "n/a".rjust(w) for x, w in zip(change, (8, 27, 9))))
            for b in bins.keys() - set(can):
                print(f"SKIP  {b}: it doesn't read v3")
    print("\nsize: " + ", ".join(f"{b} {os.path.getsize(p):,} bytes" for b, p in bins.items()))


main()
