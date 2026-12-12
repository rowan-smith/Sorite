//! The Version Control tool window (NF-019, unified UI U10): the third
//! entry of the left activity bar. Provider-neutral: it shows the
//! repositories the core discovered, the chosen one's revision and
//! status, its changed files grouped by the states the provider reports
//! (Git: staged, changed in the working tree), the provider's change
//! actions on a file (Git: stage, unstage), a message box for the
//! operations that take a message (Git: commit) and the provider's other
//! operations. No Git-only word is written here; everything named comes
//! from the provider.
//!
//! Operations go through the one operation form ([`vcs_form`]): the core
//! plans them, says what they will run and asks for confirmation when the
//! plan needs it. Change actions run in the background in the core; the
//! outcome is a notification and the status is read again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_core::Ide;
use ide_core::vcs::ops::{OperationsOffer, RunState};
use ide_core::vcs::{RepoStatus, VcsRepositoryView};
use ide_vcs::ParamKind;

use crate::model::explorer::change_mark;
use crate::model::status::repository_summary;
use crate::model::vcs_form::{self, OperationForm};

/// Changed files listed, at most (all groups together); the rest is
/// counted, not shown.
pub const MAX_CHANGE_ROWS: usize = 5000;
/// Repositories listed in the chooser, at most.
pub const MAX_REPOSITORIES: usize = 64;
/// Length of the message typed in the tool window, at most.
pub const MAX_MESSAGE: usize = 64 * 1024;

/// A repository in the chooser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoChoice {
    pub root: PathBuf,
    /// Folder name and revision.
    pub text: String,
    pub chosen: bool,
}

/// One changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRow {
    pub path: PathBuf,
    /// The path relative to the repository.
    pub text: String,
    /// One letter for the change (`M`, `A`, `D`, …) and its words.
    pub letter: &'static str,
    pub words: String,
    pub selected: bool,
    /// The file has a conflict to resolve (opens the merge pane).
    pub conflict: bool,
}

/// Files that share a state the provider reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeGroup {
    pub title: String,
    pub rows: Vec<ChangeRow>,
}

/// A change action the provider offers on a file (Git: Stage, Unstage).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionButton {
    pub id: String,
    pub label: String,
}

/// An operation that takes a message, offered beside the message box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageOperation {
    /// Index into the offer's operations.
    pub index: usize,
    pub label: String,
    /// The argument the message fills.
    pub param: String,
}

/// The tool window as shown in one frame.
#[derive(Debug, Clone, Default)]
pub struct VcsView {
    pub repos: Vec<RepoChoice>,
    /// The chosen repository.
    pub root: Option<PathBuf>,
    pub provider_label: String,
    /// Revision and status, and the longer hover text.
    pub header: Option<(String, String)>,
    pub groups: Vec<ChangeGroup>,
    /// Changed files not listed (over [`MAX_CHANGE_ROWS`], or the
    /// provider's own limit).
    pub more: bool,
    /// Why there is nothing to list (no repository yet, a clean tree, a
    /// failed read).
    pub note: Option<String>,
    pub actions: Vec<ActionButton>,
    /// The provider reads history (the History button and each file's
    /// Show History).
    pub history: bool,
    /// The comparisons the provider offers for its files, by label, in
    /// its order ([`Intent::Compare`] names one by index).
    pub comparisons: Vec<String>,
    pub offer: Option<OperationsOffer>,
    pub message_operations: Vec<MessageOperation>,
    /// The offer's other operations, grouped as the provider groups them.
    pub operation_groups: Vec<vcs_form::Group>,
    /// Operations running in the background.
    pub running: usize,
}

/// What the person asks the tool window for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    ChooseRepository(PathBuf),
    Refresh,
    Select(PathBuf),
    /// Open the file (the host does it).
    Open(PathBuf),
    /// Open a comparison of the file in the editor area (the host does
    /// it): the provider's comparison `choice`, or with `None` the first
    /// that shows a change.
    Compare {
        path: PathBuf,
        choice: Option<usize>,
    },
    /// Open the history of a file or folder, or of the repository at its
    /// root, in the editor area (the host does it).
    History {
        path: PathBuf,
        is_dir: bool,
    },
    /// Open the file with its three-way merge pane (the host does it).
    Merge(PathBuf),
    /// Run a change action on one file.
    Apply {
        path: PathBuf,
        action: String,
    },
    /// Run a change action on every file of a group.
    ApplyGroup {
        group: usize,
        action: String,
    },
}

/// What the tool window keeps between frames.
#[derive(Debug, Default)]
pub struct VcsPane {
    /// The repository the person chose (else the one owning the
    /// workspace folder, else the first).
    pub repo: Option<PathBuf>,
    pub message: String,
    pub selected: Option<PathBuf>,
    /// Views built (the hidden-view assertion).
    pub builds: u64,
    /// The chosen repository's offers, read again when the repository,
    /// its status or the operations change.
    cache: Option<Cache>,
    /// A message handed to an operation form: cleared from the box once
    /// that operation succeeded, kept when it failed or was cancelled.
    sent: Option<Sent>,
}

#[derive(Debug)]
struct Sent {
    message: String,
    root: PathBuf,
    label: String,
    /// Runs before this id were started earlier.
    after: u64,
}

#[derive(Debug)]
struct Cache {
    key: (PathBuf, u64, u64),
    offer: Option<OperationsOffer>,
    actions: Vec<ActionButton>,
    comparisons: Vec<String>,
}

impl VcsPane {
    /// Build the view. Activates version control (discovery runs in the
    /// background); the offers are asked for only when something they
    /// depend on changed.
    pub fn view(&mut self, ide: &mut Ide, workspace: Option<&Path>) -> VcsView {
        self.builds += 1;
        ide.vcs_activate();
        let repos: Vec<VcsRepositoryView> = ide
            .vcs_repositories()
            .into_iter()
            .filter(|r| r.initialised)
            .take(MAX_REPOSITORIES)
            .collect();
        let mut view = VcsView {
            running: ide.vcs_operations_running(),
            ..VcsView::default()
        };
        let chosen = self
            .repo
            .as_ref()
            .and_then(|root| repos.iter().find(|r| &r.root == root))
            .or_else(|| workspace.and_then(|w| repos.iter().find(|r| w.starts_with(&r.root))))
            .or_else(|| repos.first());
        let Some(repo) = chosen else {
            view.note = Some(if ide.vcs_discovering() {
                "Looking for repositories…".into()
            } else {
                "No repository in the open folders. Initialise one from the branch \
                 selector in the toolbar."
                    .into()
            });
            self.cache = None;
            return view;
        };
        let root = repo.root.clone();
        self.settle_sent(ide);
        view.repos = repos
            .iter()
            .map(|r| RepoChoice {
                root: r.root.clone(),
                text: repo_text(r),
                chosen: r.root == root,
            })
            .collect();
        view.provider_label = repo.provider_label.clone();
        view.history = repo.capabilities.contains(&"history");
        view.header = Some(repository_summary(repo));
        match &repo.status {
            RepoStatus::Loading => view.note = Some("Reading the status…".into()),
            RepoStatus::Failed(e) => view.note = Some(format!("The status could not be read: {e}")),
            RepoStatus::Unavailable(why) => view.note = Some(why.clone()),
            RepoStatus::Ready(report) => {
                let (groups, more) = change_groups(
                    &ide.vcs_changes(&repo.provider, &root),
                    &root,
                    self.selected.as_deref(),
                );
                view.groups = groups;
                view.more = more || report.truncated;
                if view.groups.is_empty() && !view.more {
                    view.note = Some("No changes.".into());
                }
            }
        }
        let key = (
            root.clone(),
            ide.vcs_version(),
            ide.vcs_operations_version(),
        );
        if self.cache.as_ref().is_none_or(|c| c.key != key) {
            let offer = ide
                .vcs_operations(&root)
                .into_iter()
                .find(|o| o.target.repository);
            let file = ide.vcs_file_offer(&root);
            let comparisons = file
                .as_ref()
                .map(|o| o.comparisons.iter().map(|c| c.label.clone()).collect())
                .unwrap_or_default();
            let actions = file
                .map(|o| {
                    o.actions
                        .into_iter()
                        .map(|a| ActionButton {
                            id: a.id,
                            label: a.label,
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.cache = Some(Cache {
                key,
                offer,
                actions,
                comparisons,
            });
        }
        let cache = self.cache.as_ref().expect("filled above");
        view.actions = cache.actions.clone();
        view.comparisons = cache.comparisons.clone();
        if let Some(offer) = &cache.offer {
            view.message_operations = message_operations(offer);
            view.operation_groups = vcs_form::groups(offer)
                .into_iter()
                .map(|(label, ops)| {
                    let rest: Vec<usize> = ops
                        .into_iter()
                        .filter(|i| !view.message_operations.iter().any(|m| m.index == *i))
                        .collect();
                    (label, rest)
                })
                .filter(|(_, ops)| !ops.is_empty())
                .collect();
            view.offer = Some(offer.clone());
        }
        view.root = Some(root);
        view
    }

    /// The operation form for a message operation with the typed message;
    /// the message is cleared once that operation succeeds.
    pub fn open_message_form(
        &mut self,
        ide: &Ide,
        view: &VcsView,
        operation: &MessageOperation,
    ) -> Option<OperationForm> {
        let form = message_form(view, operation, &self.message)?;
        self.sent = Some(Sent {
            message: self.message.clone(),
            root: view.root.clone()?,
            label: form.spec().label.clone(),
            after: ide
                .vcs_operation_runs()
                .iter()
                .map(|r| r.id)
                .max()
                .unwrap_or(0),
        });
        Some(form)
    }

    fn settle_sent(&mut self, ide: &Ide) {
        let Some(sent) = &self.sent else {
            return;
        };
        let runs = ide.vcs_operation_runs();
        // The first run of that operation started after the form opened.
        let Some(run) = runs
            .iter()
            .filter(|r| r.id > sent.after && r.target.path == sent.root && r.label == sent.label)
            .min_by_key(|r| r.id)
        else {
            return;
        };
        match run.state {
            RunState::Running { .. } => {}
            RunState::Done(_) => {
                if self.message == sent.message {
                    self.message.clear();
                }
                self.sent = None;
            }
            RunState::Failed(_) | RunState::Cancelled => self.sent = None,
        }
    }

    /// Handle what does not need the host. Returns the intents the host
    /// carries out (opening a file, running an action), already checked.
    pub fn apply(
        &mut self,
        ide: &mut Ide,
        view: &VcsView,
        intent: Intent,
    ) -> Result<Vec<Intent>, String> {
        match intent {
            Intent::ChooseRepository(root) => {
                self.repo = Some(root);
                self.selected = None;
                Ok(Vec::new())
            }
            Intent::Refresh => {
                ide.vcs_refresh();
                Ok(Vec::new())
            }
            Intent::Select(path) => {
                self.selected = Some(path);
                Ok(Vec::new())
            }
            Intent::Open(path) => {
                self.selected = Some(path.clone());
                Ok(vec![Intent::Open(path)])
            }
            Intent::Compare { path, choice } => {
                self.selected = Some(path.clone());
                Ok(vec![Intent::Compare { path, choice }])
            }
            Intent::History { path, is_dir } => Ok(vec![Intent::History { path, is_dir }]),
            Intent::Merge(path) => {
                self.selected = Some(path.clone());
                Ok(vec![Intent::Merge(path)])
            }
            Intent::Apply { path, action } => {
                ide.vcs_apply_change(&path, &action, None, None)?;
                Ok(Vec::new())
            }
            Intent::ApplyGroup { group, action } => {
                let rows = &view.groups.get(group).ok_or("no such group")?.rows;
                for row in rows {
                    ide.vcs_apply_change(&row.path, &action, None, None)?;
                }
                Ok(Vec::new())
            }
        }
    }
}

/// The operation form for a message operation, with the typed message
/// filled in (the form reviews and runs it like any operation).
pub fn message_form(
    view: &VcsView,
    operation: &MessageOperation,
    message: &str,
) -> Option<OperationForm> {
    let offer = view.offer.clone()?;
    let mut form = OperationForm::new(offer, operation.index);
    form.set(
        &operation.param,
        message.chars().take(MAX_MESSAGE).collect(),
    );
    Some(form)
}

fn repo_text(repo: &VcsRepositoryView) -> String {
    let folder = repo
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match &repo.revision {
        Some(r) => format!("{folder} ({r})"),
        None => folder,
    }
}

/// Operations whose first text argument is a multi-line message (Git:
/// commit): offered beside the message box.
pub fn message_operations(offer: &OperationsOffer) -> Vec<MessageOperation> {
    offer
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| vcs_form::supported(op))
        .filter_map(|(index, op)| {
            let param = op
                .params
                .iter()
                .find(|p| !matches!(p.kind, ParamKind::Flag))
                .filter(|p| matches!(p.kind, ParamKind::Multiline))?;
            Some(MessageOperation {
                index,
                label: op.label.clone(),
                param: param.id.clone(),
            })
        })
        .collect()
}

/// The changed files of a repository grouped by the states the provider
/// reported (a file with two states is in both groups); a file with none
/// is grouped by its change (Git: untracked). Conflicts come first, then
/// the states in the order the provider lists them on its files. Folder
/// entries (a folder's strongest change) are left out.
pub fn change_groups(
    changes: &[(PathBuf, ide_core::vcs::VcsPathStatus)],
    root: &Path,
    selected: Option<&Path>,
) -> (Vec<ChangeGroup>, bool) {
    // title -> (conflict, rank within files, first seen, rows)
    let mut groups: BTreeMap<String, (bool, usize, usize, Vec<ChangeRow>)> = BTreeMap::new();
    let mut shown = 0;
    let mut more = false;
    for (seen, (path, status)) in changes.iter().filter(|(_, s)| !s.inherited).enumerate() {
        let (letter, words) = change_mark(status.change.id());
        let conflict = status.change.id() == "conflicted";
        let row = ChangeRow {
            path: path.clone(),
            text: path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned(),
            letter,
            words: words.to_owned(),
            selected: selected == Some(path.as_path()),
            conflict,
        };
        let titles: Vec<(usize, String)> = if status.states.is_empty() {
            vec![(usize::MAX, words.to_owned())]
        } else {
            status
                .states
                .iter()
                .enumerate()
                .map(|(i, l)| (i, l.label.clone()))
                .collect()
        };
        for (rank, title) in titles {
            if shown >= MAX_CHANGE_ROWS {
                more = true;
                break;
            }
            let entry = groups
                .entry(title)
                .or_insert((conflict, rank, seen, Vec::new()));
            entry.0 |= conflict;
            entry.1 = entry.1.min(rank);
            entry.3.push(row.clone());
            shown += 1;
        }
    }
    let mut out: Vec<(bool, usize, usize, ChangeGroup)> = groups
        .into_iter()
        .map(|(title, (conflict, rank, seen, rows))| {
            (conflict, rank, seen, ChangeGroup { title, rows })
        })
        .collect();
    out.sort_by_key(|(conflict, rank, seen, _)| (!*conflict, *rank, *seen));
    (out.into_iter().map(|(_, _, _, g)| g).collect(), more)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::vcs::VcsPathStatus;
    use ide_core::vcs::ops::OperationTarget;
    use ide_vcs::{Change, Impact, Label, OperationSpec, Param};

    fn status(change: Change, states: &[&str]) -> VcsPathStatus {
        VcsPathStatus {
            provider: "test".into(),
            repo_root: PathBuf::from("/r"),
            change,
            states: states.iter().map(|s| Label::new(*s, *s)).collect(),
            inherited: false,
        }
    }

    #[test]
    fn changes_are_grouped_by_the_providers_states() {
        let changes = vec![
            (
                PathBuf::from("/r/a.rs"),
                status(Change::Modified, &["Changed"]),
            ),
            (
                PathBuf::from("/r/b.rs"),
                status(Change::Modified, &["Recorded", "Changed"]),
            ),
            (PathBuf::from("/r/new.txt"), status(Change::Untracked, &[])),
            (
                PathBuf::from("/r/x.rs"),
                status(Change::Conflicted, &["Both changed"]),
            ),
            (
                PathBuf::from("/r/dir"),
                VcsPathStatus {
                    inherited: true,
                    ..status(Change::Modified, &[])
                },
            ),
        ];
        let (groups, more) = change_groups(&changes, Path::new("/r"), Some(Path::new("/r/b.rs")));
        assert!(!more);
        let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, ["Both changed", "Changed", "Recorded", "Untracked"]);
        let changed: Vec<&str> = groups[1].rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(changed, ["a.rs", "b.rs"], "a file is in each of its groups");
        assert!(groups[1].rows[1].selected && !groups[1].rows[0].selected);
        assert_eq!(groups[3].rows[0].letter, "U");
        assert_eq!(groups[0].rows[0].letter, "!");
    }

    #[test]
    fn rows_are_bounded() {
        let changes: Vec<_> = (0..MAX_CHANGE_ROWS + 10)
            .map(|i| {
                (
                    PathBuf::from(format!("/r/f{i}")),
                    status(Change::Modified, &["Changed"]),
                )
            })
            .collect();
        let (groups, more) = change_groups(&changes, Path::new("/r"), None);
        assert!(more);
        assert_eq!(groups[0].rows.len(), MAX_CHANGE_ROWS);
    }

    #[test]
    fn operations_taking_a_message_sit_beside_the_message_box() {
        let spec = |id: &str, params: Vec<Param>| OperationSpec {
            id: id.into(),
            label: id.into(),
            group: Label::new("t.g", "G"),
            params,
            impact: Impact::default(),
        };
        let offer = OperationsOffer {
            target: OperationTarget {
                provider: "test".into(),
                path: PathBuf::from("/r"),
                repository: true,
            },
            provider_label: "Test".into(),
            revision: None,
            operations: vec![
                spec(
                    "t.record",
                    vec![
                        Param::new("amend", "Amend", ParamKind::Flag),
                        Param::new("message", "Message", ParamKind::Multiline),
                    ],
                ),
                spec("t.note", vec![Param::new("name", "Name", ParamKind::Text)]),
                spec("t.fetch", Vec::new()),
            ],
        };
        let ops = message_operations(&offer);
        assert_eq!(ops.len(), 1);
        assert_eq!((ops[0].index, ops[0].param.as_str()), (0, "message"));
        let view = VcsView {
            offer: Some(offer),
            ..VcsView::default()
        };
        let form = message_form(&view, &ops[0], "Fix it").unwrap();
        assert_eq!(form.values["message"], "Fix it");
        assert_eq!(form.request().operation, "t.record");
    }
}
