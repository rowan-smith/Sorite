//! Git operations through the shared framework.
//!
//! Every operation is an argument vector for the user's Git; nothing here
//! reimplements Git. Arguments are validated before anything runs (ref
//! names by Git's rules, revisions never options, URLs never `ext::`
//! transports). Operations that only write refs or configuration run
//! hardened ([`command::Mode::Hardened`]); anything that may run hooks,
//! filters, signing programs or credential helpers declares
//! `runs_repository_code` and runs with the repository's configuration
//! only after the core checked the folder's execution permission.
//!
//! Never offered: force push, hard reset, clean, checkout of paths
//! (discard), forced branch deletion. A request for them is refused.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::command::{self, Mode, OperationRun};
use super::modules::{self, checked_out, checked_out_elsewhere, declared, valid_module_path};
use super::{BARE, GitProvider};
use crate::model::{Label, Repository, VcsError};
use crate::operation::{
    Choice, Impact, MAX_ITEMS, OperationContext, OperationOutcome, OperationPlan, OperationRequest,
    OperationSpec, Param, ParamKind, Target,
};
use crate::provider::StatusContext;

/// A local step may run this long.
const LOCAL_DEADLINE: Duration = Duration::from_secs(10 * 60);
/// A step that talks to a remote may run this long.
const NETWORK_DEADLINE: Duration = Duration::from_secs(30 * 60);
/// Commits an interactive rebase may plan.
const MAX_REBASE_COMMITS: usize = 500;

const REBASE_ACTIONS: &[&str] = &["pick", "reword", "squash", "fixup", "drop"];

/// What a repository is in the middle of, from its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InProgress {
    Rebase,
    Merge,
    CherryPick,
    Revert,
    Bisect,
}

impl InProgress {
    fn id(self) -> &'static str {
        match self {
            InProgress::Rebase => "rebase",
            InProgress::Merge => "merge",
            InProgress::CherryPick => "cherry-pick",
            InProgress::Revert => "revert",
            InProgress::Bisect => "bisect",
        }
    }

    fn label(self) -> &'static str {
        match self {
            InProgress::Rebase => "Rebase",
            InProgress::Merge => "Merge",
            InProgress::CherryPick => "Cherry-pick",
            InProgress::Revert => "Revert",
            InProgress::Bisect => "Bisect",
        }
    }
}

/// What `repo` is in the middle of (files only; most specific first).
pub fn in_progress(repo: &Repository) -> Vec<InProgress> {
    let at = |name: &str| repo.storage.join(name).exists();
    let mut found = Vec::new();
    if at("rebase-merge") || at("rebase-apply") {
        found.push(InProgress::Rebase);
    } else if at("CHERRY_PICK_HEAD") {
        found.push(InProgress::CherryPick);
    } else if at("REVERT_HEAD") {
        found.push(InProgress::Revert);
    } else if at("MERGE_HEAD") {
        found.push(InProgress::Merge);
    }
    if at("BISECT_LOG") {
        found.push(InProgress::Bisect);
    }
    found
}

fn group(id: &str, label: &str) -> Label {
    Label::new(id, label)
}

fn text(id: &str, label: &str) -> Param {
    Param::new(id, label, ParamKind::Text)
}

fn flag(id: &str, label: &str) -> Param {
    Param::new(id, label, ParamKind::Flag)
}

fn choice(id: &str, label: &str, source: &str, custom: bool) -> Param {
    Param::new(
        id,
        label,
        ParamKind::Choice {
            source: source.into(),
            custom,
        },
    )
}

fn spec(id: &str, label: &str, group: &Label, params: Vec<Param>, impact: Impact) -> OperationSpec {
    OperationSpec {
        id: id.into(),
        label: label.into(),
        group: group.clone(),
        params,
        impact,
    }
}

/// Hooks, filters, signing: may run, changes files.
const WORKING: Impact = Impact {
    network: false,
    destructive: false,
    rewrites_history: false,
    runs_repository_code: true,
    changes_working_tree: true,
    read_only: false,
};
/// Refs or configuration only.
const REFS: Impact = Impact {
    network: false,
    destructive: false,
    rewrites_history: false,
    runs_repository_code: false,
    changes_working_tree: false,
    read_only: false,
};
const NETWORK: Impact = Impact {
    network: true,
    destructive: false,
    rewrites_history: false,
    runs_repository_code: true,
    changes_working_tree: false,
    read_only: false,
};
const INSPECT: Impact = Impact {
    network: false,
    destructive: false,
    rewrites_history: false,
    runs_repository_code: false,
    changes_working_tree: false,
    read_only: true,
};

/// The operations offered for `target`.
pub fn specs(target: Target<'_>) -> Vec<OperationSpec> {
    let repo = match target {
        Target::Folder(_) => {
            let g = group("git.repository", "Repository");
            return vec![
                spec("git.init", "Initialise Repository", &g, Vec::new(), REFS),
                spec(
                    "git.clone",
                    "Clone Repository",
                    &g,
                    vec![
                        text("url", "Repository URL").required(),
                        Param::new("name", "Folder name", ParamKind::Folder),
                    ],
                    Impact {
                        changes_working_tree: true,
                        ..NETWORK
                    },
                ),
            ];
        }
        Target::Repository(repo) => repo,
    };
    if repo.provider != super::ID || !repo.initialised {
        return Vec::new();
    }
    let gi = group("git.inspect", "Inspect");
    let inspections = vec![
        spec("git.stash-list", "List Stashes", &gi, Vec::new(), INSPECT),
        spec(
            "git.stash-show",
            "Show Stash",
            &gi,
            vec![choice("stash", "Stash", "git.stashes", false).required()],
            INSPECT,
        ),
        spec("git.tag-list", "List Tags", &gi, Vec::new(), INSPECT),
        spec(
            "git.tag-show",
            "Show Tag",
            &gi,
            vec![choice("tag", "Tag", "git.tags", false).required()],
            INSPECT,
        ),
        spec(
            "git.reflog",
            "Show Reflog",
            &gi,
            vec![choice("ref", "Reference", "git.branches", true).default("HEAD")],
            INSPECT,
        ),
        spec(
            "git.worktree-list",
            "List Worktrees",
            &gi,
            Vec::new(),
            INSPECT,
        ),
    ];
    if repo.read_only || !repo.working_tree || repo.has_label(BARE) {
        return inspections;
    }
    let inspections: Vec<OperationSpec> = inspections
        .into_iter()
        .chain([spec(
            "git.submodule-list",
            "List Submodules",
            &gi,
            vec![flag("recursive", "Include nested submodules").default("true")],
            INSPECT,
        )])
        .collect();
    let mut out = Vec::new();
    let progress = in_progress(repo);
    let gp = group("git.in-progress", "In Progress");
    for state in &progress {
        if *state == InProgress::Bisect {
            for (id, label) in [
                ("git.bisect-good", "Bisect: Mark Good"),
                ("git.bisect-bad", "Bisect: Mark Bad"),
                ("git.bisect-skip", "Bisect: Skip"),
            ] {
                out.push(spec(id, label, &gp, Vec::new(), WORKING));
            }
            out.push(spec(
                "git.bisect-reset",
                "Bisect: End",
                &gp,
                Vec::new(),
                WORKING,
            ));
        } else {
            out.push(spec(
                "git.continue",
                &format!("Continue {}", state.label()),
                &gp,
                Vec::new(),
                WORKING,
            ));
            out.push(spec(
                "git.abort",
                &format!("Abort {}", state.label()),
                &gp,
                Vec::new(),
                Impact {
                    destructive: true,
                    ..WORKING
                },
            ));
        }
    }
    let gc = group("git.commit", "Commit");
    out.push(spec(
        "git.commit",
        "Commit",
        &gc,
        vec![
            Param::new("message", "Message", ParamKind::Multiline),
            flag("all", "Stage all tracked changes first"),
            flag("amend", "Amend the last commit"),
        ],
        Impact {
            changes_working_tree: false,
            ..WORKING
        },
    ));
    let gr = group("git.remote", "Remote");
    out.push(spec(
        "git.fetch",
        "Fetch",
        &gr,
        vec![
            choice("remote", "Remote", "git.remotes", false),
            flag("prune", "Prune deleted remote branches"),
        ],
        NETWORK,
    ));
    out.push(spec(
        "git.pull",
        "Pull",
        &gr,
        vec![
            choice("remote", "Remote", "git.remotes", false),
            choice("branch", "Remote branch", "git.remote-branch-names", true),
            choice("mode", "Integrate", "git.pull-modes", false).default("ff-only"),
        ],
        Impact {
            changes_working_tree: true,
            ..NETWORK
        },
    ));
    out.push(spec(
        "git.push",
        "Push",
        &gr,
        vec![
            choice("remote", "Remote", "git.remotes", false),
            choice("branch", "Branch", "git.branches", false),
            flag("set_upstream", "Set as upstream"),
        ],
        NETWORK,
    ));
    out.push(spec(
        "git.remote-add",
        "Add Remote",
        &gr,
        vec![
            text("name", "Name").required(),
            text("url", "URL").required(),
        ],
        REFS,
    ));
    out.push(spec(
        "git.remote-set-url",
        "Change Remote URL",
        &gr,
        vec![
            choice("name", "Remote", "git.remotes", false).required(),
            text("url", "URL").required(),
        ],
        REFS,
    ));
    out.push(spec(
        "git.remote-rename",
        "Rename Remote",
        &gr,
        vec![
            choice("name", "Remote", "git.remotes", false).required(),
            text("new_name", "New name").required(),
        ],
        REFS,
    ));
    out.push(spec(
        "git.remote-remove",
        "Remove Remote",
        &gr,
        vec![choice("name", "Remote", "git.remotes", false).required()],
        REFS,
    ));
    out.push(spec(
        "git.set-upstream",
        "Set Upstream Branch",
        &gr,
        vec![
            choice("branch", "Branch", "git.branches", false),
            choice("upstream", "Upstream", "git.remote-branches", false).required(),
        ],
        REFS,
    ));
    let gb = group("git.branches", "Branches");
    out.push(spec(
        "git.branch-create",
        "Create Branch",
        &gb,
        vec![
            text("name", "Name").required(),
            choice("start", "Start at", "git.revisions", true).default("HEAD"),
            flag("switch", "Switch to it").default("true"),
        ],
        WORKING,
    ));
    out.push(spec(
        "git.switch",
        "Switch Branch",
        &gb,
        vec![choice("branch", "Branch", "git.switch-targets", false).required()],
        WORKING,
    ));
    out.push(spec(
        "git.branch-rename",
        "Rename Branch",
        &gb,
        vec![
            choice("branch", "Branch", "git.branches", false).required(),
            text("new_name", "New name").required(),
        ],
        REFS,
    ));
    out.push(spec(
        "git.branch-delete",
        "Delete Branch",
        &gb,
        vec![choice("branch", "Branch", "git.branches", false).required()],
        REFS,
    ));
    out.push(spec(
        "git.merge",
        "Merge",
        &gb,
        vec![
            choice("revision", "Merge from", "git.revisions", true).required(),
            flag("no_ff", "Always create a merge commit"),
        ],
        WORKING,
    ));
    out.push(spec(
        "git.rebase",
        "Rebase",
        &gb,
        vec![choice("onto", "Onto", "git.revisions", true).required()],
        Impact {
            rewrites_history: true,
            ..WORKING
        },
    ));
    out.push(spec(
        "git.rebase-interactive",
        "Rebase Interactively",
        &gb,
        vec![
            choice("base", "Commits after", "git.revisions", true).required(),
            Param::new(
                "plan",
                "Plan",
                ParamKind::Plan {
                    source: "git.rebase-todo".into(),
                    actions: REBASE_ACTIONS.iter().map(|s| (*s).to_owned()).collect(),
                },
            )
            .required()
            .depends_on(&["base"]),
        ],
        Impact {
            rewrites_history: true,
            ..WORKING
        },
    ));
    out.push(spec(
        "git.cherry-pick",
        "Cherry-pick",
        &gb,
        vec![choice("commit", "Commit", "git.commits", true).required()],
        WORKING,
    ));
    out.push(spec(
        "git.revert",
        "Revert Commit",
        &gb,
        vec![choice("commit", "Commit", "git.commits", true).required()],
        WORKING,
    ));
    let gm = group("git.submodules", "Submodules");
    let module = || choice("path", "Submodule", "git.submodule-paths", false);
    out.push(spec(
        "git.submodule-init",
        "Initialise Submodules",
        &gm,
        vec![module()],
        REFS,
    ));
    out.push(spec(
        "git.submodule-update",
        "Update Submodules",
        &gm,
        vec![
            module(),
            flag("init", "Initialise those not set up yet").default("true"),
            flag("recursive", "Include nested submodules"),
        ],
        Impact {
            changes_working_tree: true,
            ..NETWORK
        },
    ));
    out.push(spec(
        "git.submodule-sync",
        "Sync Submodule URLs",
        &gm,
        vec![module(), flag("recursive", "Include nested submodules")],
        REFS,
    ));
    out.push(spec(
        "git.submodule-add",
        "Add Submodule",
        &gm,
        vec![
            text("url", "Repository URL").required(),
            text("path", "Folder in this repository").required(),
        ],
        Impact {
            changes_working_tree: true,
            ..NETWORK
        },
    ));
    out.push(spec(
        "git.submodule-remove",
        "Remove Submodule",
        &gm,
        vec![module().required()],
        Impact {
            destructive: true,
            ..WORKING
        },
    ));
    let gw = group("git.worktrees", "Worktrees");
    out.push(spec(
        "git.worktree-add",
        "Create Worktree",
        &gw,
        vec![
            text(
                "path",
                "Folder (relative to the repository's parent folder)",
            )
            .required(),
            choice("branch", "Branch", "git.branches", true),
            text("new_branch", "New branch name"),
        ],
        WORKING,
    ));
    out.push(spec(
        "git.worktree-remove",
        "Remove Worktree",
        &gw,
        vec![choice("worktree", "Worktree", "git.worktrees", false).required()],
        Impact {
            destructive: true,
            ..WORKING
        },
    ));
    out.push(spec(
        "git.worktree-prune",
        "Prune Missing Worktrees",
        &gw,
        Vec::new(),
        REFS,
    ));
    let gs = group("git.stash", "Stash");
    out.push(spec(
        "git.stash-push",
        "Stash Changes",
        &gs,
        vec![
            text("message", "Message"),
            flag("untracked", "Include untracked files"),
        ],
        WORKING,
    ));
    out.push(spec(
        "git.stash-apply",
        "Apply Stash",
        &gs,
        vec![
            choice("stash", "Stash", "git.stashes", false).required(),
            flag("pop", "Remove it once applied"),
        ],
        WORKING,
    ));
    out.push(spec(
        "git.stash-drop",
        "Delete Stash",
        &gs,
        vec![choice("stash", "Stash", "git.stashes", false).required()],
        Impact {
            destructive: true,
            ..REFS
        },
    ));
    let gt = group("git.tags", "Tags");
    out.push(spec(
        "git.tag-create",
        "Create Tag",
        &gt,
        vec![
            text("name", "Name").required(),
            choice("revision", "At", "git.revisions", true).default("HEAD"),
            Param::new("message", "Message (annotated tag)", ParamKind::Multiline),
        ],
        Impact {
            changes_working_tree: false,
            ..WORKING
        },
    ));
    if !progress.contains(&InProgress::Bisect) {
        out.push(spec(
            "git.bisect-start",
            "Start Bisect",
            &group("git.bisect", "Bisect"),
            vec![
                choice("bad", "Bad revision", "git.revisions", true).default("HEAD"),
                choice("good", "Good revision", "git.revisions", true).required(),
            ],
            WORKING,
        ));
    }
    out.extend(inspections);
    out
}

/// A branch, tag or remote-tracking name Git accepts
/// (`git check-ref-format` rules, checked here so nothing runs).
pub fn valid_ref_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "@"
        && name != "HEAD"
        && !name.starts_with('-')
        // Allowed by Git, refused here: reads as a forcing refspec.
        && !name.starts_with('+')
        && !name.starts_with('/')
        && !name.ends_with('/')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains("//")
        && !name
            .chars()
            .any(|c| c.is_control() || " ~^:?*[\\".contains(c) || c == '\u{7f}')
        && name
            .split('/')
            .all(|part| !part.starts_with('.') && !part.ends_with(".lock"))
}

/// A remote name: a ref name component.
pub fn valid_remote_name(name: &str) -> bool {
    valid_ref_name(name) && !name.contains('/')
}

/// A URL or path Git may fetch from: never an option and never a transport
/// that runs a command (`ext::`) or reads a descriptor (`fd::`).
pub fn valid_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    !url.is_empty()
        && url.len() <= 2048
        && !url.starts_with('-')
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && !lower.starts_with("ext::")
        && !lower.starts_with("fd::")
        && !(lower.contains("::") && !lower.starts_with("file::") && is_helper_syntax(&lower))
}

/// `<transport>::<address>` names a remote helper program.
fn is_helper_syntax(url: &str) -> bool {
    url.split_once("::").is_some_and(|(t, _)| {
        !t.is_empty()
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

fn revision(request: &OperationRequest, id: &str) -> Result<String, VcsError> {
    let value = request
        .get(id)
        .ok_or_else(|| VcsError::Refused(format!("`{id}` is required")))?;
    if value == super::changes::INDEX || !super::changes::valid_revision(value) {
        return Err(VcsError::Refused(format!("`{value}` is not a revision")));
    }
    Ok(value.to_owned())
}

fn ref_name(request: &OperationRequest, id: &str) -> Result<String, VcsError> {
    let value = request
        .get(id)
        .ok_or_else(|| VcsError::Refused(format!("`{id}` is required")))?;
    if !valid_ref_name(value) {
        return Err(VcsError::Refused(format!("`{value}` is not a valid name")));
    }
    Ok(value.to_owned())
}

fn remote_name(request: &OperationRequest, id: &str) -> Result<Option<String>, VcsError> {
    match request.get(id) {
        None => Ok(None),
        Some(v) if valid_remote_name(v) => Ok(Some(v.to_owned())),
        Some(v) => Err(VcsError::Refused(format!("`{v}` is not a remote name"))),
    }
}

fn url(request: &OperationRequest, id: &str) -> Result<String, VcsError> {
    let value = request
        .get(id)
        .ok_or_else(|| VcsError::Refused(format!("`{id}` is required")))?;
    if !valid_url(value) {
        return Err(VcsError::Refused(format!(
            "`{}` is not a URL Sorite will use",
            ide_process::redact(value)
        )));
    }
    Ok(value.to_owned())
}

/// `stash@{N}`.
fn stash_ref(request: &OperationRequest) -> Result<String, VcsError> {
    let value = request
        .get("stash")
        .ok_or_else(|| VcsError::Refused("`stash` is required".into()))?;
    let ok = value
        .strip_prefix("stash@{")
        .and_then(|r| r.strip_suffix('}'))
        .is_some_and(|n| !n.is_empty() && n.len() <= 6 && n.bytes().all(|b| b.is_ascii_digit()));
    if !ok {
        return Err(VcsError::Refused(format!("`{value}` is not a stash entry")));
    }
    Ok(value.to_owned())
}

/// Arguments no operation accepts: these would make it destructive.
const REFUSED_ARGS: &[(&str, &str)] = &[
    ("force", "Sorite never forces"),
    ("hard", "Sorite never resets hard"),
    (
        "discard",
        "Sorite never discards changes as part of an operation",
    ),
];

/// The submodule a request names (one `.gitmodules` declares).
fn module_path(
    repo: &Repository,
    request: &OperationRequest,
    required: bool,
) -> Result<Option<String>, VcsError> {
    match request.get("path") {
        None if required => Err(VcsError::Refused("name the submodule".into())),
        None => Ok(None),
        Some(p) => {
            let p = p.trim_end_matches('/');
            if declared(&repo.root).iter().any(|d| d.path == p) {
                Ok(Some(p.to_owned()))
            } else {
                Err(VcsError::Refused(format!(
                    "{p} is not a submodule of this repository"
                )))
            }
        }
    }
}

/// Folders of the linked worktrees that share `common` (files only).
fn linked_worktrees(common: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(common.join("worktrees")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .take(MAX_ITEMS)
        .filter_map(|e| {
            let dir = e.path();
            let text = super::files::read_bounded(&dir.join("gitdir"), 64 * 1024)?;
            let dot_git = super::files::resolve(&dir, &String::from_utf8_lossy(&text));
            dot_git.parent().map(Path::to_path_buf)
        })
        .collect()
}

/// One planned step: Git's arguments, the input, and how it runs.
#[derive(Debug, Clone)]
pub struct Step {
    pub args: Vec<String>,
    pub input: Option<String>,
    pub mode_hardened: bool,
    pub network: bool,
}

impl Step {
    fn new(args: &[&str]) -> Self {
        Self {
            args: args.iter().map(|s| (*s).to_owned()).collect(),
            input: None,
            mode_hardened: false,
            network: false,
        }
    }

    fn hardened(mut self) -> Self {
        self.mode_hardened = true;
        self
    }

    fn network(mut self) -> Self {
        self.network = true;
        self
    }

    fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    fn display(&self) -> String {
        let shown: Vec<String> = self
            .args
            .iter()
            .map(|a| {
                let a = ide_process::redact(a);
                if a.is_empty() || a.contains(' ') {
                    format!("'{a}'")
                } else {
                    a
                }
            })
            .collect();
        format!("git {}", shown.join(" "))
    }
}

/// A checked request: the steps to run and what to show.
#[derive(Debug, Clone)]
pub struct Planned {
    pub steps: Vec<Step>,
    pub plan: OperationPlan,
}

/// Check `request` and work out its steps (files only).
pub fn plan(target: Target<'_>, request: &OperationRequest) -> Result<Planned, VcsError> {
    request.check_bounds()?;
    for (arg, why) in REFUSED_ARGS {
        if request.args.contains_key(*arg) {
            return Err(VcsError::Refused(format!("{why} (`{arg}`)")));
        }
    }
    let specs = specs(target);
    let spec = specs
        .iter()
        .find(|s| s.id == request.operation)
        .ok_or_else(|| {
            VcsError::Refused(format!(
                "`{}` is not available for {}",
                request.operation,
                target.path().display()
            ))
        })?;
    if let Some(unknown) = request
        .args
        .keys()
        .find(|k| !spec.params.iter().any(|p| &p.id == *k))
    {
        return Err(VcsError::Refused(format!(
            "{} takes no argument `{unknown}`",
            spec.label
        )));
    }
    for p in spec.params.iter().filter(|p| p.required) {
        if request.get(&p.id).is_none() && p.default.is_none() {
            return Err(VcsError::Refused(format!("{} is required", p.label)));
        }
    }
    let arg_or_default = |id: &str| -> Option<String> {
        request.get(id).map(str::to_owned).or_else(|| {
            spec.params
                .iter()
                .find(|p| p.id == id)
                .and_then(|p| p.default.clone())
        })
    };
    let flag_or_default = |id: &str| arg_or_default(id).as_deref() == Some("true");
    let mut impact = spec.impact;
    let mut affected: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut creates = None;
    let current = match target {
        Target::Repository(repo) => repo.revision.clone().filter(|r| !r.starts_with("detached")),
        Target::Folder(_) => None,
    };
    let need_branch = || {
        current
            .clone()
            .ok_or_else(|| VcsError::Refused("HEAD is detached: name the branch".into()))
    };
    let summary: String;
    let steps: Vec<Step> = match spec.id.as_str() {
        "git.init" => {
            let Target::Folder(dir) = target else {
                unreachable!()
            };
            creates = Some(dir.to_path_buf());
            summary = format!("Create a Git repository in {}", dir.display());
            vec![Step::new(&["init", "--quiet"]).hardened()]
        }
        "git.clone" => {
            let Target::Folder(dir) = target else {
                unreachable!()
            };
            let source = url(request, "url")?;
            let name = match request.get("name") {
                Some(n) => n.to_owned(),
                None => default_clone_name(&source)
                    .ok_or_else(|| VcsError::Refused("name the folder to clone into".into()))?,
            };
            if !valid_folder_name(&name) {
                return Err(VcsError::Refused(format!("`{name}` is not a folder name")));
            }
            let into = dir.join(&name);
            if std::fs::symlink_metadata(&into).is_ok() {
                return Err(VcsError::Refused(format!(
                    "{} already exists",
                    into.display()
                )));
            }
            creates = Some(into.clone());
            affected.push(into.display().to_string());
            summary = format!(
                "Clone {} into {}",
                ide_process::redact(&source),
                into.display()
            );
            vec![
                Step::new(&["clone", "--progress", "--"])
                    .arg(source)
                    .arg(name)
                    .network(),
            ]
        }
        "git.commit" => {
            let amend = request.flag("amend");
            let all = request.flag("all");
            let message = request
                .args
                .get("message")
                .map(|m| m.trim_end())
                .unwrap_or("");
            if message.trim().is_empty() && !amend {
                return Err(VcsError::Refused("a commit needs a message".into()));
            }
            let mut step = Step::new(&["commit", "--cleanup=strip"]);
            if all {
                step = step.arg("--all");
            }
            if amend {
                impact.rewrites_history = true;
                step = step.arg("--amend");
                warnings.push("Amending replaces the last commit; if it was pushed, pushing again needs a force push, which Sorite does not do.".into());
            }
            if message.trim().is_empty() {
                step = step.arg("--no-edit");
            } else {
                step = step.args_input(&["-F", "-"], message);
            }
            summary = if amend {
                "Amend the last commit".into()
            } else {
                format!(
                    "Commit {} changes",
                    if all { "staged and tracked" } else { "staged" }
                )
            };
            if let Some(b) = &current {
                affected.push(format!("branch {b}"));
            }
            vec![step]
        }
        "git.fetch" => {
            let remote = remote_name(request, "remote")?;
            let mut step = Step::new(&["fetch", "--progress"]).network();
            if request.flag("prune") {
                step = step.arg("--prune");
            }
            step = match &remote {
                Some(r) => step.arg("--").arg(r.clone()),
                None => step.arg("--all"),
            };
            summary = format!("Fetch from {}", remote.as_deref().unwrap_or("every remote"));
            affected.push("remote-tracking branches".into());
            vec![step]
        }
        "git.pull" => {
            let remote = remote_name(request, "remote")?;
            let branch = match request.get("branch") {
                Some(_) => Some(ref_name(request, "branch")?),
                None => None,
            };
            if branch.is_some() && remote.is_none() {
                return Err(VcsError::Refused("name the remote of the branch".into()));
            }
            let mode = arg_or_default("mode").unwrap_or_else(|| "ff-only".into());
            let flag = match mode.as_str() {
                "ff-only" => "--ff-only",
                "merge" => "--no-rebase",
                "rebase" => {
                    impact.rewrites_history = true;
                    "--rebase"
                }
                other => return Err(VcsError::Refused(format!("unknown pull mode `{other}`"))),
            };
            let mut step = Step::new(&["pull", "--progress", "--no-edit", flag]).network();
            if let Some(r) = &remote {
                step = step.arg(r.clone());
                if let Some(b) = &branch {
                    step = step.arg(b.clone());
                }
            }
            summary = format!(
                "Pull into {} ({mode})",
                current.as_deref().unwrap_or("HEAD")
            );
            affected.push(format!("branch {}", need_branch()?));
            vec![step]
        }
        "git.push" => {
            let remote = remote_name(request, "remote")?;
            let branch = match request.get("branch") {
                Some(_) => ref_name(request, "branch")?,
                None => need_branch()?,
            };
            let mut step = Step::new(&["push", "--progress"]).network();
            if request.flag("set_upstream") {
                step = step.arg("--set-upstream");
            }
            let remote = match remote {
                Some(r) => r,
                None if request.flag("set_upstream") => {
                    return Err(VcsError::Refused("name the remote to track".into()));
                }
                None => String::new(),
            };
            if !remote.is_empty() {
                // `refs/heads/x:refs/heads/x`: never a `+` (force) refspec.
                step = step
                    .arg(remote.clone())
                    .arg(format!("refs/heads/{branch}:refs/heads/{branch}"));
            }
            summary = format!(
                "Push {branch} to {}",
                if remote.is_empty() {
                    "its upstream"
                } else {
                    &remote
                }
            );
            affected.push(format!("remote branch {branch}"));
            warnings
                .push("A push that is not a fast-forward is rejected; Sorite never forces.".into());
            vec![step]
        }
        "git.remote-add" => {
            let name = remote_name(request, "name")?.unwrap_or_default();
            let u = url(request, "url")?;
            summary = format!("Add remote {name} ({})", ide_process::redact(&u));
            affected.push(format!("remote {name}"));
            vec![Step::new(&["remote", "add", &name, &u]).hardened()]
        }
        "git.remote-set-url" => {
            let name = remote_name(request, "name")?.unwrap_or_default();
            let u = url(request, "url")?;
            summary = format!("Point remote {name} at {}", ide_process::redact(&u));
            affected.push(format!("remote {name}"));
            vec![Step::new(&["remote", "set-url", &name, &u]).hardened()]
        }
        "git.remote-rename" => {
            let name = remote_name(request, "name")?.unwrap_or_default();
            let new = remote_name(request, "new_name")?.unwrap_or_default();
            summary = format!("Rename remote {name} to {new}");
            affected.push(format!("remote {name}"));
            vec![Step::new(&["remote", "rename", &name, &new]).hardened()]
        }
        "git.remote-remove" => {
            let name = remote_name(request, "name")?.unwrap_or_default();
            summary = format!("Remove remote {name} and its remote-tracking branches");
            affected.push(format!("remote {name}"));
            vec![Step::new(&["remote", "remove", &name]).hardened()]
        }
        "git.set-upstream" => {
            let branch = match request.get("branch") {
                Some(_) => ref_name(request, "branch")?,
                None => need_branch()?,
            };
            let upstream = ref_name(request, "upstream")?;
            summary = format!("Track {upstream} from {branch}");
            affected.push(format!("branch {branch}"));
            vec![
                Step::new(&["branch", "--quiet"])
                    .arg(format!("--set-upstream-to={upstream}"))
                    .arg(branch)
                    .hardened(),
            ]
        }
        "git.branch-create" => {
            let name = ref_name(request, "name")?;
            let start = match request.get("start") {
                Some(_) => revision(request, "start")?,
                None => "HEAD".into(),
            };
            affected.push(format!("branch {name}"));
            if flag_or_default("switch") {
                summary = format!("Create branch {name} at {start} and switch to it");
                vec![Step::new(&["switch", "--no-guess", "-c", &name, &start])]
            } else {
                impact = REFS;
                summary = format!("Create branch {name} at {start}");
                vec![Step::new(&["branch", "--no-track", "--", &name, &start]).hardened()]
            }
        }
        "git.switch" => {
            let branch = ref_name(request, "branch")?;
            if let Target::Repository(repo) = target
                && let Some(at) = checked_out_elsewhere(repo, &branch)
            {
                return Err(VcsError::Refused(format!(
                    "{branch} is already checked out in the worktree at {}",
                    at.display()
                )));
            }
            summary = format!("Switch to {branch}");
            affected.push("the working tree".into());
            vec![Step::new(&["switch", &branch])]
        }
        "git.branch-rename" => {
            let branch = ref_name(request, "branch")?;
            let new = ref_name(request, "new_name")?;
            summary = format!("Rename branch {branch} to {new}");
            affected.push(format!("branch {branch}"));
            // `-m`, never `-M`: an existing branch is not replaced.
            vec![Step::new(&["branch", "-m", "--", &branch, &new]).hardened()]
        }
        "git.branch-delete" => {
            let branch = ref_name(request, "branch")?;
            if current.as_deref() == Some(branch.as_str()) {
                return Err(VcsError::Refused(format!(
                    "{branch} is the current branch; switch to another first"
                )));
            }
            summary = format!("Delete branch {branch} (only if it is merged)");
            affected.push(format!("branch {branch}"));
            // `-d`, never `-D`: Git refuses to delete unmerged work.
            vec![Step::new(&["branch", "-d", "--", &branch]).hardened()]
        }
        "git.merge" => {
            let rev = revision(request, "revision")?;
            let mut step = Step::new(&["merge", "--no-edit", "--progress"]);
            if request.flag("no_ff") {
                step = step.arg("--no-ff");
            }
            summary = format!("Merge {rev} into {}", current.as_deref().unwrap_or("HEAD"));
            affected.push(format!("branch {}", need_branch()?));
            vec![step.arg(rev)]
        }
        "git.rebase" => {
            let onto = revision(request, "onto")?;
            let branch = need_branch()?;
            summary = format!("Replay the commits of {branch} onto {onto}");
            affected.push(format!("branch {branch}"));
            warnings.push("Rebasing replaces commits; if they were pushed, pushing again needs a force push, which Sorite does not do.".into());
            vec![Step::new(&["rebase", "--no-autosquash", &onto])]
        }
        "git.rebase-interactive" => {
            let base = revision(request, "base")?;
            let branch = need_branch()?;
            let todo = parse_rebase_plan(request.args.get("plan").map_or("", String::as_str))?;
            let dropped = todo.iter().filter(|(a, _, _)| a == "drop").count();
            if dropped > 0 {
                impact.destructive = true;
                warnings.push(format!(
                    "{dropped} commit(s) will be dropped (recoverable from the reflog for a while)."
                ));
            }
            summary = format!("Rewrite {} commit(s) of {branch} after {base}", todo.len());
            affected.push(format!("branch {branch}"));
            warnings.push("Rebasing replaces commits; if they were pushed, pushing again needs a force push, which Sorite does not do.".into());
            vec![Step::new(&["rebase", "-i", "--no-autosquash", &base])]
        }
        "git.cherry-pick" => {
            let rev = revision(request, "commit")?;
            summary = format!(
                "Apply commit {rev} on {}",
                current.as_deref().unwrap_or("HEAD")
            );
            vec![Step::new(&["cherry-pick", &rev])]
        }
        "git.revert" => {
            let rev = revision(request, "commit")?;
            summary = format!("Commit the reverse of {rev}");
            vec![Step::new(&["revert", "--no-edit", &rev])]
        }
        "git.continue" | "git.abort" => {
            let Target::Repository(repo) = target else {
                unreachable!()
            };
            let state = in_progress(repo)
                .into_iter()
                .find(|s| *s != InProgress::Bisect)
                .ok_or_else(|| VcsError::Refused("nothing is in progress".into()))?;
            let flag = if spec.id == "git.continue" {
                "--continue"
            } else {
                "--abort"
            };
            summary = format!(
                "{} the {}",
                if flag == "--continue" {
                    "Continue"
                } else {
                    "Abort"
                },
                state.id()
            );
            if flag == "--abort" {
                warnings.push("Aborting throws away the conflict resolutions made so far.".into());
            }
            vec![Step::new(&[state.id(), flag])]
        }
        "git.stash-push" => {
            let mut step = Step::new(&["stash", "push", "--quiet"]);
            if request.flag("untracked") {
                step = step.arg("--include-untracked");
            }
            if let Some(m) = request.get("message") {
                if m.contains('\n') {
                    return Err(VcsError::Refused("a stash message is one line".into()));
                }
                step = step.arg("-m").arg(m.to_owned());
            }
            summary = "Stash the working tree changes and restore a clean working tree".into();
            affected.push("the working tree".into());
            vec![step]
        }
        "git.stash-apply" => {
            let stash = stash_ref(request)?;
            let verb = if request.flag("pop") { "pop" } else { "apply" };
            summary = format!(
                "Apply {stash}{}",
                if verb == "pop" { " and remove it" } else { "" }
            );
            affected.push("the working tree".into());
            vec![Step::new(&["stash", verb, "--quiet", &stash])]
        }
        "git.stash-drop" => {
            let stash = stash_ref(request)?;
            summary = format!("Delete {stash}");
            affected.push(stash.clone());
            vec![Step::new(&["stash", "drop", "--quiet", &stash]).hardened()]
        }
        "git.tag-create" => {
            let name = ref_name(request, "name")?;
            let rev = match request.get("revision") {
                Some(_) => revision(request, "revision")?,
                None => "HEAD".into(),
            };
            affected.push(format!("tag {name}"));
            let message = request
                .args
                .get("message")
                .map(|m| m.trim_end())
                .unwrap_or("");
            if message.trim().is_empty() {
                impact = REFS;
                summary = format!("Create tag {name} at {rev}");
                vec![Step::new(&["tag", "--no-sign", "--", &name, &rev]).hardened()]
            } else {
                // Annotated: signing follows the user's `tag.gpgSign`.
                summary = format!("Create annotated tag {name} at {rev}");
                vec![
                    Step::new(&["tag", "-a", "--cleanup=strip"])
                        .args_input(&["-F", "-"], message)
                        .arg("--")
                        .arg(name)
                        .arg(rev),
                ]
            }
        }
        "git.bisect-start" => {
            let bad = match request.get("bad") {
                Some(_) => revision(request, "bad")?,
                None => "HEAD".into(),
            };
            let good = revision(request, "good")?;
            summary = format!("Search between good {good} and bad {bad} for the first bad commit");
            affected.push("the working tree".into());
            vec![Step::new(&["bisect", "start", &bad, &good, "--"])]
        }
        "git.bisect-good" | "git.bisect-bad" | "git.bisect-skip" | "git.bisect-reset" => {
            let verb = spec.id.trim_start_matches("git.bisect-");
            summary = match verb {
                "reset" => "End the bisect and return to the original branch".into(),
                v => format!("Mark the current commit {v}"),
            };
            vec![Step::new(&["bisect", verb])]
        }
        "git.submodule-list" => {
            summary = "List submodules: recorded and checked-out commits, changes".into();
            vec![
                Step::new(&["ls-files", "--stage", "-z", "--", "<submodule paths>"]).hardened(),
                Step::new(&["status", "--porcelain=v2", "(in each submodule)"]).hardened(),
            ]
        }
        "git.worktree-list" => {
            summary = "List the worktrees of this repository".into();
            vec![Step::new(&["worktree", "list", "--porcelain", "-z"]).hardened()]
        }
        "git.submodule-init" | "git.submodule-update" | "git.submodule-sync" => {
            let Target::Repository(repo) = target else {
                unreachable!()
            };
            let path = module_path(repo, request, false)?;
            let verb = spec.id.trim_start_matches("git.submodule-");
            let mut step = Step::new(&["submodule", verb]);
            if verb == "update" {
                step = step.arg("--progress").network();
                if flag_or_default("init") {
                    step = step.arg("--init");
                }
                warnings.push(
                    "Each submodule is checked out at the commit this repository records (a detached HEAD)"
                        .into(),
                );
            } else {
                step = step.hardened();
            }
            if verb != "init" && flag_or_default("recursive") {
                step = step.arg("--recursive");
                warnings.push("Nested submodules are included".into());
            }
            step = step.arg("--");
            let what = match &path {
                Some(p) => {
                    step = step.arg(p.clone());
                    format!("submodule {p}")
                }
                None => "every submodule".into(),
            };
            affected.push(what.clone());
            if verb == "init" {
                affected.push(".git/config (submodule URLs)".into());
            }
            summary = match verb {
                "init" => format!(
                    "Initialise {what} (copies its URL into this repository's configuration; nothing is downloaded)"
                ),
                "sync" => format!("Copy the URL of {what} from .gitmodules into the configuration"),
                _ => format!("Download and check out {what}"),
            };
            vec![step]
        }
        "git.submodule-add" => {
            let Target::Repository(repo) = target else {
                unreachable!()
            };
            let source = url(request, "url")?;
            let path = request
                .get("path")
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_owned();
            if !valid_module_path(&path) {
                return Err(VcsError::Refused(format!(
                    "`{path}` is not a folder in this repository"
                )));
            }
            if declared(&repo.root).iter().any(|d| d.path == path) {
                return Err(VcsError::Refused(format!("{path} is already a submodule")));
            }
            let into = modules::join(&repo.root, &path);
            if std::fs::read_dir(&into).is_ok_and(|mut d| d.next().is_some()) || into.is_file() {
                return Err(VcsError::Refused(format!(
                    "{} already exists",
                    into.display()
                )));
            }
            creates = Some(into);
            affected.push(format!(
                ".gitmodules: [submodule \"{path}\"] path = {path}, url = {}",
                ide_process::redact(&source)
            ));
            affected.push(format!("{path} (new submodule, staged in this repository)"));
            summary = format!(
                "Add {} as a submodule at {path}",
                ide_process::redact(&source)
            );
            vec![
                Step::new(&["submodule", "add", "--progress", "--"])
                    .arg(source)
                    .arg(path)
                    .network(),
            ]
        }
        "git.submodule-remove" => {
            let Target::Repository(repo) = target else {
                unreachable!()
            };
            let path = module_path(repo, request, true)?.expect("required");
            affected.push(format!(".gitmodules: the [submodule] entry for {path}"));
            affected.push(format!("{path} (its files and the recorded commit)"));
            warnings.push("Git refuses if the submodule has uncommitted changes; its repository data stays in .git/modules".into());
            summary = format!("Remove the submodule {path}");
            vec![
                Step::new(&["submodule", "deinit", "--"]).arg(path.clone()),
                Step::new(&["rm", "-q", "--"]).arg(path),
            ]
        }
        "git.worktree-add" => {
            let Target::Repository(repo) = target else {
                unreachable!()
            };
            let written = request.get("path").unwrap_or_default();
            if written.starts_with('-') || written.chars().any(char::is_control) {
                return Err(VcsError::Refused(format!("`{written}` is not a folder")));
            }
            let path = if Path::new(written).is_absolute() {
                PathBuf::from(written)
            } else {
                repo.root.parent().unwrap_or(&repo.root).join(written)
            };
            if std::fs::symlink_metadata(&path).is_ok() {
                return Err(VcsError::Refused(format!(
                    "{} already exists",
                    path.display()
                )));
            }
            let shown = path.to_string_lossy().into_owned();
            creates = Some(path);
            affected.push(shown.clone());
            match request.get("new_branch") {
                Some(_) => {
                    let new = ref_name(request, "new_branch")?;
                    let start = match request.get("branch") {
                        Some(_) => revision(request, "branch")?,
                        None => "HEAD".into(),
                    };
                    affected.push(format!("new branch {new}"));
                    summary =
                        format!("Create a worktree at {shown} on a new branch {new} from {start}");
                    vec![Step::new(&[
                        "worktree", "add", "-b", &new, "--", &shown, &start,
                    ])]
                }
                None => {
                    let branch = ref_name(request, "branch")?;
                    if let Some((_, at)) = checked_out(&repo.common_storage)
                        .into_iter()
                        .find(|(b, _)| *b == branch)
                    {
                        return Err(VcsError::Refused(format!(
                            "{branch} is already checked out in the worktree at {}; name a new branch instead",
                            at.display()
                        )));
                    }
                    summary = format!("Create a worktree at {shown} with {branch} checked out");
                    vec![Step::new(&["worktree", "add", "--", &shown, &branch])]
                }
            }
        }
        "git.worktree-remove" => {
            let Target::Repository(repo) = target else {
                unreachable!()
            };
            let chosen = request.get("worktree").unwrap_or_default();
            let canon = |p: &Path| super::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let found = linked_worktrees(&repo.common_storage)
                .into_iter()
                .find(|w| canon(w) == canon(Path::new(chosen)))
                .ok_or_else(|| {
                    VcsError::Refused(format!(
                        "{chosen} is not a linked worktree of this repository"
                    ))
                })?;
            if canon(&found) == canon(&repo.root) {
                return Err(VcsError::Refused(
                    "this is the worktree you are working in; remove it from another one".into(),
                ));
            }
            let shown = found.to_string_lossy().into_owned();
            affected.push(format!("{shown} (its folder)"));
            warnings.push(
                "Git refuses if the worktree has changes or untracked files; its branch is kept"
                    .into(),
            );
            summary = format!("Remove the worktree at {shown}");
            vec![Step::new(&["worktree", "remove", "--", &shown])]
        }
        "git.worktree-prune" => {
            summary = "Forget worktrees whose folders no longer exist".into();
            vec![Step::new(&["worktree", "prune", "-v"]).hardened()]
        }
        "git.stash-list" => {
            summary = "List stashes".into();
            vec![Step::new(&["stash", "list", "--format=%gd%x00%gs%x00%cr"]).hardened()]
        }
        "git.stash-show" => {
            let stash = stash_ref(request)?;
            summary = format!("Show {stash}");
            vec![
                Step::new(&[
                    "stash",
                    "show",
                    "--stat",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    &stash,
                ])
                .hardened(),
            ]
        }
        "git.tag-list" => {
            summary = "List tags".into();
            vec![
                Step::new(&[
                    "for-each-ref",
                    "--sort=-creatordate",
                    "--count=1000",
                    "--format=%(refname:short)%00%(objectname:short) %(contents:subject)%00%(creatordate:relative)",
                    "refs/tags",
                ])
                .hardened(),
            ]
        }
        "git.tag-show" => {
            let tag = ref_name(request, "tag")?;
            summary = format!("Show tag {tag}");
            vec![
                Step::new(&[
                    "show",
                    "--no-patch",
                    "--no-color",
                    "--no-show-signature",
                    "--format=fuller",
                    "--end-of-options",
                ])
                .arg(format!("refs/tags/{tag}"))
                .hardened(),
            ]
        }
        "git.reflog" => {
            let reference = match request.get("ref") {
                None | Some("HEAD") => "HEAD".to_owned(),
                Some(_) => ref_name(request, "ref")?,
            };
            summary = format!("Show where {reference} has been");
            vec![
                Step::new(&[
                    "reflog",
                    "show",
                    "-n",
                    "200",
                    "--format=%h%x00%gd: %gs%x00%cr",
                    "--end-of-options",
                    &reference,
                ])
                .hardened(),
            ]
        }
        other => {
            return Err(VcsError::Refused(format!("`{other}` is not implemented")));
        }
    };
    let mut repository_code = Vec::new();
    if impact.runs_repository_code {
        repository_code
            .push("Git hooks, filters and signing configured for this repository may run".into());
        if impact.network {
            repository_code
                .push("Credential helpers and SSH from your Git configuration may run".into());
        }
    }
    if steps.iter().any(|s| !s.mode_hardened) && !impact.runs_repository_code {
        // Every step that uses the configuration declares it.
        impact.runs_repository_code = true;
    }
    let plan = OperationPlan {
        operation: spec.id.clone(),
        label: spec.label.clone(),
        summary,
        commands: steps.iter().map(Step::display).collect(),
        affected,
        impact,
        repository_code,
        warnings,
        creates,
    };
    Ok(Planned { steps, plan })
}

impl Step {
    fn args_input(mut self, args: &[&str], input: &str) -> Self {
        for a in args {
            self.args.push((*a).to_owned());
        }
        self.input = Some(format!("{input}\n"));
        self
    }
}

/// `(action, commit, message)` lines of an interactive rebase plan.
pub fn parse_rebase_plan(text: &str) -> Result<Vec<(String, String, Option<String>)>, VcsError> {
    let mut todo = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut parts = line.splitn(3, ' ');
        let action = parts.next().unwrap_or_default();
        let commit = parts.next().unwrap_or_default();
        let message = parts.next().map(str::trim).filter(|m| !m.is_empty());
        if !REBASE_ACTIONS.contains(&action) {
            return Err(VcsError::Refused(format!(
                "`{action}` is not a rebase action"
            )));
        }
        if commit.len() < 7 || commit.len() > 64 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(VcsError::Refused(format!("`{commit}` is not a commit id")));
        }
        if action == "reword" && message.is_none() {
            return Err(VcsError::Refused(format!(
                "reword {commit} needs the new message"
            )));
        }
        todo.push((
            action.to_owned(),
            commit.to_owned(),
            message.map(str::to_owned),
        ));
        if todo.len() > MAX_REBASE_COMMITS {
            return Err(VcsError::Refused("too many commits to rebase".into()));
        }
    }
    if todo.is_empty() {
        return Err(VcsError::Refused("the rebase plan is empty".into()));
    }
    if matches!(todo[0].0.as_str(), "squash" | "fixup") {
        return Err(VcsError::Refused(
            "the first commit cannot be squashed into an earlier one".into(),
        ));
    }
    Ok(todo)
}

fn valid_folder_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.starts_with('-')
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(|c| c.is_control())
        && !name.eq_ignore_ascii_case(".git")
}

/// `https://host/team/app.git` → `app`.
fn default_clone_name(url: &str) -> Option<String> {
    let last = url.trim_end_matches('/').rsplit(['/', ':', '\\']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    valid_folder_name(name).then(|| name.to_owned())
}

impl GitProvider {
    fn git_path(&self) -> Result<&Path, VcsError> {
        self.git()
            .ok_or_else(|| VcsError::ToolMissing("Git".into()))
    }

    /// Values for an argument source.
    pub(super) fn list_choices(
        &self,
        repo: &Repository,
        source: &str,
        request: &OperationRequest,
        ctx: &StatusContext,
    ) -> Result<Vec<Choice>, VcsError> {
        if source == "git.pull-modes" {
            return Ok(vec![
                Choice::new("ff-only", "Fast-forward only"),
                Choice::new("merge", "Merge"),
                Choice::new("rebase", "Rebase local commits"),
            ]);
        }
        let git = self.git_path()?;
        let operation = self.next_operation();
        let filters = command::named_programs(git, &repo.root, &repo.storage, ctx, operation)?;
        let run = |args: &[&str]| -> Result<String, VcsError> {
            let out = command::run(
                git,
                &repo.root,
                &repo.storage,
                &filters,
                args,
                ctx,
                operation,
            )?;
            Ok(String::from_utf8_lossy(&out).into_owned())
        };
        let refs = |patterns: &[&str], strip_remote_name: bool| -> Result<Vec<Choice>, VcsError> {
            let mut args = vec![
                "for-each-ref",
                "--count=1000",
                "--sort=-committerdate",
                "--format=%(refname:short)%00%(objectname:short) %(contents:subject)",
            ];
            args.extend_from_slice(patterns);
            let mut out = Vec::new();
            for line in run(&args)?.lines() {
                let mut parts = line.splitn(2, '\0');
                let name = parts.next().unwrap_or_default();
                if name.is_empty() || name.ends_with("/HEAD") {
                    continue;
                }
                let value = if strip_remote_name {
                    match name.split_once('/') {
                        Some((_, b)) => b,
                        None => continue,
                    }
                } else {
                    name
                };
                out.push(Choice::new(value, value).detail(parts.next().unwrap_or_default()));
            }
            Ok(out)
        };
        let mut choices = match source {
            "git.branches" => refs(&["refs/heads"], false)?,
            "git.remote-branches" => refs(&["refs/remotes"], false)?,
            "git.remote-branch-names" => {
                let mut c = refs(&["refs/remotes"], true)?;
                c.dedup_by(|a, b| a.value == b.value);
                c
            }
            "git.switch-targets" => {
                let mut c = refs(&["refs/heads"], false)?;
                let local: Vec<String> = c.iter().map(|c| c.value.clone()).collect();
                for remote in refs(&["refs/remotes"], true)? {
                    if !local.contains(&remote.value) {
                        let detail = format!(
                            "creates a local branch tracking the remote one · {}",
                            remote.detail.clone().unwrap_or_default()
                        );
                        c.push(Choice::new(remote.value.clone(), remote.label).detail(detail));
                    }
                }
                c
            }
            "git.tags" => refs(&["refs/tags"], false)?,
            "git.revisions" => refs(&["refs/heads", "refs/remotes", "refs/tags"], false)?,
            // Each remote with its fetch address, credentials removed
            // (hosted services above Git match these, Phase 3 037).
            "git.remote-urls" => run(&["remote", "-v"])?
                .lines()
                .filter_map(|l| {
                    let (name, rest) = l.split_once('\t')?;
                    let url = rest.strip_suffix(" (fetch)")?;
                    valid_remote_name(name)
                        .then(|| Choice::new(name, name).detail(ide_process::redact(url)))
                })
                .collect(),
            "git.remotes" => run(&["remote"])?
                .lines()
                .filter(|l| valid_remote_name(l))
                .map(|l| Choice::new(l, l))
                .collect(),
            "git.stashes" => run(&["stash", "list", "--format=%gd%x00%gs"])?
                .lines()
                .filter_map(|l| {
                    let (id, subject) = l.split_once('\0')?;
                    Some(Choice::new(id, id).detail(subject))
                })
                .collect(),
            "git.commits" => run(&[
                "log",
                "-n",
                "200",
                "--no-show-signature",
                "--format=%H%x00%h %s%x00%an, %cr",
            ])?
            .lines()
            .filter_map(|l| {
                let mut p = l.split('\0');
                Some(Choice::new(p.next()?, p.next()?).detail(p.next().unwrap_or_default()))
            })
            .collect(),
            "git.submodule-paths" => declared(&repo.root)
                .into_iter()
                .map(|d| {
                    let detail = d
                        .url
                        .as_deref()
                        .map(ide_process::redact)
                        .unwrap_or_default();
                    Choice::new(d.path.clone(), d.path).detail(detail)
                })
                .collect(),
            "git.worktrees" => {
                let here = super::canonicalize(&repo.root).unwrap_or_else(|_| repo.root.clone());
                linked_worktrees(&repo.common_storage)
                    .into_iter()
                    .filter(|w| super::canonicalize(w).unwrap_or_else(|_| w.clone()) != here)
                    .map(|w| {
                        let s = w.to_string_lossy().into_owned();
                        Choice::new(s.clone(), s)
                    })
                    .collect()
            }
            "git.rebase-todo" => {
                let base = revision(request, "base")?;
                rebase_commits(&run, &base)?
            }
            other => return Err(VcsError::Refused(format!("unknown source `{other}`"))),
        };
        choices.truncate(MAX_ITEMS);
        Ok(choices)
    }

    /// Run a planned request.
    pub(super) fn run_planned(
        &self,
        target: Target<'_>,
        request: &OperationRequest,
        ctx: &OperationContext,
    ) -> Result<OperationOutcome, VcsError> {
        let Planned { steps, plan } = plan(target, request)?;
        if plan.impact.runs_repository_code && !ctx.consent.repository_code {
            return Err(VcsError::Refused(format!(
                "{} may run code this repository controls; allow running workspace code for this folder first",
                plan.label
            )));
        }
        if plan.operation == "git.submodule-list"
            && let Target::Repository(repo) = target
        {
            let recursive = request.get("recursive").is_none_or(|v| v == "true");
            let items: Vec<Choice> = self
                .submodules(repo, recursive, &ctx.status)?
                .iter()
                .map(|s| s.item())
                .collect();
            return Ok(OperationOutcome {
                message: format!("{}: {} item(s)", plan.label, items.len()),
                items,
                ..OperationOutcome::default()
            });
        }
        let git = self.git_path()?;
        let operation = self.next_operation();
        let (cwd, repo) = match target {
            Target::Repository(r) => (r.root.clone(), Some(r)),
            Target::Folder(dir) => (dir.to_path_buf(), None),
        };
        let filters = match repo {
            Some(r) if steps.iter().any(|s| s.mode_hardened) => {
                command::named_programs(git, &r.root, &r.storage, &ctx.status, operation)?
            }
            _ => Vec::new(),
        };
        // Interactive rebase: the plan, written where only this run reads it.
        let mut scratch: Option<tempfile::TempDir> = None;
        let mut extra: Vec<(String, String)> = Vec::new();
        if plan.operation == "git.rebase-interactive"
            && let Some(repo) = repo
        {
            let (dir, env) = self.prepare_rebase(repo, request, git, &filters, ctx, operation)?;
            scratch = Some(dir);
            extra = env;
        }
        let mut output = Vec::new();
        let mut last: Option<OperationRun> = None;
        for step in &steps {
            let mode = if step.mode_hardened {
                Mode::Hardened(filters.clone())
            } else {
                Mode::Consented
            };
            let mut args: Vec<&str> = Vec::new();
            if !step.mode_hardened {
                for setting in &self.operation_config {
                    args.push("-c");
                    args.push(setting);
                }
            }
            args.extend(step.args.iter().map(String::as_str));
            let env: Vec<(&str, &str)> = extra
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            let run = command::run_operation(
                git,
                &cwd,
                repo.map(|r| (r.root.as_path(), r.storage.as_path())),
                &mode,
                &args,
                &env,
                step.input.clone().map(String::into_bytes),
                ctx,
                if step.network {
                    NETWORK_DEADLINE
                } else {
                    LOCAL_DEADLINE
                },
                operation,
            )?;
            output.extend(run.lines());
            let ok = run.success;
            last = Some(run);
            if !ok {
                break;
            }
        }
        drop(scratch);
        let run = last.expect("every plan has a step");
        let mut outcome = OperationOutcome {
            output: crate::operation::bounded_output(output.iter().map(String::as_str)),
            ..OperationOutcome::default()
        };
        if plan.impact.read_only && run.success {
            outcome.items = inspection_items(&plan.operation, &run);
            outcome.message = format!("{}: {} item(s)", plan.label, outcome.items.len());
            if plan.operation == "git.worktree-list"
                && let Some(repo) = repo
            {
                outcome.items =
                    modules::worktree_items(&modules::parse_worktrees(&run.stdout), &repo.root);
                outcome.message = format!(
                    "{} worktree(s). {}",
                    outcome.items.len(),
                    modules::sharing_note(repo)
                );
            }
            return Ok(outcome);
        }
        if let Some(repo) = repo {
            let conflicts = self.conflicts(repo, git, ctx, operation);
            let state = in_progress(repo)
                .into_iter()
                .find(|s| *s != InProgress::Bisect);
            if !run.success && (state.is_some() || !conflicts.is_empty()) {
                outcome.interrupted = state.map(|s| s.id().to_owned());
                outcome.message = match state {
                    Some(s) => format!(
                        "{} stopped with conflicts in {} file(s): resolve them, then continue or abort",
                        s.label(),
                        conflicts.len()
                    ),
                    None => format!(
                        "{} left conflicts in {} file(s) to resolve",
                        plan.label,
                        conflicts.len()
                    ),
                };
                outcome.conflicts = conflicts;
                return Ok(outcome);
            }
        }
        if !run.success {
            return Err(VcsError::Failed(explain_failure(&plan, &run)));
        }
        outcome.message = success_message(&plan, &run);
        Ok(outcome)
    }

    /// Files with a conflict, from the index alone: a comparison with the
    /// files on disk would run filters.
    fn conflicts(
        &self,
        repo: &Repository,
        git: &Path,
        ctx: &OperationContext,
        operation: u64,
    ) -> Vec<PathBuf> {
        command::run(
            git,
            &repo.root,
            &repo.storage,
            &[],
            &["ls-files", "--unmerged", "-z"],
            &ctx.status,
            operation,
        )
        .map(|out| {
            // `<mode> <object> <stage>\t<path>`, up to three for a file.
            let mut paths: Vec<&[u8]> = out
                .split(|b| *b == 0)
                .filter_map(|entry| {
                    let tab = entry.iter().position(|b| *b == b'\t')?;
                    Some(&entry[tab + 1..])
                })
                .collect();
            paths.dedup();
            paths
                .into_iter()
                .take(MAX_ITEMS)
                .map(|p| {
                    String::from_utf8_lossy(p)
                        .split('/')
                        .fold(repo.root.clone(), |acc, c| acc.join(c))
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Write the rebase plan and the reworded messages; return the
    /// variables that make Git use them.
    fn prepare_rebase(
        &self,
        repo: &Repository,
        request: &OperationRequest,
        git: &Path,
        filters: &[String],
        ctx: &OperationContext,
        operation: u64,
    ) -> Result<(tempfile::TempDir, Vec<(String, String)>), VcsError> {
        let todo = parse_rebase_plan(request.args.get("plan").map_or("", String::as_str))?;
        let base = revision(request, "base")?;
        // The plan must name exactly the commits the rebase will replay,
        // so nothing is dropped by omission and nothing else is picked.
        let run = |args: &[&str]| -> Result<String, VcsError> {
            let out = command::run(
                git,
                &repo.root,
                &repo.storage,
                filters,
                args,
                &ctx.status,
                operation,
            )?;
            Ok(String::from_utf8_lossy(&out).into_owned())
        };
        let commits = rebase_commits(&run, &base)?;
        let resolve = |short: &str| -> Option<&Choice> {
            commits.iter().find(|c| c.value.starts_with(short))
        };
        let mut seen = std::collections::HashSet::new();
        for (_, commit, _) in &todo {
            let full = resolve(commit).ok_or_else(|| {
                VcsError::Stale(format!(
                    "commit {commit} is not after {base} any more; the plan"
                ))
            })?;
            if !seen.insert(full.value.clone()) {
                return Err(VcsError::Refused(format!("{commit} is in the plan twice")));
            }
        }
        if seen.len() != commits.len() {
            return Err(VcsError::Stale(format!(
                "the commits after {base} changed; the plan"
            )));
        }
        let mut folder = tempfile::Builder::new();
        folder.prefix("sorite-rebase-");
        // The messages are the person's until the commits are made.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            folder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = folder
            .tempdir()
            .map_err(|e| VcsError::Failed(e.to_string()))?;
        let mut lines = String::new();
        for (i, (action, commit, message)) in todo.iter().enumerate() {
            let full = &resolve(commit).expect("checked").value;
            if action == "reword" {
                let file = dir.path().join(format!("message-{i}"));
                std::fs::write(
                    &file,
                    format!("{}\n", message.as_deref().unwrap_or_default()),
                )
                .map_err(|e| VcsError::Failed(e.to_string()))?;
                lines.push_str(&format!("pick {full}\n"));
                lines.push_str(&format!(
                    "exec {} commit --amend --only --no-verify --cleanup=strip -F {}\n",
                    sh_quote(&git.to_string_lossy()),
                    sh_quote(&file.to_string_lossy())
                ));
            } else {
                lines.push_str(&format!("{action} {full}\n"));
            }
        }
        let plan_file = dir.path().join("todo");
        std::fs::write(&plan_file, lines).map_err(|e| VcsError::Failed(e.to_string()))?;
        // Git runs the sequence editor with the shell; only shell built-ins
        // are used, so it works with Git for Windows' shell too.
        let editor = format!(
            "sorite_plan() {{ while IFS= read -r l || [ -n \"$l\" ]; do printf '%s\\n' \"$l\"; done < {} > \"$1\"; }}; sorite_plan",
            sh_quote(&plan_file.to_string_lossy())
        );
        Ok((dir, vec![("GIT_SEQUENCE_EDITOR".into(), editor)]))
    }
}

/// Quote for a POSIX shell.
fn sh_quote(s: &str) -> String {
    let s = s.replace('\\', "/");
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The commits a rebase onto `base` replays, oldest first.
fn rebase_commits(
    run: &dyn Fn(&[&str]) -> Result<String, VcsError>,
    base: &str,
) -> Result<Vec<Choice>, VcsError> {
    let range = format!("{base}..HEAD");
    let out = run(&[
        "log",
        "--reverse",
        "--no-merges",
        "--no-show-signature",
        "-n",
        "501",
        "--format=%H%x00%h %s",
        "--end-of-options",
        &range,
    ])?;
    let commits: Vec<Choice> = out
        .lines()
        .filter_map(|l| {
            let (id, label) = l.split_once('\0')?;
            Some(Choice::new(id, label))
        })
        .collect();
    if commits.len() > MAX_REBASE_COMMITS {
        return Err(VcsError::Refused("too many commits to rebase".into()));
    }
    Ok(commits)
}

fn inspection_items(operation: &str, run: &OperationRun) -> Vec<Choice> {
    let out = String::from_utf8_lossy(&run.stdout);
    let items: Vec<Choice> = match operation {
        "git.stash-list" | "git.tag-list" | "git.reflog" => out
            .lines()
            .filter_map(|l| {
                let mut p = l.split('\0');
                let id = p.next()?;
                let label = p.next().unwrap_or(id);
                Some(Choice::new(id, label).detail(p.next().unwrap_or_default()))
            })
            .collect(),
        _ => out
            .lines()
            .enumerate()
            .map(|(i, l)| Choice::new(i.to_string(), ide_process::redact(l)))
            .collect(),
    };
    items.into_iter().take(MAX_ITEMS).collect()
}

fn explain_failure(plan: &OperationPlan, run: &OperationRun) -> String {
    let all = run.stderr.join("\n");
    if let Some(lock) = command::held_lock(&run.stderr) {
        return format!(
            "{} failed: {} ({lock} exists); try again when it finishes",
            plan.label,
            command::LOCKED
        );
    }
    if plan.impact.network
        && (all.contains("Authentication failed")
            || all.contains("could not read Username")
            || all.contains("could not read Password")
            || all.contains("Permission denied (publickey")
            || all.contains("terminal prompts disabled")
            || all.contains("403"))
    {
        return format!(
            "{} failed: the remote refused the credentials. Sorite never asks for passwords; set up a credential helper or SSH key for this remote",
            plan.label
        );
    }
    if all.contains("[rejected]") || all.contains("non-fast-forward") {
        return format!(
            "{} was rejected: the remote has commits this branch does not. Pull first; Sorite never forces",
            plan.label
        );
    }
    if all.contains("not fully merged") {
        return format!(
            "{}: the branch is not fully merged, so it was kept",
            plan.label
        );
    }
    format!("{} failed: {}", plan.label, run.failure())
}

/// Git's "first bad commit" line, the same across versions (newer Git
/// releases quote the term: `is the first 'bad' commit`).
fn first_bad_line(out: &str) -> Option<String> {
    out.lines()
        .map(str::trim)
        .find(|l| {
            let plain = l.replace('\'', "");
            plain.contains(" is the first ") && plain.ends_with(" commit")
        })
        .map(|l| l.replace('\'', ""))
}

fn success_message(plan: &OperationPlan, run: &OperationRun) -> String {
    if plan.operation.starts_with("git.bisect") {
        let out = String::from_utf8_lossy(&run.stdout);
        if let Some(line) = first_bad_line(&out) {
            return line;
        }
        if let Some(line) = out.lines().find(|l| l.starts_with("Bisecting:")) {
            return line.trim().to_owned();
        }
    }
    format!("{}: done", plan.summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_bad_commit_reads_the_same_in_every_git() {
        for out in [
            "abc is the first bad commit\ncommit abc\n",
            "abc is the first 'bad' commit\ncommit abc\n",
        ] {
            assert_eq!(
                first_bad_line(out).as_deref(),
                Some("abc is the first bad commit")
            );
        }
        assert!(first_bad_line("Bisecting: 3 revisions left").is_none());
    }

    #[test]
    fn ref_names_follow_git_rules() {
        for good in ["main", "feature/x", "v1.0", "a-b_c"] {
            assert!(valid_ref_name(good), "{good}");
        }
        for bad in [
            "", "-x", "a..b", "a b", "a~1", "x^", "a:b", "a?", "a*", "a[", "a\\b", ".x", "x/.y",
            "x.lock", "x/", "/x", "@", "a@{1}", "x.", "a//b", "HEAD",
        ] {
            assert!(!valid_ref_name(bad), "{bad}");
        }
        assert!(!valid_remote_name("a/b"));
    }

    #[test]
    fn urls_never_run_commands() {
        for good in [
            "https://example.com/r.git",
            "git@example.com:team/r.git",
            "/srv/git/r.git",
            "file:///srv/r",
            "C:\\repos\\r",
        ] {
            assert!(valid_url(good), "{good}");
        }
        for bad in [
            "ext::sh -c touch",
            "EXT::x",
            "fd::3",
            "-uhelp",
            "a b",
            "custom::thing",
        ] {
            assert!(!valid_url(bad), "{bad}");
        }
    }

    #[test]
    fn clone_names_come_from_the_url() {
        assert_eq!(
            default_clone_name("https://h/team/app.git").as_deref(),
            Some("app")
        );
        assert_eq!(default_clone_name("git@h:team/app").as_deref(), Some("app"));
        assert_eq!(default_clone_name("https://h/").as_deref(), Some("h"));
        assert_eq!(default_clone_name("x/.git"), None);
    }

    #[test]
    fn rebase_plans_are_checked() {
        let plan =
            parse_rebase_plan("pick 1234567\nreword 89abcde New message\n\nfixup 1111111").unwrap();
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[1].2.as_deref(), Some("New message"));
        for bad in [
            "",
            "edit 1234567",
            "pick zzz",
            "reword 1234567",
            "squash 1234567",
            "exec 1234567",
        ] {
            assert!(parse_rebase_plan(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn destructive_requests_are_refused_before_anything_runs() {
        let repo = Repository {
            provider: "git".into(),
            root: PathBuf::from("/r"),
            storage: PathBuf::from("/r/.git"),
            common_storage: PathBuf::from("/r/.git"),
            working_tree: true,
            initialised: true,
            read_only: false,
            labels: Vec::new(),
            revision: Some("main".into()),
        };
        let t = Target::Repository(&repo);
        let push = OperationRequest::new("git.push")
            .arg("remote", "origin")
            .arg("force", "true");
        assert!(matches!(plan(t, &push), Err(VcsError::Refused(m)) if m.contains("never forces")));
        let push = OperationRequest::new("git.push")
            .arg("remote", "origin")
            .arg("branch", "+main");
        assert!(plan(t, &push).is_err());
        assert!(plan(t, &OperationRequest::new("git.reset")).is_err());
        assert!(plan(t, &OperationRequest::new("git.clean")).is_err());
        let del = OperationRequest::new("git.branch-delete").arg("branch", "main");
        assert!(matches!(plan(t, &del), Err(VcsError::Refused(m)) if m.contains("current branch")));
        let del = plan(
            t,
            &OperationRequest::new("git.branch-delete").arg("branch", "old"),
        )
        .unwrap();
        assert_eq!(del.steps[0].args, ["branch", "-d", "--", "old"]);
        let push = plan(
            t,
            &OperationRequest::new("git.push").arg("remote", "origin"),
        )
        .unwrap();
        assert!(push.plan.impact.network && push.plan.impact.needs_confirmation());
        assert_eq!(
            push.steps[0].args.last().unwrap(),
            "refs/heads/main:refs/heads/main"
        );
        let add = plan(
            t,
            &OperationRequest::new("git.remote-add")
                .arg("name", "o")
                .arg("url", "https://u:secret@h/r.git"),
        )
        .unwrap();
        assert!(!add.plan.summary.contains("secret"));
        assert!(!add.plan.commands.iter().any(|c| c.contains("secret")));
        assert!(!add.plan.impact.runs_repository_code);
    }
}
