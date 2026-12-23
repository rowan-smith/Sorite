//! The GitLab provider against hand-written API fixtures shaped like the
//! REST API v4's documented answers (no real account, nothing sent).

use ide_hosting::{
    Action, Answer, ApiResponse, ChangeState, CheckState, FileStatus, HostedRepo, HostingError,
    HostingProvider, Instance, PatchState, Query, QueryKind, Registration, Registry, StateFilter,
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
            &ok("notes.json", ""),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(notes.items.len(), 2, "system notes are left out");
    assert_eq!(notes.items[1].path.as_deref(), Some("src/index.rs"));
    assert_eq!(notes.items[1].line, Some(11));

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
