//! Phase 3 034 in the core: `.http` documents are read but never sent on
//! open; the send command sends the request at the caret against a local
//! fixture; private environment values are used only in trusted folders
//! and are masked in history, previews, exports and copies; requests can
//! be cancelled; a second environment provider registers through the
//! contract; the documentation viewer renders project pages safely,
//! follows only local links inside the folder and refuses active content.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::Invalidation;
use ide_core::documentation::{DocLink, DocSource};
use ide_core::http_client::{HttpExchangeId, HttpState};
use ide_core::{CommandOutcome, Ide, IdeOptions};
use ide_http::env::{Environment, EnvironmentProvider, EnvironmentQuery, Registration, Variable};
use ide_text::Selection;

const SECRET: &str = "very-private-token-42";

/// A local server: `/echo` answers with the request (headers and body),
/// `/stall` sends headers and stalls. Counts requests.
fn server() -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let counter = Arc::clone(&counter);
            std::thread::spawn(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                if head.starts_with("GET /stall") {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nab",
                    );
                    std::thread::sleep(Duration::from_secs(20));
                    return;
                }
                let mut reply = head.into_bytes();
                reply.extend_from_slice(&body);
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        reply.len()
                    )
                    .as_bytes(),
                );
                let _ = stream.write_all(&reply);
            });
        }
    });
    (port, hits)
}

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
}

fn fixture(port: u16) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(
        root.join("http-client.env.json"),
        format!(r#"{{"local": {{"base": "http://127.0.0.1:{port}"}}}}"#),
    )
    .unwrap();
    fs::write(
        root.join("http-client.private.env.json"),
        format!(r#"{{"local": {{"token": "{SECRET}"}}}}"#),
    )
    .unwrap();
    fs::write(
        root.join("api.http"),
        "### Echo\nPOST {{base}}/echo?key={{token}}\nAuthorization: Bearer {{token}}\nContent-Type: text/plain\n\nhello {{token}}\n\n### Stall\nGET {{base}}/stall\n\n### Public\nGET {{base}}/echo\n",
    )
    .unwrap();
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        dir,
    }
}

fn open(f: &Fixture, trusted: bool) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(
        f.dir.path().join("config"),
    )));
    ide.open_workspace(&f.root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    ide
}

fn finish(ide: &mut Ide, id: HttpExchangeId) -> HttpState {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        ide.poll(Instant::now());
        let state = ide
            .http_history()
            .into_iter()
            .find(|e| e.id == id)
            .unwrap()
            .state;
        if state != HttpState::Sending {
            return state;
        }
        assert!(Instant::now() < deadline, "the request did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn opening_never_sends_and_the_command_sends_the_request_at_the_caret_with_secrets_masked() {
    let (port, hits) = server();
    let f = fixture(port);
    let mut ide = open(&f, true);
    let doc = ide.open_file(&f.root.join("api.http")).unwrap();
    let view = ide.http_requests(doc).unwrap();
    assert_eq!(view.requests.len(), 3);
    assert_eq!(view.requests[0].name.as_deref(), Some("Echo"));
    ide.poll(Instant::now());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "opening and listing send nothing"
    );

    // Environments list names; secret values are never returned.
    let (envs, errors) = ide.http_environments(Some(doc));
    assert!(errors.is_empty(), "{errors:?}");
    let local = &envs[0];
    assert!(local.variables.contains(&("token".to_owned(), None)));
    assert!(!format!("{envs:?}").contains(SECRET));

    // Without an environment the request cannot be resolved.
    let err = ide.send_http_request(doc, 0).unwrap_err();
    assert!(err.contains("no environment is selected"), "{err}");
    ide.take_invalidations();
    ide.select_http_environment(Some("local"));
    assert!(ide.take_invalidations().contains(&Invalidation::HttpClient));

    let preview = ide.http_request_preview(doc, 0).unwrap();
    assert!(!format!("{preview:?}").contains(SECRET));
    assert!(preview.curl.contains("Bearer ••••"));

    // The caret in the first request's body; the command sends it.
    let offset = fs::read_to_string(f.root.join("api.http"))
        .unwrap()
        .find("hello")
        .unwrap();
    ide.set_selection(doc, Selection::caret(offset));
    assert_eq!(
        ide.execute_command("http.sendRequest", Some(doc)).unwrap(),
        CommandOutcome::Done
    );
    let entry = ide.http_history().pop().unwrap();
    assert_eq!(finish(&mut ide, entry.id), HttpState::Done);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let exchange = ide.http_exchange(entry.id).unwrap();
    let ide_http::Outcome::Response(response) = &exchange.outcome else {
        panic!("{:?}", exchange.outcome)
    };
    // The server echoed the real token; Sorite shows and keeps it masked.
    assert_eq!(response.status, 200);
    let body = String::from_utf8_lossy(&response.body);
    assert!(body.contains("hello ••••"), "{body}");
    let everything = format!(
        "{:?}{:?}{:?}{}",
        ide.http_history(),
        exchange,
        ide.http_response_view(entry.id),
        ide.http_exchange_text(entry.id).unwrap()
    );
    assert!(
        !everything.contains(SECRET),
        "a secret leaked: {everything}"
    );
    let exported = f.dir.path().join("exchange.txt");
    ide.export_http_exchange(entry.id, &exported).unwrap();
    assert!(!fs::read_to_string(&exported).unwrap().contains(SECRET));
    assert!(
        ide.export_http_exchange(entry.id, &exported).is_err(),
        "never replaced"
    );
}

#[test]
fn a_stalled_request_is_cancelled_and_history_is_bounded_and_cleared() {
    let (port, _) = server();
    let f = fixture(port);
    let mut ide = open(&f, true);
    let doc = ide.open_file(&f.root.join("api.http")).unwrap();
    ide.select_http_environment(Some("local"));
    let id = ide.send_http_request(doc, 1).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    ide.poll(Instant::now());
    assert_eq!(ide.http_history()[0].state, HttpState::Sending);
    let started = Instant::now();
    assert_eq!(
        ide.execute_command("http.cancelRequests", None).unwrap(),
        CommandOutcome::Done
    );
    assert_eq!(finish(&mut ide, id), HttpState::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(ide.cancel_http_request(id).is_err(), "already finished");

    for _ in 0..ide_core::http_client::MAX_HISTORY + 3 {
        let id = ide.send_http_request(doc, 2).unwrap();
        finish(&mut ide, id);
    }
    assert_eq!(ide.http_history().len(), ide_core::http_client::MAX_HISTORY);
    ide.execute_command("http.clearHistory", None).unwrap();
    assert!(ide.http_history().is_empty());
}

#[test]
fn untrusted_folders_send_without_private_values() {
    let (port, hits) = server();
    let f = fixture(port);
    let mut ide = open(&f, false);
    let doc = ide.open_file(&f.root.join("api.http")).unwrap();
    ide.select_http_environment(Some("local"));
    let (envs, _) = ide.http_environments(Some(doc));
    assert!(envs[0].variables.iter().all(|(name, _)| name != "token"));
    let err = ide.send_http_request(doc, 0).unwrap_err();
    assert!(err.contains("only in trusted folders"), "{err}");
    let preview = ide.http_request_preview(doc, 2).unwrap();
    assert!(preview.notes[0].contains("not trusted"));
    let id = ide.send_http_request(doc, 2).unwrap();
    assert_eq!(finish(&mut ide, id), HttpState::Done);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[derive(Debug)]
struct Vault;

impl EnvironmentProvider for Vault {
    fn id(&self) -> &str {
        "vault"
    }
    fn label(&self) -> &str {
        "Test vault"
    }
    fn environments(&self, q: &EnvironmentQuery<'_>) -> Result<Vec<Environment>, String> {
        Ok(vec![Environment {
            name: "local".into(),
            variables: vec![Variable {
                name: "token".into(),
                value: format!("vault-{}", q.include_private),
                secret: true,
            }],
            providers: vec![],
        }])
    }
}

#[test]
fn a_second_provider_registers_through_the_contract() {
    let (port, _) = server();
    let f = fixture(port);
    fs::remove_file(f.root.join("http-client.private.env.json")).unwrap();
    let mut ide = open(&f, true);
    let doc = ide.open_file(&f.root.join("api.http")).unwrap();
    assert!(ide.register_http_environment_provider(Registration::built_in(Arc::new(Vault))));
    assert!(!ide.register_http_environment_provider(Registration::built_in(Arc::new(Vault))));
    assert_eq!(ide.http_environment_refusals().len(), 1);
    let (envs, _) = ide.http_environments(Some(doc));
    assert_eq!(envs[0].providers.len(), 2);
    ide.select_http_environment(Some("local"));
    let id = ide.send_http_request(doc, 0).unwrap();
    assert_eq!(finish(&mut ide, id), HttpState::Done);
    let text = ide.http_exchange_text(id).unwrap();
    assert!(!text.contains("vault-true"), "{text}");
}

#[test]
fn documentation_pages_render_safely_and_links_stay_inside_the_folder() {
    let f = fixture(1);
    fs::write(
        f.root.join("README.md"),
        "# Project\n\nSee [guide](docs/guide.md#install), [code](api.http), [web](https://example.com), [bad](javascript:alert(1)) and [out](../secret.md).\n\n<script>alert('x')</script>\n<img src=x onerror=alert(1)>\n\n![logo](https://tracker.example/pixel.png)\n",
    )
    .unwrap();
    fs::write(
        f.root.join("docs/guide.md"),
        "# Guide\n\n## Install\n\nRun it.\n",
    )
    .unwrap();
    fs::write(f.dir.path().join("secret.md"), "# outside").unwrap();
    let mut ide = open(&f, false);

    let deadline = Instant::now() + Duration::from_secs(20);
    let pages = loop {
        let pages = ide.documentation_pages();
        if !pages.is_empty() {
            break pages;
        }
        assert!(Instant::now() < deadline, "the file list did not arrive");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(20));
    };
    let titles: Vec<_> = pages.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["w", "guide"], "README is titled by its folder");

    let readme = f.root.join("README.md");
    let page = ide.documentation_page(&readme).unwrap();
    assert_eq!(page.title, "Project");
    assert_eq!(page.source, DocSource::File(readme.clone()));
    // Every element is one the preview writes, with no event handler,
    // `href` or `src`: nothing runs, navigates or loads.
    for tag in page.html.split('<').skip(1) {
        let tag = &tag[..tag.find('>').unwrap()];
        let name = tag.trim_start_matches('/').split(' ').next().unwrap();
        assert!(
            ["h1", "p", "a", "pre", "span"].contains(&name),
            "<{tag}> in {}",
            page.html
        );
        for attribute in tag.split(' ').skip(1) {
            let key = attribute.split('=').next().unwrap();
            assert!(
                [
                    "data-src",
                    "id",
                    "data-href",
                    "title",
                    "class",
                    "data-image"
                ]
                .contains(&key),
                "{key} in <{tag}>"
            );
        }
    }
    assert!(
        page.html.contains("&lt;script&gt;"),
        "raw HTML is shown as text"
    );

    assert_eq!(
        ide.documentation_link(&readme, "docs/guide.md#install")
            .unwrap(),
        DocLink::Page {
            path: f.root.join("docs").join("guide.md"),
            anchor: Some("install".into())
        }
    );
    assert_eq!(
        ide.documentation_link(&readme, "api.http").unwrap(),
        DocLink::Source {
            path: f.root.join("api.http")
        }
    );
    assert_eq!(
        ide.documentation_link(&readme, "https://example.com")
            .unwrap(),
        DocLink::Web {
            url: "https://example.com".into()
        }
    );
    assert_eq!(
        ide.documentation_link(&readme, "#project").unwrap(),
        DocLink::Anchor("project".into())
    );
    for refused in [
        "javascript:alert(1)",
        "data:text/html,x",
        "file:///etc/passwd",
        "../secret.md",
    ] {
        assert!(
            ide.documentation_link(&readme, refused).is_err(),
            "{refused}"
        );
    }
    assert!(
        ide.documentation_page(&f.dir.path().join("secret.md"))
            .is_err()
    );
    assert!(ide.documentation_page(&f.root.join("api.http")).is_err());

    // Web fetches: only https, only when asked.
    assert!(ide.fetch_documentation("http://example.com/").is_err());
    assert!(ide.fetch_documentation("javascript:alert(1)").is_err());
    assert!(ide.documentation_fetches().is_empty());
}
