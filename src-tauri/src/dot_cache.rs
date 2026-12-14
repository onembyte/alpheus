//! `~/.cache` on macOS. On Linux it is the XDG cache and `scan_caches` handles
//! it. On macOS apps keep their caches in `~/Library/Caches`, and command-line
//! tools use `~/.cache` for anything: caches, but also runtimes they run from and
//! test data. On 2026-12-13 it held 8 GB no card showed. So a folder is offered
//! only when nothing in it changed for 30 days, and as a decision.

use crate::scan::{du_many_kb, home, is_denied, ActionKind, Card, Tier};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const CARD_ID: &str = "dot-cache";
const QUIET: Duration = Duration::from_secs(30 * 86400);
const MIN_KB: u64 = 25 * 1024;

/// Folders other cards already cover, or that tools need to stay put.
pub const EXCLUDED: &[&str] = &[
    "yay", "ms-playwright", "spotify", "colima", "pnpm", "go-build", "pip", "uv", "pypoetry",
    "huggingface", "torch",
];

/// The newest modification time of `dir` and of what sits directly in it.
fn newest(dir: &Path) -> Option<SystemTime> {
    let mut best = fs::symlink_metadata(dir).ok()?.modified().ok()?;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                best = best.max(t);
            }
        }
    }
    Some(best)
}

/// The folders in `root` of at least `min_kb` where nothing changed for
/// `min_age`, biggest first. Links, denied paths, the `excluded` names and
/// Alpheus's own test folders are left out.
pub fn quiet_dirs(
    root: &Path,
    now: SystemTime,
    min_age: Duration,
    min_kb: u64,
    excluded: &[&str],
) -> Vec<(PathBuf, u64)> {
    let mut dirs: Vec<PathBuf> = vec![];
    let Ok(rd) = fs::read_dir(root) else {
        return vec![];
    };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        if !ft.is_dir()
            || excluded.contains(&name.as_str())
            || name.starts_with("alpheus_test_")
            || is_denied(&e.path())
        {
            continue;
        }
        let Some(changed) = newest(&e.path()) else { continue };
        if now.duration_since(changed).unwrap_or_default() < min_age {
            continue;
        }
        dirs.push(e.path());
    }
    let sizes = du_many_kb(&dirs);
    let mut out: Vec<(PathBuf, u64)> = dirs
        .into_iter()
        .map(|p| {
            let kb = sizes.get(&p).copied().unwrap_or(0);
            (p, kb)
        })
        .filter(|(_, kb)| *kb >= min_kb)
        .collect();
    out.sort_by_key(|(_, kb)| std::cmp::Reverse(*kb));
    out
}

pub fn card_in(root: &Path, now: SystemTime) -> Option<Card> {
    let found = quiet_dirs(root, now, QUIET, MIN_KB, EXCLUDED);
    if found.is_empty() {
        return None;
    }
    Some(Card {
        id: CARD_ID.into(),
        title: "Old tool data (~/.cache)".into(),
        description: "Folders command-line tools keep in ~/.cache where nothing changed for 30 days. Most are caches the tool rebuilds; some are runtimes or data it would download or make again. Read the list: exactly these folders are removed.".into(),
        tier: Tier::WithCare,
        size_kb: found.iter().map(|(_, kb)| kb).sum(),
        paths: found.iter().map(|(p, _)| p.to_string_lossy().to_string()).collect(),
        proof: None,
        action: ActionKind::Delete,
        command_display: None,
    })
}

/// Only on macOS, where `~/Library/Caches` exists; Linux keeps the XDG card.
pub fn scan() -> Vec<Card> {
    let h = home();
    if !h.join("Library/Caches").exists() {
        return vec![];
    }
    card_in(&h.join(".cache"), SystemTime::now()).into_iter().collect()
}
