//! What `npx` keeps: `~/.npm/_npx/<hash>`, one folder of installed packages for
//! each tool ever run with it. npm never clears them, and `npm cache clean`
//! leaves them alone. Tools started with `npx`, dev servers and MCP servers
//! among them, run from these folders for as long as they are up, so a folder a
//! running program uses is never offered or removed, nor one that changed in
//! the last day, which npx may still be filling.
//!
//! A tool can hide its command line, so this is a decision, not a safe card.

use crate::code_sign_clones::{in_use, running_paths};
use crate::dot_cache::quiet_dirs;
use crate::exec::fmt;
use crate::scan::{home, ActionKind, Card, Tier};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

pub const CARD_ID: &str = "npx-cache";
const QUIET: Duration = Duration::from_secs(86400);
const MIN_KB: u64 = 1024;

/// The packages `npx` was asked for, or the folder's own name.
fn tool(dir: &Path) -> String {
    let asked = fs::read(dir.join("package.json"))
        .ok()
        .and_then(|json| serde_json::from_slice::<serde_json::Value>(&json).ok())
        .and_then(|v| {
            let names: Vec<String> = v["_npx"]["packages"]
                .as_array()?
                .iter()
                .filter_map(|p| Some(p.as_str()?.to_string()))
                .collect();
            (!names.is_empty()).then(|| names.join(", "))
        });
    asked.unwrap_or_else(|| {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        format!("unknown tool ({name})")
    })
}

/// The card for `_npx` at `root`, given the paths of the programs running now.
pub fn card_in(root: &Path, now: SystemTime, running: &[String]) -> Option<Card> {
    let (busy, idle): (Vec<_>, Vec<_>) = quiet_dirs(root, now, QUIET, MIN_KB, &[])
        .into_iter()
        .partition(|(dir, _)| in_use(dir, running));
    if idle.is_empty() {
        return None;
    }
    let mut lines: Vec<String> = idle
        .iter()
        .map(|(dir, kb)| format!("{}  ·  {}", fmt(*kb), tool(dir)))
        .collect();
    if !busy.is_empty() {
        lines.push(format!("{} in use by a running program, kept", busy.len()));
    }
    Some(Card {
        id: CARD_ID.into(),
        title: "Tools npx keeps (~/.npm/_npx)".into(),
        description: "Packages npx installed to run a tool once and never clears. The next npx of the same tool downloads it again. Quit tools and servers you started with npx first: one that hides its name can't be recognised as running.".into(),
        tier: Tier::WithCare,
        size_kb: idle.iter().map(|(_, kb)| kb).sum(),
        paths: idle.iter().map(|(dir, _)| dir.to_string_lossy().to_string()).collect(),
        proof: Some(lines.join("\n")),
        action: ActionKind::Delete,
        command_display: None,
    })
}

pub fn scan() -> Vec<Card> {
    let root = home().join(".npm/_npx");
    if !root.is_dir() {
        return vec![];
    }
    // When `ps` can't say what runs, nothing is offered.
    running_paths()
        .and_then(|running| card_in(&root, SystemTime::now(), &running))
        .into_iter()
        .collect()
}
