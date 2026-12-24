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
use ide_core::vcs::ops::{OperationsOffer, PlanView, RunState, RunView};
use ide_vcs::{Choice, OperationRequest, OperationSpec, Param, ParamKind};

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
    /// Plan arguments being edited, by argument id.
    pub plans: BTreeMap<String, PlanEdit>,
}

/// One item of a plan argument (`vcsOpsModel.ts` `PlanItem`): the
/// provider's action for one of its values, in the order chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    pub action: String,
    pub value: String,
    pub label: String,
    /// A new message for the item, when the person gives one.
    pub message: String,
}

/// A plan argument: the list of its items, read for the values of the
/// arguments it depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEdit {
    /// The values of the arguments it depends on when the list was asked
    /// for; another value asks again.
    pub key: String,
    /// The core's list id.
    pub list: Option<u64>,
    /// The items, once the list arrived.
    pub items: Option<Vec<PlanItem>>,
}

/// Items of a plan argument, each starting with the first action.
pub fn plan_items(choices: &[Choice], actions: &[String]) -> Vec<PlanItem> {
    choices
        .iter()
        .map(|c| PlanItem {
            action: actions.first().cloned().unwrap_or_default(),
            value: c.value.clone(),
            label: c.label.clone(),
            message: String::new(),
        })
        .collect()
}

/// The plan's text for the provider: a line per item, `action value`
/// and the new message on one line when there is one.
pub fn format_plan(items: &[PlanItem]) -> String {
    items
        .iter()
        .map(|i| {
            let message = i.message.split_whitespace().collect::<Vec<_>>().join(" ");
            if message.is_empty() {
                format!("{} {}", i.action, i.value)
            } else {
                format!("{} {} {message}", i.action, i.value)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Move item `from` one place up (`by` -1) or down (1); at an end it
/// stays. Returns whether it moved.
pub fn move_item(items: &mut [PlanItem], from: usize, by: isize) -> bool {
    let Some(to) = from.checked_add_signed(by).filter(|&t| t < items.len()) else {
        return false;
    };
    items.swap(from, to);
    true
}

/// How serious a note of a reviewed plan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteLevel {
    Danger,
    Warn,
    Info,
}

/// What a reviewed plan does that the person should know, most serious
/// first (`planNotes`).
pub fn plan_notes(plan: &PlanView) -> Vec<(NoteLevel, String)> {
    let mut notes = Vec::new();
    let impact = &plan.plan.impact;
    if let Some(reason) = &plan.needs_permission {
        notes.push((NoteLevel::Danger, reason.clone()));
    }
    if impact.destructive {
        notes.push((
            NoteLevel::Danger,
            "Deletes something that cannot be recovered from the repository alone.".into(),
        ));
    }
    if impact.rewrites_history {
        notes.push((NoteLevel::Warn, "Rewrites commits.".into()));
    }
    if impact.network {
        notes.push((NoteLevel::Warn, "Contacts a remote.".into()));
    }
    for w in &plan.plan.warnings {
        notes.push((NoteLevel::Warn, w.clone()));
    }
    for c in &plan.plan.repository_code {
        notes.push((NoteLevel::Info, c.clone()));
    }
    if impact.changes_working_tree {
        notes.push((
            NoteLevel::Info,
            "Changes files in the working tree; unsaved editors must be saved first.".into(),
        ));
    }
    if plan.needs_confirmation {
        notes.push((
            NoteLevel::Info,
            "You will be asked to confirm before it runs.".into(),
        ));
    }
    notes
}

/// One line for a run (`runSummary`).
pub fn run_summary(run: &RunView) -> String {
    match &run.state {
        RunState::Running { progress: Some(p) } => format!("{}: {p}", run.label),
        RunState::Running { progress: None } => format!("{}…", run.label),
        RunState::Done(outcome) if !outcome.message.is_empty() => outcome.message.clone(),
        RunState::Done(_) => format!("{}: done", run.label),
        RunState::Failed(message) => message.clone(),
        RunState::Cancelled => format!("{}: cancelled", run.label),
    }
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
            plans: BTreeMap::new(),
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

    /// The values of the arguments `param` depends on, as one key; `None`
    /// while one of them is still empty (`fill in the fields above`).
    pub fn depends_key(&self, param: &Param) -> Option<String> {
        let mut key = String::new();
        for d in &param.depends_on {
            let v = self.values.get(d).map(|v| v.trim()).unwrap_or_default();
            if v.is_empty() {
                return None;
            }
            key.push_str(v);
            key.push('\u{1f}');
        }
        Some(key)
    }

    /// Change a plan argument's items: its value is the formatted plan.
    pub fn set_plan(&mut self, id: &str, items: Vec<PlanItem>) {
        let text = format_plan(&items);
        if let Some(edit) = self.plans.get_mut(id) {
            edit.items = Some(items);
        }
        self.set(id, text);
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
            head: None,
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

    /// `vcsOps.test.ts`: plan items, their text and moving them.
    #[test]
    fn plan_items_become_lines_and_move() {
        let choices = vec![
            Choice::new("aaaaaaa", "aaaaaaa one"),
            Choice::new("bbbbbbb", "bbbbbbb two"),
        ];
        let actions = vec!["pick".to_owned(), "drop".to_owned()];
        let mut items = plan_items(&choices, &actions);
        assert_eq!(format_plan(&items), "pick aaaaaaa\npick bbbbbbb");
        assert!(move_item(&mut items, 1, -1));
        items[0].action = "reword".into();
        items[0].message = "New\nmessage ".into();
        assert_eq!(
            format_plan(&items),
            "reword bbbbbbb New message\npick aaaaaaa"
        );
        let before = items.clone();
        assert!(!move_item(&mut items, 0, -1));
        assert!(!move_item(&mut items, 1, 1));
        assert_eq!(items, before);
    }

    /// `vcsOps.test.ts`: a plan's notes, most serious first.
    #[test]
    fn explains_a_plan_most_serious_first() {
        let plan = PlanView {
            id: 1,
            target: offer().target,
            plan: ide_vcs::OperationPlan {
                operation: "x.push".into(),
                label: "Push".into(),
                summary: "Push main".into(),
                commands: vec!["x push".into()],
                affected: Vec::new(),
                impact: Impact {
                    network: true,
                    runs_repository_code: true,
                    ..Impact::default()
                },
                repository_code: vec!["Hooks may run".into()],
                warnings: vec!["Never forces".into()],
                creates: None,
            },
            needs_confirmation: true,
            needs_permission: Some("restricted".into()),
        };
        assert_eq!(
            plan_notes(&plan),
            vec![
                (NoteLevel::Danger, "restricted".to_owned()),
                (NoteLevel::Warn, "Contacts a remote.".to_owned()),
                (NoteLevel::Warn, "Never forces".to_owned()),
                (NoteLevel::Info, "Hooks may run".to_owned()),
                (
                    NoteLevel::Info,
                    "You will be asked to confirm before it runs.".to_owned()
                ),
            ]
        );
    }

    /// `vcsOps.test.ts`: one line per run.
    #[test]
    fn summarises_runs() {
        let run = |state: RunState| RunView {
            id: 1,
            target: offer().target,
            label: "Fetch".into(),
            summary: String::new(),
            state,
        };
        assert_eq!(
            run_summary(&run(RunState::Running { progress: None })),
            "Fetch…"
        );
        assert_eq!(
            run_summary(&run(RunState::Running {
                progress: Some("Receiving 50%".into())
            })),
            "Fetch: Receiving 50%"
        );
        assert_eq!(
            run_summary(&run(RunState::Done(ide_vcs::OperationOutcome::default()))),
            "Fetch: done"
        );
        assert_eq!(
            run_summary(&run(RunState::Failed("rejected".into()))),
            "rejected"
        );
        assert_eq!(run_summary(&run(RunState::Cancelled)), "Fetch: cancelled");
    }

    /// A plan argument waits for the arguments it depends on, and its
    /// items set its value.
    #[test]
    fn a_plan_waits_for_its_arguments_and_its_items_are_its_value() {
        let plan = Param::new(
            "plan",
            "Plan",
            ParamKind::Plan {
                source: "t.todo".into(),
                actions: vec!["pick".into()],
            },
        )
        .depends_on(&["base"]);
        let mut o = offer();
        o.operations.push(op(
            "t.rebase",
            "Branches",
            vec![
                Param::new(
                    "base",
                    "Base",
                    ParamKind::Choice {
                        source: "t.revisions".into(),
                        custom: false,
                    },
                ),
                plan.clone(),
            ],
        ));
        let at = o.operations.len() - 1;
        let mut form = OperationForm::new(o, at);
        assert_eq!(form.depends_key(&plan), None);
        form.set("base", "abc1234".into());
        let key = form.depends_key(&plan).unwrap();
        form.plans.insert(
            "plan".into(),
            PlanEdit {
                key,
                list: Some(1),
                items: None,
            },
        );
        let items = plan_items(&[Choice::new("def5678", "def5678 x")], &["pick".into()]);
        form.set_plan("plan", items);
        assert_eq!(form.values["plan"], "pick def5678");
        assert!(form.plans["plan"].items.is_some());
    }
}
