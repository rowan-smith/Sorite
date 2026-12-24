//! Version control and package proposals in agent sessions (AG-015). Glue
//! at the composition root: it joins the agent sessions subsystem with the
//! version control subsystem through their existing entry points.
//!
//! An agent proposes a **change set**: which changed files to stage and a
//! commit message. The person reviews it on the session's card; **Use in
//! Commit** stages exactly those files through the provider's own change
//! action (as the Version Control window's Stage does) and puts the
//! message in the commit box. The person commits. Nothing here commits,
//! pushes, switches, rebases, resets, installs, updates or publishes.
//!
//! Manifest edits are ordinary edit proposals (`sorite.propose_edit`):
//! approving one changes the manifest text only, and nothing installs.

use std::path::{Component, Path, PathBuf};

use ide_contracts::CallContext;
use ide_contracts::wire::{AgentSessionId, ContractError};
use serde::Serialize;

use crate::Ide;
use crate::access::{AccessClass, Request, agent_refusal_error};
use crate::agent_sessions::AgentRefusal;

/// Files one change set names.
pub const MAX_COMMIT_PATHS: usize = 64;
/// Longest commit message.
pub const MAX_COMMIT_MESSAGE_BYTES: usize = 4096;
/// Change sets one session keeps; the oldest one the person has decided
/// on goes first, and while all are waiting a new one is refused.
pub const MAX_COMMIT_PROPOSALS: usize = 8;

/// Where a change set is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CommitProposalState {
    Waiting,
    Used,
    Dismissed,
}

/// A change set an agent proposed: files to stage and a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitProposal {
    pub id: u64,
    /// The repository the files are in.
    pub repository: PathBuf,
    /// Absolute paths of changed files.
    pub paths: Vec<PathBuf>,
    pub message: String,
    pub state: CommitProposalState,
}

fn refused(why: impl Into<String>) -> ContractError {
    agent_refusal_error(&AgentRefusal::Denied(why.into()))
}

/// `rel` (workspace-relative, as the tools take it) made absolute, when it
/// is a plain relative path.
pub(crate) fn tool_path_of(ide: &Ide, rel: &str) -> Option<PathBuf> {
    plain(rel).then(|| ide.tool_path(rel))
}

fn plain(rel: &str) -> bool {
    let path = Path::new(rel);
    !rel.is_empty()
        && !path.is_absolute()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

impl Ide {
    /// A workspace-relative path as the tools take it (root label first
    /// when several folders are open), made absolute.
    pub(crate) fn tool_path(&self, rel: &str) -> PathBuf {
        let (root, relative) = self.plan_root(rel);
        root.join(relative)
    }

    /// Propose a change set: `paths` (workspace-relative, as the other
    /// tools take them) are changed files of one repository; `message` is
    /// the commit message. Kept for the person; nothing is staged until
    /// they use it.
    pub fn agent_propose_commit(
        &mut self,
        cx: &CallContext,
        paths: &[String],
        message: &str,
    ) -> Result<u64, ContractError> {
        let session = cx
            .agent_session()
            .map(|b| b.session)
            .ok_or_else(|| refused("this is made only in an agent session"))?;
        let first = paths
            .first()
            .filter(|p| plain(p))
            .map(|p| self.tool_path(p));
        let first: Option<PathBuf> = first;
        let mut request = Request::new(AccessClass::Proposal);
        if let Some(first) = first.as_deref() {
            request = request.at(first);
        }
        self.agent_call(cx, request, "vcs.proposeCommit")?;
        if paths.is_empty() || paths.len() > MAX_COMMIT_PATHS {
            return Err(refused(format!(
                "a change set names 1 to {MAX_COMMIT_PATHS} files"
            )));
        }
        let message = message.trim_end();
        if message.trim().is_empty() {
            return Err(refused("a change set needs a commit message"));
        }
        if message.len() > MAX_COMMIT_MESSAGE_BYTES || message.contains('\0') {
            return Err(refused(format!(
                "the message must be text of at most {MAX_COMMIT_MESSAGE_BYTES} bytes"
            )));
        }
        let first_root = first
            .as_deref()
            .and_then(|f| self.owner_root(f))
            .map(|r| r.root().to_path_buf());
        let mut repository: Option<PathBuf> = None;
        let mut full = Vec::with_capacity(paths.len());
        for rel in paths {
            if !plain(rel) {
                return Err(refused(format!(
                    "`{rel}` must be a relative path inside the workspace"
                )));
            }
            let path = self.tool_path(rel);
            let relative = self.relative_in_root(&path).unwrap_or_default();
            if let Some(reason) = self.ai_exclusion(&relative) {
                return Err(refused(format!("`{rel}`: refused ({reason})")));
            }
            // The access check covered the first file's folder.
            if self.owner_root(&path).map(|r| r.root().to_path_buf()) != first_root {
                return Err(refused("a change set covers files of one folder"));
            }
            let Some(status) = self.vcs_path_status(&path).filter(|s| !s.inherited) else {
                return Err(refused(format!("`{rel}` has no changes to commit")));
            };
            if matches!(
                status.change,
                ide_vcs::Change::Ignored | ide_vcs::Change::Conflicted
            ) {
                return Err(refused(format!(
                    "`{rel}` is {}; it is not proposed for a commit",
                    status.change.id()
                )));
            }
            match &repository {
                Some(r) if *r != status.repo_root => {
                    return Err(refused("a change set covers one repository"));
                }
                Some(_) => {}
                None => repository = Some(status.repo_root.clone()),
            }
            if !full.contains(&path) {
                full.push(path);
            }
        }
        let repository = repository.expect("one path at least");
        self.store_commit_proposal(session, repository, full, message.to_owned())
    }

    fn store_commit_proposal(
        &mut self,
        session: AgentSessionId,
        repository: PathBuf,
        paths: Vec<PathBuf>,
        message: String,
    ) -> Result<u64, ContractError> {
        self.with_agent_sessions(|a, cx| {
            let commits = a
                .commits_mut(session)
                .ok_or_else(|| refused("no such agent session"))?;
            if commits.len() >= MAX_COMMIT_PROPOSALS {
                let Some(done) = commits
                    .iter()
                    .position(|c| c.state != CommitProposalState::Waiting)
                else {
                    return Err(refused(format!(
                        "{MAX_COMMIT_PROPOSALS} change sets are waiting for the person"
                    )));
                };
                commits.remove(done);
            }
            let id = commits.iter().map(|c| c.id).max().unwrap_or(0) + 1;
            commits.push(CommitProposal {
                id,
                repository,
                paths,
                message,
                state: CommitProposalState::Waiting,
            });
            cx.mark(crate::invalidations::Invalidation::AgentSessions);
            Ok(id)
        })
        .unwrap_or_else(|| Err(refused("agent sessions are off")))
    }

    /// The person uses change set `id` of session `session`: each of its
    /// files that still has changes is staged through the provider's own
    /// change action, and the message is returned for the commit box.
    /// Files without changes now are skipped and named in the second
    /// value. The person commits; nothing here does.
    pub fn use_agent_commit_proposal(
        &mut self,
        session: AgentSessionId,
        id: u64,
    ) -> Result<(String, Vec<String>), String> {
        let proposal = self
            .agent_session(session)
            .and_then(|s| s.commits.into_iter().find(|c| c.id == id))
            .ok_or("this change set is gone")?;
        if proposal.state != CommitProposalState::Waiting {
            return Err("this change set was already used or dismissed".into());
        }
        let mut skipped = Vec::new();
        for path in &proposal.paths {
            let name = self
                .relative_display(path)
                .unwrap_or_else(|| path.display().to_string());
            if self.vcs_path_status(path).is_none_or(|s| s.inherited) {
                skipped.push(name);
                continue;
            }
            let action = self.vcs_file_offer(path).and_then(|o| {
                o.actions
                    .into_iter()
                    .find(|a| {
                        a.right == ide_vcs::Side::Working
                            && a.apply == ide_vcs::diff::Apply::TakeIntoLeft
                    })
                    .map(|a| a.id)
            });
            let Some(action) = action else {
                return Err(format!(
                    "{name}: the repository offers no way to stage it here"
                ));
            };
            self.vcs_apply_change(path, &action, None, None)
                .map_err(|e| format!("{name}: {e}"))?;
        }
        self.set_commit_state(session, id, CommitProposalState::Used);
        Ok((proposal.message, skipped))
    }

    /// The person dismisses change set `id`.
    pub fn dismiss_agent_commit_proposal(&mut self, session: AgentSessionId, id: u64) -> bool {
        self.set_commit_state(session, id, CommitProposalState::Dismissed)
    }

    fn set_commit_state(
        &mut self,
        session: AgentSessionId,
        id: u64,
        state: CommitProposalState,
    ) -> bool {
        self.with_agent_sessions(|a, cx| {
            let Some(c) = a
                .commits_mut(session)
                .and_then(|c| c.iter_mut().find(|c| c.id == id))
                .filter(|c| c.state == CommitProposalState::Waiting)
            else {
                return false;
            };
            c.state = state;
            cx.mark(crate::invalidations::Invalidation::AgentSessions);
            true
        })
        .unwrap_or(false)
    }

    /// The state of the session's change set `id`, for the agent.
    pub fn agent_commit_proposal_state(
        &mut self,
        cx: &CallContext,
        id: u64,
    ) -> Result<CommitProposalState, ContractError> {
        let session = cx
            .agent_session()
            .map(|b| b.session)
            .ok_or_else(|| refused("this is made only in an agent session"))?;
        self.agent_call(
            cx,
            Request::new(AccessClass::Query(ide_contracts::Sensitivity::Structure)),
            "vcs.commitProposalState",
        )?;
        self.agent_session(session)
            .and_then(|s| s.commits.into_iter().find(|c| c.id == id))
            .map(|c| c.state)
            .ok_or_else(|| refused(format!("no change set {id} in this session")))
    }
}
