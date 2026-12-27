//! Files of the workspace that describe resources of a service (DS-011):
//! a kind declares their names, and this looks for them.
//!
//! Only folders that may run programs are looked at, because what such a
//! file says is carried out. The search is a bounded look at names, off
//! the owner thread, while a Services view is shown. The host never reads
//! what is in a file: it hands a provider the paths, each checked to be
//! inside its folder with links followed ([`ServiceFiles`]). When a folder
//! may no longer run programs, its files are gone at once and every call
//! that used one is cancelled.
//!
//! What a person chose for a file (other files, profiles) is theirs: it is
//! kept in `service-files.toml` in the configuration folder and never in
//! the workspace.

use std::path::{Path, PathBuf};

use ide_contracts::runtime::CancelToken;
use ide_contracts::services::{OpenedFile, ServiceFile, ServiceFiles};
use ide_contracts::{RunFieldKind, ServiceFileKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::*;

/// Files listed of one kind of a service.
pub const MAX_SERVICE_FILES: usize = 32;
/// Folders below a workspace folder that are looked into.
const MAX_DEPTH: usize = 3;
/// Names looked at in one search, over every folder.
const MAX_LOOKED: usize = 20_000;
/// The choices file is never read past this, and holds this many.
const MAX_FILE: usize = 512 * 1024;
const MAX_CHOSEN: usize = 256;
const FILE_VERSION: u32 = 1;

/// What a person chose for one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Chosen {
    path: PathBuf,
    service: String,
    kind: String,
    settings: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ChosenFile {
    version: u32,
    #[serde(default)]
    files: Vec<Chosen>,
}

/// One file that was found.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    file: ServiceFile,
    path: PathBuf,
    /// The workspace folder it is in.
    root: PathBuf,
    settings: BTreeMap<String, String>,
}

type FoundFiles = BTreeMap<String, Arc<[Found]>>;

struct Search {
    answer: Receiver<(FoundFiles, Option<String>)>,
    cancel: CancelToken,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// The files of every service.
#[derive(Default)]
pub(super) struct Files {
    /// Where the choices are kept.
    path: PathBuf,
    /// By service.
    found: FoundFiles,
    search: Option<Search>,
    /// Something changed since the last search began.
    due: bool,
    /// Why the choices cannot be read; then they are never written.
    problem: Option<String>,
}

/// A file for the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceFileView {
    pub file: ServiceFile,
    pub path: PathBuf,
    pub kind: ServiceFileKind,
    /// What the person chose.
    pub settings: BTreeMap<String, String>,
}

fn id_of(service: &str, kind: &str, path: &Path) -> String {
    let mut hash = Sha256::new();
    for part in [
        service.as_bytes(),
        kind.as_bytes(),
        path.as_os_str().as_encoded_bytes(),
    ] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.finalize()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn read_chosen(path: &Path) -> Result<Vec<Chosen>, String> {
    let bad = |why: String| format!("{} cannot be used: {why}", path.display());
    let bytes = match crate::fsio::read_bounded(path, MAX_FILE) {
        Ok((bytes, _)) => bytes,
        Err(crate::fsio::ReadError::NotFound) => return Ok(Vec::new()),
        Err(err) => return Err(bad(err.to_string())),
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| bad("it is not text".into()))?;
    let mut file: ChosenFile = toml::from_str(text).map_err(|e| bad(e.message().to_owned()))?;
    if file.version > FILE_VERSION {
        return Err(bad("a newer Sorite wrote it".into()));
    }
    file.files.truncate(MAX_CHOSEN);
    Ok(file.files)
}

/// What a search is for: a service and the files it declares.
type Wanted = Vec<(String, Vec<ServiceFileKind>)>;

/// Look at the names in `roots`, nearest first.
fn search(
    roots: &[PathBuf],
    wanted: &Wanted,
    skipped: &BTreeSet<String>,
    chosen: &[Chosen],
    cancel: &CancelToken,
) -> FoundFiles {
    let mut found: BTreeMap<String, Vec<Found>> = BTreeMap::new();
    let mut looked = 0;
    let mut folders: VecDeque<(PathBuf, &PathBuf, usize)> =
        roots.iter().map(|r| (r.clone(), r, 0)).collect();
    while let Some((folder, root, depth)) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        let mut names = BTreeSet::new();
        let mut below = Vec::new();
        for entry in entries.flatten() {
            looked += 1;
            if looked > MAX_LOOKED || cancel.is_cancelled() {
                break;
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            // A link to a folder is not followed: it may lead anywhere.
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < MAX_DEPTH && !name.starts_with('.') && !skipped.contains(&name) {
                    below.push(folder.join(&name));
                }
            } else {
                names.insert(name);
            }
        }
        below.sort();
        folders.extend(below.into_iter().map(|f| (f, root, depth + 1)));
        for (service, kinds) in wanted {
            let all = found.entry(service.clone()).or_default();
            for kind in kinds {
                let first = kind.names.iter().find(|n| names.contains(*n));
                let every = names
                    .iter()
                    .filter(|n| Some(*n) != first && kind.takes_every(n));
                let room = MAX_SERVICE_FILES
                    .saturating_sub(all.iter().filter(|f| f.file.kind == kind.id).count());
                for name in first.into_iter().chain(every).take(room) {
                    let path = folder.join(name);
                    let inside = path.strip_prefix(root).unwrap_or(&path);
                    let label = if roots.len() > 1 {
                        Path::new(root.file_name().unwrap_or_default()).join(inside)
                    } else {
                        inside.to_path_buf()
                    };
                    all.push(Found {
                        file: ServiceFile {
                            id: id_of(service, &kind.id, &path),
                            kind: kind.id.clone(),
                            label: service_line(&label.display().to_string()),
                        },
                        settings: chosen
                            .iter()
                            .find(|c| c.path == path && c.service == *service && c.kind == kind.id)
                            .map(|c| c.settings.clone())
                            .unwrap_or_default(),
                        path,
                        root: root.clone(),
                    });
                }
            }
        }
        if looked > MAX_LOOKED || cancel.is_cancelled() {
            break;
        }
    }
    found.into_iter().map(|(s, f)| (s, f.into())).collect()
}

/// The same, when it is a file.
fn file_inside(root: &Path, path: &Path) -> Result<PathBuf, ContractError> {
    let real = inside(root, path)?;
    if !real.is_file() {
        return Err(ContractError::Unavailable {
            reason: format!("{} is not a file", path.display()),
        });
    }
    Ok(real)
}

/// `path` with links followed, when it is inside `root`.
fn inside(root: &Path, path: &Path) -> Result<PathBuf, ContractError> {
    let unavailable = |why: &str| ContractError::Unavailable {
        reason: format!("{} {why}", path.display()),
    };
    let root = crate::workspace::canonicalize(root).map_err(|_| unavailable("is not there"))?;
    let real = crate::workspace::canonicalize(path).map_err(|_| unavailable("is not there"))?;
    if !real.starts_with(&root) {
        return Err(unavailable("leads out of its folder"));
    }
    Ok(real)
}

/// Check a file and everything the person wants read with it. On a worker.
fn open(found: &Found, kind: &ServiceFileKind) -> Result<OpenedFile, ContractError> {
    if let Some(problem) = kind.check(&found.settings).into_iter().next() {
        return Err(ContractError::Unavailable { reason: problem });
    }
    let path = file_inside(&found.root, &found.path)?;
    let folder = found.path.parent().unwrap_or(&found.root);
    let mut opened = OpenedFile {
        path,
        ..OpenedFile::default()
    };
    for (id, value) in &found.settings {
        if value.trim().is_empty() {
            continue;
        }
        let what = kind.field(id).map(|f| f.kind);
        if what == Some(RunFieldKind::Path) {
            // From the top of the workspace folder, as in a run.
            let path = inside(&found.root, &found.root.join(value.trim()))?;
            opened.files.insert(id.clone(), vec![path]);
        } else if what == Some(RunFieldKind::Files) {
            let files = value
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(|l| file_inside(&found.root, &folder.join(l)))
                .collect::<Result<Vec<_>, _>>()?;
            if Some(id) == kind.with_field.as_ref() {
                opened.with = files;
            } else {
                opened.files.insert(id.clone(), files);
            }
        } else {
            opened.settings.insert(id.clone(), value.trim().to_owned());
        }
    }
    if opened.with.is_empty()
        && let Some(beside) = kind
            .with
            .iter()
            .map(|n| folder.join(n))
            .find(|p| p.symlink_metadata().is_ok())
    {
        opened.with = vec![file_inside(&found.root, &beside)?];
    }
    Ok(opened)
}

impl Files {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }

    /// What a call of `kind` may use.
    pub fn of(&self, kind: &Arc<ServiceKindDescriptor>) -> ServiceFiles {
        let Some(found) = self.found.get(kind.id.as_str()).filter(|f| !f.is_empty()) else {
            return ServiceFiles::default();
        };
        let list: Arc<[ServiceFile]> = found.iter().map(|f| f.file.clone()).collect();
        let (found, kind) = (Arc::clone(found), Arc::clone(kind));
        ServiceFiles::new(list, move |id| {
            let of = found
                .iter()
                .find(|f| f.file.id == id)
                .ok_or(ContractError::Stale)?;
            open(
                of,
                kind.file_kind(&of.file.kind)
                    .ok_or(ContractError::Unsupported)?,
            )
        })
    }

    /// Another set of names, choices or folders: look again.
    pub fn look_again(&mut self) {
        self.due = true;
    }
}

impl ServicesState {
    /// The services in use that declare files.
    fn files_wanted(&self) -> Wanted {
        self.kinds
            .iter()
            .filter(|(id, k)| {
                k.off.is_none()
                    && !k.descriptor.files.is_empty()
                    && self.connections.values().any(|c| c.kind == **id)
            })
            .map(|(id, k)| (id.clone(), k.descriptor.files.clone()))
            .collect()
    }

    /// Drop the files of folders that may no longer run programs, with
    /// every call that used one, and look again.
    pub(super) fn files_follow_permission(&mut self, cx: &mut Cx<'_>) {
        self.files.due = true;
        let roots: Vec<PathBuf> = cx
            .root_paths()
            .into_iter()
            .filter(|r| cx.may_execute(r))
            .collect();
        let mut gone: Vec<String> = Vec::new();
        for found in self.files.found.values_mut() {
            if found.iter().all(|f| roots.contains(&f.root)) {
                continue;
            }
            let (kept, lost): (Vec<_>, Vec<_>) =
                found.iter().cloned().partition(|f| roots.contains(&f.root));
            gone.extend(lost.into_iter().map(|f| f.file.id));
            *found = kept.into();
        }
        if gone.is_empty() {
            return;
        }
        let used: Vec<u64> = self
            .running
            .iter()
            .filter(|(_, r)| gone.iter().any(|id| r.files.used(id)))
            .map(|(t, _)| *t)
            .collect();
        for ticket in used {
            let r = self.running.get_mut(&ticket).expect("listed above");
            let (id, operation) = (r.connection, r.operation);
            r.cancel.cancel();
            if operation {
                // It says itself how far it came.
                let op = self
                    .connections
                    .get_mut(&id)
                    .and_then(|c| c.operations.iter_mut().find(|o| o.ticket == ticket));
                if let Some(op) = op.filter(|o| o.view.state.is_live()) {
                    op.view.state = OperationState::Cancelling;
                }
            } else if let (Some(what), Some(epoch)) = (
                self.running.get_mut(&ticket).and_then(|r| r.what.take()),
                self.connections.get(&id).map(|c| c.epoch),
            ) {
                let refused = ContractError::Denied {
                    reason: "its folder may no longer run programs".into(),
                    needs: None,
                };
                self.take(cx, id, epoch, ticket, with_error(what, refused));
            }
        }
        self.files_changed(cx);
    }

    /// What the lists of services with files say may be another thing now.
    fn files_changed(&mut self, cx: &mut Cx<'_>) {
        let ids: Vec<_> = self
            .connections
            .iter()
            .filter(|(_, c)| {
                self.kinds
                    .get(&c.kind)
                    .is_some_and(|k| !k.descriptor.files.is_empty())
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(c) = self.connections.get_mut(&id) {
                c.all_stale();
            }
            Self::changed(cx, id, Vec::new());
        }
    }

    /// Take the end of a search, and start the next when one is due.
    fn files_tick(&mut self, cx: &mut Cx<'_>, skipped: &BTreeSet<String>) {
        if let Some(search) = &self.files.search {
            match search.answer.try_recv() {
                Ok((found, problem)) => {
                    self.files.search = None;
                    self.files.problem = problem;
                    // The folders it looked at may have lost their
                    // permission since; then it is due again.
                    if !self.files.due && self.files.found != found {
                        self.files.found = found;
                        self.files_changed(cx);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.files.search = None,
            }
        }
        if !self.files.due || !(self.shown || self.runs.active()) {
            return;
        }
        self.files.due = false;
        let wanted = self.files_wanted();
        if wanted.is_empty() {
            if !self.files.found.is_empty() {
                self.files.found.clear();
                self.files_changed(cx);
            }
            return;
        }
        let roots: Vec<PathBuf> = cx
            .root_paths()
            .into_iter()
            .filter(|r| cx.may_execute(r))
            .collect();
        let (tx, answer) = channel();
        let cancel = CancelToken::new();
        let (path, skipped) = (self.files.path.clone(), skipped.clone());
        let (stop, waker) = (cancel.clone(), Arc::clone(cx.waker));
        let job = Box::new(move || {
            let (chosen, problem) = match read_chosen(&path) {
                Ok(chosen) => (chosen, None),
                Err(why) => (Vec::new(), Some(why)),
            };
            let _ = tx.send((search(&roots, &wanted, &skipped, &chosen, &stop), problem));
            waker();
        });
        match self.workers.run(job) {
            Ok(()) => self.files.search = Some(Search { answer, cancel }),
            Err(err) => log::warn!("the files of services were not looked for: {err}"),
        }
    }
}

impl Ide {
    pub(super) fn services_files_tick(&mut self) {
        let files = &self.service_connections.files;
        if files.search.is_none() && !files.due {
            return;
        }
        let skipped = self.exclusions.excluded_names().clone();
        self.with_services(|state, cx| state.files_tick(cx, &skipped));
    }

    /// Files changed on disk. A change of one that is read with another is
    /// a change of both, so every change in their folders counts.
    pub(crate) fn services_paths_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        let state = &self.service_connections;
        let named = |name: &std::ffi::OsStr| {
            state.kinds.values().any(|k| {
                k.descriptor.files.iter().any(|f| {
                    let mut names = f.names.iter().chain(&f.with);
                    names.any(|n| name == std::ffi::OsStr::new(n))
                        || name.to_str().is_some_and(|n| f.takes_every(n))
                })
            })
        };
        let beside = |path: &Path| {
            state.files.found.values().any(|all| {
                all.iter().any(|f| {
                    f.path.parent().is_some_and(|folder| {
                        path.parent() == Some(folder)
                            || f.settings
                                .values()
                                .flat_map(|v| v.lines())
                                .any(|l| folder.join(l.trim()) == path)
                    })
                })
            })
        };
        let look = rescan || paths.iter().any(|p| p.file_name().is_some_and(named));
        let read = paths.iter().any(|p| beside(p));
        if !look && !read {
            return;
        }
        self.with_services(|state, cx| {
            state.files.due |= look;
            if read {
                state.files_changed(cx);
            }
        });
    }

    /// The folders of the files that were found, while Services is shown.
    pub(crate) fn services_watch_folders(&self) -> Vec<PathBuf> {
        let state = &self.service_connections;
        if !state.shown {
            return Vec::new();
        }
        let mut folders: Vec<PathBuf> = state
            .files
            .found
            .values()
            .flat_map(|f| f.iter())
            .filter_map(|f| f.path.parent().map(Path::to_path_buf))
            .collect();
        folders.sort();
        folders.dedup();
        folders
    }

    /// The files of a service that were found.
    pub fn service_files(&self, service: &str) -> Vec<ServiceFileView> {
        let state = &self.service_connections;
        let Some(kind) = state.descriptor(service) else {
            return Vec::new();
        };
        let found = state.files.found.get(service);
        found
            .into_iter()
            .flat_map(|f| f.iter())
            .filter_map(|f| {
                Some(ServiceFileView {
                    file: f.file.clone(),
                    path: f.path.clone(),
                    kind: kind.file_kind(&f.file.kind)?.clone(),
                    settings: f.settings.clone(),
                })
            })
            .collect()
    }

    /// Whether files of a service may be in an open folder that is not
    /// looked at, because it may not run programs.
    pub fn service_files_held_back(&self, service: &str) -> bool {
        self.service_connections
            .descriptor(service)
            .is_some_and(|k| !k.files.is_empty())
            && self.roots().iter().any(|r| {
                self.trust
                    .scope_check(r.root(), crate::trust::Permission::WorkspaceExecution)
                    .allows_path(r.root())
                    .is_err()
            })
    }

    /// Keep what the person chose for a file of a service, in their own
    /// settings. Without any choice nothing is kept.
    pub fn service_choose_for_file(
        &mut self,
        service: &str,
        file: &str,
        settings: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        const GONE: &str = "the file is not there any more";
        let state = &self.service_connections;
        let kind = state.descriptor(service).ok_or(GONE)?;
        let found = state
            .files
            .found
            .get(service)
            .and_then(|all| all.iter().find(|f| f.file.id == file))
            .ok_or(GONE)?
            .clone();
        let kind = kind.file_kind(&found.file.kind).ok_or(GONE)?;
        let settings: BTreeMap<String, String> = settings
            .iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| (k.clone(), v.trim().to_owned()))
            .collect();
        if let Some(problem) = kind.check(&settings).into_iter().next() {
            return Err(problem);
        }
        let path = state.files.path.clone();
        let lock = crate::file_lock::lock(&path, "what you chose for files of services")?;
        let mut all = read_chosen(&path)?;
        all.retain(|c| {
            !(c.path == found.path && c.service == service && c.kind == found.file.kind)
        });
        if !settings.is_empty() {
            if all.len() >= MAX_CHOSEN {
                // Of a file that is gone, if there is one.
                let old = all.iter().position(|c| !c.path.exists()).unwrap_or(0);
                all.remove(old);
            }
            all.push(Chosen {
                path: found.path.clone(),
                service: service.to_owned(),
                kind: found.file.kind.clone(),
                settings: settings.clone(),
            });
        }
        let text = toml::to_string_pretty(&ChosenFile {
            version: FILE_VERSION,
            files: all,
        })
        .map_err(|e| e.to_string())?;
        if !lock.held() {
            return Err("another Sorite window changed it; try again".into());
        }
        crate::fsio::replace_owned_file(&path, text.as_bytes())
            .map_err(|e| format!("it could not be saved: {e}"))?;
        drop(lock);
        self.with_services(|state, cx| {
            if let Some(all) = state.files.found.get_mut(service) {
                *all = all
                    .iter()
                    .cloned()
                    .map(|mut f| {
                        if f.file.id == file {
                            f.settings.clone_from(&settings);
                        }
                        f
                    })
                    .collect();
            }
            state.files_changed(cx);
        });
        Ok(())
    }

    /// Why what the person chose for files cannot be read.
    pub fn service_files_problem(&self) -> Option<&str> {
        self.service_connections.files.problem.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> ServiceFileKind {
        let field = |id: &str| ide_contracts::ServiceRunField {
            id: id.into(),
            title: id.into(),
            kind: RunFieldKind::Files,
            values: Vec::new(),
            required: false,
            hint: None,
        };
        ServiceFileKind {
            id: "farm".into(),
            title: "Farm".into(),
            names: vec!["farm.toml".into(), "old-farm.toml".into()],
            every: vec!["*.farm".into()],
            with: vec!["farm.local.toml".into()],
            with_field: Some("others".into()),
            fields: vec![
                field("others"),
                field("values"),
                ide_contracts::ServiceRunField {
                    kind: RunFieldKind::Path,
                    ..field("top")
                },
            ],
        }
    }

    fn found(roots: &[PathBuf]) -> Vec<Found> {
        let wanted = vec![("x".to_owned(), vec![kind()])];
        let skipped = BTreeSet::from(["target".to_owned()]);
        search(roots, &wanted, &skipped, &[], &CancelToken::new())
            .remove("x")
            .unwrap()
            .to_vec()
    }

    #[test]
    fn names_are_looked_for_near_the_top_and_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        for (folder, name) in [
            ("", "farm.toml"),
            ("", "old-farm.toml"),
            ("", "b.farm"),
            ("", "a.farm"),
            ("", ".farm"),
            ("a", "old-farm.toml"),
            ("a/b/c", "farm.toml"),
            ("a/b/c/d", "farm.toml"),
            (".hidden", "farm.toml"),
            ("target", "farm.toml"),
        ] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join(name), "").unwrap();
        }
        let label = |f: &Found| f.file.label.replace('\\', "/");
        let labels: Vec<String> = found(std::slice::from_ref(&root))
            .iter()
            .map(label)
            .collect();
        assert_eq!(
            labels,
            [
                "farm.toml",
                "a.farm",
                "b.farm",
                "a/old-farm.toml",
                "a/b/c/farm.toml"
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn what_leads_out_of_the_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (root, out) = (base.join("root"), base.join("out.toml"));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(&out, "").unwrap();
        std::fs::write(root.join("farm.toml"), "").unwrap();
        std::fs::write(root.join("sub/more.toml"), "").unwrap();
        let mut one = found(std::slice::from_ref(&root)).remove(0);
        assert_eq!(open(&one, &kind()).unwrap().with, Vec::<PathBuf>::new());
        // The one beside it is read by itself, until the person says which.
        std::fs::write(root.join("farm.local.toml"), "").unwrap();
        assert_eq!(
            open(&one, &kind()).unwrap().with,
            [root.join("farm.local.toml")]
        );
        one.settings
            .insert("others".into(), "sub/more.toml\n\n".into());
        assert_eq!(
            open(&one, &kind()).unwrap().with,
            [root.join("sub/more.toml")]
        );
        // One path starts at the top of the workspace folder.
        one.settings.insert("top".into(), "sub".into());
        assert_eq!(
            open(&one, &kind()).unwrap().files["top"],
            [root.join("sub")]
        );
        std::os::unix::fs::symlink(&base, root.join("up")).unwrap();
        for wrong in ["..", "up", "none"] {
            one.settings.insert("top".into(), wrong.into());
            assert!(open(&one, &kind()).is_err(), "{wrong}");
        }
        one.settings.remove("top");
        for wrong in ["../out.toml", "/etc/hostname", "sub", "none.toml"] {
            one.settings.insert("values".into(), wrong.into());
            assert!(open(&one, &kind()).is_err(), "{wrong}");
        }
        std::os::unix::fs::symlink(&out, root.join("link.toml")).unwrap();
        one.settings.insert("values".into(), "link.toml".into());
        let err = open(&one, &kind()).unwrap_err().to_string();
        assert!(err.contains("leads out of its folder"), "{err}");
        one.settings.clear();
        std::fs::remove_file(root.join("farm.local.toml")).unwrap();
        std::os::unix::fs::symlink(&out, root.join("farm.local.toml")).unwrap();
        assert!(open(&one, &kind()).is_err());
    }
}
