//! Virtual machines an app keeps under `~/Library/Application Support`. A folder
//! made by Apple's Virtualization framework holds `machine-identifier` or
//! `efi-variables` beside its disk images. On 2026-12-13 one such folder
//! (Dictator's, in `AgentHarness/vm`) held 12 GB no card saw.
//!
//! Each machine gets its own card and needs a decision: the app builds a fresh
//! machine when it next needs one, and what was inside this one is lost. Disks
//! that are APFS clones of each other share blocks `du` counts twice, so the
//! space freed can be less than the size shown (9.2 GB of 12 that day).

use crate::scan::{du_many_kb, home, is_denied, ActionKind, Card, Tier};
use std::fs;
use std::path::{Path, PathBuf};

const MARKERS: &[&str] = &["machine-identifier", "efi-variables"];
const DISKS: &[&str] = &["raw", "img", "qcow2", "vmdk", "asif"];
/// Claude's `vm_bundles` has its own card.
const SKIP: &[&str] = &["vm_bundles"];
const DEPTH: usize = 4;
const MIN_KB: u64 = 1024 * 1024;

fn is_machine(dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(dir) else { return false };
    let (mut marker, mut disk) = (false, false);
    for e in rd.flatten() {
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        marker |= MARKERS.contains(&name.as_str());
        disk |= Path::new(&name)
            .extension()
            .map(|x| DISKS.contains(&x.to_string_lossy().to_lowercase().as_str()))
            .unwrap_or(false);
    }
    marker && disk
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let path = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if SKIP.contains(&name.as_str()) || is_denied(&path) {
            continue;
        }
        if is_machine(&path) {
            out.push(path);
        } else {
            walk(&path, depth - 1, out);
        }
    }
}

/// Every machine folder under `root` of at least `min_kb`, biggest first.
pub fn find_in(root: &Path, min_kb: u64) -> Vec<(PathBuf, u64)> {
    let mut dirs = vec![];
    walk(root, DEPTH, &mut dirs);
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

fn slug(rel: &Path) -> String {
    let s: String = rel
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    s.trim_matches('-').to_string()
}

pub fn cards_in(root: &Path, min_kb: u64) -> Vec<Card> {
    find_in(root, min_kb)
        .into_iter()
        .map(|(path, kb)| {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            let app = rel
                .components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .unwrap_or_default();
            Card {
                id: format!("vm-image-{}", slug(&rel)),
                title: format!("Virtual machine: {app} ({})", rel.display()),
                description: format!(
                    "The disks of a virtual machine {app} keeps. {app} builds a fresh machine when it next needs one, and whatever was inside this one is lost. Disks that are APFS clones of each other share space, so removing them can free less than the size shown."
                ),
                tier: Tier::WithCare,
                size_kb: kb,
                paths: vec![path.to_string_lossy().to_string()],
                proof: None,
                action: ActionKind::Delete,
                command_display: None,
            }
        })
        .collect()
}

pub fn scan() -> Vec<Card> {
    cards_in(&home().join("Library/Application Support"), MIN_KB)
}
