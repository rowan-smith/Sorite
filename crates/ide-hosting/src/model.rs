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

/// Which change requests to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum StateFilter {
    #[default]
    Open,
    Closed,
    All,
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

/// A check run (GitHub) or commit status (GitLab) of the change request's
/// head commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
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
    /// Checks and statuses of a commit (the change request's head).
    Checks {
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
        }
    }

    /// The page asked for (1 for a single item).
    pub fn page(&self) -> u32 {
        match self {
            Query::ChangeRequests { page, .. }
            | Query::Files { page, .. }
            | Query::Comments { page, .. }
            | Query::ReviewComments { page, .. }
            | Query::Checks { page, .. } => *page,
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
}

/// One page of a list; `next` is the next page's number, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<u32>,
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

/// A change on the service, sent only after the person confirmed this
/// exact action. Comments are the only remote changes offered: nothing
/// pushes, merges, closes, approves, deletes or publishes.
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
}

impl Action {
    pub fn number(&self) -> u64 {
        match self {
            Action::Comment { number, .. } | Action::LineComment { number, .. } => *number,
        }
    }

    pub fn body(&self) -> &str {
        match self {
            Action::Comment { body, .. } | Action::LineComment { body, .. } => body,
        }
    }

    /// Checked before anything is described or sent.
    pub fn check(&self) -> Result<(), String> {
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
