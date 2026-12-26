//! Pull and merge requests in the Version Control tool window (Phase 3
//! 037) against a local GitLab API fixture: a loopback server answering
//! with the provider's hand-written fixtures and recording every request.
//! No real service, account or token is used.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::hosting::HostingDetection;
use ide_workbench::model::change_requests as cr;

use super::kit::{Workspace, assert_every_control_named, frames, wait_for_label, wait_until};

const TOKEN: &str = "glpat-synthetic-ui-0123456789";
const P: &str = "/api/v4/projects/group%2Fproj";
const THREAD: &str = "6a9c1750b37d513a43987b574953fceb50b03ce7";
const HEAD: &str = "4444444444444444444444444444444444444444";

/// One request as the fixture saw it: request line, headers (lower
/// case), body.
pub(super) type Seen = (String, String, String);

pub(super) fn fixture(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/version-control/gitlab/tests/fixtures");
    std::fs::read(dir.join(name)).unwrap()
}

/// The loopback API: answers the routes, records everything it gets.
pub(super) fn serve(routes: BTreeMap<String, (u16, Vec<u8>)>) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let web = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            let (head, body) = loop {
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).into_owned();
                    let length: usize = head
                        .to_ascii_lowercase()
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length {
                        let body =
                            String::from_utf8_lossy(&data[end + 4..end + 4 + length]).into_owned();
                        break (head, body);
                    }
                }
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            };
            let line = head.lines().next().unwrap_or("").to_owned();
            let key = line
                .rsplit_once(' ')
                .map_or(line.clone(), |(k, _)| k.to_owned());
            log.lock()
                .unwrap()
                .push((line, head.to_ascii_lowercase(), body));
            let (status, body) = routes
                .get(&key)
                .cloned()
                .unwrap_or((404, b"{\"message\":\"404 Not Found\"}".to_vec()));
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
    });
    (web, seen)
}

pub(super) fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", root)
        .output()
        .expect("this test needs git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

#[test]
fn merge_requests_are_read_when_asked_and_a_comment_is_sent_once_as_shown() {
    let list: serde_json::Value = serde_json::from_slice(&fixture("merge_requests.json")).unwrap();
    let mut routes = BTreeMap::new();
    let get = |path: &str| format!("GET {P}{path}");
    routes.insert(
        get("/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page=50&page=1"),
        (200, fixture("merge_requests.json")),
    );
    routes.insert(
        get("/merge_requests/7"),
        (200, list[0].to_string().into_bytes()),
    );
    routes.insert(
        get("/merge_requests/7/diffs?per_page=50&page=1"),
        (200, fixture("diffs.json")),
    );
    routes.insert(
        get("/merge_requests/7/discussions?per_page=50&page=1"),
        (200, fixture("discussions.json")),
    );
    routes.insert(
        get("/repository/commits/4444444444444444444444444444444444444444/statuses?per_page=50&page=1"),
        (200, fixture("statuses.json")),
    );
    routes.insert(
        format!("POST {P}/merge_requests/7/notes"),
        (201, b"{\"id\":901}".to_vec()),
    );
    routes.insert(
        format!("POST {P}/merge_requests/7/approve"),
        (201, b"{\"approved\":true}".to_vec()),
    );
    routes.insert(
        format!("PUT {P}/merge_requests/7/discussions/{THREAD}"),
        (200, format!("{{\"id\":\"{THREAD}\"}}").into_bytes()),
    );
    let (web, seen) = serve(routes);

    let ws = Workspace::new().file("a.txt", "one\n").settings(&format!(
        "[[hosting.instance]]\nprovider = \"gitlab\"\nurl = \"{web}\"\n"
    ));
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "init"]);
    git(
        &ws.root,
        &["remote", "add", "origin", &format!("{web}/group/proj.git")],
    );
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    h.state_mut().show_view("vcs");
    frames(&mut h, 3);
    // The section is there, closed, and has read nothing.
    h.get_by_label("Pull and Merge Requests").click();
    frames(&mut h, 2);
    assert_eq!(h.state().change_requests.reads, 0);
    h.get_by_label("Find Hosted Repositories").click();
    wait_until(&mut h, "the hosted repository", |app| {
        app.ide.hosting_detection() == HostingDetection::Done
            && !app.ide.hosting_repositories().is_empty()
    });
    frames(&mut h, 2);
    assert!(seen.lock().unwrap().is_empty(), "finding sends nothing");
    assert_eq!(h.state().change_requests.reads, 0);

    // The list, read anonymously when asked.
    h.get_by_label("Show Merge Requests").click();
    wait_until(&mut h, "the merge requests", |app| {
        app.change_requests.read(&app.ide).list.items.len() == 2
    });
    frames(&mut h, 2);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert!(seen[0].0.starts_with("GET "), "{seen:?}");
        assert!(
            !seen[0].1.contains("authorization"),
            "anonymous until signed in"
        );
    }

    // A request, its files, comments and checks.
    let row = {
        let app = h.state();
        let view = app.change_requests.read(&app.ide);
        let first = &view.list.items[0];
        format!("{}, {}", cr::row_text(first), cr::row_detail(first))
    };
    h.get_by_label(&row).click();
    wait_until(&mut h, "the merge request's details", |app| {
        let v = app.change_requests.read(&app.ide);
        v.request.is_some()
            && v.files.items.len() == 3
            && !v.comments.items.is_empty()
            && v.checks.items.len() == 4
    });
    frames(&mut h, 2);
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|(line, _, _)| line.starts_with("GET ")),
        "reading changes nothing"
    );

    // Sign in: the token is typed into a hidden field and never shown.
    h.get_by_label("Sign In…").click();
    frames(&mut h, 2);
    h.get_by_label("Access token").type_text(TOKEN);
    frames(&mut h, 1);
    let tree = format!("{:?}", h.root().accesskit_node());
    assert!(!tree.contains(TOKEN), "the token is never shown");
    h.get_by_label("Sign In").click();
    wait_until(&mut h, "signed in", |app| {
        app.ide.hosting_repositories().iter().any(|r| r.signed_in)
    });
    assert!(h.state().change_requests.token.is_empty());

    // A comment: written, reviewed exactly as it would be sent, sent once.
    // Signing in reads everything again. All of it, because what arrives
    // after the request moves "Comment…" away from under a press.
    wait_until(&mut h, "the details again", |app| {
        let v = app.change_requests.read(&app.ide);
        v.request.is_some()
            && v.list.items.len() == 2
            && v.files.items.len() == 3
            && !v.comments.items.is_empty()
            && v.checks.items.len() == 4
    });
    frames(&mut h, 2);
    let posts = || {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|(line, _, _)| line.starts_with("POST "))
            .cloned()
            .collect::<Vec<_>>()
    };
    h.get_by_label("Comment…").click();
    // The editor opens on a later frame on a loaded runner.
    wait_for_label(&mut h, "Comment");
    h.get_by_label("Comment").type_text("Measured: 12% faster.");
    frames(&mut h, 1);
    // Read again while writing (a late sign-in or service change does
    // this): the dialog and its draft stay open.
    let state = h.state_mut();
    state.change_requests.reread(&mut state.ide);
    frames(&mut h, 2);
    assert_eq!(h.state().change_requests.draft, "Measured: 12% faster.");
    h.get_by_label("Comment");
    wait_until(&mut h, "the details read again", |app| {
        app.change_requests.read(&app.ide).request.is_some()
    });
    frames(&mut h, 1);
    h.get_by_label("Review…").click();
    frames(&mut h, 2);
    wait_until(&mut h, "the comment as it would be sent", |app| {
        matches!(app.dialog, Some(super::Dialog::HostSend(_)))
    });
    frames(&mut h, 5);
    h.get_by_label(&format!(
        "POST {web}/api/v4/projects/group%2Fproj/merge_requests/7/notes"
    ));
    h.get_by_label("{\"body\":\"Measured: 12% faster.\"}");
    assert!(posts().is_empty(), "nothing is sent before Send");
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_role_and_label(eframe::egui::accesskit::Role::Button, "Send Comment")
        .click();
    wait_until(&mut h, "the comment to be sent", |app| {
        app.ide
            .hosting_actions()
            .iter()
            .any(|a| matches!(a.state, ide_core::hosting::HostingActionState::Done(_)))
    });
    frames(&mut h, 3);
    let comments = posts();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert_eq!(comments[0].2, "{\"body\":\"Measured: 12% faster.\"}");
    assert!(
        comments[0].1.contains(&format!(
            "authorization: bearer {}",
            TOKEN.to_ascii_lowercase()
        )),
        "sent as the person"
    );
    assert!(h.state().dialog.is_none());
    assert_every_control_named(h.root().accesskit_node());

    // ADR 0094 D2: approving, bound to the head shown. GitLab has no
    // request for "request changes", so that control says why.
    {
        let app = h.state();
        let view = app.change_requests.read(&app.ide);
        let offers: Vec<_> = view.reviews.iter().map(|(v, o)| (*v, o.is_ok())).collect();
        assert_eq!(
            offers,
            [
                (cr::ReviewVerdict::Comment, false),
                (cr::ReviewVerdict::Approve, true),
                (cr::ReviewVerdict::RequestChanges, false),
            ]
        );
        assert!(view.resolve.is_ok());
    }
    let sent = |method: &'static str| {
        let seen = Arc::clone(&seen);
        move || {
            seen.lock()
                .unwrap()
                .iter()
                .filter(|(line, _, _)| line.starts_with(method))
                .cloned()
                .collect::<Vec<_>>()
        }
    };
    let (gets, puts) = (sent("GET "), sent("PUT "));
    h.get_by_label("Approve…").click();
    wait_for_label(&mut h, "Review comment");
    frames(&mut h, 2);
    h.get_by_label("Review…").click();
    wait_until(&mut h, "the approval as it would be sent", |app| {
        matches!(app.dialog, Some(super::Dialog::HostSend(_)))
    });
    frames(&mut h, 3);
    h.get_by_label(&format!("{{\"sha\":\"{HEAD}\"}}"));
    let before = gets().len();
    h.get_by_role_and_label(eframe::egui::accesskit::Role::Button, "Send Review")
        .click();
    wait_until(&mut h, "the approval to be sent", |app| {
        app.ide.hosting_actions().iter().any(|a| {
            a.kind == cr::ActionKind::Review(cr::ReviewVerdict::Approve)
                && matches!(a.state, ide_core::hosting::HostingActionState::Done(_))
        })
    });
    // The head was read again just before sending.
    assert!(
        gets()[before..]
            .iter()
            .any(|(line, _, _)| line == &format!("GET {P}/merge_requests/7 HTTP/1.1")),
        "{:?}",
        gets()
    );
    let approvals: Vec<_> = posts()
        .into_iter()
        .filter(|(line, _, _)| line.contains("/approve"))
        .collect();
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0].2, format!("{{\"sha\":\"{HEAD}\"}}"));

    // Resolving the line thread: described, shown, sent once.
    frames(&mut h, 2);
    // The thread's control is under its last comment, below the fold at
    // this window size: fold the files and checks away.
    h.get_by_label("Changed files (3)").click();
    frames(&mut h, 2);
    h.get_by_label("Checks (4)").click();
    frames(&mut h, 3);
    h.get_by_label("Resolve Thread…").scroll_to_me();
    frames(&mut h, 5);
    h.get_by_label("Resolve Thread…").click();
    wait_until(&mut h, "the thread change as it would be sent", |app| {
        matches!(app.dialog, Some(super::Dialog::HostSend(_)))
    });
    frames(&mut h, 3);
    assert!(puts().is_empty());
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_role_and_label(eframe::egui::accesskit::Role::Button, "Resolve Thread")
        .click();
    wait_until(&mut h, "the thread to be resolved", |app| {
        app.ide.hosting_actions().iter().any(|a| {
            a.kind == cr::ActionKind::ResolveThread
                && matches!(a.state, ide_core::hosting::HostingActionState::Done(_))
        })
    });
    let puts = puts();
    assert_eq!(puts.len(), 1, "{puts:?}");
    assert_eq!(puts[0].2, "{\"resolved\":true}");
}
