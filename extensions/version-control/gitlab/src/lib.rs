//! GitLab merge requests through the REST API v4 (Phase 3 037), as a
//! provider of the `sorite.vcs.hosting` contract over the Git provider.
//!
//! Endpoints used (`{id}` is the project's URL-encoded path):
//!
//! | Query or action | Request |
//! |---|---|
//! | Merge requests | `GET /projects/{id}/merge_requests?state=…&order_by=updated_at` |
//! | One merge request | `GET /projects/{id}/merge_requests/{iid}` |
//! | Changed files | `GET /projects/{id}/merge_requests/{iid}/diffs` (GitLab 15.7 or later) |
//! | Comments (line comments included) | `GET /projects/{id}/merge_requests/{iid}/discussions` |
//! | Checks | `GET /projects/{id}/repository/commits/{sha}/statuses` |
//! | Comment | `POST /projects/{id}/merge_requests/{iid}/notes` |
//! | Line comment | `POST /projects/{id}/merge_requests/{iid}/discussions` |
//! | Approve | `POST /projects/{id}/merge_requests/{iid}/approve` with `sha` |
//! | Resolve or reopen a thread | `PUT /projects/{id}/merge_requests/{iid}/discussions/{discussion}` |
//!
//! System notes (GitLab's own "changed the description" entries) are left
//! out of comments. Line comments come with the other comments, so the
//! separate line-comment query is not offered. Comments are read through
//! discussions so that each carries its thread and whether it is
//! resolved. An approval names the head it approves: GitLab refuses it
//! (409) when the merge request moved. GitLab has no REST request for
//! "request changes", and its reviews are published draft notes, so
//! those review verdicts are not offered.

use ide_hosting::json::{at, commit, flag, items, number, opt_text, text};
use ide_hosting::patch;
use ide_hosting::{
    Action, ActionKind, ActionOutcome, Answer, ApiRequest, ApiResponse, ChangeRequest, ChangeState,
    ChangedFile, Check, CheckKind, CheckState, Comment, FileStatus, HostedRepo, HostingError,
    HostingProvider, Instance, MAX_LABELS, MAX_PAGE_ITEMS, MAX_PATCH_LINES, MAX_SHORT, MAX_TEXT,
    MAX_THREAD_ID, Page, PatchState, Query, QueryKind, ReviewVerdict, StateFilter,
    next_page_from_header, next_page_from_link, status_error,
};
use serde_json::{Value, json};

pub const ID: &str = "gitlab";
/// Items asked for per page.
const PER_PAGE: usize = 50;
/// Group nesting GitLab allows, plus the project.
const MAX_DEPTH: usize = 21;
const REVIEW_UNSUPPORTED: &str =
    "GitLab offers no REST request for this review verdict; approve, or write a comment";

#[derive(Debug, Default)]
pub struct GitLab;

/// The project's id in a path: its full path, URL-encoded.
fn project(repo: &HostedRepo) -> String {
    format!("/projects/{}", repo.path.replace('/', "%2F"))
}

fn change_request(v: &Value) -> Option<ChangeRequest> {
    let number = number(v, &["iid"])?;
    let state_label = text(v, &["state"], MAX_SHORT);
    let state = match state_label.as_str() {
        "opened" => ChangeState::Open,
        "closed" | "locked" => ChangeState::Closed,
        "merged" => ChangeState::Merged,
        _ => ChangeState::Other,
    };
    Some(ChangeRequest {
        number,
        title: text(v, &["title"], MAX_SHORT),
        author: text(v, &["author", "username"], MAX_SHORT),
        state,
        state_label,
        draft: flag(v, &["draft"]) || flag(v, &["work_in_progress"]),
        source_branch: text(v, &["source_branch"], MAX_SHORT),
        target_branch: text(v, &["target_branch"], MAX_SHORT),
        head: commit(v, &["diff_refs", "head_sha"]).or_else(|| commit(v, &["sha"])),
        base: commit(v, &["diff_refs", "base_sha"]),
        start: commit(v, &["diff_refs", "start_sha"]),
        updated: text(v, &["updated_at"], 64),
        web_url: text(v, &["web_url"], 2048),
        body: text(v, &["description"], MAX_TEXT),
        labels: items(v, Some("labels"), MAX_LABELS)
            .unwrap_or_default()
            .iter()
            .filter_map(|l| l.as_str().map(|s| ide_hosting::cut(s, MAX_SHORT)))
            .collect(),
    })
}

fn changed_file(v: &Value) -> Option<ChangedFile> {
    let path = opt_text(v, &["new_path"], 4096)?;
    let old = opt_text(v, &["old_path"], 4096);
    let status = if flag(v, &["new_file"]) {
        FileStatus::Added
    } else if flag(v, &["deleted_file"]) {
        FileStatus::Removed
    } else if flag(v, &["renamed_file"]) {
        FileStatus::Renamed
    } else {
        FileStatus::Modified
    };
    let diff = v.get("diff").and_then(Value::as_str).unwrap_or("");
    let missing = diff.is_empty() || flag(v, &["too_large"]) || flag(v, &["collapsed"]);
    let (hunks, state) = if missing {
        (Vec::new(), PatchState::Missing)
    } else {
        let (hunks, was_cut) = patch::parse(diff, MAX_PATCH_LINES);
        (
            hunks,
            if was_cut {
                PatchState::Cut
            } else {
                PatchState::Whole
            },
        )
    };
    // GitLab does not count lines here; the patch does.
    let (additions, deletions) = patch::counts(&hunks);
    Some(ChangedFile {
        previous_path: old.filter(|o| status == FileStatus::Renamed && *o != path),
        path,
        status,
        additions,
        deletions,
        hunks,
        patch: state,
    })
}

fn comment(v: &Value, thread: Option<&str>) -> Option<Comment> {
    if flag(v, &["system"]) {
        return None;
    }
    let resolvable = flag(v, &["resolvable"]);
    Some(Comment {
        id: number(v, &["id"])?.to_string(),
        author: text(v, &["author", "username"], MAX_SHORT),
        body: text(v, &["body"], MAX_TEXT),
        created: text(v, &["created_at"], 64),
        path: opt_text(v, &["position", "new_path"], 4096),
        line: number(v, &["position", "new_line"]).and_then(|l| u32::try_from(l).ok()),
        outdated: false,
        thread: thread.filter(|_| resolvable).map(str::to_owned),
        resolved: resolvable.then(|| flag(v, &["resolved"])),
    })
}

/// A page of discussions, flattened into their comments (at most
/// [`MAX_PAGE_ITEMS`] in all), each naming its thread.
fn discussions(response: &ApiResponse, v: &Value) -> Result<Page<Comment>, HostingError> {
    let list = items(v, None, MAX_PAGE_ITEMS)
        .ok_or_else(|| HostingError::Invalid("expected a list".into()))?;
    let mut out = Vec::new();
    let mut cut = false;
    for d in list {
        let id = at(d, &["id"]).and_then(Value::as_str).filter(|id| {
            id.len() <= MAX_THREAD_ID && id.chars().all(|c| c.is_ascii_alphanumeric())
        });
        for note in items(d, Some("notes"), MAX_PAGE_ITEMS).unwrap_or_default() {
            if out.len() == MAX_PAGE_ITEMS {
                cut = true;
                break;
            }
            out.extend(comment(note, id));
        }
    }
    let mut page = Page::new(
        out,
        next_page_from_header(response, "x-next-page").or_else(|| next_page_from_link(response)),
    );
    if cut {
        page.incomplete = Some(format!(
            "more than {MAX_PAGE_ITEMS} comments on this page; the rest were not kept"
        ));
    }
    Ok(page)
}

fn check(v: &Value) -> Option<Check> {
    let name = opt_text(v, &["name"], MAX_SHORT)?;
    let status = text(v, &["status"], 32);
    let state = match status.as_str() {
        "created" | "pending" | "waiting_for_resource" | "preparing" | "scheduled" => {
            CheckState::Pending
        }
        "running" => CheckState::Running,
        "success" => CheckState::Success,
        "failed" => CheckState::Failure,
        "canceled" => CheckState::Cancelled,
        "skipped" => CheckState::Skipped,
        "manual" => CheckState::Waiting,
        _ => CheckState::Other,
    };
    Some(Check {
        kind: CheckKind::Status,
        id: number(v, &["id"]).map(|n| n.to_string()),
        revision: commit(v, &["sha"]),
        name,
        state,
        state_label: status,
        description: opt_text(v, &["description"], MAX_SHORT),
        web_url: opt_text(v, &["target_url"], 2048),
    })
}

fn page<T>(
    response: &ApiResponse,
    v: &Value,
    read: fn(&Value) -> Option<T>,
) -> Result<Page<T>, HostingError> {
    let list = items(v, None, MAX_PAGE_ITEMS)
        .ok_or_else(|| HostingError::Invalid("expected a list".into()))?;
    let mut page = Page::new(
        list.iter().filter_map(read).collect(),
        next_page_from_header(response, "x-next-page").or_else(|| next_page_from_link(response)),
    );
    let skipped = list.len() - page.items.len();
    if skipped > 0 {
        page.incomplete = Some(format!(
            "{skipped} {} could not be read",
            if skipped == 1 { "entry" } else { "entries" }
        ));
    }
    Ok(page)
}

impl HostingProvider for GitLab {
    fn id(&self) -> &str {
        ID
    }

    fn label(&self) -> &str {
        "GitLab"
    }

    fn vcs_provider(&self) -> &str {
        "git"
    }

    fn change_request_noun(&self) -> &str {
        "merge request"
    }

    fn review_references(&self, repo: &HostedRepo, message: &str) -> Vec<(String, String)> {
        ide_hosting::numbered_references(message, '!', &repo.path)
            .into_iter()
            .map(|n| {
                (
                    format!("!{n}"),
                    format!("{}/-/merge_requests/{n}", repo.web_url()),
                )
            })
            .collect()
    }

    fn default_instances(&self) -> Vec<Instance> {
        vec![Instance::new(
            ID,
            "https://gitlab.com",
            "https://gitlab.com/api/v4",
        )]
    }

    fn api_base(&self, web: &str) -> String {
        format!("{}/api/v4", web.trim_end_matches('/'))
    }

    fn valid_path(&self, path: &str) -> bool {
        let parts: Vec<&str> = path.split('/').collect();
        (2..=MAX_DEPTH).contains(&parts.len())
            && parts.iter().all(|p| ide_hosting::remote::segment(p))
    }

    fn supports(&self, kind: QueryKind) -> bool {
        // Commit statuses are GitLab's checks; there is no second list.
        !matches!(kind, QueryKind::ReviewComments | QueryKind::Statuses)
    }

    fn offers(&self, kind: ActionKind) -> Result<(), String> {
        match kind {
            ActionKind::Comment
            | ActionKind::LineComment
            | ActionKind::Review(ReviewVerdict::Approve)
            | ActionKind::ResolveThread => Ok(()),
            ActionKind::Review(_) => Err(REVIEW_UNSUPPORTED.into()),
        }
    }

    fn auth_header(&self, token: &str) -> (String, String) {
        ("authorization".into(), format!("Bearer {token}"))
    }

    fn request(&self, repo: &HostedRepo, query: &Query) -> Result<ApiRequest, HostingError> {
        let p = project(repo);
        let page = query.page().max(1);
        let path = match query {
            Query::ChangeRequests { state, .. } => {
                let state = match state {
                    StateFilter::Open => "opened",
                    StateFilter::Merged => "merged",
                    // GitLab's `closed` leaves merged ones out.
                    StateFilter::ClosedUnmerged => "closed",
                    StateFilter::All => "all",
                };
                format!(
                    "{p}/merge_requests?state={state}&order_by=updated_at&sort=desc&per_page={PER_PAGE}&page={page}"
                )
            }
            Query::ChangeRequest { number } => format!("{p}/merge_requests/{number}"),
            Query::Files { number, .. } => {
                format!("{p}/merge_requests/{number}/diffs?per_page={PER_PAGE}&page={page}")
            }
            Query::Comments { number, .. } => {
                format!("{p}/merge_requests/{number}/discussions?per_page={PER_PAGE}&page={page}")
            }
            Query::ReviewComments { .. } => {
                return Err(HostingError::Unsupported(
                    "GitLab lists line comments with the other comments".into(),
                ));
            }
            Query::Checks { commit, .. } => {
                if !ide_hosting::is_commit_id(commit) {
                    return Err(HostingError::Invalid("not a commit id".into()));
                }
                format!("{p}/repository/commits/{commit}/statuses?per_page={PER_PAGE}&page={page}")
            }
            Query::Statuses { .. } => {
                return Err(HostingError::Unsupported(
                    "GitLab's commit statuses are its checks".into(),
                ));
            }
        };
        Ok(ApiRequest::get(path).header("accept", "application/json"))
    }

    fn parse(
        &self,
        _repo: &HostedRepo,
        query: &Query,
        response: &ApiResponse,
    ) -> Result<Answer, HostingError> {
        if response.status != 200 {
            return Err(status_error(response));
        }
        let v = response.json()?;
        Ok(match query {
            Query::ChangeRequests { .. } => {
                Answer::ChangeRequests(page(response, &v, change_request)?)
            }
            Query::ChangeRequest { .. } => Answer::ChangeRequest(Box::new(
                change_request(&v)
                    .ok_or_else(|| HostingError::Invalid("no merge request".into()))?,
            )),
            Query::Files { .. } => Answer::Files(page(response, &v, changed_file)?),
            Query::Comments { .. } => Answer::Comments(discussions(response, &v)?),
            Query::ReviewComments { .. } => {
                return Err(HostingError::Unsupported(
                    "GitLab lists line comments with the other comments".into(),
                ));
            }
            Query::Checks { .. } => Answer::Checks(page(response, &v, check)?),
            Query::Statuses { .. } => {
                return Err(HostingError::Unsupported(
                    "GitLab's commit statuses are its checks".into(),
                ));
            }
        })
    }

    fn action_request(
        &self,
        repo: &HostedRepo,
        action: &Action,
    ) -> Result<ApiRequest, HostingError> {
        action.check().map_err(HostingError::Invalid)?;
        let p = project(repo);
        Ok(match action {
            Action::Comment { number, body } => ApiRequest::post(
                format!("{p}/merge_requests/{number}/notes"),
                &json!({ "body": body }),
            ),
            Action::LineComment {
                number,
                head,
                base,
                start,
                path,
                line,
                body,
            } => {
                let (Some(base), Some(start)) = (base, start) else {
                    return Err(HostingError::Invalid(
                        "GitLab needs the merge request's base and start commits; reload it".into(),
                    ));
                };
                ApiRequest::post(
                    format!("{p}/merge_requests/{number}/discussions"),
                    &json!({
                        "body": body,
                        "position": {
                            "position_type": "text",
                            "base_sha": base,
                            "start_sha": start,
                            "head_sha": head,
                            "old_path": path,
                            "new_path": path,
                            "new_line": line,
                        },
                    }),
                )
            }
            Action::Review {
                number,
                head,
                verdict: ReviewVerdict::Approve,
                ..
            } => ApiRequest::post(
                format!("{p}/merge_requests/{number}/approve"),
                &json!({ "sha": head }),
            ),
            Action::Review { .. } => {
                return Err(HostingError::Unsupported(REVIEW_UNSUPPORTED.into()));
            }
            Action::ResolveThread {
                number,
                thread,
                resolve,
                ..
            } => ApiRequest::put(
                format!("{p}/merge_requests/{number}/discussions/{thread}"),
                &json!({ "resolved": resolve }),
            ),
        }
        .header("accept", "application/json"))
    }

    fn parse_action(
        &self,
        repo: &HostedRepo,
        action: &Action,
        response: &ApiResponse,
    ) -> Result<ActionOutcome, HostingError> {
        let mr = format!("{}/-/merge_requests/{}", repo.web_url(), action.number());
        match action {
            Action::Review { .. } => {
                return match response.status {
                    201 => Ok(ActionOutcome {
                        web_url: Some(mr),
                        id: None,
                    }),
                    409 => Err(HostingError::Invalid(
                        "GitLab refused the approval: the merge request changed since it was described"
                            .into(),
                    )),
                    _ => Err(status_error(response)),
                };
            }
            Action::ResolveThread { thread, .. } => {
                return match response.status {
                    200 => Ok(ActionOutcome {
                        web_url: Some(mr),
                        id: Some(thread.clone()),
                    }),
                    _ => Err(status_error(response)),
                };
            }
            Action::Comment { .. } | Action::LineComment { .. } => {}
        }
        if response.status != 201 {
            return Err(status_error(response));
        }
        let v = response.json()?;
        // A discussion carries its first note; a note is itself.
        let id = number(&v, &["id"])
            .map(|n| n.to_string())
            .or_else(|| at(&v, &["id"]).and_then(Value::as_str).map(str::to_owned));
        let note = at(&v, &["notes"])
            .and_then(|n| n.get(0))
            .and_then(|n| number(n, &["id"]))
            .or_else(|| number(&v, &["id"]));
        Ok(ActionOutcome {
            web_url: note.map(|n| format!("{mr}#note_{n}")),
            id,
        })
    }
}
