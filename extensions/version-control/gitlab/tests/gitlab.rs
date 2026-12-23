//! The GitLab provider against hand-written API fixtures shaped like the
//! REST API v4's documented answers (no real account, nothing sent).

use ide_hosting::{
    Action, ActionKind, Answer, ApiResponse, ChangeState, CheckKind, CheckState, FileStatus,
    HostedRepo, HostingError, HostingProvider, Instance, Method, PatchState, Query, QueryKind,
    Registration, Registry, ReviewVerdict, StateFilter,
};
use ide_hosting_gitlab::GitLab;
use std::sync::Arc;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn ok(name: &str, next: &str) -> ApiResponse {
    ApiResponse {
        status: 200,
        headers: vec![("X-Next-Page".to_owned(), next.to_owned())],
        body: fixture(name),
        truncated: false,
    }
}

fn repo() -> HostedRepo {
    let mut registry = Registry::default();
    assert!(registry.register(Registration::built_in(Arc::new(GitLab))));
    registry
        .match_remote("https://gitlab.com/group/sub/proj.git", &[])
        .unwrap()
}

#[test]
fn a_self_managed_instance_is_matched_only_when_configured() {
    let mut registry = Registry::default();
    registry.register(Registration::built_in(Arc::new(GitLab)));
    let address = "git@git.example.org:team/app.git";
    assert_eq!(registry.match_remote(address, &[]), None);
    let configured = [Instance::new(
        "gitlab",
        "https://git.example.org",
        &GitLab.api_base("https://git.example.org/"),
    )];
    let repo = registry.match_remote(address, &configured).unwrap();
    assert_eq!(repo.instance.api, "https://git.example.org/api/v4");
    // An instance configured for a provider that is not admitted is ignored.
    let other = [Instance::new(
        "github",
        "https://ghe.example.org",
        "https://ghe.example.org/api/v3",
    )];
    assert_eq!(
        registry.match_remote("https://ghe.example.org/a/b", &other),
        None
    );
}

#[test]
fn requests_use_the_encoded_project_path() {
    let p = GitLab;
    let r = repo();
    let list = p
        .request(
            &r,
            &Query::ChangeRequests {
                state: StateFilter::Open,
                page: 1,
            },
        )
        .unwrap();
    assert_eq!(
        list.path,
        "/projects/group%2Fsub%2Fproj/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page=50&page=1"
    );
    assert!(!p.supports(QueryKind::ReviewComments));
    assert!(matches!(
        p.request(&r, &Query::ReviewComments { number: 7, page: 1 }),
        Err(HostingError::Unsupported(_))
    ));
}

#[test]
fn merge_requests_files_notes_and_statuses() {
    let p = GitLab;
    let r = repo();
    let Answer::ChangeRequests(mrs) = p
        .parse(
            &r,
            &Query::ChangeRequests {
                state: StateFilter::All,
                page: 1,
            },
            &ok("merge_requests.json", "2"),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(mrs.next, Some(2));
    let first = &mrs.items[0];
    assert_eq!(
        (first.number, first.state, first.draft),
        (7, ChangeState::Open, true)
    );
    assert_eq!(
        first.start.as_deref(),
        Some("6666666666666666666666666666666666666666")
    );
    assert_eq!(mrs.items[1].state, ChangeState::Closed);
    assert_eq!(mrs.items[1].state_label, "locked");
    assert_eq!(mrs.items[1].base, None);

    let Answer::Files(files) = p
        .parse(
            &r,
            &Query::Files { number: 7, page: 1 },
            &ok("diffs.json", ""),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(files.next, None);
    assert_eq!((files.items[0].additions, files.items[0].deletions), (1, 0));
    assert_eq!(files.items[0].hunks[0].lines[1].new, Some(11));
    assert_eq!(files.items[1].status, FileStatus::Renamed);
    assert_eq!(files.items[1].previous_path.as_deref(), Some("README"));
    assert_eq!(files.items[2].status, FileStatus::Removed);
    assert_eq!(files.items[2].patch, PatchState::Missing);

    let Answer::Comments(notes) = p
        .parse(
            &r,
            &Query::Comments { number: 7, page: 1 },
            &ok("discussions.json", ""),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(notes.items.len(), 3, "system notes are left out");
    assert_eq!(notes.items[1].path.as_deref(), Some("src/index.rs"));
    assert_eq!(notes.items[1].line, Some(11));
    // A general comment cannot be resolved; a line thread can, and both of
    // its comments name it.
    assert_eq!(
        (notes.items[0].thread.as_deref(), notes.items[0].resolved),
        (None, None)
    );
    let thread = Some("6a9c1750b37d513a43987b574953fceb50b03ce7");
    assert_eq!(notes.items[1].thread.as_deref(), thread);
    assert_eq!(notes.items[2].thread.as_deref(), thread);
    assert_eq!(notes.items[2].resolved, Some(false));

    let Answer::Checks(checks) = p
        .parse(
            &r,
            &Query::Checks {
                commit: "4444444".into(),
                page: 1,
            },
            &ok("statuses.json", ""),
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
            CheckState::Waiting,
            CheckState::Running
        ]
    );
    assert!(checks.items.iter().all(|c| c.kind == CheckKind::Status));
    assert!(checks.items.iter().all(|c| c.id.is_some()));
}

#[test]
fn line_comments_need_the_merge_requests_commits() {
    let p = GitLab;
    let r = repo();
    let without = Action::LineComment {
        number: 7,
        head: "4444444444444444444444444444444444444444".into(),
        base: None,
        start: None,
        path: "src/index.rs".into(),
        line: 11,
        body: "nit".into(),
    };
    assert!(matches!(
        p.action_request(&r, &without),
        Err(HostingError::Invalid(_))
    ));
    let with = Action::LineComment {
        number: 7,
        head: "4444444444444444444444444444444444444444".into(),
        base: Some("5555555555555555555555555555555555555555".into()),
        start: Some("6666666666666666666666666666666666666666".into()),
        path: "src/index.rs".into(),
        line: 11,
        body: "nit".into(),
    };
    let request = p.action_request(&r, &with).unwrap();
    assert_eq!(
        request.path,
        "/projects/group%2Fsub%2Fproj/merge_requests/7/discussions"
    );
    let body: serde_json::Value = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
    assert_eq!(body["position"]["new_line"], 11);
    let created = ApiResponse {
        status: 201,
        headers: Vec::new(),
        body: br#"{"id": "6a9c1750b37d513a43987b574953fceb50b03ce7", "notes": [{"id": 1126}]}"#
            .to_vec(),
        truncated: false,
    };
    let outcome = p.parse_action(&r, &with, &created).unwrap();
    assert_eq!(
        outcome.web_url.as_deref(),
        Some("https://gitlab.com/group/sub/proj/-/merge_requests/7#note_1126")
    );
}

/// Contract 1.1: merge requests a commit message names become links.
#[test]
fn messages_name_merge_requests() {
    let p = GitLab;
    let refs = p.review_references(
        &repo(),
        "Merge branch 'x'\n\nSee merge request group/sub/proj!7",
    );
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].0, "!7");
    assert!(
        refs[0].1.ends_with("/group/sub/proj/-/merge_requests/7"),
        "{:?}",
        refs
    );
}

/// ADR 0094 D3: each provider-neutral state maps to GitLab's own filter.
#[test]
fn every_state_filter_maps_to_gitlabs_own() {
    let p = GitLab;
    let r = repo();
    let path = |state| {
        p.request(&r, &Query::ChangeRequests { state, page: 1 })
            .unwrap()
            .path
    };
    for (state, word) in [
        (StateFilter::Open, "opened"),
        (StateFilter::Merged, "merged"),
        (StateFilter::ClosedUnmerged, "closed"),
        (StateFilter::All, "all"),
    ] {
        assert!(path(state).contains(&format!("state={word}&")), "{state:?}");
    }
    let Answer::ChangeRequests(merged) = p
        .parse(
            &r,
            &Query::ChangeRequests {
                state: StateFilter::Merged,
                page: 1,
            },
            &ok("merged_merge_requests.json", ""),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(
        merged.items.iter().map(|m| m.number).collect::<Vec<_>>(),
        [40, 38]
    );
    assert_eq!(merged.incomplete, None, "GitLab filters on the service");
    assert!(!p.supports(QueryKind::Statuses));
}

/// ADR 0094 D2: approving names the head, resolving names the thread,
/// and the verdicts GitLab has no request for are refused with a reason.
#[test]
fn approvals_and_thread_resolution_are_described_exactly() {
    let p = GitLab;
    let r = repo();
    let head = "4444444444444444444444444444444444444444".to_owned();
    let approve = Action::Review {
        number: 7,
        head: head.clone(),
        verdict: ReviewVerdict::Approve,
        body: String::new(),
    };
    let request = p.action_request(&r, &approve).unwrap();
    assert_eq!(request.method, Method::Post);
    assert_eq!(
        request.path,
        "/projects/group%2Fsub%2Fproj/merge_requests/7/approve"
    );
    assert_eq!(
        request.body.as_deref(),
        Some(format!("{{\"sha\":\"{head}\"}}").as_str())
    );
    let answer = |status: u16| ApiResponse {
        status,
        headers: Vec::new(),
        body: b"{}".to_vec(),
        truncated: false,
    };
    assert!(p.parse_action(&r, &approve, &answer(201)).is_ok());
    let moved = p.parse_action(&r, &approve, &answer(409)).unwrap_err();
    assert!(moved.to_string().contains("changed"), "{moved}");

    for verdict in [ReviewVerdict::RequestChanges, ReviewVerdict::Comment] {
        assert!(p.offers(ActionKind::Review(verdict)).is_err());
        let refused = p.action_request(
            &r,
            &Action::Review {
                number: 7,
                head: head.clone(),
                verdict,
                body: "Please split this".into(),
            },
        );
        assert!(
            matches!(refused, Err(HostingError::Unsupported(_))),
            "{refused:?}"
        );
    }
    assert!(p.offers(ActionKind::ResolveThread).is_ok());

    let resolve = Action::ResolveThread {
        number: 7,
        head: head.clone(),
        thread: "6a9c1750b37d513a43987b574953fceb50b03ce7".into(),
        resolve: true,
    };
    let request = p.action_request(&r, &resolve).unwrap();
    assert_eq!(request.method, Method::Put);
    assert_eq!(
        request.path,
        "/projects/group%2Fsub%2Fproj/merge_requests/7/discussions/6a9c1750b37d513a43987b574953fceb50b03ce7"
    );
    assert_eq!(request.body.as_deref(), Some("{\"resolved\":true}"));
    assert!(p.parse_action(&r, &resolve, &answer(200)).is_ok());
    // A thread id that could change the path is refused before it is
    // described.
    let bad = Action::ResolveThread {
        number: 7,
        head,
        thread: "../../x".into(),
        resolve: false,
    };
    assert!(p.action_request(&r, &bad).is_err());
}
