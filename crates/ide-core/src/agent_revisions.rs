//! What an agent run's context was built from, and whether it still holds
//! (AW-012 correction 2, owner decision 2026-12-24).
//!
//! Each run keeps a bounded revision vector next to its tools: the open
//! folders' permission epochs (the run record), the files it read (the
//! editor's revision for an open document, unsaved edits included, and
//! the content identity on disk), the repository head and the version
//! control state of those files, the project model generation, and the
//! evidence it consumed (diagnostics, task and test results, the
//! debugger, project facts) with what that evidence depended on.
//!
//! Nothing polls. Open documents are compared by revision, repositories
//! and projects by what the core already holds, and changes on disk to a
//! closed file arrive through file watching ([`Ide::agents_disk_changed`]),
//! which marks the entries. Staleness is computed when asked: by the
//! Agents window when the core marks a change, and before a state-changing
//! operation of the run, which is refused while its context is stale.
//! Proposals keep their own per-file checks; nothing is rebased, merged or
//! overwritten.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use ide_contracts::wire::FileVersion;

use super::Ide;

/// Files a vector remembers; later reads past it are counted, not kept.
pub const MAX_FILES: usize = 256;
/// Repositories a vector remembers.
pub const MAX_REPOSITORIES: usize = 16;
/// Evidence a vector remembers (the oldest dropped).
pub const MAX_EVIDENCE: usize = 64;
/// Open documents one evidence entry remembers.
pub const MAX_EVIDENCE_DOCUMENTS: usize = 64;
/// Names a staleness report lists per kind.
pub const MAX_SHOWN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    /// The editor's revision, when it was open.
    document: Option<u64>,
    /// It had unsaved changes when read.
    dirty: bool,
    /// The content on disk when read.
    disk: Option<FileVersion>,
    /// File watching reported a change since.
    disk_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RepoStamp {
    /// The revision label and identity (contract 1.2) when read.
    revision: (Option<String>, Option<String>),
    /// The version control state of the files read in it.
    files: BTreeMap<PathBuf, Option<String>>,
}

/// A kind of evidence a run consumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceKind {
    Diagnostics,
    TaskResults,
    Debugger,
    Project,
}

impl EvidenceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Diagnostics => "diagnostics",
            Self::TaskResults => "task and test results",
            Self::Debugger => "debugger state",
            Self::Project => "project facts",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct EvidenceStamp {
    kind: EvidenceKind,
    /// The one file it is about, or the whole workspace.
    file: Option<PathBuf>,
    /// Open documents and their revisions when consumed.
    documents: Vec<(PathBuf, u64)>,
    /// Disk changes noted before it was consumed.
    disk_events: u64,
    /// The debugger stop, or the project model generation, it was read at.
    generation: Option<u64>,
}

/// One run's revision vector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevisionVector {
    files: BTreeMap<PathBuf, FileStamp>,
    repositories: BTreeMap<PathBuf, RepoStamp>,
    project: Option<u64>,
    evidence: VecDeque<EvidenceStamp>,
    /// Disk changes noted under the folders it read.
    disk_events: u64,
    /// File watching lost events: everything read may have changed.
    rescanned: bool,
    /// Reads and evidence past the bounds.
    dropped: u64,
}

impl RevisionVector {
    pub fn files(&self) -> usize {
        self.files.len()
    }

    pub fn evidence(&self) -> usize {
        self.evidence.len()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// File watching reported these paths changed.
    /// Returns whether anything was marked.
    pub(crate) fn note_disk_changes(&mut self, paths: &[PathBuf], rescan: bool) -> bool {
        if rescan {
            if self.files.is_empty() && self.evidence.is_empty() {
                return false;
            }
            self.rescanned = true;
            self.disk_events += 1;
            return true;
        }
        let mut marked = false;
        for path in paths {
            // The file itself, or a folder event over files it read
            // (children sort right after their folder).
            let mut hit = false;
            for (file, stamp) in self.files.range_mut(path.clone()..) {
                if !file.starts_with(path) {
                    break;
                }
                stamp.disk_changed = true;
                hit = true;
            }
            if hit {
                self.disk_events += 1;
                marked = true;
            }
        }
        marked
    }
}

/// What changed under a run since it read it. Empty when its context
/// still holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Staleness {
    /// Open folders closed or whose permissions changed.
    pub folders: Vec<PathBuf>,
    /// Files changed since read (edited, saved, changed on disk).
    pub files: Vec<PathBuf>,
    /// Repositories whose head or state of the files read changed.
    pub repositories: Vec<PathBuf>,
    /// The project model changed.
    pub project: bool,
    /// Evidence that predates a change it depends on.
    pub evidence: Vec<String>,
    /// File watching lost events: changes may be missing from the list.
    pub uncertain: bool,
    /// Names left out past [`MAX_SHOWN`].
    pub more: usize,
}

impl Staleness {
    /// What the run read itself changed (files, repositories, folders or
    /// the project model): a state-changing step waits for a fresh read.
    /// Out-of-date evidence alone does not block, so a run can refresh it
    /// (run the tests again).
    pub fn blocks_changes(&self) -> bool {
        !self.folders.is_empty()
            || !self.files.is_empty()
            || !self.repositories.is_empty()
            || self.project
    }

    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
            && self.files.is_empty()
            && self.repositories.is_empty()
            && !self.project
            && self.evidence.is_empty()
            && !self.uncertain
    }

    /// One line for people: what changed.
    pub fn summary(&self) -> String {
        let names = |paths: &[PathBuf]| {
            paths
                .iter()
                .map(|p| {
                    p.file_name().map_or_else(
                        || p.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut parts = Vec::new();
        if !self.folders.is_empty() {
            parts.push(format!("folders changed: {}", names(&self.folders)));
        }
        if !self.files.is_empty() {
            parts.push(format!("files changed since read: {}", names(&self.files)));
        }
        if !self.repositories.is_empty() {
            parts.push(format!(
                "repositories changed: {}",
                names(&self.repositories)
            ));
        }
        if self.project {
            parts.push("the project model changed".into());
        }
        if !self.evidence.is_empty() {
            parts.push(format!("out of date: {}", self.evidence.join(", ")));
        }
        if self.uncertain {
            parts.push("file watching missed changes".into());
        }
        if self.more > 0 {
            parts.push(format!("{} more", self.more));
        }
        parts.join("; ")
    }
}

fn push_bounded(list: &mut Vec<PathBuf>, more: &mut usize, path: &Path) {
    if list.iter().any(|p| p == path) {
        return;
    }
    if list.len() < MAX_SHOWN {
        list.push(path.to_path_buf());
    } else {
        *more += 1;
    }
}

impl Ide {
    fn open_document_at(&self, path: &Path) -> Option<&crate::documents::OpenDocument> {
        self.editor_documents().find(|d| d.path == path)
    }

    /// The run read `path` (canonical, inside an open folder): remember
    /// its revision, content identity and repository state.
    pub(crate) fn agent_note_file(&self, vector: &mut RevisionVector, path: &Path) {
        let document = self.open_document_at(path);
        let stamp = FileStamp {
            document: document.map(|d| d.revision().0),
            dirty: document.is_some_and(|d| d.is_dirty()),
            disk: crate::proposals::file_version(path),
            disk_changed: false,
        };
        if vector.files.len() >= MAX_FILES && !vector.files.contains_key(path) {
            vector.dropped += 1;
        } else {
            vector.files.insert(path.to_path_buf(), stamp);
        }
        if let Some(repo) = self.vcs_owner(path) {
            if vector.repositories.len() >= MAX_REPOSITORIES
                && !vector.repositories.contains_key(&repo.root)
            {
                vector.dropped += 1;
            } else {
                let state = self
                    .vcs_path_status(path)
                    .map(|s| format!("{:?}", s.change));
                let entry = vector
                    .repositories
                    .entry(repo.root.clone())
                    .or_insert_with(|| RepoStamp {
                        revision: (None, None),
                        files: BTreeMap::new(),
                    });
                // Read again at this head: earlier files keep their own
                // stamps.
                entry.revision = (repo.revision.clone(), repo.head.clone());
                if entry.files.len() < MAX_FILES {
                    entry.files.insert(path.to_path_buf(), state);
                }
            }
        }
        if vector.project.is_none() {
            vector.project = Some(self.project_model().generation);
        }
    }

    /// The run consumed evidence of `kind`, about `file` or the whole
    /// workspace; `generation` is the debugger stop it was read at.
    pub(crate) fn agent_note_evidence(
        &self,
        vector: &mut RevisionVector,
        kind: EvidenceKind,
        file: Option<&Path>,
        generation: Option<u64>,
    ) {
        // Project facts depend on the project model only.
        let documents = self
            .documents
            .values()
            .filter(|_| kind != EvidenceKind::Project)
            .filter(|d| file.is_none_or(|f| d.path == f))
            .take(MAX_EVIDENCE_DOCUMENTS)
            .map(|d| (d.path.clone(), d.revision().0))
            .collect();
        let generation = match kind {
            EvidenceKind::Project => Some(self.project_model().generation),
            _ => generation,
        };
        // Consumed again: the newer reading replaces the older.
        vector
            .evidence
            .retain(|e| !(e.kind == kind && e.file.as_deref() == file));
        if kind == EvidenceKind::Project {
            vector.project = generation;
        }
        if vector.evidence.len() >= MAX_EVIDENCE {
            vector.evidence.pop_front();
            vector.dropped += 1;
        }
        vector.evidence.push_back(EvidenceStamp {
            kind,
            file: file.map(Path::to_path_buf),
            documents,
            disk_events: vector.disk_events,
            generation,
        });
        if vector.project.is_none() {
            vector.project = Some(self.project_model().generation);
        }
    }

    /// What changed since run `vector` read it, given the folders (and
    /// epochs) the run started with. Reads no file.
    pub fn agent_staleness(
        &self,
        folders: &[(PathBuf, u64)],
        vector: &RevisionVector,
    ) -> Staleness {
        let mut out = Staleness::default();
        for (path, epoch) in folders {
            let current = self.roots().iter().find(|r| r.root() == path.as_path());
            if current.is_none_or(|r| r.epoch() != *epoch) {
                push_bounded(&mut out.folders, &mut out.more, path);
            }
        }
        let file_changed = |path: &Path, stamp: &FileStamp| -> bool {
            match (self.open_document_at(path), stamp.document) {
                (Some(doc), Some(revision)) => doc.revision().0 != revision,
                // Opened since: unsaved edits, or a change on disk.
                (Some(doc), None) => doc.is_dirty() || stamp.disk_changed,
                // Closed since: unsaved edits it read were saved or
                // dropped, or the file changed on disk.
                (None, Some(_)) => stamp.dirty || stamp.disk_changed,
                (None, None) => stamp.disk_changed,
            }
        };
        for (path, stamp) in &vector.files {
            if file_changed(path, stamp) {
                push_bounded(&mut out.files, &mut out.more, path);
            }
        }
        for (root, stamp) in &vector.repositories {
            let Some(repo) = self.vcs_owner(root).filter(|r| r.root == *root) else {
                push_bounded(&mut out.repositories, &mut out.more, root);
                continue;
            };
            let moved = (repo.revision.clone(), repo.head.clone()) != stamp.revision
                || stamp.files.iter().any(|(path, state)| {
                    self.vcs_path_status(path)
                        .map(|s| format!("{:?}", s.change))
                        != *state
                });
            if moved {
                push_bounded(&mut out.repositories, &mut out.more, root);
            }
        }
        let generation = self.project_model().generation;
        out.project = vector.project.is_some_and(|g| g != generation);
        let debugger = vector
            .evidence
            .iter()
            .any(|e| e.kind == EvidenceKind::Debugger)
            .then(|| crate::ai_session::AiSession::debugger_revision(self))
            .flatten();
        for e in &vector.evidence {
            let docs_moved = e.documents.iter().any(|(path, revision)| {
                self.open_document_at(path)
                    .is_none_or(|d| d.revision().0 != *revision)
            });
            let disk_moved = match (&e.file, e.kind) {
                (_, EvidenceKind::Project) => false,
                (Some(file), _) => vector.files.get(file).is_some_and(|s| s.disk_changed),
                (None, _) => vector.disk_events > e.disk_events,
            };
            let source_moved = match e.kind {
                EvidenceKind::Project => e.generation.is_some_and(|g| g != generation),
                EvidenceKind::Debugger => e.generation != debugger,
                _ => false,
            };
            if docs_moved || disk_moved || source_moved {
                let label = match &e.file {
                    Some(f) => format!(
                        "{} of {}",
                        e.kind.label(),
                        f.file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    ),
                    None => e.kind.label().to_owned(),
                };
                if !out.evidence.contains(&label) {
                    if out.evidence.len() < MAX_SHOWN {
                        out.evidence.push(label);
                    } else {
                        out.more += 1;
                    }
                }
            }
        }
        out.uncertain = vector.rescanned;
        out
    }

    /// Tests: run `run` read `path` (as its read tool records it).
    #[cfg(feature = "testing")]
    pub fn agent_note_read_for_test(&mut self, run: ide_ai::run::RunId, path: &Path) {
        let Some(mut ai) = self.ai.take() else {
            return;
        };
        if let Some(slot) = ai.agent_slot_mut(run) {
            self.agent_note_file(slot.agent.tools.revisions_mut(), path);
        }
        self.ai = Some(ai);
    }

    /// Tests: run `run` consumed evidence of `kind`.
    #[cfg(feature = "testing")]
    pub fn agent_note_evidence_for_test(
        &mut self,
        run: ide_ai::run::RunId,
        kind: EvidenceKind,
        file: Option<&Path>,
    ) {
        let Some(mut ai) = self.ai.take() else {
            return;
        };
        if let Some(slot) = ai.agent_slot_mut(run) {
            self.agent_note_evidence(slot.agent.tools.revisions_mut(), kind, file, None);
        }
        self.ai = Some(ai);
    }

    /// File watching reported changes: mark them in every live run's
    /// vector (bounded lookups; no file is read).
    pub(crate) fn agents_disk_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        let Some(ai) = self.ai.as_deref_mut() else {
            return;
        };
        let mut any = false;
        for slot in ai.agent_slots_mut() {
            if slot.live() {
                any |= slot
                    .agent
                    .tools
                    .revisions_mut()
                    .note_disk_changes(paths, rescan);
            }
        }
        if any {
            self.mark(crate::invalidations::Invalidation::Ai);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vector_with(paths: &[&str]) -> RevisionVector {
        let mut v = RevisionVector::default();
        for p in paths {
            v.files.insert(
                PathBuf::from(p),
                FileStamp {
                    document: None,
                    dirty: false,
                    disk: None,
                    disk_changed: false,
                },
            );
        }
        v
    }

    #[test]
    fn disk_events_mark_files_and_folders_and_a_rescan_marks_everything_uncertain() {
        let mut v = vector_with(&["/w/a/x.rs", "/w/a/y.rs", "/w/ab/z.rs", "/w/b/q.rs"]);
        assert!(
            !v.note_disk_changes(&[PathBuf::from("/w/c.rs")], false),
            "unrelated"
        );
        assert!(
            v.note_disk_changes(&[PathBuf::from("/w/a")], false),
            "a folder event"
        );
        let changed: Vec<&str> = v
            .files
            .iter()
            .filter(|(_, s)| s.disk_changed)
            .map(|(p, _)| p.to_str().unwrap())
            .collect();
        assert_eq!(changed, ["/w/a/x.rs", "/w/a/y.rs"], "not the sibling /w/ab");
        assert_eq!(v.disk_events, 1);
        assert!(v.note_disk_changes(&[PathBuf::from("/w/b/q.rs")], false));
        assert!(v.note_disk_changes(&[], true));
        assert!(v.rescanned);
        assert!(
            !RevisionVector::default().note_disk_changes(&[], true),
            "nothing read"
        );
    }
}
