//! History records what the disk really gained (PLAN F2). `du` counts blocks
//! that APFS clones share once for each clone: on 2026-12-13 removing a "12 GB"
//! virtual machine freed 9.2 GB.

use alpheus_lib::exec::{self, ExecResult};
use alpheus_lib::history::{self, HistoryEntry};
use alpheus_lib::scan::{self, ActionKind, Card, Tier};
use std::cell::Cell;
use std::fs;

const GB: u64 = 1024 * 1024;

fn removed(kb: u64, method: &str, effective: bool) -> ExecResult {
    ExecResult {
        freed_kb: kb,
        method: method.into(),
        message: "Deleted 12.0 GB across 1 locations.".into(),
        effective,
        disk_gain_kb: None,
    }
}

/// Runs `with_gain` against scripted `df` readings; the last one repeats.
/// Returns the result and how many pauses it took.
fn gain(res: ExecResult, before: u64, readings: &[u64]) -> (ExecResult, usize) {
    let (reads, pauses) = (Cell::new(0), Cell::new(0));
    let out = exec::with_gain(
        res,
        before,
        || {
            let i = reads.get();
            reads.set(i + 1);
            readings[i.min(readings.len() - 1)]
        },
        || pauses.set(pauses.get() + 1),
    );
    (out, pauses.get())
}

#[test]
fn the_gain_is_what_the_disk_says_not_what_du_said() {
    let (r, _) = gain(removed(12 * GB, "delete", true), GB, &[GB + 9 * GB]);
    assert_eq!(r.freed_kb, 12 * GB, "what was removed stays on record");
    assert_eq!(r.disk_gain_kb, Some(9 * GB));
    assert!(
        r.message.contains("The disk gained 9.0 GB"),
        "{}",
        r.message
    );
}

#[test]
fn a_full_gain_is_taken_at_once_and_adds_no_words() {
    let (r, pauses) = gain(removed(12 * GB, "delete", true), GB, &[13 * GB]);
    assert_eq!(r.disk_gain_kb, Some(12 * GB));
    assert_eq!(pauses, 0, "nothing to wait for");
    assert!(!r.message.contains("gained"), "{}", r.message);
}

/// APFS gives space back over a few seconds.
#[test]
fn space_that_comes_back_late_is_waited_for() {
    let (r, pauses) = gain(removed(10 * GB, "delete", true), 0, &[GB, 4 * GB, 10 * GB]);
    assert_eq!(r.disk_gain_kb, Some(10 * GB));
    assert_eq!(pauses, 2);
}

/// Other programs write meanwhile: the best reading counts, never below zero,
/// and the wait ends.
#[test]
fn the_wait_ends_and_a_shrinking_disk_is_no_negative_gain() {
    let (r, pauses) = gain(removed(10 * GB, "delete", true), 20 * GB, &[19 * GB]);
    assert_eq!(r.disk_gain_kb, Some(0));
    assert!((1..=10).contains(&pauses), "{pauses}");
    let (r, _) = gain(removed(10 * GB, "delete", true), 0, &[6 * GB, 5 * GB]);
    assert_eq!(r.disk_gain_kb, Some(6 * GB));
}

#[test]
fn moving_to_the_trash_or_doing_nothing_claims_no_gain() {
    let (r, pauses) = gain(removed(2 * GB, "trash", true), 0, &[2 * GB]);
    assert_eq!(r.disk_gain_kb, None, "the Trash still holds it");
    assert_eq!(pauses, 0);
    let (r, _) = gain(removed(0, "command", false), 0, &[2 * GB]);
    assert_eq!(r.disk_gain_kb, None);
}

#[test]
fn a_real_removal_reports_a_gain() {
    // The "trash" card empties the folders it names; here, one of our own.
    let dir = scan::home().join(format!(".cache/alpheus_test_gain_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("old"), vec![1u8; 3 << 20]).unwrap();
    let card = Card {
        id: "trash".into(),
        title: "Trash".into(),
        description: String::new(),
        tier: Tier::Safe,
        size_kb: 3072,
        paths: vec![dir.to_string_lossy().to_string()],
        proof: None,
        action: ActionKind::Delete,
        command_display: None,
    };
    let r = exec::execute(&card).unwrap();
    assert!(!dir.join("old").exists());
    assert!(r.disk_gain_kb.is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn history_keeps_the_gain_and_still_reads_older_entries() {
    let dir = scan::home().join(format!(".cache/alpheus_test_hist_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("history.json"),
        r#"[{"timestamp":1,"card_id":"a","title":"A","freed_kb":5,"method":"delete"}]"#,
    )
    .unwrap();
    history::append(
        &dir,
        HistoryEntry {
            timestamp: 2,
            card_id: "b".into(),
            title: "B".into(),
            freed_kb: 12,
            disk_gain_kb: Some(9),
            method: "delete".into(),
            auto: false,
        },
    );
    let all = history::load(&dir);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].disk_gain_kb, None, "never measured, so not zero");
    assert_eq!(all[1].disk_gain_kb, Some(9));
    let _ = fs::remove_dir_all(&dir);
}
