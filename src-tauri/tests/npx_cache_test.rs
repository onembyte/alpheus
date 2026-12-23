//! `~/.npm` beyond npm's own cache (PLAN F2): on 2026-12-13 it held 1.6 GB and
//! the package-manager card showed 34 MB. The rest was `_npx`, the packages
//! `npx` installs to run a tool once and then keeps. NuGet's `~/.nuget/packages`
//! was missed the same way.

use alpheus_lib::exec;
use alpheus_lib::npx_cache;
use alpheus_lib::scan::{self, ActionKind, Tier};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let root = scan::home().join(format!(
            ".cache/alpheus_test_npx_{name}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Home(root)
    }

    fn file(&self, rel: &str, kb: usize) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![1u8; kb * 1024]).unwrap();
        p
    }

    fn npx(&self) -> PathBuf {
        self.0.join(".npm/_npx")
    }

    /// One `_npx/<hash>` folder holding `package`, as npx writes it.
    fn tool(&self, hash: &str, package: &str, kb: usize) -> PathBuf {
        self.file(&format!(".npm/_npx/{hash}/node_modules/dep/index.js"), kb);
        let dir = self.npx().join(hash);
        fs::write(
            dir.join("package.json"),
            format!(r#"{{"dependencies":{{"x":"^1"}},"_npx":{{"packages":["{package}"]}}}}"#),
        )
        .unwrap();
        dir
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The folders were just made; two days on, they are quiet.
fn later() -> SystemTime {
    SystemTime::now() + Duration::from_secs(2 * 86400)
}

#[test]
fn offers_what_npx_kept_and_names_the_tools() {
    let h = Home::new("offer");
    let big = h.tool("aaaa", "wrangler@4.172.1", 3000);
    let small = h.tool("bbbb", "create-vite", 2000);
    let card = npx_cache::card_in(&h.npx(), later(), &[]).expect("a card");
    assert_eq!(card.id, npx_cache::CARD_ID);
    assert_eq!(
        card.paths,
        [big.to_string_lossy(), small.to_string_lossy()],
        "biggest first, folder by folder"
    );
    assert!(card.size_kb >= 5000);
    let proof = card.proof.clone().unwrap();
    assert!(
        proof.contains("wrangler@4.172.1") && proof.contains("create-vite"),
        "{proof}"
    );
    // A decision, so automatic cleaning (safe cards only) never takes it, and
    // never removed outright: it goes to the Trash.
    assert!(card.tier == Tier::WithCare);
    assert!(card.action == ActionKind::Delete);
    assert!(!exec::RM_ALLOWED.contains(&npx_cache::CARD_ID));
}

#[test]
fn a_tool_that_is_running_is_kept() {
    let h = Home::new("running");
    let used = h.tool("aaaa", "some-mcp-server", 2000);
    let idle = h.tool("bbbb", "create-vite", 2000);
    let running = [format!(
        "{}/node_modules/.bin/some-mcp-server --stdio",
        used.display()
    )];
    let card = npx_cache::card_in(&h.npx(), later(), &running).expect("a card");
    assert_eq!(card.paths, [idle.to_string_lossy()]);
    assert!(card.proof.unwrap().contains("1 in use"));

    let both = [running[0].clone(), format!("{}/x", idle.display())];
    assert!(npx_cache::card_in(&h.npx(), later(), &both).is_none());
}

/// npx may still be installing into a folder that changed today.
#[test]
fn a_fresh_folder_is_not_offered() {
    let h = Home::new("fresh");
    h.tool("aaaa", "wrangler", 3000);
    assert!(npx_cache::card_in(&h.npx(), SystemTime::now(), &[]).is_none());
    assert!(npx_cache::card_in(&h.0.join("nowhere"), later(), &[]).is_none());
}

/// A tool started after the scan runs from a folder on the card.
#[test]
fn a_tool_started_since_the_scan_is_left_out_of_the_removal() {
    let h = Home::new("since");
    let used = h.tool("aaaa", "server", 2000);
    let idle = h.tool("bbbb", "create-vite", 2000);
    let card = npx_cache::card_in(&h.npx(), later(), &[]).expect("a card");
    assert_eq!(card.paths.len(), 2);

    let mut server = Command::new("/bin/sh")
        .args(["-c", "sleep 30; :"])
        .arg(used.join("node_modules/.bin/server"))
        .spawn()
        .unwrap();
    let plan = exec::dry_run(&card);
    let _ = server.kill();
    let _ = server.wait();
    let entries: Vec<String> = plan.unwrap().entries.into_iter().map(|e| e.path).collect();
    assert_eq!(entries, [idle.to_string_lossy()]);
}

#[test]
fn a_folder_without_a_readable_package_json_still_counts() {
    let h = Home::new("noname");
    h.file(".npm/_npx/cccc/node_modules/x.js", 2000);
    let card = npx_cache::card_in(&h.npx(), later(), &[]).expect("a card");
    assert!(card.proof.unwrap().contains("cccc"));
}

/// Automatic cleaning works card by card, so a card that is already ticked must
/// not grow to hold more than it did when it was: NuGet gets its own.
#[test]
fn nuget_has_its_own_card_and_the_ticked_one_does_not_grow() {
    let h = Home::new("pkg");
    h.file(".npm/_cacache/content-v2/a", 2000);
    h.file(".npm/_npx/aaaa/node_modules/a", 2000);
    h.file(".nuget/packages/newtonsoft.json/a", 2000);
    let cards = scan::fixed_cards(&h.0);
    let paths = |id: &str| -> Vec<PathBuf> {
        cards
            .iter()
            .filter(|c| c.id == id)
            .flat_map(|c| c.paths.iter().map(PathBuf::from))
            .collect()
    };
    assert_eq!(paths("pkg-caches"), [h.0.join(".npm/_cacache")]);
    assert_eq!(paths("nuget-packages"), [h.0.join(".nuget/packages")]);
    assert!(!exec::RM_ALLOWED.contains(&"nuget-packages"));
    assert_eq!(cards.len(), 2);
}
