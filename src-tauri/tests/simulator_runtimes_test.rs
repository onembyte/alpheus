//! Simulator runtimes are sized by the disk image they take, not by the volume
//! mounted from it (PLAN.md, F1). On 2026-10-24 the card said 16.5 GB for an
//! iOS 27.0 runtime whose image took 8.1 GB, and advised a `sudo` delete of a
//! read-only mount, which always fails.

#![cfg(target_os = "macos")]

use alpheus_lib::scan::{ActionKind, Card, Tier};
use alpheus_lib::simulators::{self, RuntimeImage};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const IOS: &str = "0D3C4F2A-1B5E-4C7D-9E8F-A1B2C3D4E5F6";
const TV: &str = "7A6B5C4D-3E2F-4A1B-8C9D-0E1F2A3B4C5D";

/// `xcrun simctl runtime list -j`: one cryptex image, one tvOS image macOS won't
/// let go of, and one runtime kept as a plain bundle folder.
fn listing() -> String {
    format!(
        r#"{{
  "{IOS}" : {{
    "build" : "24A434", "deletable" : true, "identifier" : "{IOS}",
    "kind" : "Patchable Cryptex Disk Image",
    "mountPath" : "/Library/Developer/CoreSimulator/Volumes/iOS_24A434",
    "path" : "/System/Library/AssetsV2/com_apple_MobileAsset_iOSSimulatorRuntime/3e80.asset/AssetData",
    "platformIdentifier" : "com.apple.platform.iphonesimulator",
    "runtimeBundlePath" : "/Library/Developer/CoreSimulator/Volumes/iOS_24A434/Library/Developer/CoreSimulator/Profiles/Runtimes/iOS 27.0.simruntime",
    "runtimeIdentifier" : "com.apple.CoreSimulator.SimRuntime.iOS-27-0",
    "sizeBytes" : 8067000161, "state" : "Ready", "version" : "27.0"
  }},
  "{TV}" : {{
    "build" : "24J400", "deletable" : false, "identifier" : "{TV}",
    "kind" : "Disk Image",
    "path" : "/Library/Developer/CoreSimulator/Images/{TV}.dmg",
    "platformIdentifier" : "com.apple.platform.appletvsimulator",
    "runtimeIdentifier" : "com.apple.CoreSimulator.SimRuntime.tvOS-27-0",
    "sizeBytes" : 4294967296, "state" : "Ready", "version" : "27.0"
  }},
  "BUNDLE" : {{
    "build" : "20F66", "deletable" : true, "identifier" : "BUNDLE",
    "kind" : "Bundle",
    "path" : "/Library/Developer/CoreSimulator/Profiles/Runtimes/iOS 16.4.simruntime",
    "platformIdentifier" : "com.apple.platform.iphonesimulator",
    "runtimeIdentifier" : "com.apple.CoreSimulator.SimRuntime.iOS-16-4",
    "sizeBytes" : 7000000000, "state" : "Ready", "version" : "16.4"
  }}
}}"#
    )
}

fn images() -> Vec<RuntimeImage> {
    simulators::parse_runtime_images(listing().as_bytes()).expect("the listing parses")
}

fn ios() -> RuntimeImage {
    images().remove(0)
}

fn text(card: &Card) -> String {
    format!(
        "{}\n{}\n{}\n{}",
        card.title,
        card.description,
        card.proof.clone().unwrap_or_default(),
        card.command_display.clone().unwrap_or_default()
    )
}

/// A folder of this test's own under the scratch temp dir.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("alpheus-f1-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Fixture(dir)
    }
    fn file(&self, rel: &str, bytes: usize) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![7u8; bytes]).unwrap();
        p
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_image_is_sized_by_its_file_and_never_by_its_mount() {
    let found = images();
    assert_eq!(
        found.len(),
        2,
        "the bundle folder is measured on disk instead"
    );
    let ios = &found[0];
    assert_eq!(ios.name, "iOS 27.0 (24A434)");
    assert_eq!(ios.size_kb, 8_067_000_161u64.div_ceil(1024));
    assert_eq!(ios.id.as_deref(), Some(IOS));
    assert!(ios.deletable);
    assert_eq!(found[1].name, "tvOS 27.0 (24J400)");
    assert!(!found[1].deletable);
    for r in &found {
        assert!(
            !r.path
                .starts_with("/Library/Developer/CoreSimulator/Volumes"),
            "a mount point is not where the space is: {}",
            r.path.display()
        );
    }
}

#[test]
fn an_unreadable_listing_is_unknown_not_empty() {
    assert!(simulators::parse_runtime_images(b"xcrun: error").is_none());
    assert_eq!(
        simulators::parse_runtime_images(b"{ }").map(|v| v.len()),
        Some(0)
    );
}

#[test]
fn the_card_offers_simctl_and_never_sudo() {
    let card = simulators::runtime_card(&[ios()], &[]).expect("a card");
    assert_eq!(card.id, "xcode-sim-runtimes");
    assert_eq!(card.size_kb, ios().size_kb);
    assert!(card.tier == Tier::Manual);
    assert!(card.action == ActionKind::Explain);
    assert_eq!(
        card.command_display.as_deref(),
        Some(format!("xcrun simctl runtime delete {IOS}").as_str())
    );
    let all = text(&card);
    assert!(!all.to_lowercase().contains("sudo"), "{all}");
    assert!(all.contains("Settings → Components"), "{all}");
    assert!(
        all.contains("7.5 GB") && all.contains("iOS 27.0 (24A434)"),
        "{all}"
    );
}

#[test]
fn with_several_runtimes_each_line_has_its_own_command() {
    let card = simulators::runtime_card(&images(), &[]).expect("a card");
    assert_eq!(
        card.size_kb,
        images().iter().map(|r| r.size_kb).sum::<u64>()
    );
    assert_eq!(
        card.command_display, None,
        "one command can't cover two runtimes"
    );
    let proof = card.proof.unwrap();
    assert!(
        proof.contains(&format!("xcrun simctl runtime delete {IOS}")),
        "{proof}"
    );
    assert!(
        !proof.contains(&format!("delete {TV}")),
        "macOS says this one can't be deleted: {proof}"
    );
}

#[test]
fn no_runtimes_means_no_card() {
    assert!(simulators::runtime_card(&[], &[]).is_none());
}

#[test]
fn real_bundle_folders_are_measured_and_links_are_not() {
    let f = Fixture::new("bundles");
    f.file("Runtimes/iOS 16.4.simruntime/Contents/blob", 3 << 20);
    std::os::unix::fs::symlink(
        f.0.join("Runtimes/iOS 16.4.simruntime"),
        f.0.join("Runtimes/linked.simruntime"),
    )
    .unwrap();
    let found = simulators::runtime_bundles_in(&f.0.join("Runtimes"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1 >= 3 * 1024);

    let card = simulators::runtime_card(&[ios()], &found).expect("a card");
    assert_eq!(card.size_kb, ios().size_kb + found[0].1);
    assert_eq!(
        card.command_display, None,
        "the command would cover only one of the two"
    );
    assert!(card.proof.unwrap().contains("iOS 16.4.simruntime"));
}

/// Without Xcode there is no `simctl` to ask, but the images are still on disk.
#[test]
fn images_left_behind_without_xcode_are_measured_and_offer_no_command() {
    let f = Fixture::new("assets");
    f.file(
        "com_apple_MobileAsset_iOSSimulatorRuntime/3e80.asset/AssetData/Restore/a.dmg",
        2 << 20,
    );
    f.file(
        "com_apple_MobileAsset_iOSSimulatorRuntime/com_apple.xml",
        2000,
    );
    f.file(
        "com_apple_MobileAsset_MacSoftwareUpdate/9f.asset/AssetData/big",
        2 << 20,
    );
    let found = simulators::left_behind_images_in(&f.0);
    assert_eq!(found.len(), 1, "only simulator runtimes count");
    assert!(found[0].name.starts_with("iOS"), "{}", found[0].name);
    assert!(found[0].size_kb >= 2048);
    assert!(found[0].id.is_none());

    let card = simulators::runtime_card(&found, &[]).expect("a card");
    let all = text(&card);
    assert!(
        !all.contains("runtime delete"),
        "there is no simctl to run: {all}"
    );
    assert!(!all.to_lowercase().contains("sudo"), "{all}");
}

// ---------------------------------------------------------------- saved copies

fn small(bytes: u64) -> RuntimeImage {
    RuntimeImage {
        size_bytes: bytes,
        size_kb: bytes.div_ceil(1024),
        ..ios()
    }
}

fn save_copy(f: &Fixture, folder: &str, bytes: usize, sums: Option<&str>) -> PathBuf {
    f.file(
        &format!("{folder}/3e80.asset/AssetData/Restore/043.dmg"),
        bytes,
    );
    if let Some(s) = sums {
        fs::write(f.0.join(folder).join("SHA256SUMS"), s).unwrap();
    }
    f.0.join(folder)
}

const SUMS: &str = "aa11  ./Info.plist\n5136  ./AssetData/Restore/043.dmg\n";

#[test]
fn a_saved_copy_with_checksums_and_the_same_size_is_named() {
    let f = Fixture::new("copy-ok");
    let dir = save_copy(&f, "iOS-27.0-24A434", 5000, Some(SUMS));
    let copy = simulators::saved_copy_in(&[f.0.clone()], &small(5000));
    assert_eq!(copy.as_deref(), Some(dir.as_path()));

    let with = RuntimeImage {
        saved_copy: copy,
        ..small(5 << 20)
    };
    let proof = simulators::runtime_card(&[with], &[])
        .unwrap()
        .proof
        .unwrap();
    assert!(proof.contains("iOS-27.0-24A434"), "{proof}");
    assert!(proof.contains("copy"), "{proof}");
}

#[test]
fn anything_short_of_a_checked_copy_is_not_called_one() {
    let cases: [(&str, &str, usize, Option<&str>); 5] = [
        ("partial", "iOS-27.0-24A434.partial", 5000, Some(SUMS)),
        ("nosums", "iOS-27.0-24A434", 5000, None),
        ("size", "iOS-27.0-24A434", 4999, Some(SUMS)),
        (
            "unlisted",
            "iOS-27.0-24A434",
            5000,
            Some("aa11  ./Info.plist\n"),
        ),
        ("other", "iOS-26.4-23E244", 5000, Some(SUMS)),
    ];
    for (name, folder, bytes, sums) in cases {
        let f = Fixture::new(name);
        save_copy(&f, folder, bytes, sums);
        assert_eq!(
            simulators::saved_copy_in(&[f.0.clone()], &small(5000)),
            None,
            "case {name}"
        );
    }
    assert_eq!(simulators::saved_copy_in(&[], &ios()), None);
    assert_eq!(
        simulators::saved_copy_in(&[Path::new("/nonexistent").into()], &ios()),
        None
    );
}

/// A saved copy sits on a network share. One that stopped answering must not
/// hold the scan.
#[test]
fn a_share_that_does_not_answer_is_given_up_on() {
    let start = Instant::now();
    let got = simulators::within(Duration::from_millis(50), || {
        std::thread::sleep(Duration::from_secs(5));
        1
    });
    assert_eq!(got, None);
    assert!(start.elapsed() < Duration::from_secs(3));
    assert_eq!(simulators::within(Duration::from_secs(5), || 2), Some(2));
}
