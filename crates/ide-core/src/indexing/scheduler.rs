//! The indexing work queue (P4-004): priority classes, fairness and a
//! bound, with no clock or thread of its own.
//!
//! Work is a file (index or forget it) or a folder to reconcile (walk and
//! compare stamps). Each item sits in one priority class; asking for it
//! again with a higher class moves it up, never down. [`Scheduler::next`]
//! takes from the highest non-empty class, except that a class that has
//! waited through [`FAIRNESS_WINDOW`] picks of higher classes gets the
//! next one: every non-empty class is served at least once per window, so
//! nothing starves however busy the classes above it are.
//!
//! The queue is bounded ([`Scheduler::new`]). When it is full, file items
//! of the lowest class present are dropped and their folder is queued for
//! reconciliation instead, which finds them again from their stamps:
//! overload loses no work, it only coarsens it.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

/// Why a piece of work matters now, highest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// The document the person is editing.
    Active = 0,
    /// Documents on screen.
    Visible = 1,
    /// Files of the projects that are open.
    Project = 2,
    /// Dependencies of those projects.
    Dependency = 3,
    /// Work an interactive query is waiting for.
    Interactive = 4,
    /// Everything else.
    Background = 5,
}

impl Priority {
    pub const ALL: [Priority; 6] = [
        Priority::Active,
        Priority::Visible,
        Priority::Project,
        Priority::Dependency,
        Priority::Interactive,
        Priority::Background,
    ];

    fn index(self) -> usize {
        self as usize
    }

    /// Interactive classes run even while the person types (the governor
    /// holds back only the others).
    pub fn interactive(self) -> bool {
        matches!(self, Priority::Active | Priority::Visible)
    }
}

/// One piece of indexing work.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Work {
    /// Index the file (or forget it if it is gone).
    File(PathBuf),
    /// Walk the folder and queue what changed since the last checkpoint.
    /// `force` names indexers whose outputs under it are stale whatever
    /// the stamps say (a manifest or toolchain changed).
    Reconcile {
        folder: PathBuf,
        force: BTreeSet<String>,
    },
}

impl Work {
    fn key(&self) -> Key {
        match self {
            Work::File(p) => Key::File(p.clone()),
            Work::Reconcile { folder, .. } => Key::Folder(folder.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    File(PathBuf),
    Folder(PathBuf),
}

/// Picks of higher classes a waiting class tolerates before it is served.
pub const FAIRNESS_WINDOW: u32 = 8;

/// What the queue holds, for status and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueStats {
    pub queued: usize,
    pub per_class: [usize; 6],
    /// File items replaced by a folder reconciliation because the queue
    /// was full.
    pub coarsened: u64,
}

#[derive(Debug)]
pub struct Scheduler {
    classes: [VecDeque<Work>; 6],
    /// Where each queued item is (its class), so it is queued once.
    queued: HashMap<Key, Priority>,
    /// Picks of other classes since each class was last served while it
    /// had work.
    waited: [u32; 6],
    max_items: usize,
    coarsened: u64,
}

impl Scheduler {
    /// A queue holding at most `max_items` items (at least 2).
    pub fn new(max_items: usize) -> Self {
        Self {
            classes: Default::default(),
            queued: HashMap::new(),
            waited: [0; 6],
            max_items: max_items.max(2),
            coarsened: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.queued.is_empty()
    }

    pub fn len(&self) -> usize {
        self.queued.len()
    }

    pub fn stats(&self) -> QueueStats {
        let mut per_class = [0; 6];
        for (i, c) in self.classes.iter().enumerate() {
            per_class[i] = c.len();
        }
        QueueStats {
            queued: self.queued.len(),
            per_class,
            coarsened: self.coarsened,
        }
    }

    /// The paths of the first `most` items, in no promised order.
    pub fn first(&self, most: usize) -> Vec<PathBuf> {
        self.classes
            .iter()
            .flatten()
            .take(most)
            .map(|w| match w {
                Work::File(path) => path.clone(),
                Work::Reconcile { folder, .. } => folder.clone(),
            })
            .collect()
    }

    /// Queue `work` at `priority`. Already queued: moved up if `priority`
    /// is higher, and a reconciliation's forced indexers are merged.
    pub fn push(&mut self, work: Work, priority: Priority) {
        let key = work.key();
        if let Some(&at) = self.queued.get(&key) {
            let class = &mut self.classes[at.index()];
            let Some(pos) = class.iter().position(|w| w.key() == key) else {
                return;
            };
            if let (
                Work::Reconcile { force, .. },
                Work::Reconcile {
                    force: more_force, ..
                },
            ) = (&mut class[pos], &work)
            {
                force.extend(more_force.iter().cloned());
            }
            if priority < at {
                let item = class.remove(pos).expect("position is in range");
                self.classes[priority.index()].push_back(item);
                self.queued.insert(key, priority);
            }
            return;
        }
        if self.queued.len() >= self.max_items && !self.make_room(&work, priority) {
            return;
        }
        self.queued.insert(key, priority);
        self.classes[priority.index()].push_back(work);
    }

    /// Full: drop file items of the lowest class present (not above
    /// `priority`) and queue their folders for reconciliation instead.
    /// Returns whether `work` still fits.
    fn make_room(&mut self, work: &Work, priority: Priority) -> bool {
        for class in Priority::ALL.iter().rev() {
            if *class < priority {
                break;
            }
            let files: Vec<PathBuf> = self.classes[class.index()]
                .iter()
                .filter_map(|w| match w {
                    Work::File(p) => Some(p.clone()),
                    Work::Reconcile { .. } => None,
                })
                .collect();
            if files.is_empty() {
                continue;
            }
            let mut folders: BTreeMap<PathBuf, ()> = BTreeMap::new();
            for path in &files {
                self.queued.remove(&Key::File(path.clone()));
                folders.insert(parent(path), ());
            }
            self.classes[class.index()].retain(|w| !matches!(w, Work::File(_)));
            self.coarsened += files.len() as u64;
            for folder in folders.into_keys() {
                let key = Key::Folder(folder.clone());
                if self.queued.contains_key(&key) {
                    continue;
                }
                self.queued.insert(key, *class);
                self.classes[class.index()].push_back(Work::Reconcile {
                    folder,
                    force: BTreeSet::new(),
                });
            }
            if self.queued.len() < self.max_items {
                return true;
            }
        }
        // Nothing to coarsen: a file is folded into its folder's walk.
        if let Work::File(path) = work {
            let folder = parent(path);
            let key = Key::Folder(folder.clone());
            self.coarsened += 1;
            if !self.queued.contains_key(&key) && self.queued.len() < self.max_items + 1 {
                self.queued.insert(key, priority);
                self.classes[priority.index()].push_back(Work::Reconcile {
                    folder,
                    force: BTreeSet::new(),
                });
            }
        }
        false
    }

    /// The next item, among the classes `allowed` admits. Fair: a class
    /// with work that `allowed` admits and that has waited through
    /// [`FAIRNESS_WINDOW`] picks is served before higher classes.
    pub fn next(&mut self, allowed: impl Fn(Priority) -> bool) -> Option<(Work, Priority)> {
        let candidates: Vec<Priority> = Priority::ALL
            .into_iter()
            .filter(|p| allowed(*p) && !self.classes[p.index()].is_empty())
            .collect();
        let first = *candidates.first()?;
        let chosen = candidates
            .iter()
            .copied()
            .filter(|p| self.waited[p.index()] >= FAIRNESS_WINDOW)
            .max_by_key(|p| (self.waited[p.index()], std::cmp::Reverse(*p)))
            .unwrap_or(first);
        for p in &candidates {
            if *p == chosen {
                self.waited[p.index()] = 0;
            } else {
                self.waited[p.index()] = self.waited[p.index()].saturating_add(1);
            }
        }
        let work = self.classes[chosen.index()].pop_front()?;
        self.queued.remove(&work.key());
        Some((work, chosen))
    }

    /// Drop everything under `folder` (a root left the workspace, or its
    /// trust changed).
    pub fn remove_under(&mut self, folder: &Path) {
        for class in &mut self.classes {
            class.retain(|w| {
                let path = match w {
                    Work::File(p) => p,
                    Work::Reconcile { folder: f, .. } => f,
                };
                !path.starts_with(folder)
            });
        }
        self.queued.retain(|k, _| {
            let path = match k {
                Key::File(p) | Key::Folder(p) => p,
            };
            !path.starts_with(folder)
        });
    }

    /// Drop the waiting work for one file: it is gone, and nothing about
    /// it was recorded.
    pub fn forget_file(&mut self, path: &Path) {
        let Some(at) = self.queued.remove(&Key::File(path.to_path_buf())) else {
            return;
        };
        self.classes[at.index()].retain(|w| !matches!(w, Work::File(p) if p == path));
    }

    pub fn clear(&mut self) {
        for class in &mut self.classes {
            class.clear();
        }
        self.queued.clear();
        self.waited = [0; 6];
    }
}

fn parent(path: &Path) -> PathBuf {
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Work {
        Work::File(PathBuf::from("/w").join(name))
    }

    fn all(_: Priority) -> bool {
        true
    }

    #[test]
    fn higher_classes_go_first_and_an_item_is_queued_once() {
        let mut s = Scheduler::new(100);
        s.push(file("b.rs"), Priority::Background);
        s.push(file("a.rs"), Priority::Visible);
        s.push(file("b.rs"), Priority::Active);
        s.push(file("a.rs"), Priority::Background);
        assert_eq!(s.len(), 2);
        assert_eq!(s.next(all), Some((file("b.rs"), Priority::Active)));
        assert_eq!(s.next(all), Some((file("a.rs"), Priority::Visible)));
        assert_eq!(s.next(all), None);
    }

    #[test]
    fn a_file_that_went_is_forgotten_and_nothing_else() {
        let mut s = Scheduler::new(100);
        s.push(file("a.tmp"), Priority::Background);
        s.push(file("a.tmp.keep"), Priority::Background);
        let folder = Work::Reconcile {
            folder: PathBuf::from("/w/a.tmp"),
            force: BTreeSet::new(),
        };
        s.push(folder.clone(), Priority::Background);
        s.forget_file(Path::new("/w/a.tmp"));
        s.forget_file(Path::new("/w/other"));
        assert_eq!(s.len(), 2);
        assert_eq!(
            s.next(all),
            Some((file("a.tmp.keep"), Priority::Background))
        );
        assert_eq!(s.next(all), Some((folder, Priority::Background)));
        s.push(file("a.tmp"), Priority::Background);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn every_waiting_class_is_served_within_the_fairness_window() {
        let mut s = Scheduler::new(10_000);
        for i in 0..10 {
            s.push(file(&format!("bg{i}")), Priority::Background);
            s.push(file(&format!("dep{i}")), Priority::Dependency);
        }
        // The active class never runs dry.
        let mut served_at = Vec::new();
        for pick in 0..60u32 {
            s.push(file(&format!("active{pick}")), Priority::Active);
            let (_, p) = s.next(all).unwrap();
            if p != Priority::Active {
                served_at.push((pick, p));
            }
        }
        let bg: Vec<u32> = served_at
            .iter()
            .filter(|(_, p)| *p == Priority::Background)
            .map(|(i, _)| *i)
            .collect();
        let dep: Vec<u32> = served_at
            .iter()
            .filter(|(_, p)| *p == Priority::Dependency)
            .map(|(i, _)| *i)
            .collect();
        assert!(!bg.is_empty() && !dep.is_empty(), "{served_at:?}");
        for picks in [&bg, &dep] {
            let mut last = 0;
            for &at in picks.iter() {
                assert!(at - last <= FAIRNESS_WINDOW + 2, "{served_at:?}");
                last = at;
            }
        }
    }

    #[test]
    fn classes_not_allowed_wait_without_losing_their_place() {
        let mut s = Scheduler::new(100);
        s.push(file("bg"), Priority::Background);
        s.push(file("active"), Priority::Active);
        let typing = |p: Priority| p.interactive();
        assert_eq!(s.next(typing), Some((file("active"), Priority::Active)));
        assert_eq!(s.next(typing), None);
        assert_eq!(s.next(all), Some((file("bg"), Priority::Background)));
    }

    #[test]
    fn a_full_queue_coarsens_files_into_their_folders_and_loses_nothing() {
        let mut s = Scheduler::new(4);
        for name in ["d1/a", "d1/b", "d2/c", "d2/d"] {
            s.push(file(name), Priority::Background);
        }
        s.push(file("x"), Priority::Active);
        let mut got = Vec::new();
        while let Some((w, p)) = s.next(all) {
            got.push((w, p));
        }
        assert!(got.contains(&(file("x"), Priority::Active)));
        for folder in ["d1", "d2"] {
            assert!(
                got.iter().any(|(w, _)| matches!(w, Work::Reconcile { folder: f, .. } if f == &PathBuf::from("/w").join(folder))),
                "{got:?}"
            );
        }
        assert_eq!(s.stats().coarsened, 4);
    }

    #[test]
    fn reconciliations_merge_their_forced_indexers() {
        let mut s = Scheduler::new(10);
        let folder = PathBuf::from("/w/p");
        let force = |n: &str| Work::Reconcile {
            folder: folder.clone(),
            force: [n.to_string()].into(),
        };
        s.push(force("text"), Priority::Background);
        s.push(force("symbols"), Priority::Project);
        let (w, p) = s.next(all).unwrap();
        assert_eq!(p, Priority::Project);
        assert_eq!(
            w,
            Work::Reconcile {
                folder,
                force: ["symbols".to_string(), "text".to_string()].into()
            }
        );
    }

    #[test]
    fn removing_a_root_drops_its_work_only() {
        let mut s = Scheduler::new(10);
        s.push(Work::File("/a/x".into()), Priority::Background);
        s.push(Work::File("/b/y".into()), Priority::Background);
        s.push(
            Work::Reconcile {
                folder: "/a".into(),
                force: BTreeSet::new(),
            },
            Priority::Project,
        );
        s.remove_under(Path::new("/a"));
        assert_eq!(s.len(), 1);
        assert_eq!(
            s.next(all),
            Some((Work::File("/b/y".into()), Priority::Background))
        );
    }
}
