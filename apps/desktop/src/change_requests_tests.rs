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

/// One request as the fixture saw it: request line, headers (lower
/// case), body.
type Seen = (String, String, String);

fn fixture(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/version-control/gitlab/tests/fixtures");
    std::fs::read(dir.join(name)).unwrap()
}

/// The loopback API: answers the routes, records everything it gets.
fn serve(routes: BTreeMap<String, (u16, Vec<u8>)>) -> (String, Arc<Mutex<Vec<Seen>>>) {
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

fn git(root: &Path, args: &[&str]) {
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
        get("/merge_requests/7/notes?sort=asc&order_by=created_at&per_page=50&page=1"),
        (200, fixture("notes.json")),
    );
    routes.insert(
        get("/repository/commits/4444444444444444444444444444444444444444/statuses?per_page=50&page=1"),
        (200, fixture("statuses.json")),
    );
    routes.insert(
        format!("POST {P}/merge_requests/7/notes"),
        (201, b"{\"id\":901}".to_vec()),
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
    wait_until(&mut h, "the details again", |app| {
        app.change_requests.read(&app.ide).request.is_some()
    });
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
    let posts = posts();
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert_eq!(posts[0].2, "{\"body\":\"Measured: 12% faster.\"}");
    assert!(
        posts[0].1.contains(&format!(
            "authorization: bearer {}",
            TOKEN.to_ascii_lowercase()
        )),
        "sent as the person"
    );
    assert!(h.state().dialog.is_none());
    assert_every_control_named(h.root().accesskit_node());
}
