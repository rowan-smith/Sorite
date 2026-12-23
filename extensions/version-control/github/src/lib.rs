//! GitHub pull requests through the REST API (Phase 3 037), as a provider
//! of the `sorite.vcs.hosting` contract over the Git provider.
//!
//! Endpoints used (REST API version `2022-11-28`):
//!
//! | Query or action | Request |
//! |---|---|
//! | Pull requests | `GET /repos/{owner}/{repo}/pulls?state=…&sort=updated&direction=desc` |
//! | One pull request | `GET /repos/{owner}/{repo}/pulls/{number}` |
//! | Changed files | `GET /repos/{owner}/{repo}/pulls/{number}/files` |
//! | Comments | `GET /repos/{owner}/{repo}/issues/{number}/comments` |
//! | Line comments | `GET /repos/{owner}/{repo}/pulls/{number}/comments` |
//! | Checks | `GET /repos/{owner}/{repo}/commits/{sha}/check-runs` |
//! | Comment | `POST /repos/{owner}/{repo}/issues/{number}/comments` |
//! | Line comment | `POST /repos/{owner}/{repo}/pulls/{number}/comments` |
//!
//! Legacy commit statuses (`/commits/{sha}/status`) are not read; checks
//! cover GitHub Actions and most current integrations.

use ide_hosting::json::{at, commit, flag, items, number, opt_text, text};
use ide_hosting::patch;
use ide_hosting::{
    Action, ActionOutcome, Answer, ApiRequest, ApiResponse, ChangeRequest, ChangeState,
    ChangedFile, Check, CheckState, Comment, FileStatus, HostedRepo, HostingError, HostingProvider,
    Instance, MAX_LABELS, MAX_PAGE_ITEMS, MAX_PATCH_LINES, MAX_SHORT, MAX_TEXT, Page, PatchState,
    Query, QueryKind, StateFilter, next_page_from_link, status_error,
};
use serde_json::{Value, json};

pub const ID: &str = "github";
/// Items asked for per page.
const PER_PAGE: usize = 50;

#[derive(Debug, Default)]
pub struct GitHub;

fn get(path: String) -> ApiRequest {
    ApiRequest::get(path)
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28")
}

fn base(repo: &HostedRepo) -> String {
    format!("/repos/{}", repo.path)
}

fn change_request(v: &Value) -> Option<ChangeRequest> {
    let number = number(v, &["number"])?;
    let merged = at(v, &["merged_at"]).is_some() || flag(v, &["merged"]);
    let state_label = text(v, &["state"], MAX_SHORT);
    let state = match (state_label.as_str(), merged) {
        (_, true) => ChangeState::Merged,
        ("open", _) => ChangeState::Open,
        ("closed", _) => ChangeState::Closed,
        _ => ChangeState::Other,
    };
    Some(ChangeRequest {
        number,
        title: text(v, &["title"], MAX_SHORT),
        author: text(v, &["user", "login"], MAX_SHORT),
        state,
        state_label: if merged { "merged".into() } else { state_label },
        draft: flag(v, &["draft"]),
        source_branch: text(v, &["head", "ref"], MAX_SHORT),
        target_branch: text(v, &["base", "ref"], MAX_SHORT),
        head: commit(v, &["head", "sha"]),
        base: commit(v, &["base", "sha"]),
        start: None,
        updated: text(v, &["updated_at"], 64),
        web_url: text(v, &["html_url"], 2048),
        body: text(v, &["body"], MAX_TEXT),
        labels: items(v, Some("labels"), MAX_LABELS)
            .unwrap_or_default()
            .iter()
            .filter_map(|l| opt_text(l, &["name"], MAX_SHORT))
            .collect(),
    })
}

fn changed_file(v: &Value) -> Option<ChangedFile> {
    let path = opt_text(v, &["filename"], 4096)?;
    let status = match text(v, &["status"], 32).as_str() {
        "added" => FileStatus::Added,
        "removed" => FileStatus::Removed,
        "modified" | "changed" => FileStatus::Modified,
        "renamed" => FileStatus::Renamed,
        "copied" => FileStatus::Copied,
        _ => FileStatus::Other,
    };
    let (hunks, state) = match v.get("patch").and_then(Value::as_str) {
        Some(p) => {
            let (hunks, was_cut) = patch::parse(p, MAX_PATCH_LINES);
            (
                hunks,
                if was_cut {
                    PatchState::Cut
                } else {
                    PatchState::Whole
                },
            )
        }
        None => (Vec::new(), PatchState::Missing),
    };
    let (added, removed) = patch::counts(&hunks);
    let count = |key: &str, fallback: u32| {
        number(v, &[key])
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(fallback)
    };
    Some(ChangedFile {
        path,
        previous_path: opt_text(v, &["previous_filename"], 4096),
        status,
        additions: count("additions", added),
        deletions: count("deletions", removed),
        hunks,
        patch: state,
    })
}

fn comment(v: &Value) -> Option<Comment> {
    let id = number(v, &["id"])?.to_string();
    let line = number(v, &["line"]).and_then(|l| u32::try_from(l).ok());
    let path = opt_text(v, &["path"], 4096);
    Some(Comment {
        id,
        author: text(v, &["user", "login"], MAX_SHORT),
        body: text(v, &["body"], MAX_TEXT),
        created: text(v, &["created_at"], 64),
        // A review comment whose line is gone from the latest changes has
        // no `line` (only `original_line`).
        outdated: path.is_some() && line.is_none(),
        path,
        line,
    })
}

fn check(v: &Value) -> Option<Check> {
    let name = opt_text(v, &["name"], MAX_SHORT)?;
    let status = text(v, &["status"], 32);
    let conclusion = text(v, &["conclusion"], 32);
    let state = match (status.as_str(), conclusion.as_str()) {
        ("queued" | "requested" | "pending", _) => CheckState::Pending,
        ("waiting", _) => CheckState::Waiting,
        ("in_progress", _) => CheckState::Running,
        (_, "success") => CheckState::Success,
        (_, "failure" | "timed_out" | "startup_failure") => CheckState::Failure,
        (_, "cancelled") => CheckState::Cancelled,
        (_, "skipped") => CheckState::Skipped,
        (_, "neutral" | "stale") => CheckState::Neutral,
        (_, "action_required") => CheckState::Waiting,
        _ => CheckState::Other,
    };
    Some(Check {
        name,
        state,
        state_label: if conclusion.is_empty() {
            status
        } else {
            conclusion
        },
        description: opt_text(v, &["output", "title"], MAX_SHORT),
        web_url: opt_text(v, &["html_url"], 2048),
    })
}

fn page<T>(
    response: &ApiResponse,
    list: Option<&[Value]>,
    read: fn(&Value) -> Option<T>,
) -> Result<Page<T>, HostingError> {
    let list = list.ok_or_else(|| HostingError::Invalid("expected a list".into()))?;
    Ok(Page {
        items: list.iter().filter_map(read).collect(),
        next: next_page_from_link(response),
    })
}

impl HostingProvider for GitHub {
    fn id(&self) -> &str {
        ID
    }

    fn label(&self) -> &str {
        "GitHub"
    }

    fn vcs_provider(&self) -> &str {
        "git"
    }

    fn change_request_noun(&self) -> &str {
        "pull request"
    }

    fn review_references(&self, repo: &HostedRepo, message: &str) -> Vec<(String, String)> {
        ide_hosting::numbered_references(message, '#', &repo.path)
            .into_iter()
            .map(|n| (format!("#{n}"), format!("{}/pull/{n}", repo.web_url())))
            .collect()
    }

    fn default_instances(&self) -> Vec<Instance> {
        vec![Instance::new(
            ID,
            "https://github.com",
            "https://api.github.com",
        )]
    }

    fn api_base(&self, web: &str) -> String {
        // GitHub Enterprise Server.
        format!("{}/api/v3", web.trim_end_matches('/'))
    }

    fn valid_path(&self, path: &str) -> bool {
        let parts: Vec<&str> = path.split('/').collect();
        parts.len() == 2 && parts.iter().all(|p| ide_hosting::remote::segment(p))
    }

    fn supports(&self, _kind: QueryKind) -> bool {
        true
    }

    fn auth_header(&self, token: &str) -> (String, String) {
        ("authorization".into(), format!("Bearer {token}"))
    }

    fn request(&self, repo: &HostedRepo, query: &Query) -> Result<ApiRequest, HostingError> {
        let base = base(repo);
        let page = query.page().max(1);
        Ok(get(match query {
            Query::ChangeRequests { state, .. } => {
                let state = match state {
                    StateFilter::Open => "open",
                    StateFilter::Closed => "closed",
                    StateFilter::All => "all",
                };
                format!(
                    "{base}/pulls?state={state}&sort=updated&direction=desc&per_page={PER_PAGE}&page={page}"
                )
            }
            Query::ChangeRequest { number } => format!("{base}/pulls/{number}"),
            Query::Files { number, .. } => {
                format!("{base}/pulls/{number}/files?per_page={PER_PAGE}&page={page}")
            }
            Query::Comments { number, .. } => {
                format!("{base}/issues/{number}/comments?per_page={PER_PAGE}&page={page}")
            }
            Query::ReviewComments { number, .. } => {
                format!("{base}/pulls/{number}/comments?per_page={PER_PAGE}&page={page}")
            }
            Query::Checks { commit, .. } => {
                if !ide_hosting::is_commit_id(commit) {
                    return Err(HostingError::Invalid("not a commit id".into()));
                }
                format!("{base}/commits/{commit}/check-runs?per_page={PER_PAGE}&page={page}")
            }
        }))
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
        let top = || items(&v, None, MAX_PAGE_ITEMS);
        Ok(match query {
            Query::ChangeRequests { .. } => {
                Answer::ChangeRequests(page(response, top(), change_request)?)
            }
            Query::ChangeRequest { .. } => Answer::ChangeRequest(Box::new(
                change_request(&v)
                    .ok_or_else(|| HostingError::Invalid("no pull request".into()))?,
            )),
            Query::Files { .. } => Answer::Files(page(response, top(), changed_file)?),
            Query::Comments { .. } | Query::ReviewComments { .. } => {
                Answer::Comments(page(response, top(), comment)?)
            }
            Query::Checks { .. } => Answer::Checks(page(
                response,
                items(&v, Some("check_runs"), MAX_PAGE_ITEMS),
                check,
            )?),
        })
    }

    fn action_request(
        &self,
        repo: &HostedRepo,
        action: &Action,
    ) -> Result<ApiRequest, HostingError> {
        action.check().map_err(HostingError::Invalid)?;
        let base = base(repo);
        let request = match action {
            Action::Comment { number, body } => ApiRequest::post(
                format!("{base}/issues/{number}/comments"),
                &json!({ "body": body }),
            ),
            Action::LineComment {
                number,
                head,
                path,
                line,
                body,
                ..
            } => ApiRequest::post(
                format!("{base}/pulls/{number}/comments"),
                &json!({
                    "body": body,
                    "commit_id": head,
                    "path": path,
                    "line": line,
                    "side": "RIGHT",
                }),
            ),
        };
        Ok(request
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28"))
    }

    fn parse_action(
        &self,
        _repo: &HostedRepo,
        _action: &Action,
        response: &ApiResponse,
    ) -> Result<ActionOutcome, HostingError> {
        if response.status != 201 {
            return Err(status_error(response));
        }
        let v = response.json()?;
        Ok(ActionOutcome {
            web_url: opt_text(&v, &["html_url"], 2048),
            id: number(&v, &["id"]).map(|n| n.to_string()),
        })
    }
}
