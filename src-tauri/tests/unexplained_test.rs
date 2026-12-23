//! "Unexplained": every folder of 1 GB or more that no card covers (PLAN.md, F2).
//! The cards come from a fixed list of known places, so a new space hog used to
//! stay invisible: on 2026-12-13 about 45 GB was. Here 1 MB stands in for 1 GB.

use alpheus_lib::breakdown::Session;
use alpheus_lib::scan;
use alpheus_lib::unexplained::{self, Report, Row};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MIN: u64 = 1024 * 1024;

struct Disk(PathBuf);

impl Disk {
    fn new(name: &str) -> Self {
        let root = scan::home().join(format!(
            ".cache/alpheus_test_unexplained_{name}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Users/me")).unwrap();
        Disk(root)
    }

    fn mk(&self, rel: &str, kb: usize) -> &Self {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![1u8; kb * 1024]).unwrap();
        self
    }

    /// Walks the disk to the end, then asks what `cards` leave unexplained.
    fn report(&self, cards: &[&str]) -> Report {
        let s = self.walk();
        s.wait();
        self.ask(&s, cards).expect("the walk has finished")
    }

    fn walk(&self) -> Session {
        Session::start(
            self.0.clone(),
            PathBuf::from("/Users/me"),
            None,
            Duration::from_millis(5),
            |_| {},
        )
    }

    fn ask(&self, s: &Session, cards: &[&str]) -> Option<Report> {
        let cards: Vec<PathBuf> = cards.iter().map(PathBuf::from).collect();
        s.unexplained(&cards, MIN, |paths| {
            // The real one runs `du`; paths here live under the fixture.
            let on_disk: Vec<PathBuf> = paths
                .iter()
                .map(|p| self.0.join(p.strip_prefix("/").unwrap()))
                .collect();
            let sizes = scan::du_many_kb(&on_disk);
            paths
                .iter()
                .zip(&on_disk)
                .filter_map(|(p, d)| Some((p.clone(), *sizes.get(d)?)))
                .collect::<HashMap<_, _>>()
        })
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn paths(r: &Report) -> Vec<&str> {
    r.rows.iter().map(|x| x.path.as_str()).collect()
}

fn row<'a>(r: &'a Report, path: &str) -> &'a Row {
    r.rows
        .iter()
        .find(|x| x.path == path)
        .unwrap_or_else(|| panic!("{path} is not listed: {:?}", paths(r)))
}

fn near(bytes: u64, kb: u64) -> bool {
    bytes.abs_diff(kb * 1024) < 200 * 1024
}

#[test]
fn hidden_folders_app_data_and_temp_folders_are_listed() {
    let d = Disk::new("hogs");
    d.mk("Users/me/.claude/projects/a/log.jsonl", 900)
        .mk("Users/me/.claude/projects/b/log.jsonl", 900)
        .mk("Users/me/Library/Application Support/AgentHarness/vm/disk.raw", 3000)
        .mk("private/var/folders/p4/abc123/X/com.google.Chrome.code_sign_clone/code_sign_clone.A/app", 2500)
        .mk("opt/homebrew/Cellar/llvm/lib", 1500)
        .mk("Users/me/.vscode/extensions/small", 200);
    let r = d.report(&[]);
    assert_eq!(
        paths(&r),
        [
            "/Users/me/Library/Application Support/AgentHarness/vm",
            "/private/var/folders/p4/abc123/X/com.google.Chrome.code_sign_clone",
            "/Users/me/.claude/projects",
            "/opt/homebrew/Cellar/llvm",
        ],
        "biggest first, each at the folder that holds the space"
    );
    assert!(near(row(&r, "/Users/me/.claude/projects").bytes, 1800));
}

#[test]
fn what_a_card_covers_is_not_listed() {
    let d = Disk::new("covered");
    d.mk("Users/me/.cache/huggingface/model", 3000)
        .mk("Users/me/.ollama/models/blobs/x", 2000);
    // One card names the folder itself, the other a folder above the big one.
    let r = d.report(&["/Users/me/.cache/huggingface", "/Users/me/.ollama"]);
    assert_eq!(paths(&r), [] as [&str; 0]);
    assert!(near(r.in_cards, 5000), "{}", r.in_cards);
}

#[test]
fn a_card_on_part_of_a_folder_leaves_the_rest() {
    let d = Disk::new("part");
    // node_modules sits below the levels the tree keeps, so it is measured.
    d.mk(
        "Users/me/dev/web/shop/packages/app/ui/node_modules/dep/index.js",
        2000,
    )
    .mk("Users/me/dev/web/shop/packages/app/ui/video.mov", 1500);
    let card = "/Users/me/dev/web/shop/packages/app/ui/node_modules";
    let r = d.report(&[card, &format!("{card}/dep")]);
    assert_eq!(r.rows.len(), 1, "{:?}", paths(&r));
    assert!(r.rows[0].path.starts_with("/Users/me/dev/web/shop"));
    assert!(
        near(r.rows[0].bytes, 1500),
        "a nested card path counts once: {}",
        r.rows[0].bytes
    );
    assert!(r.rows[0].rest, "part of this folder is in a card");
}

#[test]
fn a_card_that_leaves_under_the_minimum_hides_the_folder() {
    let d = Disk::new("under");
    d.mk("Users/me/dev/a/target/bin", 4000)
        .mk("Users/me/dev/a/src/main.rs", 700);
    let r = d.report(&["/Users/me/dev/a/target"]);
    assert_eq!(paths(&r), [] as [&str; 0]);
}

#[test]
fn many_small_things_add_up_at_the_folder_they_share() {
    let d = Disk::new("shared");
    for i in 0..6 {
        d.mk(&format!("Applications/App{i}.app/Contents/bin"), 400);
    }
    d.mk("Applications/Xcode.app/Contents/bin", 5000);
    let r = d.report(&[]);
    assert_eq!(paths(&r), ["/Applications/Xcode.app", "/Applications"]);
    let apps = row(&r, "/Applications");
    assert!(near(apps.bytes, 2400), "Xcode counts once: {}", apps.bytes);
    assert!(apps.rest);
    assert!(!row(&r, "/Applications/Xcode.app").rest);
}

#[test]
fn everything_adds_up() {
    let d = Disk::new("sum");
    d.mk("Users/me/Movies/film.mov", 3000)
        .mk("Users/me/.npm/_cacache/x", 2000)
        .mk("Users/me/Desktop/note.txt", 100)
        .mk("Library/Caches/y", 300);
    let r = d.report(&["/Users/me/.npm/_cacache"]);
    let listed: u64 = r.rows.iter().map(|x| x.bytes).sum();
    assert_eq!(listed, r.listed);
    assert_eq!(paths(&r), ["/Users/me/Movies"]);
    assert!(near(r.small, 400), "{}", r.small);
    let du = scan::du_kb(&d.0) * 1024;
    assert!(
        (r.listed + r.in_cards + r.small).abs_diff(du) < 200 * 1024,
        "listed, in cards and small make up the disk"
    );
}

/// Small things at the top of the disk have no folder in common worth naming.
#[test]
fn the_disk_itself_is_not_a_row() {
    let d = Disk::new("root");
    for name in ["Library", "cores", "private", "opt", "Shared"] {
        d.mk(&format!("{name}/x"), 500);
    }
    let r = d.report(&[]);
    assert_eq!(paths(&r), [] as [&str; 0]);
    assert!(near(r.small, 2500), "{}", r.small);
}

/// Card paths on another volume (`/System/Volumes/Update`) or already gone say
/// nothing about this one.
#[test]
fn paths_that_are_not_on_the_disk_change_nothing() {
    let d = Disk::new("gone");
    d.mk("Users/me/Movies/film.mov", 3000);
    let r = d.report(&["/Users/me/gone", "/nowhere/at/all", "relative"]);
    assert_eq!(paths(&r), ["/Users/me/Movies"]);
    assert_eq!(r.in_cards, 0);
}

#[test]
fn an_unfinished_walk_answers_nothing() {
    let d = Disk::new("running");
    for i in 0..300 {
        d.mk(&format!("Users/me/dev/p{i}/a"), 4);
    }
    let s = d.walk();
    s.cancel();
    s.wait();
    assert!(
        d.ask(&s, &[]).is_none(),
        "a half-measured disk would call folders small that aren't"
    );
}

/// The folders this list exists for say what they are.
#[test]
fn known_folders_are_named() {
    let what = |p: &str| unexplained::what_is(p, Path::new("/Users/me"));
    assert!(what("/Users/me/.claude/projects")
        .unwrap()
        .contains("Claude Code"));
    assert!(what("/Users/me/.rustup/toolchains")
        .unwrap()
        .contains("Rust"));
    assert!(what("/Users/me/.npm/_cacache").unwrap().contains("npm"));
    assert!(what("/private/var/vm").unwrap().contains("swap"));
    assert!(what("/opt/homebrew/Cellar/llvm")
        .unwrap()
        .contains("Homebrew"));
    assert!(
        what("/Users/me/Library/Group Containers/ABC.WhatsApp.shared")
            .unwrap()
            .contains("WhatsApp")
    );
    assert!(
        what("/Users/me/Library/Application Support/Autodesk/webdeploy/production")
            .unwrap()
            .contains("Fusion")
    );
    assert!(what("/Users/me/.local/share/claude/versions")
        .unwrap()
        .contains("Claude Code"));
    assert!(what("/private/tmp/x").unwrap().contains("Temporary"));
    // Shown as a bare "~", which says little by itself; only the folder itself.
    assert!(what("/Users/me").unwrap().contains("home folder"));
    // `.npm-global` is not `.npm`, and somebody else's home is not this one.
    assert!(!what("/Users/me/.npm-global/lib").unwrap().contains("cache"));
    assert_eq!(what("/Users/you/.claude/projects"), None);
    assert_eq!(what("/Users/me/Movies"), None);
}
