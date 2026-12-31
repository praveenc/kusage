"""Tests the checks: plants one bug at a time in a copy of the source, and expects a check to fail.

A bug that no check catches is a hole in the checks. Unit tests don't count here: they are for the
code as it is now, and these checks must also hold after a rewrite. Add a line for every bug that got
past them. `mutants.py CARGO [TEXT]` plants only the bugs with TEXT in their name.
"""
import os, pathlib, queue, random, shutil, subprocess, sys, tempfile, threading
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lab

HERE = pathlib.Path(__file__).resolve().parent
ROOT, CARGO = HERE.parents[2], sys.argv[1]
# file, what goes wrong, code, replacement
BUGS = [
    ("window", "--since starts a day early", "today - Duration::days(n - 1)", "today - Duration::days(n)"),
    ("window", "--day yesterday is two days ago", "today - Duration::days(1)", "today - Duration::days(2)"),
    ("window", "--day tomorrow is accepted", "(day <= today).then_some", "(day != Date::MAX).then_some"),
    ("window", "a day ends an hour late", "at.unix_timestamp().max(0)", "(at.unix_timestamp() - 3600).max(0)"),
    ("trend", "typical is an average", "let middle = median(before.iter().map(|t| t.credits).collect())?;", "let middle = credits / before.len() as f64;"),
    ("trend", "typical counts weeks before the first usage", ".take_while(|&from| from >= self.first)", ".take_while(|&from| from >= self.first - Duration::days(length))"),
    ("trend", "a week starts on its second day", "let start = first.max(end - Duration::days(step - 1));", "let start = first.max(end - Duration::days((step - 1).min(5)));"),
    ("trend", "the chart loses its newest day", "days_between(first, last) + 1, step", "days_between(first, last), step"),
    ("trend", "a day in the past shows no week after it", "(w.last + Duration::days(7)).min(today.max(w.last))", "w.last"),
    ("aggregate", "--day includes the next midnight", "|until| at < until", "|until| at <= until"),
    ("aggregate", "v2 days follow the time zone of the file", "t.to_offset(UtcOffset::UTC).date()", "t.date()"),
    ("aggregate", "background credits need a turn", ".filter(|s| s.source == Source::V3)\n", ".filter(|s| s.source == Source::V3 && span.turns(s).count() > 1)\n"),
    ("aggregate", "background credits ignore the window", ".filter(|c| self.contains(c.at))", ".filter(|_| true)"),
    ("aggregate", "durations are added as floats", "duration_ms = duration_ms.saturating_add(turn.duration_ms.unwrap_or(0));", "summary.duration_secs += turn.duration_ms.unwrap_or(0) as f64 / 1000.0;"),
    ("aggregate", "shares are half", "acc.credits / total * 100.0", "acc.credits / total * 50.0"),
    ("aggregate", "--top hides one row too many", "rows.truncate(top_n);\n    for i in", "rows.truncate(top_n - 1);\n    for i in"),
    ("aggregate", "change is relative to the wrong session", "(rows[i - 1].credits - older) / older", "(rows[i - 1].credits - older) / rows[i - 1].credits"),
    ("aggregate", "a session counts once, not once a day", "for day in days_seen {", "for day in days_seen.into_iter().take(1) {"),
    ("aggregate", "equal totals have no fixed order", ".then_with(|| a.label.cmp(&b.label))", ".then_with(|| b.label.cmp(&a.label))"),
    ("aggregate", "a v2 project is its last folder only", '[.., a, b] => format!("{a}/{b}")', "[.., _, b] => b.to_string()"),
    ("aggregate", "PRIVACY: the project is the full path", "Source::V3 => project_label_v3(cwd)", 'Source::V3 => cwd.unwrap_or("(unknown)").to_string()'),
    ("aggregate", "PRIVACY: the v2 project is the full path", "Source::V2 => project_label(cwd)", 'Source::V2 => cwd.unwrap_or("(unknown)").to_string()'),
    ("model", "v2 credits include other units", 'm.unit.as_deref() == Some("credit")', "m.unit.is_some()"),
    ("model", "a refused v2 tool counts as ok", '"Error" | "ToolUseRejected"', '"Error"'),
    ("model", "v2 durations lose their fraction", "self.nanos as f64 / 1_000_000_000.0", "self.nanos as f64 / 1_000_000_000_000.0"),
    ("loader", "a broken v2 file is dropped silently", "Err(_) => out.stats.skipped_sessions += 1,", "Err(_) => {}"),
    ("loader", "PRIVACY: v2 titles always load", "session.title.filter(|_| titles)", "session.title.filter(|_| titles || dir.exists())"),
    ("loader", "KIRO_HOME wins over KIRO_DIR", '["KIRO_DIR", "KIRO_HOME"]', '["KIRO_HOME", "KIRO_DIR"]'),
    ("loader_v3", "the v2 store counts as v3 too", '|name| name != "cli"', "|_| true"),
    ("loader_v3", "symlinks are ignored silently", "Ok(kind) if !kind.is_symlink() => {}", "Ok(_) => {}"),
    ("loader_v3", "a copied session counts twice", 'bail!("the id is not the folder name");', ""),
    ("loader_v3", "unused sessions count as broken", "out.stats.empty_sessions += 1;", "out.stats.skipped_sessions += 1;"),
    ("loader_v3", "PRIVACY: v3 titles always load", "header.title.filter(|_| titles)", "header.title.filter(|_| titles || dir_exists())"),
    ("model_v3", "only the last charge of a turn counts", "*self.0.get_or_insert(0.0) += entry.usage.max(0.0);", "self.0 = Some(entry.usage.max(0.0));"),
    ("model_v3", "an unfinished turn costs nothing", "NormalizedTurn::new(self.credits + self.estimate,", "NormalizedTurn::new(self.credits,"),
    ("model_v3", "estimates stay next to real credits", "turn.estimate = 0.0;", ""),
    ("model_v3", "overlapping turns pay twice", "later.estimate -= taken;", ""),
    ("model_v3", "sub-agent credits are left out of estimates", "value.main + value.delegated", "value.main"),
    ("model_v3", "background credits are the running total", "credits: value.auxiliary - self.auxiliary,", "credits: value.auxiliary,"),
    ("model_v3", "a denied tool counts as failed", 'p.status.as_deref() == Some("denied")', 'p.status.as_deref() == Some("never")'),
    ("model_v3", "bad lines are not counted", "bad_lines += 1;", ""),
    ("normalized", "max_tokens counts as ok", '"refusal" | "max_tokens"', '"refusal"'),
    ("normalized", "a cancelled turn hides a failed one", "self.max(other)", "if other == Status::Cancelled { other } else { self.max(other) }"),
    ("render", "bars are too tall", "(b.credits / top * levels as f64).round()", "(b.credits / top * levels as f64).ceil()"),
    ("render", "small rows disappear from the total", "let credits = rest.iter().map(|r| r.credits).sum();", "let credits = rest.iter().skip(1).map(|r| r.credits).sum();"),
    ("render", "twice the usual is not red", "(format!(\"{}× {base}\", tenths(ratio)), Some(Ink::Red))", "(format!(\"{}× {base}\", tenths(ratio)), Some(Ink::Yellow))"),
    ("render", "v2 shows a false 0", 'n.map_or("n/a".to_string(), whole)', "whole(n.unwrap_or(0))"),
    ("render", "a tie rounds down", "if x.fract() == 0.25 { x.next_up() } else { x }", "x"),
    ("render", "a gap in the days is one too long", "days_between(d.date, n) - 1)", "days_between(d.date, n))"),
    ("render", "narrow terminals get bars", "if style.width < 64 {\n            return", "if style.width < 50 {\n            return"),
    ("render", "a long date runs off the screen", "if used + 2 + width(&range) <= self.style.width {", "if used + width(&range) <= self.style.width + 9 {"),
    ("style", "PRIVACY: control characters reach the terminal", "text.replace(is_unsafe, \" \")", "text.to_string()"),
    ("style", "wide characters count as one column", "_ => c.width().unwrap_or(0),", "_ => c.width().unwrap_or(0).min(1),"),
    ("style", "NO_COLOR is ignored", 'env_text("NO_COLOR").is_none()', 'env_text("NO_COLOUR").is_none()'),
    ("output", "v3 JSON holds the project as title", "Some(_) => r.title.clone(),", "Some(_) => v2_title(r),"),
    ("output", "JSON holds raw control characters", "if c != '\\n' && is_unsafe(c)", "if c != '\\n' && c.is_ascii_control()"),
    ("main", "a turn dated tomorrow is on the screen", "span.until = span.until.or(Some(tomorrow));", ""),
    ("main", "PRIVACY: a new format version is not cleaned", "let shown = clean(version);", "let shown = version;"),
    ("main", "a closed pipe is an error", "e.kind() != ErrorKind::BrokenPipe", "e.kind() != ErrorKind::NotFound"),
]
HELPERS = {"dir_exists()": "\nfn dir_exists() -> bool {\n    true\n}\n"}
KEEP = ("src", "tests", "Cargo.toml", "Cargo.lock")


def copy(tmp):
    tmp.mkdir()
    for name in KEEP:
        (shutil.copytree if (ROOT / name).is_dir() else shutil.copy)(ROOT / name, tmp / name)


def build(tmp):
    env = {**os.environ, "CARGO_TARGET_DIR": str(tmp / "target"), "CARGO_INCREMENTAL": "1"}
    return subprocess.run([CARGO, "build", "--locked", "-j", "3"], cwd=tmp, env=env, capture_output=True, text=True)


def checks(tmp, stores):
    """The names of the checks that fail on this copy."""
    binary, env = tmp / "target" / "debug" / "kusage", {**os.environ, "TMPDIR": str(tmp / "tmp")}
    (tmp / "tmp").mkdir()
    commands = [("flows", ["flows.py", binary]), ("properties", ["properties.py", binary, "--seeds", "80"]),
                ("recount v3", ["recount.py", binary, "v3"]), ("recount v2", ["recount.py", binary, "v2"])]
    out = []
    for name, (script, *args) in commands:
        # The recount gets an invented store too, so that it is tested where there is no real one.
        if subprocess.run([sys.executable, "-I", HERE / script, *args], capture_output=True, env={**env, "KIRO_DIR": str(stores)}).returncode:
            out.append(name)
    shutil.rmtree(tmp / "tmp")
    return out


def plant(tmp, bug, stores):
    file, _, code, new = bug
    source = tmp / "src" / f"{file}.rs"
    text = source.read_text()
    body = text.split("#[cfg(test)]\nmod tests")[0]
    if body.count(code) != 1:
        return f"STALE: the code is in {file}.rs {body.count(code)} times. Update mutants.py"
    try:
        source.write_text(text.replace(code, new, 1) + "".join(v for k, v in HELPERS.items() if k in new))
        built = build(tmp)
        if built.returncode:
            return "STALE: does not build. Update mutants.py\n" + built.stderr[-800:]
        return checks(tmp, stores)
    finally:
        source.write_text(text)


def main():
    bugs = [b for b in BUGS if len(sys.argv) < 3 or sys.argv[2] in b[1]]
    base = pathlib.Path(tempfile.mkdtemp(prefix="kusage-mutants."))
    stores, first = base / "stores", base / "copy0"
    for write, v3_only in ((lab.write_v3, True), (lab.write_v2, False)):
        write(stores, max((lab.random_store(random.Random(seed), lab.today(), v3_only) for seed in range(20)), key=lambda s: sum(len(x["turns"]) for x in s)))
    copy(first)
    built = build(first)
    assert built.returncode == 0, built.stderr
    clean = checks(first, stores)
    assert not clean, f"{clean} fail without a planted bug"
    # Each worker has its own copy. The first one's build saves the others the dependencies.
    copies = [first] + [base / f"copy{i}" for i in range(1, min(len(bugs), 8, max(1, (os.cpu_count() or 1) // 2)))]
    for other in copies[1:]:
        copy(other)
        shutil.copytree(first / "target", other / "target")
    todo, results = queue.Queue(), {}
    for bug in bugs:
        todo.put(bug)

    def work(tmp):
        while True:
            try:
                bug = todo.get_nowait()
            except queue.Empty:
                return
            try:
                results[bug[1]] = plant(tmp, bug, stores)
            except Exception as e:
                results[bug[1]] = f"ERROR: {type(e).__name__}: {e}"
    threads = [threading.Thread(target=work, args=(c,)) for c in copies]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    shutil.rmtree(base)
    caught = 0
    for file, name, *_ in bugs:
        found = results[name]
        good = isinstance(found, list) and bool(found)
        caught += good
        print(f"{'ok  ' if good else 'MISS'}  {file}: {name}: {', '.join(found) if isinstance(found, list) else found}")
    print(f"{caught} of {len(bugs)} planted bugs are caught")
    return caught != len(bugs)


sys.exit(main())
