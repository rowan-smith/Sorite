//! The branch selector and its operation dialog (UI-005, unified UI U5).
//!
//! Provider-neutral: the selector shows the repository that owns the
//! active file (else the workspace folder) from the core's repository
//! views, the same model the status bar and the version-control views
//! read, and lists the operations its provider offers, grouped as the
//! provider groups them. Git is the first provider; no Git-only word is
//! written here. Choosing an operation opens one form: a field per
//! argument, then Review (the core plans it and says what it will run),
//! then Run (the core asks for confirmation when the plan needs one).

use std::collections::BTreeMap;
use std::path::Path;

use ide_core::vcs::VcsRepositoryView;
use ide_core::vcs::ops::{OperationsOffer, PlanView};
use ide_vcs::{OperationRequest, OperationSpec, ParamKind};

use crate::model::status::owning_repository;

/// Operations listed in the selector, at most.
pub const MAX_OPERATIONS: usize = 64;

/// What the selector shows for the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// The current revision (a branch name for Git), else the folder name.
    pub text: String,
    /// Accessible name and tooltip: provider, repository, revision.
    pub name: String,
}

/// The repository the selector acts on: the one owning `path` (the
/// active file, else the workspace folder).
pub fn repository<'a>(
    repos: &'a [VcsRepositoryView],
    path: &Path,
) -> Option<&'a VcsRepositoryView> {
    owning_repository(repos, path).filter(|r| r.initialised)
}

pub fn branch(repo: &VcsRepositoryView) -> Branch {
    let folder = repo
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let text = repo.revision.clone().unwrap_or_else(|| folder.clone());
    Branch {
        name: format!("{} repository {folder}, at {text}", repo.provider_label),
        text,
    }
}

/// The form can show this operation: every argument is a field it can
/// draw. Plans (interactive rebase) stay in the version-control views.
pub fn supported(spec: &OperationSpec) -> bool {
    spec.params
        .iter()
        .all(|p| !matches!(p.kind, ParamKind::Plan { .. }))
}

/// Groups the selector lists first, by the last part of the provider's
/// group id (`git.branches`): branches, then remotes. Every other group
/// sits in a submenu. A provider that names its groups otherwise still
/// has all its operations listed, in the submenu.
pub const FIRST_GROUPS: &[&str] = &["branches", "remote"];

/// One group of operations: its label and indexes into
/// `offer.operations`.
pub type Group = (String, Vec<usize>);

/// The selector's groups: those of [`FIRST_GROUPS`] in that order, and
/// the rest in the provider's order.
pub fn selector_groups(offer: &OperationsOffer) -> (Vec<Group>, Vec<Group>) {
    let suffix = |i: usize| -> &str {
        let id = &offer.operations[i].group.id;
        id.rsplit('.').next().unwrap_or(id)
    };
    let mut first: Vec<(usize, Group)> = Vec::new();
    let mut rest = Vec::new();
    for g in groups(offer) {
        match FIRST_GROUPS.iter().position(|f| *f == suffix(g.1[0])) {
            Some(rank) => first.push((rank, g)),
            None => rest.push(g),
        }
    }
    first.sort_by_key(|(rank, _)| *rank);
    (first.into_iter().map(|(_, g)| g).collect(), rest)
}

/// The repository offer's operations, grouped in the provider's order:
/// (group label, operation indexes into `offer.operations`), bounded.
pub fn groups(offer: &OperationsOffer) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    let usable = offer
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| supported(op))
        .take(MAX_OPERATIONS);
    for (i, op) in usable {
        match out.iter_mut().find(|(g, _)| *g == op.group.label) {
            Some((_, ops)) => ops.push(i),
            None => out.push((op.group.label.clone(), vec![i])),
        }
    }
    out
}

/// Where the form is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// Arguments are being entered.
    Edit,
    /// The core planned it: the plan is shown before it runs.
    Review(Box<PlanView>),
}

/// One operation being prepared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationForm {
    pub offer: OperationsOffer,
    /// Index into `offer.operations`.
    pub operation: usize,
    /// Argument values by id (flags `"true"` / `"false"`).
    pub values: BTreeMap<String, String>,
    /// Choice lists being read, by argument id (the core's list ids).
    pub choices: BTreeMap<String, u64>,
    pub stage: Stage,
    /// The last refusal (planning or running), shown in the form.
    pub error: Option<String>,
}

impl OperationForm {
    pub fn new(offer: OperationsOffer, operation: usize) -> Self {
        let mut values = BTreeMap::new();
        for p in &offer.operations[operation].params {
            let value = match (&p.default, &p.kind) {
                (Some(v), _) => v.clone(),
                (None, ParamKind::Flag) => "false".into(),
                (None, _) => String::new(),
            };
            values.insert(p.id.clone(), value);
        }
        Self {
            offer,
            operation,
            values,
            choices: BTreeMap::new(),
            stage: Stage::Edit,
            error: None,
        }
    }

    pub fn spec(&self) -> &OperationSpec {
        &self.offer.operations[self.operation]
    }

    /// Change an argument: a reviewed plan no longer applies.
    pub fn set(&mut self, id: &str, value: String) {
        if self.values.get(id) != Some(&value) {
            self.values.insert(id.to_owned(), value);
            self.stage = Stage::Edit;
            self.error = None;
        }
    }

    /// Labels of required arguments still empty.
    pub fn missing(&self) -> Vec<&str> {
        self.spec()
            .params
            .iter()
            .filter(|p| p.required)
            .filter(|p| self.values.get(&p.id).is_none_or(|v| v.trim().is_empty()))
            .map(|p| p.label.as_str())
            .collect()
    }

    /// The request for the core: blank values are left out.
    pub fn request(&self) -> OperationRequest {
        let mut request = OperationRequest::new(&self.spec().id);
        for (id, value) in &self.values {
            if !value.trim().is_empty() {
                request = request.arg(id, value);
            }
        }
        request
    }

    /// The request that lists the values of `source` (other arguments
    /// may narrow them).
    pub fn choices_request(&self) -> OperationRequest {
        self.request()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::vcs::ops::OperationTarget;
    use ide_vcs::{Impact, Label, Param};
    use std::path::PathBuf;

    fn op(id: &str, group: &str, params: Vec<Param>) -> OperationSpec {
        OperationSpec {
            id: id.into(),
            label: id.into(),
            group: Label::new(group, group),
            params,
            impact: Impact::default(),
        }
    }

    fn offer() -> OperationsOffer {
        OperationsOffer {
            target: OperationTarget {
                provider: "test".into(),
                path: PathBuf::from("/r"),
                repository: true,
            },
            provider_label: "Test".into(),
            revision: Some("main".into()),
            operations: vec![
                op(
                    "t.switch",
                    "Branches",
                    vec![
                        Param::new(
                            "target",
                            "Branch",
                            ParamKind::Choice {
                                source: "t.targets".into(),
                                custom: false,
                            },
                        )
                        .required(),
                    ],
                ),
                op("t.fetch", "Remote", vec![]),
                op(
                    "t.create",
                    "Branches",
                    vec![
                        Param::new("name", "Name", ParamKind::Text).required(),
                        Param::new("switch", "Switch to it", ParamKind::Flag).default("true"),
                    ],
                ),
                op(
                    "t.rebase-plan",
                    "History",
                    vec![Param::new(
                        "plan",
                        "Plan",
                        ParamKind::Plan {
                            source: "t.commits".into(),
                            actions: vec!["pick".into()],
                        },
                    )],
                ),
            ],
        }
    }

    #[test]
    fn operations_are_grouped_in_the_providers_order() {
        let groups = groups(&offer());
        assert_eq!(
            groups,
            [
                ("Branches".to_string(), vec![0, 2]),
                ("Remote".to_string(), vec![1]),
            ],
            "plans stay in the version-control views"
        );
    }

    #[test]
    fn branches_and_remotes_come_first() {
        let mut o = offer();
        for op in &mut o.operations {
            op.group = Label::new(
                format!("t.{}", op.group.label.to_lowercase()),
                &op.group.label,
            );
        }
        let (first, rest) = selector_groups(&o);
        assert_eq!(
            first,
            [
                ("Branches".to_string(), vec![0, 2]),
                ("Remote".to_string(), vec![1])
            ]
        );
        assert!(rest.is_empty());
        o.operations[1].group = Label::new("t.sync", "Sync");
        let (first, rest) = selector_groups(&o);
        assert_eq!(first.len(), 1);
        assert_eq!(rest, [("Sync".to_string(), vec![1])], "still listed");
    }

    #[test]
    fn the_form_checks_required_arguments_and_builds_the_request() {
        let mut form = OperationForm::new(offer(), 2);
        assert_eq!(form.missing(), ["Name"]);
        assert_eq!(form.values["switch"], "true", "the provider's default");
        form.set("name", "feature".into());
        assert!(form.missing().is_empty());
        let request = form.request();
        assert_eq!(request.operation, "t.create");
        assert_eq!(request.get("name"), Some("feature"));
        assert!(request.flag("switch"));
        // A change after review goes back to editing.
        form.stage = Stage::Edit;
        form.error = Some("refused".into());
        form.set("name", "other".into());
        assert_eq!(form.error, None);
    }

    #[test]
    fn the_selector_names_the_owning_repository() {
        let repo = |root: &str, revision: Option<&str>| VcsRepositoryView {
            provider: "test".into(),
            provider_label: "Test".into(),
            root: PathBuf::from(root),
            labels: Vec::new(),
            revision: revision.map(Into::into),
            read_only: false,
            initialised: true,
            working_tree: true,
            capabilities: Vec::new(),
            provider_capabilities: Vec::new(),
            status: ide_core::vcs::RepoStatus::Loading,
            changes: 0,
            refreshing: false,
        };
        let repos = vec![repo("/w", Some("main")), repo("/w/sub", None)];
        let outer = repository(&repos, Path::new("/w/a.rs")).unwrap();
        assert_eq!(branch(outer).text, "main");
        let inner = repository(&repos, Path::new("/w/sub/b.rs")).unwrap();
        assert_eq!(branch(inner).text, "sub", "no revision: the folder name");
        assert_eq!(branch(outer).name, "Test repository w, at main");
        assert!(repository(&repos, Path::new("/elsewhere")).is_none());
    }
}
