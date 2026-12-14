//! Chromium browsers (Chrome, Comet, Edge, Brave) copy their whole app into the
//! per-user temp folder, `X/<bundle id>.code_sign_clone/code_sign_clone.<id>`,
//! each time they start, so a running browser keeps a valid signature while it
//! updates itself. A copy should go when the browser quits; after a crash or an
//! update it stays. On 2026-12-13 nineteen copies held 27.8 GB and no card saw
//! them, because the denylist refuses everything outside the home folder.
//!
//! The copies are the only paths outside the home folder this module opens, and
//! a copy some running program was started from is never offered or removed.

use crate::scan::{du_many_kb, modified_day, ActionKind, Card, Tier};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub const CARD_ID: &str = "code-sign-clones";
const SUFFIX: &str = ".code_sign_clone";
const COPY_PREFIX: &str = "code_sign_clone.";

/// This user's `X` folder: the folder above `DARWIN_USER_TEMP_DIR`, then `X`.
/// `None` off macOS or when `getconf` can't say.
pub fn x_dir() -> Option<PathBuf> {
    static X: OnceLock<Option<PathBuf>> = OnceLock::new();
    X.get_or_init(|| {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let out = Command::new("/usr/bin/getconf")
            .arg("DARWIN_USER_TEMP_DIR")
            .output()
            .ok()?;
        let temp = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !out.status.success() || temp.is_empty() {
            return None;
        }
        Some(Path::new(temp.trim_end_matches('/')).parent()?.join("X"))
    })
    .clone()
}

/// `/private/var/...` and `/var/...` name the same place; compare without
/// `/private`.
fn plain(p: &Path) -> PathBuf {
    match p.strip_prefix("/private") {
        Ok(rest) => Path::new("/").join(rest),
        Err(_) => p.to_path_buf(),
    }
}

/// True only for a copy itself: exactly `x/<name>.code_sign_clone/code_sign_clone.<id>`.
/// Not `x`, not the container, nothing inside a copy, never a path with `.` or `..`.
pub fn is_clone_path_in(x: &Path, p: &Path) -> bool {
    if p
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    let (x, p) = (plain(x), plain(p));
    let Ok(rel) = p.strip_prefix(&x) else {
        return false;
    };
    let parts: Vec<&str> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect();
    parts.len() == rel.components().count()
        && parts.len() == 2
        && parts[0].len() > SUFFIX.len()
        && parts[0].ends_with(SUFFIX)
        && parts[1].len() > COPY_PREFIX.len()
        && parts[1].starts_with(COPY_PREFIX)
}

/// True when a running program was started from inside `copy`.
pub fn in_use(copy: &Path, running: &[String]) -> bool {
    let copy = plain(copy);
    running
        .iter()
        .any(|exe| plain(Path::new(exe)).starts_with(&copy))
}

/// `paths` without the copies a running program uses.
pub fn drop_in_use(paths: Vec<PathBuf>, running: &[String]) -> Vec<PathBuf> {
    paths.into_iter().filter(|p| !in_use(p, running)).collect()
}

/// Every copy folder under `x`, links left out.
pub fn copies(x: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let Ok(apps) = fs::read_dir(x) else {
        return out;
    };
    for app in apps.flatten() {
        let name = app.file_name().to_string_lossy().to_string();
        if !name.ends_with(SUFFIX) || !app.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let Ok(inner) = fs::read_dir(app.path()) else {
            continue;
        };
        for copy in inner.flatten() {
            let n = copy.file_name().to_string_lossy().to_string();
            if n.starts_with(COPY_PREFIX) && copy.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                out.push(copy.path());
            }
        }
    }
    out.sort();
    out
}

/// The card for `x`, given the paths of the programs running now.
pub fn card_in(x: &Path, running: &[String]) -> Option<Card> {
    let all = copies(x);
    let kept = drop_in_use(all.clone(), running);
    if kept.is_empty() {
        return None;
    }
    let busy = all.len() - kept.len();
    let sizes = du_many_kb(&kept);
    let total: u64 = kept.iter().map(|p| sizes.get(p).copied().unwrap_or(0)).sum();
    let mut apps: Vec<String> = kept
        .iter()
        .filter_map(|p| p.parent()?.file_name())
        .map(|n| n.to_string_lossy().trim_end_matches(SUFFIX).to_string())
        .collect();
    apps.sort();
    apps.dedup();
    let oldest = kept
        .iter()
        .map(|p| modified_day(p))
        .min()
        .unwrap_or_else(|| "unknown date".into());
    let busy_text = match busy {
        0 => "none is in use".to_string(),
        n => format!("{n} in use by a running browser, kept"),
    };
    Some(Card {
        id: CARD_ID.into(),
        title: "Leftover browser copies (code_sign_clone)".into(),
        description: format!(
            "Copies of the browser app ({}) that the browser makes in a temp folder each time it starts and leaves behind after a crash or an update. They are not your profile, bookmarks or passwords; the browser makes a fresh copy when it next starts.",
            apps.join(", ")
        ),
        tier: Tier::Safe,
        size_kb: total,
        paths: kept.iter().map(|p| p.to_string_lossy().to_string()).collect(),
        proof: Some(format!(
            "{} copies left behind since {oldest}; {busy_text}.",
            kept.len()
        )),
        action: ActionKind::Delete,
        command_display: None,
    })
}

/// The executable paths and command lines of every running program, or `None`
/// when `ps` can't say; then no copy is offered or removed.
pub fn running_paths() -> Option<Vec<String>> {
    let out = Command::new("/bin/ps")
        .args(["-axww", "-o", "comm=", "-o", "args="])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut lines = vec![];
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        lines.push(line.to_string());
        // `comm` and `args` share the line; also keep every "/…" start in it,
        // so a path in the middle of the line still matches by prefix.
        for (i, _) in line.match_indices(" /") {
            lines.push(line[i + 1..].to_string());
        }
    }
    Some(lines)
}

pub fn scan() -> Vec<Card> {
    let (Some(x), Some(running)) = (x_dir(), running_paths()) else {
        return vec![];
    };
    card_in(&x, &running).into_iter().collect()
}
