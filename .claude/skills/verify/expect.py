"""What kusage should say about an invented store, worked out from the usage itself.

Written from the README, not from the Rust code. Keep it that way: a shared mistake would go unseen.
"""
import collections, datetime as dt, decimal, math, re, statistics

DAY = dt.timedelta(days=1)
BAD = ("refusal", "max_tokens", "error", "max_turn_requests")


def label(path):
    """The last two folders of a workspace path."""
    return "/".join([p for p in re.split(r"[/\\]", path) if p][-2:]) if path else "(unknown)"


def rounded(x, places=0):
    return f"{decimal.Decimal(x).quantize(decimal.Decimal(1).scaleb(-places), decimal.ROUND_HALF_UP):,}"


def credits(x):
    return "<0.1" if 0 < x < 0.05 else rounded(x, 0 if x >= 9.95 else 1)


def percent(part):
    return "<1%" if 0 < part < 0.005 else rounded(part * 100.0) + "%"


def plural(n, noun):
    return f"{n:,} {noun}" + ("" if n == 1 else "s")


def short(day):
    return f"{day:%b} {day.day}"


def cost(turns):
    return sum(sum(t["credits"]) for t in turns)


class Usage:
    """The turns of a store from `first` to `last`, UTC days, both included. No limit means all time."""

    def __init__(self, store, first=dt.date.min, last=dt.date.max):
        self.sessions = [(s, kept) for s in store if (kept := [t for t in s["turns"] if first <= t["end"].date() <= last])]
        self.turns = [t for _, kept in self.sessions for t in kept]
        self.credits = cost(self.turns)
        self.days = collections.Counter()
        for t in self.turns:
            self.days[t["end"].date()] += sum(t["credits"])

    def count(self, field):
        return sum(t[field] for t in self.turns)

    def groups(self, key):
        """(label, credits, sessions, turns), most credits first, equal ones by label."""
        rows = collections.defaultdict(lambda: [0.0, 0, 0])
        for s, kept in self.sessions:
            row = rows[label(s["path"]) if key == "path" else s[key] or "(unknown)"]
            row[0] += cost(kept)
            row[1] += 1
            row[2] += len(kept)
        return sorted(((name, *row) for name, row in rows.items()), key=lambda r: (-r[1], r[0].encode()))

    def rows(self):
        """(credits, status, newest end, note, id) for each session."""
        out = []
        for s, kept in self.sessions:
            stops = [t["stop"] for t in kept]
            failed, cancelled = sum(x in BAD for x in stops), stops.count("cancelled")
            status, note = (("error", f"✗ {failed}/{len(kept)} failed") if failed else ("cancelled", f"{cancelled}/{len(kept)} cancelled") if cancelled
                            else ("unfinished", "unfinished") if None in stops else ("ok", plural(len(kept), "turn")))
            out.append((cost(kept), status, max(t["end"] for t in kept), note, s["id"]))
        return out

    def recent(self):
        return sorted(self.rows(), key=lambda r: r[2], reverse=True)

    def biggest(self):
        return sorted(self.rows(), key=lambda r: (-r[0], r[4]))


def comparison(store, first, last, today):
    """The two notes under the headline: against a typical window, and the usual credits per turn."""
    begin = min(t["end"].date() for s in store for t in s["turns"])
    length = (last - first).days + 1
    starts = [first - DAY * length * back for back in range(1, 29 if length == 1 else 5)]
    before = [Usage(store, a, a + DAY * (length - 1)) for a in starts if a >= begin]
    typical = statistics.median([u.credits for u in before] or [0])
    if first == today or not typical:
        return None, None
    name = {1: "day", 7: "week"}.get(length, f"{length} days")
    if len(before) > 1:
        base = f"your typical {name}"
    else:
        base = f"the {name} before"
    ratio = Usage(store, first, last).credits / typical
    off = rounded(abs(ratio - 1) * 100.0) + "%"
    said = (f"{rounded(ratio, 1).replace(',', '')}× {base}" if ratio >= 2 else f"{off} above {base}" if ratio > 1.05
            else f"{off} below {base}" if ratio < 0.95 else f"close to {base}")
    color = "31" if ratio >= 2 else "33" if ratio >= 1.25 else "32" if ratio <= 0.75 else None
    return (said, color), f"usually {credits(sum(u.credits for u in before) / sum(len(u.turns) for u in before))}"


def chart(store, first, last, today, width=80):
    """The lines of the chart, without color. None when every bar is empty."""
    room = (width - 8) // 2
    step, end = 1, min(last + 7 * DAY, today)
    start = end - DAY * (min(room, 30) - 1)
    if start > first:
        start, end = first, last
        length = (end - start).days + 1
        if length > room:
            step = 7 if math.ceil(length / 7) <= room else max(30, math.ceil(length / room))
    bars, day = [], end
    while day >= start:  # From the end, so that only the oldest bar can be short.
        a = max(start, day - DAY * (step - 1))
        bars.insert(0, (a, Usage(store, a, day).credits))
        day = a - DAY
    most = max(c for _, c in bars)
    if not most:
        return None
    top = next(m * 10 ** e for e in range(20) for m in (1, 2, 2.5, 5) if m * 10 ** e >= most)
    peak = next(a for a, c in bars if c == most)
    year = "" if peak.year == today.year else f", {peak.year}"
    unit = {1: "day", 7: "week"}.get(step, f"{step} days")
    out = [f"Credits per {unit}   peak {credits(most)} {'on' if step == 1 else 'from'} {short(peak)}{year}"]
    scale = f"{top / 1e6:,.0f}M" if top >= 1e8 else f"{top / 1e3:,.0f}k" if top >= 1e5 else credits(top)
    for row in (3, 2, 1, 0):
        cells = []
        for _, c in bars:
            full = max(1, int(rounded(c / top * 32.0))) if c else 0
            cells.append(" ▁▂▃▄▅▆▇█"[min(8, max(0, full - row * 8))] if c else " " if row else "·")
        out.append(f"{scale if row == 3 else '0' if row == 0 else '':>6} │" + " ".join(cells).rstrip())
    axis = ""
    for i in range(0, len(bars), 7):
        a = bars[i][0]
        name = f"{a:%b} {a.year}" if step > 1 and bars[0][0].year != end.year else short(a)
        if 8 + 2 * i + len(name) <= width:
            axis = axis.ljust(8 + 2 * i) + name
    return out + [axis]


def table(rows, total, limit, floor, size=20):
    """(label, credits, share, bar) for each line of a ranked table."""
    shown = [r for i, r in enumerate(rows[:limit]) if i == 0 or r[1] / total * 100.0 >= floor]
    if len(rows) == len(shown) + 1:
        shown = rows
    lines = [(r[0], r[1]) for r in shown]
    if len(rows) > len(shown):
        lines.append((f"{len(rows) - len(shown)} others", sum(r[1] for r in rows[len(shown):])))
    halves = [max(1, int(rounded(c / total * size * 2.0))) for _, c in lines]
    return [(name, credits(c), percent(c / total), "█" * (h // 2) + "▌" * (h % 2)) for (name, c), h in zip(lines, halves)]
