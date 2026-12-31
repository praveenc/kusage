#!/usr/bin/env python3
"""Screenshots kusage as dark and light PNG files, from invented usage. See SKILL.md."""
import argparse, datetime as dt, glob, html, os, pathlib, random, re, shutil, subprocess, sys, tempfile
sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "verify"))
import lab

ROOT = HERE.parents[2]
ASSETS = ROOT / "docs" / "assets"
BINARY = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "release" / "kusage"
# One column is exactly 9 pixels, so that boxes above each other line up. The font itself is 0.03 wider.
FONT, COLUMN, LINE, PAD = 15, 9, 20, 20
# Background, text, dim text, then the ANSI colors that kusage uses.
THEMES = {
    "dark": dict(back="#0d1117", text="#e6edf3", dim="#8b949e", c31="#ff7b72", c32="#56d364", c33="#e3b341", c35="#d2a8ff", c36="#56d4dd", dim36="#2a7f88"),
    "light": dict(back="#ffffff", text="#1f2328", dim="#59636e", c31="#cf222e", c32="#1a7f37", c33="#9a6700", c35="#8250df", c36="#1b7c83", dim36="#7fbcc1"),
}


def demo_store():
    """Seven weeks of one invented person's work. The same every time, but for the dates."""
    rng, today, sessions = random.Random(7), lab.today(), []
    kinds = [("/work/acme/search", "builder", "model-large", 1.6), ("/work/acme/search", "reviewer", "model-large", 0.9), ("/work/acme/checkout", "builder", "model-medium", 1.0),
             ("/work/acme/mobile", "designer", "model-medium", 0.7), ("/work/acme/infra", "reviewer", "model-small", 0.3), ("/work/acme/docs", "writer", "model-small", 0.2)]
    for ago in range(48, -1, -1):
        if ago % 7 == 4 or (ago % 7 == 5 and rng.random() < 0.6):  # Days off.
            continue
        for path, agent, model, size in rng.sample(kinds, rng.randint(1, 3)):
            turns, clock = [], rng.uniform(8, 11) * 3600
            for _ in range(rng.randint(2, 9)):
                clock += rng.uniform(120, 1500)
                tools = rng.randint(1, 14)
                turns.append(lab.turn(lab.at(today - dt.timedelta(days=ago), clock), [round(size * rng.lognormvariate(0.6, 0.6), 2)], ms=rng.randrange(20_000, 400_000),
                                      requests=rng.randint(1, 9), tools=tools, failed=int(rng.random() < 0.15), denied=int(tools > 12), background=rng.choice([0, 0, 0.12])))
            sessions.append(lab.session(len(sessions), turns, path, model, agent))
    # One of each way that a turn can go wrong, in sessions large enough to be listed.
    recent = sorted((s for s in sessions[:-1] if (today - s["turns"][-1]["end"].date()).days < 7), key=lambda s: -sum(t["credits"][0] for t in s["turns"]))
    recent[0]["turns"][2]["stop"] = "error"
    recent[1]["turns"][1]["stop"] = "cancelled"
    sessions[-1]["turns"][-1]["stop"] = None
    return sessions


def box(run, column):
    """Lines and blocks become boxes at exact places, because a font leaves gaps between them."""
    width, back = len(run) * COLUMN, "currentColor"
    if run[0] in "█▌":
        width -= run.count("▌") * COLUMN / 2
    elif run[0] == "─":
        back = "linear-gradient(currentColor,currentColor) 0 50%/100% 1px no-repeat"
    elif run[0] == "│":
        back = "linear-gradient(currentColor,currentColor) 50% 0/1px 100% no-repeat"
    else:
        back = f"linear-gradient(currentColor,currentColor) 0 100%/100% {('▁▂▃▄▅▆▇'.index(run) + 1) * 12.5}% no-repeat"
    return f"<i style='left:{column * COLUMN}px;width:{width}px;background:{back}'></i>{' ' * len(run)}"


def page(screen, theme):
    t = THEMES[theme]
    looks = {"1": "font-weight:bold", "2": f"color:{t['dim']}", "2;36": f"color:{t['dim36']}", "1;36": f"font-weight:bold;color:{t['c36']}",
             **{c: f"color:{t['c' + c]}" for c in ("31", "32", "33", "35", "36")}}
    body = ""
    for line in screen.splitlines():
        column, out = 0, ""
        for code, blocks, text in re.findall(r"\x1b\[([\d;]+)m|(█+▌?|▌|─+|[│▁▂▃▄▅▆▇])|([^\x1b█▌─│▁▂▃▄▅▆▇]+)", line):
            if code:
                out += "</b>" if code == "0" else f"<b style='{looks[code]}'>"  # An unknown color is an error.
            else:
                out += box(blocks, column) if blocks else html.escape(text)
                column += lab.columns(blocks or text)
        body += f"<div>{out}</div>"
    return (f"<!doctype html><meta charset=utf-8><style>body{{margin:{PAD}px;background:{t['back']};color:{t['text']}}}b{{font-weight:normal}}"
            f"pre{{margin:0;font:{FONT}px/{LINE}px 'DejaVu Sans Mono',Menlo,Consolas,monospace;letter-spacing:{COLUMN - FONT * 0.60205:.4f}px}}"
            f"div{{position:relative;height:{LINE}px}}i{{position:absolute;top:0;height:{LINE}px}}</style><pre>{body}</pre>")


def chromium():
    home = os.path.expanduser("~/.cache/ms-playwright")
    found = [p for name in ("chrome-headless-shell", "headless_shell", "chrome") for p in sorted(glob.glob(f"{home}/chromium*/*/{name}"), reverse=True)]
    found += filter(None, map(shutil.which, ("chromium", "chromium-browser", "google-chrome", "chrome")))
    if not found:
        sys.exit("No Chromium in ~/.cache/ms-playwright or on PATH. One way to get it: npx playwright install chromium-headless-shell")
    return found[0]


def shoot(browser, screen, width, name, folder):
    height = LINE * len(screen.splitlines()) + 2 * PAD
    pixels = COLUMN * width + 2 * PAD
    for theme in THEMES:
        with tempfile.TemporaryDirectory() as tmp:
            source, out = pathlib.Path(tmp, "page.html"), pathlib.Path(folder, f"{name}-{theme}.png")
            source.write_text(page(screen, theme))
            r = subprocess.run([browser, "--headless", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=2", f"--user-data-dir={tmp}/profile",
                                f"--window-size={pixels},{height}", f"--screenshot={tmp}/out.png", source.as_uri()], capture_output=True, text=True, timeout=60)
            if not pathlib.Path(tmp, "out.png").exists():
                sys.exit(f"{browser} made no image:\n{r.stderr[-1500:]}")
            shutil.move(f"{tmp}/out.png", out)
        print(f"{out}  {out.stat().st_size // 1024} KB")


def main():
    ap = argparse.ArgumentParser(description=__doc__, epilog="Put kusage arguments after --, such as: shot.py -- --day yesterday")
    ap.add_argument("--readme", action="store_true", help="make the images of the README, in docs/assets")
    ap.add_argument("--real", action="store_true", help="use your own store. The images go to a temporary folder: don't share them")
    ap.add_argument("--width", type=int, default=80)
    ap.add_argument("args", nargs="*", help="arguments for kusage")
    opt = ap.parse_args()
    if opt.readme and (opt.real or opt.args or opt.width != 80):
        ap.error("--readme takes no other option")
    if not BINARY.exists():
        sys.exit(f"Build first: cargo build --release. There is no {BINARY}")
    browser = chromium()
    folder = ASSETS if opt.readme else tempfile.mkdtemp(prefix="kusage-shot.")
    with tempfile.TemporaryDirectory(prefix="kusage-demo.") as tmp:
        if opt.real:
            root = os.environ.get("KIRO_DIR") or os.environ.get("KIRO_HOME") or os.path.expanduser("~/.kiro")
        else:
            root = lab.write_v3(tmp, demo_store())
        for name, args in [("overview", []), ("all", ["--all"])] if opt.readme else [("kusage", opt.args)]:
            screen = lab.show(BINARY, root, *args, width=opt.width).strip("\n")
            if not screen:
                sys.exit("kusage shows nothing for these arguments")
            shoot(browser, screen, max(map(lab.columns, lab.bare(screen).splitlines())), name, folder)


main()
