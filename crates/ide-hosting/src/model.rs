//! The neutral model: what any hosted service shows of a repository's
//! change requests (pull requests, merge requests).

use crate::patch::Hunk;

/// One installation of a service: `github.com`, `gitlab.com`, or one the
/// person configured (GitHub Enterprise Server, a self-managed GitLab).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Instance {
    /// The provider's local id (`github`, `gitlab`).
    pub provider: String,
    /// The web address people open (`https://github.com`), without a
    /// trailing slash.
    pub web: String,
    /// The API base requests are sent to (`https://api.github.com`),
    /// without a trailing slash.
    pub api: String,
}

impl Instance {
    pub fn new(provider: &str, web: &str, api: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            web: web.trim_end_matches('/').to_owned(),
            api: api.trim_end_matches('/').to_owned(),
        }
    }

    /// The web address's host (and port, when it is not the default),
    /// lower case: what a remote address is matched against.
    pub fn host(&self) -> String {
        let rest = self.web.split_once("://").map_or(&*self.web, |(_, r)| r);
        rest.split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .rsplit('@')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    }
}

/// A repository on a service, found from one of a local repository's
/// remotes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HostedRepo {
    pub instance: Instance,
    /// The repository's path on the service (`owner/name`, or
    /// `group/subgroup/name` on GitLab), checked by [`crate::remote`].
    pub path: String,
}

impl HostedRepo {
    /// The repository's web page.
    pub fn web_url(&self) -> String {
        format!("{}/{}", self.instance.web, self.path)
    }
}

/// Which change requests to list: the same four states on every
/// provider (ADR 0094 D3). A provider without a filter of its own for a
/// state lists a broader state and keeps only the matching items,
/// reporting that on the page ([`Page::incomplete`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum StateFilter {
    #[default]
    Open,
    Merged,
    /// Closed without being merged.
    ClosedUnmerged,
    All,
}

impl StateFilter {
    pub const ALL: [StateFilter; 4] = [
        StateFilter::Open,
        StateFilter::Merged,
        StateFilter::ClosedUnmerged,
        StateFilter::All,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StateFilter::Open => "Open",
            StateFilter::Merged => "Merged",
            StateFilter::ClosedUnmerged => "Closed without merge",
            StateFilter::All => "All",
        }
    }

    /// Whether a change request in `state` belongs in this list.
    pub fn matches(self, state: ChangeState) -> bool {
        match self {
            StateFilter::Open => state == ChangeState::Open,
            StateFilter::Merged => state == ChangeState::Merged,
            StateFilter::ClosedUnmerged => state == ChangeState::Closed,
            StateFilter::All => true,
        }
    }
}

/// Where a change request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeState {
    Open,
    Closed,
    Merged,
    /// A state this build does not know, shown as the service named it.
    Other,
}

/// A pull request (GitHub) or merge request (GitLab).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRequest {
    /// The number people use (`#12`, `!12`).
    pub number: u64,
    pub title: String,
    pub author: String,
    pub state: ChangeState,
    /// The service's own word for the state (`opened`, `closed`, `locked`).
    pub state_label: String,
    pub draft: bool,
    /// The branch with the changes, and the one it would go into.
    pub source_branch: String,
    pub target_branch: String,
    /// The commit at the tip of the changes, when the service says.
    pub head: Option<String>,
    /// The commit the changes are compared with, when the service says.
    pub base: Option<String>,
    /// GitLab's start commit for line comments, when the service says.
    pub start: Option<String>,
    /// As the service wrote it (ISO 8601).
    pub updated: String,
    pub web_url: String,
    /// The description, at most [`crate::MAX_TEXT`] bytes.
    pub body: String,
    pub labels: Vec<String>,
}

/// How a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileStatus {
    Added,
    Modified,
    Removed,
    Renamed,
    Copied,
    Other,
}

/// One file a change request changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    /// The path before a rename or copy.
    pub previous_path: Option<String>,
    pub status: FileStatus,
    /// Lines added and removed, as the service counts them or, when it
    /// does not, as the patch shows them.
    pub additions: u32,
    pub deletions: u32,
    pub hunks: Vec<Hunk>,
    /// The service sent no patch (a binary file, or one too large for
    /// it), or the patch was longer than [`crate::MAX_PATCH_LINES`].
    pub patch: PatchState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatchState {
    Whole,
    /// Lines beyond the bound were not kept.
    Cut,
    /// No patch: binary, or too large for the service to send.
    Missing,
}

/// A comment on a change request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub id: String,
    pub author: String,
    /// At most [`crate::MAX_TEXT`] bytes, shown as text (never rendered as
    /// HTML).
    pub body: String,
    pub created: String,
    /// A line comment's file and line (in the new version), when the
    /// comment is on a line.
    pub path: Option<String>,
    pub line: Option<u32>,
    /// The line comment no longer matches the latest changes.
    pub outdated: bool,
    /// The thread (GitLab discussion) the comment belongs to, when the
    /// service names one that can be resolved.
    pub thread: Option<String>,
    /// Whether that thread is resolved; `None` when it cannot be.
    pub resolved: Option<bool>,
}

/// How a check or status ended, or that it has not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckState {
    Pending,
    Running,
    Success,
    Failure,
    Cancelled,
    Skipped,
    Neutral,
    /// Waiting for a person (a manual job, an action required).
    Waiting,
    Other,
}

/// What kind of result a [`Check`] is. GitHub keeps check runs and the
/// older commit statuses apart; a name can appear as both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckKind {
    /// A GitHub check run.
    Run,
    /// A commit status (GitHub's legacy statuses, GitLab's statuses).
    Status,
}

/// A check run or commit status of a commit (the change request's head).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub kind: CheckKind,
    /// The service's id for this result, when it sends one.
    pub id: Option<String>,
    /// The commit the result is for, as the service reported it.
    pub revision: Option<String>,
    pub name: String,
    pub state: CheckState,
    /// The service's own words for the state.
    pub state_label: String,
    pub description: Option<String>,
    pub web_url: Option<String>,
}

/// What can be read. Every query reads; none changes anything.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Query {
    /// Change requests, newest activity first; `page` from 1.
    ChangeRequests {
        state: StateFilter,
        page: u32,
    },
    ChangeRequest {
        number: u64,
    },
    /// The files the change request changes, with their patches.
    Files {
        number: u64,
        page: u32,
    },
    /// Comments on the change request (on GitLab, line comments too).
    Comments {
        number: u64,
        page: u32,
    },
    /// Line comments where the service keeps them apart (GitHub).
    ReviewComments {
        number: u64,
        page: u32,
    },
    /// Checks of a commit (the change request's head): GitHub check runs,
    /// GitLab commit statuses.
    Checks {
        commit: String,
        page: u32,
    },
    /// GitHub's legacy commit statuses of a commit, the latest one per
    /// context, read alongside its check runs.
    Statuses {
        commit: String,
        page: u32,
    },
}

impl Query {
    pub fn kind(&self) -> QueryKind {
        match self {
            Query::ChangeRequests { .. } => QueryKind::ChangeRequests,
            Query::ChangeRequest { .. } => QueryKind::ChangeRequest,
            Query::Files { .. } => QueryKind::Files,
            Query::Comments { .. } => QueryKind::Comments,
            Query::ReviewComments { .. } => QueryKind::ReviewComments,
            Query::Checks { .. } => QueryKind::Checks,
            Query::Statuses { .. } => QueryKind::Statuses,
        }
    }

    /// The page asked for (1 for a single item).
    pub fn page(&self) -> u32 {
        match self {
            Query::ChangeRequests { page, .. }
            | Query::Files { page, .. }
            | Query::Comments { page, .. }
            | Query::ReviewComments { page, .. }
            | Query::Checks { page, .. }
            | Query::Statuses { page, .. } => *page,
            Query::ChangeRequest { .. } => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum QueryKind {
    ChangeRequests,
    ChangeRequest,
    Files,
    Comments,
    ReviewComments,
    Checks,
    Statuses,
}

/// One page of a list; `next` is the next page's number, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<u32>,
    /// Why this page may not hold everything it stands for, when it may
    /// not: a filter applied after reading, entries the service counted
    /// but did not send, or entries that could not be read.
    pub incomplete: Option<String>,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, next: Option<u32>) -> Self {
        Self {
            items,
            next,
            incomplete: None,
        }
    }
}

/// A provider's reading of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    ChangeRequests(Page<ChangeRequest>),
    ChangeRequest(Box<ChangeRequest>),
    Files(Page<ChangedFile>),
    Comments(Page<Comment>),
    Checks(Page<Check>),
}

/// The verdict of a submitted review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReviewVerdict {
    /// Comments without a verdict.
    Comment,
    Approve,
    RequestChanges,
}

impl ReviewVerdict {
    pub fn label(self) -> &'static str {
        match self {
            ReviewVerdict::Comment => "Submit review",
            ReviewVerdict::Approve => "Approve",
            ReviewVerdict::RequestChanges => "Request changes",
        }
    }
}

/// The kinds of [`Action`], for asking a provider what it offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionKind {
    Comment,
    LineComment,
    Review(ReviewVerdict),
    /// Resolving or reopening a thread.
    ResolveThread,
}

/// A change on the service, sent only after the person confirmed this
/// exact action. Comments, reviews and thread resolution are the only
/// remote changes offered: nothing pushes, merges, closes, deletes or
/// publishes. Reviews and thread resolution are bound to the change
/// request's head: the core reads the head again before sending and
/// sends nothing when it moved (ADR 0094 D2).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Action {
    /// A comment on the change request as a whole.
    Comment { number: u64, body: String },
    /// A comment on one line of the new version of a file.
    LineComment {
        number: u64,
        /// The change request's head, base and (GitLab) start commits the
        /// line refers to.
        head: String,
        base: Option<String>,
        start: Option<String>,
        path: String,
        line: u32,
        body: String,
    },
    /// A review of the change request at `head`. The body may be empty
    /// only for an approval.
    Review {
        number: u64,
        head: String,
        verdict: ReviewVerdict,
        body: String,
    },
    /// Resolve (or, with `resolve` false, reopen) one thread.
    ResolveThread {
        number: u64,
        head: String,
        thread: String,
        resolve: bool,
    },
}

/// The longest thread id taken.
pub const MAX_THREAD_ID: usize = 128;

impl Action {
    pub fn number(&self) -> u64 {
        match self {
            Action::Comment { number, .. }
            | Action::LineComment { number, .. }
            | Action::Review { number, .. }
            | Action::ResolveThread { number, .. } => *number,
        }
    }

    pub fn body(&self) -> &str {
        match self {
            Action::Comment { body, .. }
            | Action::LineComment { body, .. }
            | Action::Review { body, .. } => body,
            Action::ResolveThread { .. } => "",
        }
    }

    pub fn kind(&self) -> ActionKind {
        match self {
            Action::Comment { .. } => ActionKind::Comment,
            Action::LineComment { .. } => ActionKind::LineComment,
            Action::Review { verdict, .. } => ActionKind::Review(*verdict),
            Action::ResolveThread { .. } => ActionKind::ResolveThread,
        }
    }

    /// The head the action must still find before it is sent, for the
    /// actions bound to it (reviews and thread resolution).
    pub fn bound_head(&self) -> Option<&str> {
        match self {
            Action::Review { head, .. } | Action::ResolveThread { head, .. } => Some(head),
            Action::Comment { .. } | Action::LineComment { .. } => None,
        }
    }

    /// Checked before anything is described or sent.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Action::Review {
                head,
                verdict,
                body,
                ..
            } => {
                if !is_commit_id(head) {
                    return Err("the change request's head commit is not known".into());
                }
                if *verdict != ReviewVerdict::Approve && body.trim().is_empty() {
                    return Err("the review needs a comment".into());
                }
                if body.len() > crate::MAX_SENT_COMMENT {
                    return Err(format!(
                        "the review is longer than {} KiB",
                        crate::MAX_SENT_COMMENT / 1024
                    ));
                }
                return Ok(());
            }
            Action::ResolveThread { head, thread, .. } => {
                if !is_commit_id(head) {
                    return Err("the change request's head commit is not known".into());
                }
                if thread.is_empty()
                    || thread.len() > MAX_THREAD_ID
                    || !thread
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return Err("the thread id is not valid".into());
                }
                return Ok(());
            }
            Action::Comment { .. } | Action::LineComment { .. } => {}
        }
        let body = self.body();
        if body.trim().is_empty() {
            return Err("the comment is empty".into());
        }
        if body.len() > crate::MAX_SENT_COMMENT {
            return Err(format!(
                "the comment is longer than {} KiB",
                crate::MAX_SENT_COMMENT / 1024
            ));
        }
        if let Action::LineComment {
            path, line, head, ..
        } = self
        {
            if path.is_empty() || path.len() > 4096 || path.split('/').any(|s| s == "..") {
                return Err("the file path is not valid".into());
            }
            if *line == 0 {
                return Err("lines are counted from 1".into());
            }
            if !is_commit_id(head) {
                return Err("the change request's head commit is not known".into());
            }
        }
        Ok(())
    }
}

/// A full or abbreviated commit id: 7 to 64 hexadecimal digits.
pub fn is_commit_id(text: &str) -> bool {
    (7..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What an action did, as the service answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionOutcome {
    /// The new comment's page, when the service says.
    pub web_url: Option<String>,
    pub id: Option<String>,
}
