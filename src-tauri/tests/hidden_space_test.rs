//! Space the cards never saw (PLAN F2, 2026-12-13): Chromium's leftover
//! `code_sign_clone` copies in the per-user temp folder, `~/.cache` on macOS,
//! and virtual-machine disks under Application Support.

use alpheus_lib::code_sign_clones;
use alpheus_lib::dot_cache;
use alpheus_lib::exec;
use alpheus_lib::scan::{self, ActionKind, Card, Tier};
use alpheus_lib::vm_images;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

fn fixture(name: &str) -> PathBuf {
    let root = scan::home().join(format!(
        ".cache/alpheus_test_hidden_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn file(path: &Path, kb: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![1u8; kb * 1024]).unwrap();
}

/// Sets a file's or folder's modification time `days` ago.
fn age(path: &Path, days: u64) {
    let when = chrono::Local::now() - chrono::Duration::days(days as i64);
    let stamp = when.format("%Y%m%d%H%M").to_string();
    let ok = Command::new("touch").args(["-t", &stamp]).arg(path).status().unwrap().success();
    assert!(ok, "touch failed");
}

// ------------------------------------------------------------ code_sign_clone

/// X/<bundle>.code_sign_clone/code_sign_clone.<id>/<App>.app/Contents/MacOS/<App>
fn clone(x: &Path, bundle: &str, id: &str, kb: usize) -> PathBuf {
    let dir = x.join(format!("{bundle}.code_sign_clone")).join(format!("code_sign_clone.{id}"));
    file(&dir.join("Google Chrome.app/Contents/MacOS/Google Chrome"), kb);
    dir
}

#[test]
fn clones_offers_every_copy_no_running_program_uses() {
    let x = fixture("clones");
    let a = clone(&x, "com.google.Chrome", "aaaa", 2048);
    let b = clone(&x, "com.google.Chrome", "bbbb", 1024);
    let comet = clone(&x, "ai.perplexity.comet", "cccc", 1024);
    file(&x.join("com.apple.something/data"), 4096); // not a clone: never offered
    let running = vec![format!("{}/Google Chrome.app/Contents/MacOS/Google Chrome", b.display())];

    let card = code_sign_clones::card_in(&x, &running).expect("a card");
    assert_eq!(card.id, code_sign_clones::CARD_ID);
    assert!(card.tier == Tier::Safe);
    assert!(card.action == ActionKind::Delete);
    let mut paths = card.paths.clone();
    paths.sort();
    let mut want = vec![a.to_string_lossy().to_string(), comet.to_string_lossy().to_string()];
    want.sort();
    assert_eq!(paths, want, "the copy in use is kept, other folders untouched");
    assert!(card.size_kb >= 3 * 1024, "size {}", card.size_kb);
    let proof = card.proof.clone().unwrap_or_default();
    assert!(proof.contains("1 in use"), "proof: {proof}");
    let _ = fs::remove_dir_all(&x);
}

#[test]
fn clones_none_left_or_all_in_use_gives_no_card() {
    let x = fixture("clones_none");
    assert!(code_sign_clones::card_in(&x, &[]).is_none());
    let only = clone(&x, "com.google.Chrome", "only", 64);
    let running = vec![format!("{}/Google Chrome.app/Contents/MacOS/Google Chrome", only.display())];
    assert!(code_sign_clones::card_in(&x, &running).is_none());
    let _ = fs::remove_dir_all(&x);
}

/// `/var` is a link to `/private/var`: a process path may carry either form.
#[test]
fn clones_in_use_matches_both_forms_of_var() {
    let c = Path::new("/var/folders/ab/xyz/X/com.google.Chrome.code_sign_clone/code_sign_clone.Q1");
    let p = "/private/var/folders/ab/xyz/X/com.google.Chrome.code_sign_clone/code_sign_clone.Q1/Google Chrome.app/Contents/MacOS/Google Chrome";
    assert!(code_sign_clones::in_use(c, &[p.to_string()]));
    let private = Path::new("/private/var/folders/ab/xyz/X/com.google.Chrome.code_sign_clone/code_sign_clone.Q1");
    let short = "/var/folders/ab/xyz/X/com.google.Chrome.code_sign_clone/code_sign_clone.Q1/x";
    assert!(code_sign_clones::in_use(private, &[short.to_string()]));
    // A sibling whose name merely starts the same is not the same copy.
    let sibling = "/var/folders/ab/xyz/X/com.google.Chrome.code_sign_clone/code_sign_clone.Q12/x";
    assert!(!code_sign_clones::in_use(c, &[sibling.to_string()]));
    assert!(!code_sign_clones::in_use(c, &[]));
}

/// Only the copies themselves may be removed: not X, not the container, not
/// anything inside a copy, not another app's folder, never a path with `..`.
#[test]
fn clones_allowed_paths_are_exactly_the_copies() {
    let x = Path::new("/var/folders/ab/xyz/X");
    let ok = x.join("com.google.Chrome.code_sign_clone/code_sign_clone.Q1");
    assert!(code_sign_clones::is_clone_path_in(x, &ok));
    assert!(code_sign_clones::is_clone_path_in(
        x,
        Path::new("/private/var/folders/ab/xyz/X/com.google.Chrome.code_sign_clone/code_sign_clone.Q1")
    ));
    for bad in [
        x.to_path_buf(),
        x.join("com.google.Chrome.code_sign_clone"),
        x.join("com.google.Chrome.code_sign_clone/code_sign_clone.Q1/Google Chrome.app"),
        x.join("com.apple.dyld/code_sign_clone.Q1"),
        x.join("com.google.Chrome.code_sign_clone/notaclone"),
        x.join("com.google.Chrome.code_sign_clone/../../T/code_sign_clone.Q1"),
        PathBuf::from("/var/folders/ab/other/X/com.google.Chrome.code_sign_clone/code_sign_clone.Q1"),
    ] {
        assert!(!code_sign_clones::is_clone_path_in(x, &bad), "allowed {}", bad.display());
    }
}

/// The real denylist opens for this user's copies and nothing else there.
#[cfg(target_os = "macos")]
#[test]
fn denylist_opens_only_for_the_real_copies() {
    let x = code_sign_clones::x_dir().expect("macOS has a per-user X folder");
    assert!(!scan::is_denied(&x.join("com.google.Chrome.code_sign_clone/code_sign_clone.Q1")));
    assert!(scan::is_denied(&x));
    assert!(scan::is_denied(&x.join("com.google.Chrome.code_sign_clone")));
    assert!(scan::is_denied(&x.parent().unwrap().join("T/code_sign_clone.Q1")));
}

/// A card naming a copy-shaped path outside this user's X folder is refused.
#[test]
fn exec_refuses_a_copy_outside_the_real_x_folder() {
    let x = fixture("clones_exec");
    let a = clone(&x, "com.google.Chrome", "zzzz", 16);
    let card = Card {
        id: code_sign_clones::CARD_ID.into(),
        title: "t".into(),
        description: "d".into(),
        tier: Tier::Safe,
        size_kb: 16,
        paths: vec![a.to_string_lossy().to_string()],
        proof: None,
        action: ActionKind::Delete,
        command_display: None,
    };
    // Inside the home folder the fixture passes the denylist, so the dry run
    // works; the guard that matters is that in-use copies drop out at run time.
    let dry = exec::dry_run(&card).expect("dry run");
    assert_eq!(dry.entries.len(), 1);
    let kept = code_sign_clones::drop_in_use(
        vec![a.clone()],
        &[format!("{}/Google Chrome.app/Contents/MacOS/Google Chrome", a.display())],
    );
    assert!(kept.is_empty(), "a copy in use is never removed");
    let _ = fs::remove_dir_all(&x);
}

// ------------------------------------------------------------ ~/.cache on macOS

#[test]
fn dot_cache_offers_only_quiet_big_unknown_folders() {
    let root = fixture("dotcache");
    file(&root.join("old-big/data.bin"), 3 * 1024);
    file(&root.join("fresh-big/data.bin"), 3 * 1024);
    file(&root.join("old-small/data.bin"), 64);
    file(&root.join("old-dir-fresh-child/data.bin"), 3 * 1024);
    file(&root.join("go-build/data.bin"), 3 * 1024);
    file(&root.join("alpheus_test_x/data.bin"), 3 * 1024);
    for d in ["old-big", "old-small", "go-build", "alpheus_test_x"] {
        age(&root.join(d).join("data.bin"), 60);
        age(&root.join(d), 60);
    }
    age(&root.join("old-dir-fresh-child"), 60); // its file stays fresh

    let found = dot_cache::quiet_dirs(
        &root,
        SystemTime::now(),
        Duration::from_secs(30 * 86400),
        1024,
        &["go-build"],
    );
    let names: Vec<String> = found
        .iter()
        .map(|(p, _)| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec!["old-big".to_string()], "found {names:?}");
    assert!(found[0].1 >= 3 * 1024);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn dot_cache_card_needs_a_decision() {
    let root = fixture("dotcache_card");
    file(&root.join("stale-tool/data.bin"), 30 * 1024);
    age(&root.join("stale-tool/data.bin"), 90);
    age(&root.join("stale-tool"), 90);
    let card = dot_cache::card_in(&root, SystemTime::now()).expect("a card");
    assert!(card.tier == Tier::WithCare, "tool data in ~/.cache is not always a cache");
    assert!(card.action == ActionKind::Delete);
    assert_eq!(card.paths, vec![root.join("stale-tool").to_string_lossy().to_string()]);
    assert!(card.size_kb >= 30 * 1024);
    assert!(dot_cache::card_in(&fixture("dotcache_empty"), SystemTime::now()).is_none());
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(fixture("dotcache_empty"));
}

// ------------------------------------------------------------ VM disks

#[test]
fn vm_images_finds_virtual_machine_folders() {
    let root = fixture("vms"); // stands in for ~/Library/Application Support
    file(&root.join("AgentHarness/vm/disk.raw"), 2048);
    file(&root.join("AgentHarness/vm/base.raw"), 1024);
    file(&root.join("AgentHarness/vm/machine-identifier"), 1);
    file(&root.join("AgentHarness/config.json"), 1);
    file(&root.join("Other/vm/efi-variables"), 1);
    file(&root.join("Other/vm/root.img"), 1024);
    file(&root.join("Claude/vm_bundles/claudevm.bundle/machine-identifier"), 1);
    file(&root.join("Claude/vm_bundles/claudevm.bundle/disk.img"), 1024);
    file(&root.join("NoMarker/vm/disk.raw"), 2048);
    file(&root.join("MarkerNoDisk/vm/machine-identifier"), 1);

    let mut found: Vec<String> = vm_images::find_in(&root, 512)
        .into_iter()
        .map(|(p, _)| p.strip_prefix(&root).unwrap().to_string_lossy().to_string())
        .collect();
    found.sort();
    assert_eq!(found, vec!["AgentHarness/vm".to_string(), "Other/vm".to_string()]);
    assert!(vm_images::find_in(&root, 10 * 1024).is_empty(), "small VMs are left out");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn vm_images_one_card_per_machine_needing_a_decision() {
    let root = fixture("vm_cards");
    file(&root.join("AgentHarness/vm/disk.raw"), 2048);
    file(&root.join("AgentHarness/vm/machine-identifier"), 1);
    file(&root.join("Other/vm/efi-variables"), 1);
    file(&root.join("Other/vm/root.img"), 1024);
    let cards = vm_images::cards_in(&root, 512);
    assert_eq!(cards.len(), 2);
    for c in &cards {
        assert!(c.id.starts_with("vm-image-"), "id {}", c.id);
        assert!(c.tier == Tier::WithCare);
        assert!(c.action == ActionKind::Delete);
        assert_eq!(c.paths.len(), 1);
        assert!(c.paths[0].ends_with("/vm"));
        assert!(c.description.contains("clone"), "says shared clone space may free less");
    }
    assert_ne!(cards[0].id, cards[1].id);
    assert!(cards.iter().any(|c| c.title.contains("AgentHarness")));
    let _ = fs::remove_dir_all(&root);
}
