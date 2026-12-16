//! Pull and merge requests (Phase 3 037): the "changerequests" section of
//! the Version Control tool window.
//!
//! The core finds hosted repositories, reads the services and sends the
//! one remote change it offers (a comment) after the person confirmed the
//! exact request. This model keeps what the section shows: the chosen
//! repository and filter, the reads it asked for and the selected change
//! request. It never reads on its own: the person asks (Find, Refresh, a
//! row, More), and the answers arrive with `Invalidation::Hosting`.
//!
//! The core runs at most four reads at once; reads this model wants
//! beyond that wait in a queue and start as others finish.

use std::collections::VecDeque;

use ide_core::Ide;
use ide_core::hosting::{HostedRepositoryView, HostingDetection, HostingFetchState};
pub use ide_hosting::patch::{Hunk, LineKind, PatchLine};
pub use ide_hosting::{
    Action, Answer, ChangeRequest, ChangeState, ChangedFile, Check, CheckState, Comment,
    FileStatus, HostedRepo, PatchState, Query, StateFilter,
};

/// The core's refusals that mean "not yet": four reads already run, or
/// the saved sign-ins are still loading. The read waits for its turn.
const NOT_YET: [&str; 2] = [
    "four reads are already running",
    "saved sign-ins are still loading",
];

/// Which list of the selected change request a read fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    List,
    Request,
    Files,
    Comments,
    ReviewComments,
    Checks,
}

/// The reads behind one list: one per page, in order.
#[derive(Debug, Default, Clone)]
struct Pages {
    ids: Vec<u64>,
    /// A read that could not start, in the core's words.
    refused: Option<String>,
}

/// A list as the section shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing<T> {
    pub items: Vec<T>,
    /// A page is being read (or waits to be).
    pub loading: bool,
    pub failed: Option<String>,
    /// Another page can be read.
    pub more: bool,
}

impl<T> Default for Listing<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            loading: false,
            failed: None,
            more: false,
        }
    }
}

/// What the section draws.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeRequestsView {
    /// Why nothing can be shown (hosting turned off, a refusal).
    pub note: Option<String>,
    pub detection: HostingDetection,
    pub repositories: Vec<HostedRepositoryView>,
    pub chosen: usize,
    /// "Pull Requests" or "Merge Requests" (the chosen service's noun).
    pub title: String,
    /// "pull request" or "merge request".
    pub noun: String,
    pub filter: StateFilter,
    pub list: Listing<ChangeRequest>,
    pub selected: Option<u64>,
    /// The selected change request, once read.
    pub request: Option<ChangeRequest>,
    pub request_failed: Option<String>,
    pub files: Listing<ChangedFile>,
    /// Comments on the request and on its lines (GitHub keeps the latter
    /// apart; both are shown together).
    pub comments: Listing<Comment>,
    pub checks: Listing<Check>,
    /// Comments sent this session, newest last, with how they ended.
    pub sent: Vec<(String, String)>,
}

impl ChangeRequestsView {
    /// "pull requests", "merge requests".
    pub fn noun_plural(&self) -> String {
        format!("{}s", self.noun)
    }
}

/// The section's state over the core's hosting subsystem.
#[derive(Debug, Default)]
pub struct ChangeRequests {
    pub chosen: usize,
    pub filter: StateFilter,
    pub selected: Option<u64>,
    /// The section is open in the tool window (a command can open it).
    pub open: bool,
    /// The sign-in field (a secret: never shown, cleared once used).
    pub token: String,
    /// The comment being written.
    pub draft: String,
    list: Pages,
    request: Pages,
    files: Pages,
    comments: Pages,
    review: Pages,
    checks: Pages,
    /// The head commit whose checks were asked for.
    checks_for: Option<String>,
    /// Reads waiting for a free place, oldest first.
    queue: VecDeque<(Slot, Query)>,
    /// The repository the reads belong to.
    repo: Option<HostedRepo>,
    /// Reads asked of the core (tests: a hidden section reads nothing).
    pub reads: u64,
}

pub fn title(noun: &str) -> String {
    let mut words: Vec<String> = noun
        .split(' ')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        })
        .collect();
    if let Some(last) = words.last_mut() {
        last.push('s');
    }
    words.join(" ")
}

/// A short line for a change request row.
pub fn row_text(cr: &ChangeRequest) -> String {
    let draft = if cr.draft { "Draft: " } else { "" };
    format!("#{} {draft}{}", cr.number, cr.title)
}

/// The row's second line: who, where it stands, the branches.
pub fn row_detail(cr: &ChangeRequest) -> String {
    format!(
        "{} · {} · {} → {}",
        cr.author, cr.state_label, cr.source_branch, cr.target_branch
    )
}

pub fn file_status(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Added => "A",
        FileStatus::Modified => "M",
        FileStatus::Removed => "D",
        FileStatus::Renamed => "R",
        FileStatus::Copied => "C",
        FileStatus::Other => "?",
    }
}

pub fn check_words(state: CheckState) -> &'static str {
    match state {
        CheckState::Pending => "pending",
        CheckState::Running => "running",
        CheckState::Success => "passed",
        CheckState::Failure => "failed",
        CheckState::Cancelled => "cancelled",
        CheckState::Skipped => "skipped",
        CheckState::Neutral => "neutral",
        CheckState::Waiting => "waiting",
        CheckState::Other => "other",
    }
}

pub fn filter_label(filter: StateFilter) -> &'static str {
    match filter {
        StateFilter::Open => "Open",
        StateFilter::Closed => "Closed",
        StateFilter::All => "All",
    }
}

impl ChangeRequests {
    /// The chosen hosted repository, if any was found.
    pub fn repository(&self, ide: &Ide) -> Option<HostedRepositoryView> {
        let repos = ide.hosting_repositories();
        repos
            .get(self.chosen.min(repos.len().saturating_sub(1)))
            .cloned()
    }

    /// Find the hosted repositories of the open folders (local only).
    pub fn find(&mut self, ide: &mut Ide) -> Result<(), String> {
        self.open = true;
        // Whether a sign-in is saved is known only once the store is read.
        ide.open_credentials();
        ide.hosting_detect()
    }

    /// Choose another repository: what was read for the last one goes.
    pub fn choose(&mut self, ide: &mut Ide, index: usize) {
        if index != self.chosen {
            self.chosen = index;
            self.forget(ide);
        }
    }

    pub fn set_filter(&mut self, ide: &mut Ide, filter: StateFilter) {
        if filter != self.filter {
            self.filter = filter;
            self.refresh(ide);
        }
    }

    /// Read the list again from its first page; the selection stays.
    pub fn refresh(&mut self, ide: &mut Ide) {
        let Some(repo) = self.repository(ide) else {
            return;
        };
        self.cancel(ide, Slot::List);
        self.repo = Some(repo.hosted.clone());
        self.want(
            Slot::List,
            Query::ChangeRequests {
                state: self.filter,
                page: 1,
            },
        );
        self.pump(ide);
    }

    /// Read the next page of the list, the files or the comments.
    pub fn more(&mut self, ide: &mut Ide, slot: Slot) {
        let view = self.view(ide);
        let page = |pages: &Pages| pages.ids.len() as u32 + 1;
        let query = match (slot, self.selected) {
            (Slot::List, _) if view.list.more => Some(Query::ChangeRequests {
                state: self.filter,
                page: page(&self.list),
            }),
            (Slot::Files, Some(number)) if view.files.more => Some(Query::Files {
                number,
                page: page(&self.files),
            }),
            (Slot::Comments, Some(number)) if view.comments.more => Some(Query::Comments {
                number,
                page: page(&self.comments),
            }),
            _ => None,
        };
        if let Some(query) = query {
            self.want(slot, query);
            self.pump(ide);
        }
    }

    /// Select a change request and read it, its files and its comments;
    /// its checks follow once its head commit is known.
    pub fn select(&mut self, ide: &mut Ide, number: u64) {
        if self.selected == Some(number) {
            return;
        }
        for slot in [
            Slot::Request,
            Slot::Files,
            Slot::Comments,
            Slot::ReviewComments,
            Slot::Checks,
        ] {
            self.cancel(ide, slot);
        }
        self.selected = Some(number);
        self.checks_for = None;
        self.draft.clear();
        self.want(Slot::Request, Query::ChangeRequest { number });
        self.want(Slot::Files, Query::Files { number, page: 1 });
        self.want(Slot::Comments, Query::Comments { number, page: 1 });
        self.want(
            Slot::ReviewComments,
            Query::ReviewComments { number, page: 1 },
        );
        self.pump(ide);
    }

    /// Read everything shown again (signed in or out): the list and the
    /// selected change request.
    pub fn reread(&mut self, ide: &mut Ide) {
        let selected = self.selected;
        let listed = !self.list.ids.is_empty();
        // A comment being written to the same request survives the re-read.
        let draft = std::mem::take(&mut self.draft);
        self.forget(ide);
        if listed {
            self.refresh(ide);
        }
        if let Some(n) = selected {
            self.select(ide, n);
            self.draft = draft;
        }
    }

    /// Forget everything read (another repository, or signing in or out).
    pub fn forget(&mut self, ide: &mut Ide) {
        for slot in [
            Slot::List,
            Slot::Request,
            Slot::Files,
            Slot::Comments,
            Slot::ReviewComments,
            Slot::Checks,
        ] {
            self.cancel(ide, slot);
        }
        self.selected = None;
        self.checks_for = None;
        self.repo = None;
    }

    fn pages(&mut self, slot: Slot) -> &mut Pages {
        match slot {
            Slot::List => &mut self.list,
            Slot::Request => &mut self.request,
            Slot::Files => &mut self.files,
            Slot::Comments => &mut self.comments,
            Slot::ReviewComments => &mut self.review,
            Slot::Checks => &mut self.checks,
        }
    }

    /// End the slot's reads that still run, and forget them.
    fn cancel(&mut self, ide: &mut Ide, slot: Slot) {
        self.queue.retain(|(s, _)| *s != slot);
        let pages = std::mem::take(self.pages(slot));
        for id in pages.ids {
            if matches!(
                ide.hosting_fetch_state(id),
                Some(HostingFetchState::Loading)
            ) {
                let _ = ide.cancel_hosting_fetch(id);
            }
        }
    }

    fn want(&mut self, slot: Slot, query: Query) {
        self.pages(slot).refused = None;
        self.queue.push_back((slot, query));
    }

    /// Start the waiting reads the core has room for.
    pub fn pump(&mut self, ide: &mut Ide) {
        let Some(repo) = self
            .repo
            .clone()
            .or_else(|| self.repository(ide).map(|r| r.hosted))
        else {
            self.queue.clear();
            return;
        };
        self.repo = Some(repo.clone());
        while let Some((slot, query)) = self.queue.front().cloned() {
            match ide.hosting_fetch(&repo, query) {
                Ok(id) => {
                    self.reads += 1;
                    self.pages(slot).ids.push(id);
                }
                Err(e) if NOT_YET.iter().any(|w| e.starts_with(w)) => break,
                // GitLab keeps line comments with the others: nothing to
                // read apart, and nothing to report.
                Err(_) if slot == Slot::ReviewComments => {}
                Err(e) => self.pages(slot).refused = Some(e),
            }
            self.queue.pop_front();
        }
    }

    /// Read the core's answers into what the section draws; ask for the
    /// checks once the head commit is known, and start waiting reads.
    pub fn view(&mut self, ide: &mut Ide) -> ChangeRequestsView {
        let repositories = ide.hosting_repositories();
        if !repositories.is_empty() && self.chosen >= repositories.len() {
            self.chosen = 0;
        }
        let v = self.read(ide);
        // The checks of the head commit, once it is known.
        if self.selected.is_some()
            && let Some(head) = v.request.as_ref().and_then(|cr| cr.head.clone())
            && self.checks_for.as_deref() != Some(&head)
        {
            self.checks_for = Some(head.clone());
            self.cancel(ide, Slot::Checks);
            self.want(
                Slot::Checks,
                Query::Checks {
                    commit: head,
                    page: 1,
                },
            );
        }
        self.pump(ide);
        v
    }

    /// What the section shows, from the answers so far (reads nothing).
    pub fn read(&self, ide: &Ide) -> ChangeRequestsView {
        let repositories = ide.hosting_repositories();
        let mut v = ChangeRequestsView {
            note: (!ide.settings().hosting.enabled)
                .then(|| "Hosted repositories are turned off (hosting.enabled).".to_owned()),
            detection: ide.hosting_detection(),
            chosen: self.chosen,
            filter: self.filter,
            selected: self.selected,
            ..Default::default()
        };
        if let Some(repo) = repositories.get(self.chosen) {
            v.noun = repo.noun.clone();
            v.title = title(&repo.noun);
        } else {
            v.noun = "change request".into();
            v.title = "Pull and Merge Requests".into();
        }
        v.repositories = repositories;
        v.list = collect(ide, &self.list, self.has_queued(Slot::List), |a| match a {
            Answer::ChangeRequests(p) => Some((p.items.clone(), p.next.is_some())),
            _ => None,
        });
        if self.selected.is_some() {
            let request = collect(
                ide,
                &self.request,
                self.has_queued(Slot::Request),
                |a| match a {
                    Answer::ChangeRequest(cr) => Some((vec![(**cr).clone()], false)),
                    _ => None,
                },
            );
            v.request = request.items.into_iter().next();
            v.request_failed = request.failed;
            v.files = collect(
                ide,
                &self.files,
                self.has_queued(Slot::Files),
                |a| match a {
                    Answer::Files(p) => Some((p.items.clone(), p.next.is_some())),
                    _ => None,
                },
            );
            let read = |a: &Answer| match a {
                Answer::Comments(p) => Some((p.items.clone(), p.next.is_some())),
                _ => None,
            };
            let mut comments = collect(ide, &self.comments, self.has_queued(Slot::Comments), read);
            let review = collect(
                ide,
                &self.review,
                self.has_queued(Slot::ReviewComments),
                read,
            );
            comments.items.extend(review.items);
            comments.loading |= review.loading;
            comments.failed = comments.failed.or(review.failed);
            v.comments = comments;
            v.checks = collect(
                ide,
                &self.checks,
                self.has_queued(Slot::Checks),
                |a| match a {
                    Answer::Checks(p) => Some((p.items.clone(), p.next.is_some())),
                    _ => None,
                },
            );
        }
        v.sent = ide
            .hosting_actions()
            .into_iter()
            .map(|a| {
                let state = match a.state {
                    ide_core::hosting::HostingActionState::Sending => "sending".to_owned(),
                    ide_core::hosting::HostingActionState::Done(_) => "sent".to_owned(),
                    ide_core::hosting::HostingActionState::Failed(e) => format!("failed: {e}"),
                };
                (a.description, state)
            })
            .collect();
        v
    }

    fn has_queued(&self, slot: Slot) -> bool {
        self.queue.iter().any(|(s, _)| *s == slot)
    }

    /// The comment action for the draft: on the request, or on `line` of
    /// `path` in its new version.
    pub fn comment(&self, request: &ChangeRequest, line: Option<(&str, u32)>) -> Action {
        let body = self.draft.trim_end().to_owned();
        match line {
            None => Action::Comment {
                number: request.number,
                body,
            },
            Some((path, line)) => Action::LineComment {
                number: request.number,
                head: request.head.clone().unwrap_or_default(),
                base: request.base.clone(),
                start: request.start.clone(),
                path: path.to_owned(),
                line,
                body,
            },
        }
    }
}

/// Items of the pages read so far, in order; the list is loading while a
/// read runs or waits, failed with the first failure, and has more when
/// the last page says so.
fn collect<T>(
    ide: &Ide,
    pages: &Pages,
    queued: bool,
    read: impl Fn(&Answer) -> Option<(Vec<T>, bool)>,
) -> Listing<T> {
    let mut out = Listing {
        loading: queued,
        failed: pages.refused.clone(),
        ..Listing::default()
    };
    for id in &pages.ids {
        match ide.hosting_fetch_state(*id) {
            Some(HostingFetchState::Loading) => out.loading = true,
            Some(HostingFetchState::Ready(answer)) => {
                if let Some((items, more)) = read(answer.as_ref()) {
                    out.items.extend(items);
                    out.more = more;
                }
            }
            Some(HostingFetchState::Failed(e)) => {
                out.failed.get_or_insert(e);
            }
            Some(HostingFetchState::Cancelled) => {}
            None => {
                out.failed
                    .get_or_insert_with(|| "the answer is no longer kept; refresh".into());
            }
        }
    }
    if out.loading {
        out.more = false;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_follow_the_service_noun() {
        assert_eq!(title("pull request"), "Pull Requests");
        assert_eq!(title("merge request"), "Merge Requests");
    }

    #[test]
    fn rows_say_who_where_and_whether_a_draft() {
        let cr = ChangeRequest {
            number: 7,
            title: "Fix it".into(),
            author: "ana".into(),
            state: ChangeState::Open,
            state_label: "opened".into(),
            draft: true,
            source_branch: "fix".into(),
            target_branch: "main".into(),
            head: None,
            base: None,
            start: None,
            updated: String::new(),
            web_url: String::new(),
            body: String::new(),
            labels: Vec::new(),
        };
        assert_eq!(row_text(&cr), "#7 Draft: Fix it");
        assert_eq!(row_detail(&cr), "ana · opened · fix → main");
    }
}
