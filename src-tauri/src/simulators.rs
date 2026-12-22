//! iOS Simulator accounting — the one category where the obvious command lies.
//!
//! `xcrun simctl delete unavailable` removes only devices whose *runtime* is
//! missing. It is not a way to reclaim the Devices tree, and it does not exist
//! at all unless full Xcode is installed: `simctl` ships inside `Xcode.app`,
//! never in the Command Line Tools. Offering it against the measured size of
//! the whole tree promised space it could never deliver, and on a
//! CommandLineTools-only Mac it failed outright.
//!
//! This module measures what is actually on disk and classifies each device, so
//! the scanner can offer a remedy that matches the machine it is running on.

#![cfg(target_os = "macos")]

use crate::scan::{du_many_kb, home, ActionKind, Card, Tier};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// One simulator device directory under `CoreSimulator/Devices/<UDID>`.
pub struct Device {
    pub udid: String,
    pub name: String,
    pub runtime: String,
    pub size_kb: u64,
    pub path: PathBuf,
    /// Its runtime is gone (or unknowable because Xcode is not installed), so
    /// the directory is dead weight that nothing can boot.
    pub stranded: bool,
    /// Currently booted — never a deletion candidate.
    pub booted: bool,
}

pub fn devices_dir() -> PathBuf {
    home().join("Library/Developer/CoreSimulator/Devices")
}

/// Absolute path to a *working* `simctl`, or `None`.
///
/// Resolved through `xcrun --find` rather than assumed, because the answer
/// depends on what `xcode-select` points at and changes when Xcode is
/// installed or removed. Re-resolved at execute time, never cached.
pub fn simctl() -> Option<PathBuf> {
    let out = Command::new("/usr/bin/xcrun")
        .args(["--find", "simctl"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

/// True while a simulator is genuinely live — Simulator.app is open, or a
/// device is booted (`launchd_sim` is spawned once per booted device).
///
/// Deliberately does NOT test for `CoreSimulatorService`. That XPC daemon lives
/// in a system framework that outlives Xcode itself and is woken lazily by
/// anything that so much as reads the CoreSimulator framework — including this
/// scanner. Gating on it suppressed the card on an idle machine.
pub fn simulator_booted() -> bool {
    ["Simulator", "launchd_sim"].iter().any(|proc_name| {
        Command::new("/usr/bin/pgrep")
            .arg("-x")
            .arg(proc_name)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    })
}

/// What Alpheus may legitimately offer for stranded devices on this machine.
///
/// Kept as a pure decision so the rule can be tested without a Mac in any
/// particular state — this is the exact logic that shipped broken.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Remedy {
    /// Full Xcode is present: let `simctl` own the device set.
    Simctl,
    /// No `simctl`, so no Xcode — the directories are inert and can be removed
    /// directly, like any other folder in $HOME.
    DeleteDirs,
    /// A simulator is live and there is no tool to coordinate with it. Report
    /// the space, offer nothing.
    Blocked,
}

/// `simctl delete unavailable` stays safe even while a simulator is booted —
/// an unavailable device is by definition one that cannot be running — so a
/// working `simctl` outranks the booted check. Without it, a live host means
/// hands off.
pub fn remedy(have_simctl: bool, booted: bool) -> Remedy {
    if have_simctl {
        Remedy::Simctl
    } else if booted {
        Remedy::Blocked
    } else {
        Remedy::DeleteDirs
    }
}

/// A plist (binary or XML) decoded to JSON via the system `plutil`.
fn plist_json(p: &Path) -> Option<serde_json::Value> {
    let out = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-"])
        .arg(p)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// `com.apple.CoreSimulator.SimRuntime.iOS-27-0` → `iOS 27.0`
fn pretty_runtime(identifier: &str) -> String {
    let tail = identifier.rsplit('.').next().unwrap_or(identifier);
    let mut parts = tail.split('-');
    match parts.next() {
        Some(os) => {
            let version: Vec<&str> = parts.collect();
            if version.is_empty() {
                os.to_string()
            } else {
                format!("{os} {}", version.join("."))
            }
        }
        None => identifier.to_string(),
    }
}

/// What `simctl` knows: UDID → (is_available, is_booted).
///
/// An empty map means simctl could not be consulted; callers must treat that as
/// "unknown", never as "everything is fine".
fn simctl_state(simctl: &Path) -> std::collections::HashMap<String, (bool, bool)> {
    let mut map = std::collections::HashMap::new();
    let Ok(out) = Command::new(simctl)
        .args(["list", "devices", "--json"])
        .output()
    else {
        return map;
    };
    if !out.status.success() {
        return map;
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return map;
    };
    let Some(runtimes) = v.get("devices").and_then(|d| d.as_object()) else {
        return map;
    };
    for list in runtimes.values() {
        for dev in list.as_array().into_iter().flatten() {
            let Some(udid) = dev.get("udid").and_then(|u| u.as_str()) else {
                continue;
            };
            let available = dev
                .get("isAvailable")
                .and_then(|a| a.as_bool())
                .unwrap_or(false);
            let booted = dev
                .get("state")
                .and_then(|s| s.as_str())
                .map(|s| s.eq_ignore_ascii_case("Booted"))
                .unwrap_or(false);
            map.insert(udid.to_string(), (available, booted));
        }
    }
    map
}

/// Every device directory on disk, sized and classified.
///
/// Classification is driven by what is actually installed: with no `simctl`
/// there is no Xcode, so nothing can boot any of them and all of them are
/// stranded.
pub fn devices() -> Vec<Device> {
    let dir = devices_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return vec![];
    };

    let mut found: Vec<(String, PathBuf)> = vec![];
    for e in rd.flatten() {
        let path = e.path();
        if !path.is_dir() || !path.join("device.plist").is_file() {
            continue;
        }
        let udid = e.file_name().to_string_lossy().to_string();
        found.push((udid, path));
    }
    if found.is_empty() {
        return vec![];
    }

    let paths: Vec<PathBuf> = found.iter().map(|(_, p)| p.clone()).collect();
    let sizes = du_many_kb(&paths);

    let simctl_bin = simctl();
    let state = simctl_bin
        .as_ref()
        .map(|s| simctl_state(s))
        .unwrap_or_default();
    let have_simctl = simctl_bin.is_some();

    let mut out: Vec<Device> = found
        .into_iter()
        .map(|(udid, path)| {
            let plist = plist_json(&path.join("device.plist"));
            let name = plist
                .as_ref()
                .and_then(|v| v.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("Unnamed device")
                .to_string();
            let runtime = plist
                .as_ref()
                .and_then(|v| v.get("runtime"))
                .and_then(|r| r.as_str())
                .map(pretty_runtime)
                .unwrap_or_else(|| "unknown runtime".into());

            // No simctl → no Xcode → nothing can boot it. Known to simctl →
            // trust its verdict. Unknown to a working simctl → also stranded.
            let (available, booted) = match state.get(&udid) {
                Some(&(a, b)) => (a, b),
                None => (false, false),
            };
            let stranded = !have_simctl || !available;

            Device {
                size_kb: sizes.get(&path).copied().unwrap_or(0),
                udid,
                name,
                runtime,
                path,
                stranded,
                booted,
            }
        })
        .collect();

    out.sort_by_key(|d| std::cmp::Reverse(d.size_kb));
    out
}

// ---------------------------------------------------------------- runtimes

const RUNTIME_BUNDLES: &str = "/Library/Developer/CoreSimulator/Profiles/Runtimes";
const MOBILE_ASSETS: &str = "/System/Library/AssetsV2";
/// How long a saved copy's volume gets to answer; it is usually a network share.
const SHARE_PATIENCE: Duration = Duration::from_secs(3);

/// A runtime installed as a disk image.
///
/// The space it takes is the image file. macOS also mounts that image under
/// `CoreSimulator/Volumes`, and measuring the mount counts what is inside the
/// image: 16.5 GB for an iOS 27.0 image of 8.1 GB. That volume is sealed and
/// read-only, so nothing in it can be removed either.
#[derive(Debug, Clone)]
pub struct RuntimeImage {
    pub name: String,
    /// The folder a saved copy is kept in: `iOS-27.0-24A434`.
    pub folder: String,
    /// What `simctl runtime delete` takes. `None` when there is no `simctl`.
    pub id: Option<String>,
    pub size_bytes: u64,
    pub size_kb: u64,
    pub path: PathBuf,
    pub deletable: bool,
    /// A checked copy on another volume, see [`saved_copy_in`].
    pub saved_copy: Option<PathBuf>,
}

fn platform_name(identifier: &str) -> &str {
    match identifier.rsplit('.').next().unwrap_or(identifier) {
        "iphonesimulator" => "iOS",
        "appletvsimulator" => "tvOS",
        "watchsimulator" => "watchOS",
        "xrsimulator" => "visionOS",
        other => other,
    }
}

/// The disk images in `simctl runtime list -j`, biggest first. Runtimes kept as
/// plain folders are left to [`runtime_bundles_in`], which measures them.
///
/// `None` means the listing could not be read: unknown, not "none installed".
pub fn parse_runtime_images(json: &[u8]) -> Option<Vec<RuntimeImage>> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let mut out: Vec<RuntimeImage> = v
        .as_object()?
        .iter()
        .filter_map(|(key, r)| {
            let get = |k: &str| r.get(k).and_then(|x| x.as_str());
            let path = PathBuf::from(get("path")?);
            let image = get("kind").is_some_and(|k| k.contains("Disk Image"))
                || get("mountPath").is_some()
                || path.extension().is_some_and(|x| x == "dmg");
            if !image {
                return None;
            }
            let size_bytes = r.get("sizeBytes")?.as_u64()?;
            let os = platform_name(get("platformIdentifier").unwrap_or("Simulator"));
            let version = get("version").unwrap_or("?");
            let build = get("build").unwrap_or("?");
            Some(RuntimeImage {
                name: format!("{os} {version} ({build})"),
                folder: format!("{os}-{version}-{build}"),
                id: Some(get("identifier").unwrap_or(key).to_string()),
                size_bytes,
                size_kb: size_bytes.div_ceil(1024),
                path,
                deletable: r
                    .get("deletable")
                    .and_then(|d| d.as_bool())
                    .unwrap_or(false),
                saved_copy: None,
            })
        })
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.size_bytes));
    Some(out)
}

/// Images found on disk when there is no `simctl` to ask, that is without Xcode.
pub fn left_behind_images_in(assets: &Path) -> Vec<RuntimeImage> {
    let mut found: Vec<(String, PathBuf)> = vec![];
    for kind in std::fs::read_dir(assets).into_iter().flatten().flatten() {
        let kind_name = kind.file_name().to_string_lossy().to_string();
        let Some(os) = kind_name
            .strip_prefix("com_apple_MobileAsset_")
            .and_then(|n| n.strip_suffix("SimulatorRuntime"))
        else {
            continue;
        };
        let os = match os {
            "appleTVOS" => "tvOS",
            "xrOS" => "visionOS",
            other => other,
        };
        for asset in std::fs::read_dir(kind.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = asset.path();
            if path.extension().is_some_and(|x| x == "asset") {
                found.push((os.to_string(), path));
            }
        }
    }
    let sizes = du_many_kb(&found.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
    let mut out: Vec<RuntimeImage> = found
        .into_iter()
        .filter_map(|(os, path)| {
            let kb = sizes.get(&path).copied().filter(|kb| *kb > 0)?;
            Some(RuntimeImage {
                name: format!("{os} runtime"),
                folder: String::new(),
                id: None,
                size_bytes: kb * 1024,
                size_kb: kb,
                path,
                deletable: false,
                saved_copy: None,
            })
        })
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.size_kb));
    out
}

/// Runtimes kept as plain folders, the way older Xcodes installed them. Links
/// are skipped: what they point at is counted where it is.
pub fn runtime_bundles_in(root: &Path) -> Vec<(PathBuf, u64)> {
    let found: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| e.path())
        .collect();
    let sizes = du_many_kb(&found);
    let mut out: Vec<(PathBuf, u64)> = found
        .into_iter()
        .map(|p| {
            let kb = sizes.get(&p).copied().unwrap_or(0);
            (p, kb)
        })
        .filter(|(_, kb)| *kb > 0)
        .collect();
    out.sort_by_key(|(_, kb)| std::cmp::Reverse(*kb));
    out
}

/// `f`'s answer, or `None` once `patience` runs out. The thread of a share that
/// never answers is left behind: a blocked file system call can't be stopped.
pub fn within<T: Send + 'static>(
    patience: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(patience).ok()
}

/// A checked copy of `image` in one of `roots`: a folder named after the
/// runtime, holding its `.asset` folder and the `SHA256SUMS` written when the
/// copy was checked. The image must be on that list and have the same size. A
/// `.partial` folder is a copy that was never finished.
pub fn saved_copy_in(roots: &[PathBuf], image: &RuntimeImage) -> Option<PathBuf> {
    if image.folder.is_empty() {
        return None;
    }
    roots.iter().map(|r| r.join(&image.folder)).find(|dir| {
        let Ok(sums) = std::fs::read_to_string(dir.join("SHA256SUMS")) else {
            return false;
        };
        let assets = std::fs::read_dir(dir).into_iter().flatten().flatten();
        assets
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "asset"))
            .any(|asset| {
                sums.lines()
                    .filter_map(|l| l.split_once("  ").map(|(_, rel)| rel))
                    .filter(|rel| rel.ends_with(".dmg"))
                    .any(|rel| {
                        std::fs::metadata(asset.join(rel))
                            .is_ok_and(|m| m.len() == image.size_bytes)
                    })
            })
    })
}

/// `Offload/simulators` on every mounted volume.
fn saved_copy_roots() -> Vec<PathBuf> {
    std::fs::read_dir("/Volumes")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| e.path().join("Offload/simulators"))
        .collect()
}

/// Every runtime image on this Mac, with its saved copy when there is one.
fn runtime_images() -> Vec<RuntimeImage> {
    let listed = simctl().and_then(|s| {
        let out = Command::new(s)
            .args(["runtime", "list", "-j"])
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| parse_runtime_images(&out.stdout))
            .flatten()
    });
    let images = listed.unwrap_or_else(|| left_behind_images_in(Path::new(MOBILE_ASSETS)));
    if images.is_empty() {
        return images;
    }
    let asked = images.clone();
    within(SHARE_PATIENCE, move || {
        let roots = saved_copy_roots();
        asked
            .into_iter()
            .map(|r| RuntimeImage {
                saved_copy: saved_copy_in(&roots, &r),
                ..r
            })
            .collect()
    })
    .unwrap_or(images)
}

/// The runtimes card: what each one really takes, and the command that removes
/// it. Alpheus shows the command and leaves running it to the user.
pub fn runtime_card(images: &[RuntimeImage], bundles: &[(PathBuf, u64)]) -> Option<Card> {
    use crate::exec::fmt;

    let size_kb = images.iter().map(|r| r.size_kb).sum::<u64>()
        + bundles.iter().map(|(_, kb)| kb).sum::<u64>();
    if size_kb < 1024 {
        return None;
    }
    let command = |r: &RuntimeImage| {
        r.id.as_ref()
            .filter(|_| r.deletable)
            .map(|id| format!("xcrun simctl runtime delete {id}"))
    };
    let only = match (images, bundles) {
        ([one], []) => command(one),
        _ => None,
    };

    let mut lines = vec![];
    for r in images {
        lines.push(format!("{}  ·  {}", fmt(r.size_kb), r.name));
        if let Some(copy) = &r.saved_copy {
            lines.push(format!("    checked copy in {}", copy.display()));
        }
        if only.is_none() {
            lines.extend(command(r).map(|c| format!("    {c}")));
        }
    }
    for (p, kb) in bundles {
        lines.push(format!("{}  ·  {}", fmt(*kb), p.display()));
    }

    let how = if images.iter().any(|r| r.id.is_some()) {
        "Remove one in Xcode → Settings → Components, or with the command shown."
    } else {
        "Only Xcode can remove one (Xcode → Settings → Components), and it is not installed here."
    };
    Some(Card {
        id: "xcode-sim-runtimes".into(),
        title: "Simulator runtimes".into(),
        description: format!(
            "The systems simulators run, each kept as a disk image and sized by that image. {how} Xcode downloads a runtime again when you need it."
        ),
        tier: Tier::Manual,
        size_kb,
        paths: images
            .iter()
            .map(|r| &r.path)
            .chain(bundles.iter().map(|(p, _)| p))
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
        proof: Some(lines.join("\n")),
        action: ActionKind::Explain,
        command_display: only,
    })
}

/// The runtimes card for this Mac. Independent of the devices: a runtime with
/// no simulator left still takes its space.
pub fn scan_runtimes() -> Option<Card> {
    runtime_card(
        &runtime_images(),
        &runtime_bundles_in(Path::new(RUNTIME_BUNDLES)),
    )
}
