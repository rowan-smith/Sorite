//! Version control operations (Phase 3 task 008): the shared framework's
//! offers, argument values, reviewed plans and runs.
//!
//! The page builds forms from what the provider declares and shows the
//! core's plan; it never decides whether a plan is risky. Running a plan
//! goes through the host: a plan the core marks as needing confirmation is
//! confirmed natively first (`vcs_operation_approval`, then
//! `vcs_run_operation` with `confirmed`), so page code cannot skip it.

use std::collections::BTreeMap;
use std::path::Path;

use ide_core::vcs::ops::{
    ChoicesState, OperationTarget, OperationsOffer, PlanView, RunState, RunView,
};
use ide_vcs::{Choice, Impact, OperationRequest, OperationSpec, ParamKind};
use serde::{Deserialize, Serialize};

use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};
use crate::vcs::WireLabel;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireOperationTarget {
    pub provider: String,
    /// Workspace-relative path of the repository root, or of the folder
    /// for initialise and clone.
    pub path: String,
    pub repository: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireImpact {
    pub network: bool,
    pub destructive: bool,
    pub rewrites_history: bool,
    pub runs_repository_code: bool,
    pub changes_working_tree: bool,
    pub read_only: bool,
}

fn impact(i: Impact) -> WireImpact {
    WireImpact {
        network: i.network,
        destructive: i.destructive,
        rewrites_history: i.rewrites_history,
        runs_repository_code: i.runs_repository_code,
        changes_working_tree: i.changes_working_tree,
        read_only: i.read_only,
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WireParamKind {
    Text,
    Multiline,
    Flag,
    Choice {
        source: String,
        custom: bool,
    },
    Plan {
        source: String,
        actions: Vec<String>,
    },
    Folder,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireParam {
    pub id: String,
    pub label: String,
    pub kind: WireParamKind,
    pub required: bool,
    pub default: Option<String>,
    pub depends_on: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireOperationSpec {
    pub id: String,
    pub label: String,
    pub group: WireLabel,
    pub params: Vec<WireParam>,
    pub impact: WireImpact,
}

fn spec(s: &OperationSpec) -> WireOperationSpec {
    WireOperationSpec {
        id: s.id.clone(),
        label: s.label.clone(),
        group: WireLabel {
            id: s.group.id.clone(),
            label: s.group.label.clone(),
        },
        params: s
            .params
            .iter()
            .map(|p| WireParam {
                id: p.id.clone(),
                label: p.label.clone(),
                kind: match &p.kind {
                    ParamKind::Text => WireParamKind::Text,
                    ParamKind::Multiline => WireParamKind::Multiline,
                    ParamKind::Flag => WireParamKind::Flag,
                    ParamKind::Choice { source, custom } => WireParamKind::Choice {
                        source: source.clone(),
                        custom: *custom,
                    },
                    ParamKind::Plan { source, actions } => WireParamKind::Plan {
                        source: source.clone(),
                        actions: actions.clone(),
                    },
                    ParamKind::Folder => WireParamKind::Folder,
                },
                required: p.required,
                default: p.default.clone(),
                depends_on: p.depends_on.clone(),
            })
            .collect(),
        impact: impact(s.impact),
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireOperationsOffer {
    pub target: WireOperationTarget,
    pub provider_label: String,
    pub revision: Option<String>,
    pub operations: Vec<WireOperationSpec>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireChoice {
    pub value: String,
    pub label: String,
    pub detail: Option<String>,
    /// A folder the item names, workspace-relative, when it is in an open
    /// folder (a submodule): show its history.
    pub path: Option<String>,
    /// A folder the item names outside the open folders (a worktree):
    /// `vcs_open_folder` can add it.
    pub external: Option<String>,
}

fn choice(c: &Choice) -> WireChoice {
    WireChoice {
        value: c.value.clone(),
        label: c.label.clone(),
        detail: c.detail.clone(),
        path: None,
        external: None,
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum WireChoices {
    Loading,
    Ready { choices: Vec<WireChoice> },
    Failed { message: String },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WirePlan {
    pub id: String,
    pub target: WireOperationTarget,
    pub operation: String,
    pub label: String,
    pub summary: String,
    /// The commands it runs, credentials redacted.
    pub commands: Vec<String>,
    pub affected: Vec<String>,
    pub impact: WireImpact,
    pub repository_code: Vec<String>,
    pub warnings: Vec<String>,
    /// Running it asks for native confirmation first.
    pub needs_confirmation: bool,
    /// Why it cannot run until the folder may run its code.
    pub needs_permission: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum WireOperationRunState {
    Running {
        progress: Option<String>,
    },
    Done {
        message: String,
        output: Vec<String>,
        items: Vec<WireChoice>,
        /// What waits for continue or abort (`merge`, `rebase`).
        interrupted: Option<String>,
        conflicts: Vec<String>,
    },
    Failed {
        message: String,
    },
    Cancelled,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireOperationRun {
    pub id: String,
    pub target: WireOperationTarget,
    pub label: String,
    pub summary: String,
    pub state: WireOperationRunState,
}

/// Arguments one request may carry (the core checks sizes too).
const MAX_ARGS: usize = 16;

fn parse_id(id: &str, what: &str) -> Result<u64, BridgeError> {
    id.parse().map_err(|_| BridgeError::invalid(what))
}

fn request(
    operation: &str,
    args: &BTreeMap<String, String>,
) -> Result<OperationRequest, BridgeError> {
    if operation.is_empty() || operation.len() > 128 {
        return Err(BridgeError::invalid("operation"));
    }
    if args.len() > MAX_ARGS {
        return Err(BridgeError::invalid("arguments"));
    }
    Ok(OperationRequest {
        operation: operation.to_owned(),
        args: args.clone(),
    })
}

impl Owner {
    fn wire_target(&self, t: &OperationTarget) -> WireOperationTarget {
        WireOperationTarget {
            provider: t.provider.clone(),
            path: self.wire_path(&t.path),
            repository: t.repository,
        }
    }

    fn core_target(&self, t: &WireOperationTarget) -> Result<OperationTarget, BridgeError> {
        if t.provider.is_empty() || t.provider.len() > 64 {
            return Err(BridgeError::invalid("provider"));
        }
        Ok(OperationTarget {
            provider: t.provider.clone(),
            path: self.workspace_path(&t.path)?,
            repository: t.repository,
        })
    }

    fn wire_offer(&self, o: &OperationsOffer) -> WireOperationsOffer {
        WireOperationsOffer {
            target: self.wire_target(&o.target),
            provider_label: o.provider_label.clone(),
            revision: o.revision.clone(),
            operations: o.operations.iter().map(spec).collect(),
        }
    }

    fn wire_plan(&self, p: &PlanView) -> WirePlan {
        WirePlan {
            id: p.id.to_string(),
            target: self.wire_target(&p.target),
            operation: p.plan.operation.clone(),
            label: p.plan.label.clone(),
            summary: p.plan.summary.clone(),
            commands: p.plan.commands.clone(),
            affected: p.plan.affected.clone(),
            impact: impact(p.plan.impact),
            repository_code: p.plan.repository_code.clone(),
            warnings: p.plan.warnings.clone(),
            needs_confirmation: p.needs_confirmation,
            needs_permission: p.needs_permission.clone(),
        }
    }

    fn wire_run(&self, r: &RunView) -> WireOperationRun {
        WireOperationRun {
            id: r.id.to_string(),
            target: self.wire_target(&r.target),
            label: r.label.clone(),
            summary: r.summary.clone(),
            state: match &r.state {
                RunState::Running { progress } => WireOperationRunState::Running {
                    progress: progress.clone(),
                },
                RunState::Done(o) => WireOperationRunState::Done {
                    message: o.message.clone(),
                    output: o.output.clone(),
                    items: o
                        .items
                        .iter()
                        .map(|c| {
                            let mut w = choice(c);
                            if let Some(p) = &c.path {
                                if self.ide.owner_root(p).is_some() {
                                    w.path = Some(self.wire_path(p));
                                } else {
                                    w.external = Some(p.to_string_lossy().into_owned());
                                }
                            }
                            w
                        })
                        .collect(),
                    interrupted: o.interrupted.clone(),
                    conflicts: o.conflicts.iter().map(|p| self.wire_path(p)).collect(),
                },
                RunState::Failed(message) => WireOperationRunState::Failed {
                    message: message.clone(),
                },
                RunState::Cancelled => WireOperationRunState::Cancelled,
            },
        }
    }

    /// Add `folder`, a working folder of the repository owning `relative`
    /// (a worktree an inspection listed), as a workspace folder.
    pub fn vcs_open_folder(&mut self, relative: &str, folder: &str) -> Result<(), BridgeError> {
        if folder.len() > 4096 || folder.chars().any(char::is_control) {
            return Err(BridgeError::invalid("not a folder"));
        }
        let path = self.workspace_path(relative)?;
        self.ide
            .vcs_open_related_folder(&path, std::path::Path::new(folder))
            .map_err(BridgeError::Refused)
    }

    /// What the repository owning `relative` (and, for a folder that is no
    /// repository root, each provider) offers.
    pub fn vcs_operations(
        &mut self,
        relative: &str,
    ) -> Result<Vec<WireOperationsOffer>, BridgeError> {
        let path = self.workspace_path(relative)?;
        let offers = self.ide.vcs_operations(Path::new(&path));
        Ok(offers.iter().map(|o| self.wire_offer(o)).collect())
    }

    /// Start reading the values of an argument; pull them with
    /// `vcs_choices` after `vcsOperationsChanged`.
    pub fn vcs_operation_choices(
        &mut self,
        target: &WireOperationTarget,
        source: &str,
        args: &BTreeMap<String, String>,
    ) -> Result<String, BridgeError> {
        if source.is_empty() || source.len() > 128 {
            return Err(BridgeError::invalid("source"));
        }
        let target = self.core_target(target)?;
        let request = request("choices", args)?;
        self.ide
            .vcs_operation_choices(&target, source, request)
            .map(|id| id.to_string())
            .map_err(BridgeError::Refused)
    }

    pub fn vcs_choices(&mut self, id: &str) -> Result<WireChoices, BridgeError> {
        let id = parse_id(id, "choices")?;
        Ok(match self.ide.vcs_choices(id) {
            None => return Err(BridgeError::NotFound("choices".into())),
            Some(ChoicesState::Loading) => WireChoices::Loading,
            Some(ChoicesState::Ready(list)) => WireChoices::Ready {
                choices: list.iter().map(choice).collect(),
            },
            Some(ChoicesState::Failed(message)) => WireChoices::Failed {
                message: message.clone(),
            },
        })
    }

    /// Check a request; the plan is kept for review and runs at most once.
    pub fn vcs_plan_operation(
        &mut self,
        target: &WireOperationTarget,
        operation: &str,
        args: &BTreeMap<String, String>,
    ) -> Result<WirePlan, BridgeError> {
        let target = self.core_target(target)?;
        let request = request(operation, args)?;
        let plan = self
            .ide
            .vcs_plan_operation(&target, request)
            .map_err(BridgeError::Refused)?;
        Ok(self.wire_plan(&plan))
    }

    /// The native confirmation a plan needs, if any (title, message).
    pub fn vcs_operation_approval(
        &mut self,
        plan: &str,
    ) -> Result<Option<(String, String)>, BridgeError> {
        let id = parse_id(plan, "plan")?;
        self.ide
            .vcs_operation_approval(id)
            .map_err(BridgeError::Refused)
    }

    /// Run a reviewed plan. `confirmed` is set only by the host after its
    /// native confirmation.
    pub fn vcs_run_operation(
        &mut self,
        plan: &str,
        confirmed: bool,
    ) -> Result<String, BridgeError> {
        let id = parse_id(plan, "plan")?;
        // The user is the caller of every bridge command; a confirmation
        // comes only from the host's native dialog and names this plan.
        let cx = ide_core::access::user();
        let confirmation = confirmed.then(|| {
            let path = self.ide.vcs_plan_path(id);
            let key = ide_core::Ide::vcs_operation_key(id);
            self.ide.confirm_for_user(&cx, &key, path.as_deref())
        });
        let run = self
            .ide
            .vcs_run_operation_as(&cx, id, confirmation)
            .map_err(BridgeError::Refused)?;
        self.report_vcs_operation_changes();
        Ok(run.to_string())
    }

    pub fn vcs_cancel_operation(&mut self, run: &str) -> Result<bool, BridgeError> {
        let id = parse_id(run, "run")?;
        Ok(self.ide.vcs_cancel_operation(id))
    }

    /// Recent runs, oldest first.
    pub fn vcs_operation_runs(&mut self) -> Vec<WireOperationRun> {
        self.ide
            .vcs_operation_runs()
            .iter()
            .map(|r| self.wire_run(r))
            .collect()
    }

    pub(crate) fn report_vcs_operation_changes(&mut self) {
        let seen = self.ide.vcs_operations_version();
        if seen != self.vcs_ops_seen {
            self.vcs_ops_seen = seen;
            self.emit(Event::VcsOperationsChanged);
        }
    }
}
