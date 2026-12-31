---
name: screenshot
description: Take dark and light PNG screenshots of kusage from invented usage, and remake the README images. Use after a change to layout or color, or when someone asks to see the output.
---

```sh
cargo build --release
python3 .claude/skills/screenshot/shot.py                      # the default screen, in a temporary folder
python3 .claude/skills/screenshot/shot.py -- --day yesterday   # any kusage arguments after --
python3 .claude/skills/screenshot/shot.py --readme             # docs/assets/{overview,all}-{dark,light}.png
```

It prints the path of each image. Open every one and check alignment, gaps in the bars, clipping, contrast on both backgrounds, and that color is not the only signal.

- It needs a Chromium in `~/.cache/ms-playwright` or on `PATH`, and works best with the font DejaVu Sans Mono.
- The usage is invented (`demo_store`) and always the same, but its dates end today. So remake the README images only when the screens change.
- `--real` uses your own store. Those images show real project names: they go to a temporary folder. Never commit or upload them.
- Bars and lines are drawn as boxes, so a gap between them is a bug in `shot.py`, not in kusage. Other terminals use their own colors and fonts.
