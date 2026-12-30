//! Finds and loads sessions from the Kiro CLI v3 store. Read-only.
//!
//! Layout: `<sessions>/<workspace hash>/sess_<uuid>/{session.json,messages.jsonl}`.
//! Symlinks are never followed: one could count a session twice, or loop.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::model_v3::{parse_header, parse_trace};
use crate::normalized::{NormalizedSession, Source};

/// A real `session.json` is a few KB.
const MAX_HEADER_BYTES: u64 = 1 << 20;

/// What a load found.
#[derive(Debug, Default)]
pub struct Loaded {
    /// Sessions that have a trace, ordered by id.
    pub sessions: Vec<NormalizedSession>,
    pub stats: LoadStats,
}

/// Where the sessions came from, and what was left out.
#[derive(Debug, Default)]
pub struct LoadStats {
    /// Every `schemaVersion` seen.
    pub schema_versions: BTreeSet<String>,
    /// Session folders with no `messages.jsonl`: Kiro makes one for each unused
    /// "New Session".
    pub empty_sessions: u64,
    /// Sessions, or whole workspace folders, that could not be read. Symlinks
    /// count here.
    pub skipped_sessions: u64,
    /// Trace lines that were not valid events, in sessions that did load.
    pub bad_lines: u64,
}

/// The sessions folder under `KIRO_DIR`, else `KIRO_HOME`, else `~/.kiro`. An
/// empty variable counts as unset.
pub fn sessions_dir() -> Result<PathBuf> {
    let root = ["KIRO_DIR", "KIRO_HOME"]
        .into_iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty());
    let root = match root {
        Some(root) => PathBuf::from(root),
        None => dirs::home_dir()
            .context("could not determine home directory")?
            .join(".kiro"),
    };
    Ok(root.join("sessions"))
}

/// Load every session under `dir`. A missing `dir` holds no sessions.
pub fn load_sessions(dir: &Path) -> Result<Loaded> {
    let mut out = Loaded::default();
    if !dir.exists() {
        return Ok(out);
    }
    let buckets = fs::read_dir(dir)
        .with_context(|| format!("failed to read sessions directory: {}", dir.display()))?;
    // `cli` is the v2 store.
    for bucket in folders(buckets, |name| name != "cli", &mut out.stats) {
        let Ok(entries) = fs::read_dir(&bucket) else {
            out.stats.skipped_sessions += 1;
            continue;
        };
        for folder in folders(entries, |name| name.starts_with("sess_"), &mut out.stats) {
            if load_session(&folder, &mut out).is_err() {
                out.stats.skipped_sessions += 1;
            }
        }
    }
    // Folders come in any order. A fixed one keeps sums and ties the same.
    out.sessions.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// The real folders in `entries` with a name that `wanted` accepts. A symlink
/// or an unreadable entry with such a name counts as skipped.
fn folders(
    entries: fs::ReadDir,
    wanted: impl Fn(&str) -> bool,
    stats: &mut LoadStats,
) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            stats.skipped_sessions += 1;
            continue;
        };
        if !entry.file_name().to_str().is_some_and(&wanted) {
            continue;
        }
        // `DirEntry::file_type` does not follow symlinks.
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => found.push(entry.path()),
            Ok(kind) if !kind.is_symlink() => {}
            _ => stats.skipped_sessions += 1,
        }
    }
    found
}

/// Load one session folder into `out`. An error means "skip this session".
fn load_session(folder: &Path, out: &mut Loaded) -> Result<()> {
    let trace_path = folder.join("messages.jsonl");
    match fs::symlink_metadata(&trace_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            out.stats.empty_sessions += 1;
            return Ok(());
        }
        found => found?,
    };

    let mut json = Vec::new();
    let header_path = folder.join("session.json");
    open_regular(&header_path, MAX_HEADER_BYTES)?.read_to_end(&mut json)?;
    let header = parse_header(&json).context("no session id")?;
    // A header that names another session is a copied folder. Loading it would
    // count that session twice.
    if folder.file_name().and_then(|n| n.to_str()) != Some(header.id.as_str()) {
        bail!("the id is not the folder name");
    }

    let trace = open_regular(&trace_path, u64::MAX)?;
    let trace = parse_trace(BufReader::with_capacity(64 * 1024, trace))?;
    out.stats.bad_lines += trace.bad_lines;
    out.stats.schema_versions.extend(header.schema);
    out.sessions.push(NormalizedSession {
        id: header.id,
        source: Source::V3,
        cwd: header.project_path,
        title: None,
        model_id: header.model,
        agent: header.agent,
        effort: header.effort,
        created: header.created,
        updated: header.updated,
        turns: trace.turns,
        background: trace.background,
    });
    Ok(())
}

/// Open a regular file of at most `max_bytes`. Refuses symlinks, and pipes,
/// which could block forever.
fn open_regular(path: &Path, max_bytes: u64) -> Result<File> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > max_bytes {
        bail!("not a regular file, or too large");
    }
    Ok(File::open(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "sess_00000001-0000-4000-8000-000000000000";

    /// A sessions folder that is deleted when the test ends.
    struct Store(PathBuf);

    impl Store {
        fn new(test: &str) -> Store {
            let dir = std::env::temp_dir().join(format!("kusage-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Store(dir)
        }

        fn session(&self, bucket: &str, name: &str, header: &str, trace: Option<&str>) {
            let folder = self.0.join(bucket).join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("session.json"), header).unwrap();
            if let Some(trace) = trace {
                fs::write(folder.join("messages.jsonl"), trace).unwrap();
            }
        }

        /// (loaded, empty, skipped)
        fn counts(&self) -> (usize, u64, u64) {
            let l = load_sessions(&self.0).unwrap();
            (
                l.sessions.len(),
                l.stats.empty_sessions,
                l.stats.skipped_sessions,
            )
        }
    }

    impl Drop for Store {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn header(id: &str) -> String {
        format!(r#"{{"id":"{id}"}}"#)
    }

    #[test]
    fn loads_the_fixtures() {
        let store = Store::new("fixtures");
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v3");
        for name in ["plain-turn", "unfinished-turn", "empty-session"] {
            let json = fs::read_to_string(fixtures.join(name).join("session.json")).unwrap();
            let trace = fs::read_to_string(fixtures.join(name).join("messages.jsonl")).ok();
            let id = parse_header(json.as_bytes()).unwrap().id;
            store.session("0123456789abcdef", &id, &json, trace.as_deref());
        }
        assert_eq!(store.counts(), (2, 1, 0));
        let loaded = load_sessions(&store.0).unwrap();
        assert_eq!(loaded.stats.bad_lines, 0);
        assert!(loaded.stats.schema_versions.iter().eq(["1.0.0"]));
        for s in &loaded.sessions {
            assert_eq!((s.source, s.title.as_deref()), (Source::V3, None));
            assert_eq!(s.cwd.as_deref(), Some("/redacted/project"));
        }
    }

    #[test]
    fn missing_folder_is_empty() {
        let store = Store::new("missing");
        let loaded = load_sessions(&store.0.join("nope")).unwrap();
        assert!(loaded.sessions.is_empty());
    }

    #[test]
    fn ignores_the_v2_store_and_other_names() {
        let store = Store::new("names");
        store.session("cli", ID, &header(ID), Some(""));
        store.session("hash", "other", &header("other"), Some(""));
        fs::write(store.0.join("file"), "").unwrap();
        assert_eq!(store.counts(), (0, 0, 0));
    }

    #[test]
    fn skips_bad_headers() {
        let store = Store::new("headers");
        let big = format!(r#"{{"id":"{ID}","x":"{}"}}"#, "a".repeat(1 << 20));
        store.session("a", ID, &big, Some(""));
        store.session("b", ID, "{", Some(""));
        store.session("c", ID, &header("sess_other"), Some(""));
        store.session("d", ID, &header(ID), Some("not json\n"));
        assert_eq!(store.counts(), (1, 0, 3));
        assert_eq!(load_sessions(&store.0).unwrap().stats.bad_lines, 1);
    }

    #[test]
    fn sessions_are_ordered_by_id() {
        let store = Store::new("order");
        for (bucket, id) in [("a", "sess_3"), ("b", "sess_1"), ("c", "sess_2")] {
            store.session(bucket, id, &header(id), Some(""));
        }
        let loaded = load_sessions(&store.0).unwrap();
        let ids: Vec<_> = loaded.sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["sess_1", "sess_2", "sess_3"]);
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_symlinks() {
        use std::os::unix::fs::symlink;
        let store = Store::new("links");
        store.session("real", ID, &header(ID), Some(""));
        symlink(store.0.join("real"), store.0.join("bucket-link")).unwrap();
        symlink(
            store.0.join("real").join(ID),
            store.0.join("real/sess_link"),
        )
        .unwrap();
        // A folder whose trace is a link.
        store.session("other", "sess_2", &header("sess_2"), None);
        symlink(
            store.0.join("real").join(ID).join("messages.jsonl"),
            store.0.join("other/sess_2/messages.jsonl"),
        )
        .unwrap();
        assert_eq!(store.counts(), (1, 0, 3));
    }
}
