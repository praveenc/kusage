#!/usr/bin/env python3
"""Proves that kusage works. Prints one line for each step, and exits 0 only when none fails. See SKILL.md."""
import concurrent.futures, os, pathlib, shutil, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
CARGO = shutil.which("cargo") or os.path.expanduser("~/.cargo/bin/cargo")
BINARY = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "release" / "kusage"
MAX_BYTES = 1_400_000
NOTHING_TO_DO = 77  # A step that exits with this can't run here. Its last line says why.
failed, skipped = [], []


def script(name, *args):
    return [sys.executable, "-I", str(HERE / name), *map(str, args)]


def execute(command):
    try:
        r = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", timeout=900)
        return r.returncode, r.stdout.strip().splitlines() or [""]
    except (OSError, subprocess.TimeoutExpired) as e:
        return 1, [str(e)]


def run(steps):
    """Run independent steps at the same time, and report each in order."""
    with concurrent.futures.ThreadPoolExecutor() as pool:
        for name, result in [(name, pool.submit(execute, command)) for name, command in steps]:
            code, lines = result.result()
            if code == 0:
                said = next((l for l in reversed(lines) if l.startswith("test result")), lines[-1]).removeprefix("test result: ").strip()
                print(f"ok    {name}: {said or 'clean'}", flush=True)
            elif code == NOTHING_TO_DO:
                skipped.append(name)
                print(f"SKIP  {name}: {lines[-1]}", flush=True)
            else:
                failed.append(name)
                shown = lines if len(lines) <= 60 else [*lines[:30], "...", *lines[-30:]]
                print("\n".join([f"FAIL  {name}", *shown]), flush=True)


def main():
    start = time.time()
    # Cargo itself makes the two that share a folder take turns.
    run([("fmt", [CARGO, "fmt", "--check"]),
         ("clippy", [CARGO, "clippy", "--all-targets", "--locked", "--", "-D", "warnings", "-F", "unsafe_code"]),
         ("test", [CARGO, "test", "--locked"]),
         ("build", [CARGO, "build", "--release", "--locked"])])
    if "build" not in failed:
        size = BINARY.stat().st_size
        print(f"{'ok  ' if size <= MAX_BYTES else 'FAIL'}  size: {size:,} bytes, limit {MAX_BYTES:,}")
        if size > MAX_BYTES:
            failed.append("size")
        peer = os.environ.get("KUSAGE_PEER")
        run([("flows", script("flows.py", BINARY)),
             ("properties", script("properties.py", BINARY, "--seeds", 300)),
             ("recount v3", script("recount.py", BINARY, "v3")),
             ("recount v2", script("recount.py", BINARY, "v2")),
             ("peer", script("peer.py", BINARY, peer) if peer else
              [sys.executable, "-c", f"print('KUSAGE_PEER is not set'); exit({NOTHING_TO_DO})"])])
    if "--self-test" in sys.argv[1:]:
        run([("self-test", script("mutants.py", CARGO))])
    print(f"NOT verified: {', '.join(failed)} failed" if failed else "verified" + (f", except for what was skipped: {', '.join(skipped)}" if skipped else ""), f"({time.time() - start:.0f} s)")
    return 1 if failed else 0


if set(sys.argv[1:]) - {"--self-test"}:
    sys.exit("usage: verify.py [--self-test]")
sys.exit(main())
