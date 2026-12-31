"""Compares with another kusage that reads v3, on random and damaged stores: `peer.py BINARY PEER`.
Both must draw the same screens byte for byte, and agree on every JSON field that both have."""
import argparse, os, random, re, shutil, sys, tempfile
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lab

ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("peer")
ap.add_argument("--seeds", type=int, default=100)
ap.add_argument("--seed", type=int)
opt = ap.parse_args()
BIN, PEER, TODAY = os.path.abspath(opt.binary), os.path.abspath(opt.peer), lab.today()
VIEWS = [[], ["--all"], ["--all", "--top", "2"], ["--since", "30"], ["--since", "1"], ["--since", "365"], ["--day", "today"], ["--day", "yesterday"]]
LOOKS = [[], [], ["--titles"], ["--ascii"], ["--plain"]]
TERMS = [{}, {}, {"NO_COLOR": "1"}, {"TERM": "dumb"}, {"TERM": "linux"}, {"LANG": "C"}]


def same(a, b, where=""):
    if isinstance(a, dict) and isinstance(b, dict):
        for k in a.keys() & b.keys():
            same(a[k], b[k], f"{where}.{k}")
    elif isinstance(a, list) and isinstance(b, list):
        assert len(a) == len(b), f"{where}: {len(a)} rows, the peer has {len(b)}"
        for i, (x, y) in enumerate(zip(a, b)):
            same(x, y, f"{where}[{i}]")
    elif where.endswith(".when") and a and b:
        assert re.sub(r"\.?0*Z", "Z", a) == re.sub(r"\.?0*Z", "Z", b), f"{where}: {a}, the peer has {b}"
    elif isinstance(a, float) and isinstance(b, (int, float)):
        assert abs(a - b) <= 1e-9 * max(1, abs(a)), f"{where}: {a}, the peer has {b}"
    else:
        assert a == b, f"{where}: {a!r}, the peer has {b!r}"


def check(seed):
    rng = random.Random(seed)
    root = tempfile.mkdtemp(prefix=f"kusage-peer{seed}.")
    lab.write_v3(root, lab.random_store(rng, TODAY, v3_only=True))
    if seed % 2:
        lab.damage(rng, root)
    for _ in range(5):
        args, width, env = rng.choice(VIEWS) + rng.choice(LOOKS), rng.choice([40, 44, 63, 64, 80, 100, 200]), rng.choice(TERMS)
        assert lab.show(BIN, root, *args, width=width, **env) == lab.show(PEER, root, *args, width=width, **env), f"{args} at {width} with {env} looks different"
        a, b = lab.run(BIN, root, *args, **env), lab.run(PEER, root, *args, **env)
        assert (a.returncode, a.stdout, a.stderr) == (b.returncode, b.stdout, b.stderr), f"{args} in a pipe with {env}"
    r, p = lab.report(BIN, root, *lab.ALL_ROWS), lab.report(PEER, root, *lab.ALL_ROWS)
    same(r, p)
    shutil.rmtree(root)


sys.exit(lab.each_seed(check, opt, "stores look the same in both programs"))
