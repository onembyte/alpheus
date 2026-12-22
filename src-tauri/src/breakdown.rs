//! Runs the walks that fill the storage detail tree.
//!
//! Jobs (one folder each, already placed in the tree) are taken in order by a
//! few worker threads at lowered QoS, so the first rows fill in first, big
//! folders don't hold up small ones, and the app keeps its speed. Meanwhile
//! the calling thread hands a snapshot to `on_snapshot` every `every`, and
//! once more when the last walk ends.
//!
//! A [`Session`] is one such walk of the whole disk, as the app runs it: it
//! sends small payloads while running, lets the user move the focus, can be
//! cancelled, and leaves a result worth keeping for the next launch.

use crate::apfs::Container;
use crate::categories;
use crate::qos;
use crate::tree::{NodeId, State, Tree, View};
use crate::unexplained::{Folders, Report};
use crate::walker::{self, Shared};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub fn run<F: Fn(&Tree)>(
    jobs: Vec<(PathBuf, NodeId)>,
    tree: Arc<Tree>,
    shared: Arc<Shared>,
    workers: usize,
    every: Duration,
    on_snapshot: F,
) {
    let queue = Mutex::new(VecDeque::from(jobs));
    let running = AtomicUsize::new(workers.max(1));
    let main = std::thread::current();

    std::thread::scope(|s| {
        for _ in 0..workers.max(1) {
            s.spawn(|| {
                qos::lower();
                while !shared.cancel.load(Relaxed) {
                    let Some((path, id)) = queue.lock().unwrap().pop_front() else {
                        break;
                    };
                    tree.set_state(id, State::Measuring);
                    walker::walk(&path, id, &*tree, &shared);
                    if !shared.cancel.load(Relaxed) {
                        tree.set_state(id, State::Done);
                    }
                }
                running.fetch_sub(1, Relaxed);
                main.unpark();
            });
        }
        while running.load(Relaxed) > 0 {
            std::thread::park_timeout(every);
            if running.load(Relaxed) > 0 {
                on_snapshot(&tree);
            }
        }
    });
    on_snapshot(&tree);
}

// ---------------------------------------------------------------- session

/// Parallel walks per session: enough to overlap disk waits, few enough to
/// leave cores for everything else.
const WORKERS: usize = 3;

/// What the view receives: the category rows, and the children of the row
/// the user opened. Kept small because it is sent several times a second.
#[derive(Serialize, Deserialize, Clone)]
pub struct Payload {
    pub root: View,
    pub focus: Option<View>,
    pub files: u64,
    pub unreadable: u64,
    pub running: bool,
    /// While the walk runs: the part of the disk not measured yet, which the
    /// tree holds in Unattributed. Reported apart so the window doesn't show
    /// it as System Data. Zero once the walk has ended.
    #[serde(default)]
    pub unmeasured: u64,
    /// Unix seconds.
    pub started: u64,
    pub finished: Option<u64>,
}

/// Levels kept below a folder whose insides are measured on demand.
const DEEPEN_LEVELS: usize = 3;

type Emit = dyn Fn(Payload) + Send + Sync;

/// What every thread of a session shares.
struct Core {
    tree: Arc<Tree>,
    shared: Arc<Shared>,
    /// Folder each job node was walked from, to find a node's path on disk.
    paths: HashMap<NodeId, PathBuf>,
    /// Where the Data volume is mounted (`/System/Volumes/Data` on macOS).
    data: PathBuf,
    home: PathBuf,
    focus: Mutex<Option<NodeId>>,
    finished: Mutex<Option<u64>>,
    started: u64,
    every: Duration,
    emit: Box<Emit>,
}

impl Core {
    fn payload(&self) -> Payload {
        let finished = *self.finished.lock().unwrap();
        let unmeasured = match (finished, self.tree.remainder_id()) {
            (None, Some(r)) => self.tree.snapshot(r, 0, 0).bytes,
            _ => 0,
        };
        Payload {
            unmeasured,
            root: self.tree.snapshot(Tree::ROOT, 1, 50),
            focus: self
                .focus
                .lock()
                .unwrap()
                .map(|id| self.tree.snapshot(id, 1, 200)),
            files: self.shared.files.load(Relaxed),
            unreadable: self.shared.unreadable.load(Relaxed),
            running: finished.is_none(),
            started: self.started,
            finished,
        }
    }

    fn emit(&self) {
        (self.emit)(self.payload());
    }
}

pub struct Session {
    core: Arc<Core>,
    /// The main walk, then one thread per folder opened past the kept depth.
    threads: Mutex<Vec<JoinHandle<()>>>,
    /// Each on-demand walk's own state: a fresh hard-link set, so files the
    /// main walk already counted aren't read as zero inside the folder.
    deepens: Mutex<Vec<Arc<Shared>>>,
}

impl Session {
    /// Plans the walk of the Data volume at `data` for the user at `home`,
    /// and starts it on a background thread. `emit` gets a payload every
    /// `every` while it runs, and a last one, not running, when it ends.
    pub fn start<F>(
        data: PathBuf,
        home: PathBuf,
        container: Option<Container>,
        every: Duration,
        emit: F,
    ) -> Session
    where
        F: Fn(Payload) + Send + Sync + 'static,
    {
        let name = container
            .as_ref()
            .and_then(|c| c.role("System"))
            .map_or("Disk".to_string(), |v| v.name.clone());
        let tree = Arc::new(Tree::new(&name));
        let jobs = categories::build(&tree, container.as_ref(), categories::plan(&data, &home));
        // Until the walk ends, Unattributed is mostly "not measured yet".
        let remainder = tree.remainder_id();
        if let Some(r) = remainder {
            tree.set_state(r, State::Measuring);
        }
        let core = Arc::new(Core {
            tree,
            shared: Arc::new(Shared::default()),
            paths: jobs.iter().map(|(p, id)| (*id, p.clone())).collect(),
            data,
            home,
            focus: Mutex::new(None),
            finished: Mutex::new(None),
            started: now(),
            every,
            emit: Box::new(emit),
        });
        let c = core.clone();
        let main = std::thread::spawn(move || {
            qos::lower();
            run(
                jobs,
                c.tree.clone(),
                c.shared.clone(),
                WORKERS,
                every,
                |_| c.emit(),
            );
            if let Some(r) = remainder {
                c.tree.set_state(r, State::Done);
            }
            *c.finished.lock().unwrap() = Some(now());
            c.emit();
        });
        Session {
            core,
            threads: Mutex::new(vec![main]),
            deepens: Mutex::new(vec![]),
        }
    }

    pub fn cancel(&self) {
        self.core.shared.cancel.store(true, Relaxed);
        for d in self.deepens.lock().unwrap().iter() {
            d.cancel.store(true, Relaxed);
        }
    }

    /// Whether the main walk is still running.
    pub fn running(&self) -> bool {
        self.core.finished.lock().unwrap().is_none()
    }

    /// Blocks until every walk of this session has ended.
    pub fn wait(&self) {
        loop {
            let Some(h) = self.threads.lock().unwrap().pop() else {
                break;
            };
            let _ = h.join();
        }
    }

    /// The row whose children travel with each payload; an id the tree
    /// doesn't have clears it. Opening a row past the kept depth measures
    /// its insides in the background.
    pub fn set_focus(&self, id: Option<NodeId>) {
        let id = id.filter(|i| self.core.tree.has(*i));
        *self.core.focus.lock().unwrap() = id;
        if let Some(id) = id {
            self.deepen(id);
        }
    }

    fn deepen(&self, id: NodeId) {
        let Some(path) = self.core.tree.path_from(id, &self.core.paths) else {
            return;
        };
        if !path.is_dir() || self.core.shared.cancel.load(Relaxed) {
            return;
        }
        let Some(staging) = self.core.tree.try_stage(id, DEEPEN_LEVELS) else {
            return;
        };
        let shared = Arc::new(Shared::default());
        self.deepens.lock().unwrap().push(shared.clone());
        let c = self.core.clone();
        let h = std::thread::spawn(move || {
            qos::lower();
            let every = c.every;
            run(
                vec![(path, staging)],
                c.tree.clone(),
                shared.clone(),
                1,
                every,
                |_| c.emit(),
            );
            if !shared.cancel.load(Relaxed) {
                c.tree.swap(id);
            }
            c.emit();
        });
        self.threads.lock().unwrap().push(h);
    }

    pub fn payload(&self) -> Payload {
        self.core.payload()
    }

    /// Applies fresh APFS figures to the rows that come from APFS and to the
    /// total, then tells the window. Cheap: nothing is walked.
    pub fn refresh_volumes(&self, container: &Container) {
        categories::refresh(&self.core.tree, container);
        self.core.emit();
    }

    /// For each path, the rows holding it from the root down (empty when the
    /// walk doesn't cover it). Paths may be written as the user sees them
    /// (`/Users/…`) or on the Data volume itself.
    pub fn locate(&self, paths: &[PathBuf]) -> Vec<Vec<NodeId>> {
        let c = &self.core;
        let mut chains = c.tree.locate_all(paths, &c.paths);
        // Paths the walk doesn't hold as written: try them on the Data volume.
        let missing: Vec<usize> = (0..paths.len()).filter(|i| chains[*i].is_empty()).collect();
        let on_data: Vec<PathBuf> = missing
            .iter()
            .map(|i| {
                c.data
                    .join(paths[*i].strip_prefix("/").unwrap_or(&paths[*i]))
            })
            .collect();
        for (i, chain) in missing
            .into_iter()
            .zip(c.tree.locate_all(&on_data, &c.paths))
        {
            chains[i] = chain;
        }
        chains
    }

    /// Every folder of at least `min` bytes that none of `cards` (the paths of
    /// every card, as the user sees them) covers. `None` until the walk has
    /// measured everything. `sizes` measures card paths deeper than the rows
    /// the walk kept.
    pub fn unexplained(
        &self,
        cards: &[PathBuf],
        min: u64,
        sizes: impl Fn(&[PathBuf]) -> HashMap<PathBuf, u64>,
    ) -> Option<Report> {
        let c = &self.core;
        if self.running() || c.shared.cancel.load(Relaxed) {
            return None;
        }
        let folders = Folders::new(c.tree.folders(), &c.paths);
        let device = std::fs::symlink_metadata(&c.data).map(|m| m.dev()).ok();
        let here: Vec<(&PathBuf, PathBuf)> = cards
            .iter()
            .filter_map(|p| Some((p, c.data.join(p.strip_prefix("/").ok()?))))
            .filter(|(_, at)| std::fs::symlink_metadata(at).is_ok_and(|m| Some(m.dev()) == device))
            .collect();
        let deeper: Vec<PathBuf> = here
            .iter()
            .filter(|(_, at)| !folders.knows(at))
            .map(|(p, _)| (*p).clone())
            .collect();
        let measured = sizes(&deeper);
        let covered = here
            .into_iter()
            .map(|(p, at)| (at, measured.get(p).map_or(0, |kb| kb * 1024)))
            .collect();
        Some(folders.report(&covered, &c.data, &c.home, min))
    }

    /// The result as kept for the next launch (see `last_state`): three
    /// levels, so the snapshot can stand in for most of the view until the
    /// new walk reaches each row. 30 rows a level keeps the file small.
    pub fn cached(&self) -> Payload {
        let mut p = self.payload();
        p.root = self.core.tree.snapshot(Tree::ROOT, 3, 30);
        p.focus = None;
        p
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The app's one walk. The app starts it at launch and the window asks for
/// it when it opens; both get the same walk, and only a finished one is
/// replaced. The lock is held while a new walk is planned, so two callers
/// racing can't start two.
#[derive(Default)]
pub struct Slot(Mutex<Option<Arc<Session>>>);

impl Slot {
    /// The running walk, or a new one from `start`.
    pub fn ensure(&self, start: impl FnOnce() -> Session) -> Arc<Session> {
        let mut slot = self.0.lock().unwrap();
        if let Some(s) = slot.as_ref().filter(|s| s.running()) {
            return s.clone();
        }
        let s = Arc::new(start());
        *slot = Some(s.clone());
        s
    }

    /// The current walk, running or finished.
    pub fn current(&self) -> Option<Arc<Session>> {
        self.0.lock().unwrap().clone()
    }
}
