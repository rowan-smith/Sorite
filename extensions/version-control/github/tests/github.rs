//! The GitHub provider against hand-written API fixtures shaped like the
//! REST API's documented answers (no real account, nothing sent).

use ide_hosting::{
    Action, ActionKind, Answer, ApiResponse, ChangeState, CheckKind, CheckState, FileStatus,
    HostedRepo, HostingError, HostingProvider, Method, PatchState, Query, QueryKind, Registration,
    Registry, ReviewVerdict, StateFilter,
};
use ide_hosting_github::GitHub;
use std::sync::Arc;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn ok(name: &str, link: Option<&str>) -> ApiResponse {
    ApiResponse {
        status: 200,
        headers: link
            .map(|l| vec![("Link".to_owned(), l.to_owned())])
            .unwrap_or_default(),
        body: fixture(name),
        truncated: false,
    }
}

fn repo() -> HostedRepo {
    let mut registry = Registry::default();
    assert!(registry.register(Registration::built_in(Arc::new(GitHub))));
    registry
        .match_remote("git@github.com:octo-org/hello.git", &[])
        .unwrap()
}

#[test]
fn requests_read_only_and_name_the_repository() {
    let p = GitHub;
    let r = repo();
    let list = p
        .request(
            &r,
            &Query::ChangeRequests {
                state: StateFilter::Open,
                page: 2,
            },
        )
        .unwrap();
    assert_eq!(list.method, Method::Get);
    assert_eq!(
        list.path,
        "/repos/octo-org/hello/pulls?state=open&sort=updated&direction=desc&per_page=50&page=2"
    );
    assert!(list.headers.iter().all(|(k, _)| k != "authorization"));
    assert!(list.body.is_none());
    let checks = p
        .request(
            &r,
            &Query::Checks {
                commit: "1111111".into(),
                page: 1,
            },
        )
        .unwrap();
    assert_eq!(
        checks.path,
        "/repos/octo-org/hello/commits/1111111/check-runs?per_page=50&page=1"
    );
    // A commit "id" that could change the path is refused.
    assert!(
        p.request(
            &r,
            &Query::Checks {
                commit: "../../x".into(),
                page: 1
            }
        )
        .is_err()
    );
}

#[test]
fn pull_requests_are_read_with_their_state_and_branches() {
    let p = GitHub;
    let query = Query::ChangeRequests {
        state: StateFilter::All,
        page: 1,
    };
    let Answer::ChangeRequests(page) = p
        .parse(
            &repo(),
            &query,
            &ok("pulls.json", Some("<https://api.github.com/repos/octo-org/hello/pulls?state=all&page=2>; rel=\"next\"")),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(page.next, Some(2));
    assert_eq!(page.items.len(), 2, "an item without a number is skipped");
    assert_eq!(
        page.incomplete.as_deref(),
        Some("1 entry could not be read")
    );
    let first = &page.items[0];
    assert_eq!((first.number, first.state), (42, ChangeState::Open));
    assert_eq!(first.source_branch, "feature/parser");
    assert_eq!(
        first.head.as_deref(),
        Some("1111111111111111111111111111111111111111")
    );
    assert_eq!(first.labels, ["enhancement", "parser"]);
    // The description is kept as text, as written.
    assert!(first.body.contains("<script>"));
    let merged = &page.items[1];
    assert_eq!(merged.state, ChangeState::Merged);
    assert!(merged.draft);
    assert_eq!(merged.base, None, "not a commit id");
    assert_eq!(merged.body, "");
}

#[test]
fn files_comments_and_checks() {
    let p = GitHub;
    let r = repo();
    let Answer::Files(files) = p
        .parse(
            &r,
            &Query::Files {
                number: 42,
                page: 1,
            },
            &ok("files.json", None),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(files.next, None);
    assert_eq!(files.items[0].hunks[0].lines.len(), 5);
    assert_eq!(files.items[0].patch, PatchState::Whole);
    assert_eq!((files.items[0].additions, files.items[0].deletions), (2, 1));
    assert_eq!(files.items[1].status, FileStatus::Renamed);
    assert_eq!(files.items[1].previous_path.as_deref(), Some("docs/old.md"));
    assert_eq!(files.items[2].patch, PatchState::Missing);

    let Answer::Comments(comments) = p
        .parse(
            &r,
            &Query::ReviewComments {
                number: 42,
                page: 1,
            },
            &ok("review_comments.json", None),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(comments.items[0].line, Some(2));
    assert!(!comments.items[0].outdated);
    assert!(comments.items[1].outdated);
    let Answer::Comments(general) = p
        .parse(
            &r,
            &Query::Comments {
                number: 42,
                page: 1,
            },
            &ok("comments.json", None),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(general.items[0].path, None);

    let Answer::Checks(checks) = p
        .parse(
            &r,
            &Query::Checks {
                commit: "1111111".into(),
                page: 1,
            },
            &ok("check_runs.json", None),
        )
        .unwrap()
    else {
        panic!()
    };
    let states: Vec<_> = checks.items.iter().map(|c| c.state).collect();
    assert_eq!(
        states,
        [
            CheckState::Success,
            CheckState::Failure,
            CheckState::Running,
            CheckState::Waiting
        ]
    );
    assert_eq!(
        checks.items[1].description.as_deref(),
        Some("3 tests failed")
    );
    assert!(checks.items.iter().all(|c| c.kind == CheckKind::Run));
    assert_eq!(checks.incomplete, None, "4 counted, 4 sent");
}

#[test]
fn errors_are_named_and_cut_answers_refused() {
    let p = GitHub;
    let r = repo();
    let q = Query::ChangeRequest { number: 1 };
    let status = |code: u16, body: &str| ApiResponse {
        status: code,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
        truncated: false,
    };
    assert_eq!(
        p.parse(&r, &q, &status(401, "{}")),
        Err(HostingError::SignInNeeded)
    );
    assert_eq!(
        p.parse(&r, &q, &status(404, "{}")),
        Err(HostingError::NotFound)
    );
    assert!(matches!(
        p.parse(&r, &q, &status(200, "not json")),
        Err(HostingError::Invalid(_))
    ));
    let mut cut = ok("pulls.json", None);
    cut.truncated = true;
    assert!(matches!(
        p.parse(
            &r,
            &Query::ChangeRequests {
                state: StateFilter::Open,
                page: 1
            },
            &cut
        ),
        Err(HostingError::Invalid(_))
    ));
}

#[test]
fn comments_are_the_only_changes_and_are_checked_first() {
    let p = GitHub;
    let r = repo();
    let comment = p
        .action_request(
            &r,
            &Action::Comment {
                number: 42,
                body: "Thanks!".into(),
            },
        )
        .unwrap();
    assert_eq!(comment.method, Method::Post);
    assert_eq!(comment.path, "/repos/octo-org/hello/issues/42/comments");
    assert_eq!(comment.body.as_deref(), Some("{\"body\":\"Thanks!\"}"));
    let line = p
        .action_request(
            &r,
            &Action::LineComment {
                number: 42,
                head: "1111111111111111111111111111111111111111".into(),
                base: None,
                start: None,
                path: "src/config.rs".into(),
                line: 2,
                body: "nit".into(),
            },
        )
        .unwrap();
    let body: serde_json::Value = serde_json::from_str(line.body.as_deref().unwrap()).unwrap();
    assert_eq!(body["side"], "RIGHT");
    assert_eq!(body["line"], 2);
    assert!(
        p.action_request(
            &r,
            &Action::Comment {
                number: 42,
                body: "  ".into()
            }
        )
        .is_err()
    );
    assert!(
        p.action_request(
            &r,
            &Action::LineComment {
                number: 1,
                head: "zzz".into(),
                base: None,
                start: None,
                path: "a".into(),
                line: 1,
                body: "x".into()
            }
        )
        .is_err()
    );
    let created = ApiResponse {
        status: 201,
        headers: Vec::new(),
        body: br#"{"id": 77, "html_url": "https://github.com/octo-org/hello/pull/42#issuecomment-77"}"#.to_vec(),
        truncated: false,
    };
    let outcome = p
        .parse_action(
            &r,
            &Action::Comment {
                number: 42,
                body: "x".into(),
            },
            &created,
        )
        .unwrap();
    assert_eq!(outcome.id.as_deref(), Some("77"));
}

/// Contract 1.1: pull requests a commit message names become links; a
/// reference to another repository does not.
#[test]
fn messages_name_pull_requests() {
    let p = GitHub;
    let refs = p.review_references(&repo(), "Fix totals (#12), see octo-org/other#3");
    assert_eq!(
        refs,
        [(
            "#12".to_owned(),
            "https://github.com/octo-org/hello/pull/12".to_owned()
        )]
    );
}

/// ADR 0094 D3: GitHub has no merged filter, so both closed states read
/// `state=closed` and keep the matching items, saying what was left out.
#[test]
fn closed_pull_requests_are_split_by_merge_state() {
    let p = GitHub;
    let r = repo();
    for state in [StateFilter::Merged, StateFilter::ClosedUnmerged] {
        let request = p
            .request(&r, &Query::ChangeRequests { state, page: 1 })
            .unwrap();
        assert!(request.path.contains("state=closed&"), "{}", request.path);
    }
    let read = |state| {
        let Answer::ChangeRequests(page) = p
            .parse(
                &r,
                &Query::ChangeRequests { state, page: 1 },
                &ok("closed_pulls.json", None),
            )
            .unwrap()
        else {
            panic!()
        };
        page
    };
    let merged = read(StateFilter::Merged);
    assert_eq!(
        merged.items.iter().map(|c| c.number).collect::<Vec<_>>(),
        [40, 38]
    );
    assert!(merged.items.iter().all(|c| c.state_label == "merged"));
    assert!(
        merged
            .incomplete
            .as_deref()
            .unwrap()
            .contains("1 closed pull request"),
        "{:?}",
        merged.incomplete
    );
    let closed = read(StateFilter::ClosedUnmerged);
    assert_eq!(
        closed.items.iter().map(|c| c.number).collect::<Vec<_>>(),
        [39]
    );
    assert_eq!(closed.items[0].state, ChangeState::Closed);
}

/// ADR 0094 D4: legacy statuses are read alongside check runs, each with
/// its own kind, id and commit.
#[test]
fn legacy_statuses_are_read_with_their_identity_and_commit() {
    let p = GitHub;
    let r = repo();
    assert!(p.supports(QueryKind::Statuses));
    let commit = "1111111111111111111111111111111111111111".to_owned();
    let request = p
        .request(
            &r,
            &Query::Statuses {
                commit: commit.clone(),
                page: 1,
            },
        )
        .unwrap();
    assert_eq!(
        request.path,
        format!("/repos/octo-org/hello/commits/{commit}/status?per_page=50&page=1")
    );
    let Answer::Checks(statuses) = p
        .parse(
            &r,
            &Query::Statuses {
                commit: commit.clone(),
                page: 1,
            },
            &ok("combined_status.json", None),
        )
        .unwrap()
    else {
        panic!()
    };
    let read: Vec<_> = statuses
        .items
        .iter()
        .map(|s| (s.kind, s.id.as_deref(), s.name.as_str(), s.state))
        .collect();
    assert_eq!(
        read,
        [
            (
                CheckKind::Status,
                Some("1001"),
                "ci/jenkins",
                CheckState::Success
            ),
            (
                CheckKind::Status,
                Some("1002"),
                "build",
                CheckState::Failure
            ),
            (
                CheckKind::Status,
                Some("1003"),
                "coverage",
                CheckState::Pending
            ),
        ]
    );
    assert_eq!(statuses.items[1].state_label, "error");
    assert!(
        statuses
            .items
            .iter()
            .all(|s| s.revision.as_deref() == Some(commit.as_str()))
    );

    // A count the pages cannot reach is reported.
    let mut short = ok("combined_status.json", None);
    short.body = String::from_utf8(short.body)
        .unwrap()
        .replace("\"total_count\": 3", "\"total_count\": 5")
        .into_bytes();
    let Answer::Checks(short) = p
        .parse(&r, &Query::Statuses { commit, page: 1 }, &short)
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(
        short.incomplete.as_deref(),
        Some("GitHub counted 5 statuses; 3 were sent")
    );
}

/// ADR 0094 D2: a review names the head it reviews; thread resolution
/// is not offered (GraphQL only) and says why.
#[test]
fn reviews_name_their_head_and_threads_are_not_resolved() {
    let p = GitHub;
    let r = repo();
    let head = "1111111111111111111111111111111111111111".to_owned();
    let review = |verdict, body: &str| Action::Review {
        number: 42,
        head: head.clone(),
        verdict,
        body: body.into(),
    };
    let approve = p
        .action_request(&r, &review(ReviewVerdict::Approve, ""))
        .unwrap();
    assert_eq!(approve.path, "/repos/octo-org/hello/pulls/42/reviews");
    let body: serde_json::Value = serde_json::from_str(approve.body.as_deref().unwrap()).unwrap();
    assert_eq!(
        body,
        serde_json::json!({ "commit_id": head, "event": "APPROVE" })
    );
    let changes = p
        .action_request(&r, &review(ReviewVerdict::RequestChanges, "Split this"))
        .unwrap();
    let body: serde_json::Value = serde_json::from_str(changes.body.as_deref().unwrap()).unwrap();
    assert_eq!(body["event"], "REQUEST_CHANGES");
    assert_eq!(body["body"], "Split this");
    // Requesting changes and commenting need words; approving does not.
    assert!(
        p.action_request(&r, &review(ReviewVerdict::RequestChanges, " "))
            .is_err()
    );
    assert!(
        p.action_request(&r, &review(ReviewVerdict::Comment, ""))
            .is_err()
    );
    let answered = ApiResponse {
        status: 200,
        headers: Vec::new(),
        body: br#"{"id": 80, "html_url": "https://github.com/octo-org/hello/pull/42#pullrequestreview-80"}"#.to_vec(),
        truncated: false,
    };
    let outcome = p
        .parse_action(&r, &review(ReviewVerdict::Approve, ""), &answered)
        .unwrap();
    assert_eq!(outcome.id.as_deref(), Some("80"));

    assert!(
        p.offers(ActionKind::Review(ReviewVerdict::RequestChanges))
            .is_ok()
    );
    let why = p.offers(ActionKind::ResolveThread).unwrap_err();
    assert!(why.contains("GraphQL"), "{why}");
    assert!(matches!(
        p.action_request(
            &r,
            &Action::ResolveThread {
                number: 42,
                head,
                thread: "abc".into(),
                resolve: true
            }
        ),
        Err(HostingError::Unsupported(_))
    ));
}
