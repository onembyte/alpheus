//! What takes space and has no card.
//!
//! The cards come from a fixed list of known places, so a new space hog stays
//! invisible: on 2026-12-13 about 45 GB was (Chrome's copies of itself, a VM
//! disk, hidden folders). The storage detail walk has measured everything, so
//! this takes its finished tree, takes away what the cards cover, and lists
//! every folder that still holds a lot. Information only: nothing here can be
//! removed, that stays the cards' job.
//!
//! Each byte is listed once, at the deepest folder that holds enough by itself.
//! What is left of a folder after its big subfolders are listed goes up to the
//! folder above, so many small things still show where they add up.

use crate::tree::{Folder, NodeId};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Folders under this are too small to list: 1 GB.
pub const MIN_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Row {
    pub path: String,
    /// What no card and no other row holds.
    pub bytes: u64,
    /// The folder holds more than `bytes`: the rest is in cards or other rows.
    pub rest: bool,
    /// What it is, when it's a folder Alpheus knows.
    pub what: Option<&'static str>,
}

/// `listed + in_cards + small` is everything the walk measured.
#[derive(Serialize, Clone, Debug)]
pub struct Report {
    /// Biggest first.
    pub rows: Vec<Row>,
    pub listed: u64,
    pub in_cards: u64,
    /// Everything else: folders too small to list, even together.
    pub small: u64,
}

/// The walked folders with their paths, ready to be asked about card paths.
pub struct Folders {
    folders: Vec<Folder>,
    paths: Vec<Option<PathBuf>>,
    by_path: HashMap<PathBuf, usize>,
}

impl Folders {
    /// `jobs` maps the nodes that were walked to where they are on disk.
    pub fn new(folders: Vec<Folder>, jobs: &HashMap<NodeId, PathBuf>) -> Self {
        let mut paths: Vec<Option<PathBuf>> = Vec::with_capacity(folders.len());
        for (i, f) in folders.iter().enumerate() {
            let path = jobs.get(&i).cloned().or_else(|| {
                let above = paths[f.parent?].as_ref()?;
                Some(above.join(&f.name))
            });
            paths.push(path);
        }
        let by_path = paths
            .iter()
            .enumerate()
            .filter_map(|(i, p)| Some((p.clone()?, i)))
            .collect();
        Folders {
            folders,
            paths,
            by_path,
        }
    }

    /// Whether the walk kept a row for exactly this folder, so its size is known.
    pub fn knows(&self, path: &Path) -> bool {
        self.by_path.contains_key(path)
    }

    /// The deepest walked folder holding `path`.
    fn holding(&self, path: &Path) -> Option<usize> {
        path.ancestors().find_map(|p| self.by_path.get(p)).copied()
    }

    /// `covered` is every card path with its size in bytes; the size is used
    /// only for paths below the folders the walk kept. `data` is where the Data
    /// volume is mounted, taken off the paths shown.
    pub fn report(
        &self,
        covered: &HashMap<PathBuf, u64>,
        data: &Path,
        home: &Path,
        min: u64,
    ) -> Report {
        let n = self.folders.len();
        let mut total: Vec<u64> = self.folders.iter().map(|f| f.own).collect();
        for i in (1..n).rev() {
            if let Some(p) = self.folders[i].parent {
                total[p] += total[i];
            }
        }

        // Taken off each folder: all of it, or the part a deeper card path holds.
        let mut whole = vec![false; n];
        let mut part = vec![0u64; n];
        for (path, bytes) in covered {
            let inside_another = path.ancestors().skip(1).any(|p| covered.contains_key(p));
            if inside_another {
                continue;
            }
            match self.holding(path) {
                Some(i) if self.paths[i].as_deref() == Some(path) => whole[i] = true,
                Some(i) => part[i] += bytes,
                // A card on a folder above the walked ones (`/Applications`).
                None => {
                    for (i, p) in self.paths.iter().enumerate() {
                        whole[i] |= p.as_ref().is_some_and(|p| p.starts_with(path));
                    }
                }
            }
        }

        // A covered folder covers everything in it.
        for i in 1..n {
            whole[i] |= self.folders[i].parent.is_some_and(|p| whole[p]);
        }

        let mut rows = vec![];
        let mut in_cards = 0;
        let mut row = |path: &Path, bytes: u64, held: u64| {
            let shown = Path::new("/").join(path.strip_prefix(data).unwrap_or(path));
            rows.push(Row {
                what: what_is(&shown.to_string_lossy(), home),
                path: shown.to_string_lossy().to_string(),
                bytes,
                rest: held > bytes,
            });
        };

        // Children come after their parent, so going backwards every folder is
        // reached with what its own subfolders left over.
        let mut left: Vec<u64> = self.folders.iter().map(|f| f.own).collect();
        // Leftovers of the walked folders themselves, by the folder they sit in.
        let mut above: BTreeMap<PathBuf, (u64, u64)> = BTreeMap::new();
        let mut small = 0;
        for i in (0..n).rev() {
            let Some(path) = &self.paths[i] else {
                // A category or an APFS volume: a row of the view, not a folder.
                continue;
            };
            let taken = if whole[i] {
                left[i]
            } else {
                part[i].min(left[i])
            };
            in_cards += taken;
            left[i] -= taken;
            if left[i] >= min {
                row(path, left[i], total[i]);
                left[i] = 0;
            }
            match self.folders[i].parent.filter(|p| self.paths[*p].is_some()) {
                Some(p) => left[p] += left[i],
                None => {
                    let dir = path.parent().unwrap_or(path).to_path_buf();
                    let at = above.entry(dir).or_default();
                    at.0 += left[i];
                    at.1 += total[i];
                }
            }
        }

        // The folders above the walked ones, deepest first: a path sorts after
        // the folders it is in.
        while let Some((dir, (bytes, held))) = above.pop_last() {
            let up = dir.parent().filter(|_| dir != data).map(Path::to_path_buf);
            // The disk itself is no folder to look in, whatever adds up there.
            let rest = if bytes >= min && up.is_some() {
                row(&dir, bytes, held);
                0
            } else {
                bytes
            };
            match up {
                Some(up) => {
                    let at = above.entry(up).or_default();
                    at.0 += rest;
                    at.1 += held;
                }
                None => small += rest,
            }
        }

        rows.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
        Report {
            listed: rows.iter().map(|r| r.bytes).sum(),
            rows,
            in_cards,
            small,
        }
    }
}

/// Folders worth a word, by where they are in the home folder. Compared name by
/// name, so `.npm-global` is not `.npm`.
const HOME: &[(&str, &str)] = &[
    (
        ".claude/projects",
        "Claude Code conversations. Copy them elsewhere before removing any.",
    ),
    (".claude", "Claude Code: settings, plugins and history."),
    (".codex", "Codex: settings, sessions and runtimes."),
    (".codex-api", "Codex: settings, sessions and runtimes."),
    (
        ".npm",
        "npm's download cache; `npm cache clean --force` empties it.",
    ),
    (
        ".npm-global",
        "Command-line tools installed with `npm install -g`.",
    ),
    (".cargo", "Rust: installed tools and downloaded crates."),
    (
        ".rustup",
        "Rust toolchains; `rustup toolchain list` names them.",
    ),
    (".vscode", "VS Code extensions, old versions included."),
    (".local/share/claude", "Claude Code's installed versions."),
    (".local", "Command-line tools and their data."),
    (".cache", "Caches of command-line tools."),
    (".ollama", "Ollama models; `ollama list` names them."),
    (".expo", "Expo: downloaded simulator and Android apps."),
    (".dotnet10", "A .NET SDK."),
    (".dotnet", "A .NET SDK."),
    (".BurpSuite", "Burp Suite: its browser and settings."),
    (".gradle", "Gradle: downloaded libraries and build caches."),
    (".nuget", "NuGet packages."),
    (".android", "Android emulators and settings."),
    (
        "Library/Application Support/Autodesk/webdeploy",
        "Autodesk Fusion's installed builds; the old ones get a card.",
    ),
    (
        "Library/Mail",
        "Mail and its attachments; delete them in Mail.",
    ),
    (
        "Library/Messages",
        "Messages and their attachments; delete them in Messages.",
    ),
    (
        "Library/Android",
        "The Android SDK; Android Studio manages it.",
    ),
    (
        "Library/Developer",
        "Xcode: simulators, builds and device files.",
    ),
    (
        "Library/Mobile Documents",
        "iCloud Drive files kept on this Mac.",
    ),
    (
        "Library/Containers",
        "Data of sandboxed apps; clear it in each app.",
    ),
];

const SYSTEM: &[(&str, &str)] = &[
    (
        "/private/tmp",
        "Temporary files of programs, running ones included.",
    ),
    (
        "/private/var/vm",
        "Memory macOS moved to disk (swap). A restart empties it.",
    ),
    ("/private/var/db", "macOS's own databases and logs."),
    (
        "/private/var/folders",
        "Temporary files and caches of running apps.",
    ),
    (
        "/opt/homebrew",
        "Homebrew packages; `brew list` names them.",
    ),
    ("/usr/local", "Tools installed by hand or by Homebrew."),
    (
        "/System/Library/AssetsV2",
        "Files macOS downloads for itself: models, voices, fonts.",
    ),
    (
        "/Library/Developer",
        "Xcode's command-line tools and simulator runtimes.",
    ),
];

/// What a listed folder is, for the ones people ask about.
pub fn what_is(path: &str, home: &Path) -> Option<&'static str> {
    let path = Path::new(path);
    if path == home {
        return Some("Your home folder.");
    }
    if let Ok(rel) = path.strip_prefix(home) {
        if rel.starts_with("Library/Group Containers") {
            let name = rel.to_string_lossy();
            if name.contains("WhatsApp") {
                return Some("WhatsApp chats and media; clear them in WhatsApp.");
            }
            if name.contains("Telegram") || name.contains("telegra") {
                return Some("Telegram's cache; clear it in Telegram.");
            }
            return None;
        }
        return HOME
            .iter()
            .find(|(at, _)| rel.starts_with(at))
            .map(|(_, what)| *what);
    }
    SYSTEM
        .iter()
        .find(|(at, _)| path.starts_with(at))
        .map(|(_, what)| *what)
}
