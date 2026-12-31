//! Finding the Kiro sessions folder, and loading the v2 store.
//!
//! Kiro CLI v2 stores sessions at `<sessions>/cli/<uuid>.json`. Malformed or
//! partial files are skipped rather than aborting the whole load, so one bad
//! file never blocks the report.

use std::collections::BTreeSet;
use std::fs::{self, ReadDir};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};

use crate::model::Session;
use crate::normalized::NormalizedSession;
use crate::style::clean;

/// What a load found.
#[derive(Debug, Default)]
pub struct Loaded {
    /// v3 sessions have a trace, and come in folder order.
    pub sessions: Vec<NormalizedSession>,
    pub stats: LoadStats,
}

/// Where the sessions came from, and what was left out.
#[derive(Debug, Default)]
pub struct LoadStats {
    /// Every v3 `schemaVersion` seen.
    pub schema_versions: BTreeSet<String>,
    /// v3 session folders with no `messages.jsonl`: Kiro makes one for each unused
    /// "New Session".
    pub empty_sessions: u64,
    /// Sessions, or whole v3 workspace folders, that could not be read. Symlinks
    /// count here.
    pub skipped_sessions: u64,
    /// v3 trace lines that were not valid events, in sessions that did load.
    pub bad_lines: u64,
}

/// The sessions folder under `KIRO_DIR`, else `KIRO_HOME`, else `~/.kiro`. An
/// empty variable counts as unset. The v2 store is its `cli` folder.
pub fn sessions_dir() -> Result<PathBuf> {
    let root = ["KIRO_DIR", "KIRO_HOME"]
        .into_iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty());
    let root = match root {
        Some(root) => PathBuf::from(root),
        None => dirs::home_dir()
            .context("set HOME, or point KIRO_HOME at your Kiro folder")?
            .join(".kiro"),
    };
    Ok(root.join("sessions"))
}

/// List a folder, or say why it can't be read.
pub fn list(dir: &Path) -> Result<ReadDir> {
    fs::read_dir(dir).map_err(|e| {
        let reason = match e.kind() {
            ErrorKind::NotFound => "not found".to_string(),
            ErrorKind::PermissionDenied => "permission denied".to_string(),
            ErrorKind::NotADirectory => "not a folder".to_string(),
            _ => e.to_string(),
        };
        anyhow!(
            "can't read or write {}: {reason}",
            clean(&dir.to_string_lossy())
        )
    })
}

/// Whether `dir` holds any v2 session file.
pub fn has_sessions(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| entries.flatten().any(|e| is_session_file(&e.path())))
}

fn is_session_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "json")
}

/// Load every v2 session file in `dir`. A missing `dir` holds no sessions. Titles
/// can hold private text, so they stay out unless `titles` is set.
pub fn load_sessions(dir: &Path, titles: bool) -> Result<Loaded> {
    let mut out = Loaded::default();
    if !dir.exists() {
        return Ok(out);
    }
    for entry in list(dir)? {
        let Ok(entry) = entry else {
            out.stats.skipped_sessions += 1;
            continue;
        };
        let path = entry.path();
        if !is_session_file(&path) {
            continue;
        }
        match parse_session_file(&path) {
            Ok(session) => {
                let mut session = NormalizedSession::from(session);
                session.title = session.title.filter(|_| titles);
                out.sessions.push(session);
            }
            Err(_) => out.stats.skipped_sessions += 1,
        }
    }
    Ok(out)
}

fn parse_session_file(path: &Path) -> Result<Session> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_v2_files_and_counts_bad_ones() {
        let dir = std::env::temp_dir().join(format!("kusage-v2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(!has_sessions(&dir));
        assert!(load_sessions(&dir, true).unwrap().sessions.is_empty());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.history"), "x").unwrap();
        assert!(!has_sessions(&dir));
        fs::write(
            dir.join("a.json"),
            r#"{"session_id":"a","title":"private"}"#,
        )
        .unwrap();
        fs::write(dir.join("b.json"), "{").unwrap();
        assert!(has_sessions(&dir));
        let hidden = load_sessions(&dir, false).unwrap();
        let shown = load_sessions(&dir, true).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            (hidden.sessions.len(), hidden.stats.skipped_sessions),
            (1, 1)
        );
        assert_eq!(hidden.sessions[0].title, None);
        assert_eq!(shown.sessions[0].title.as_deref(), Some("private"));
    }
}
