//! API descriptions (P4E-017) through the core: navigation, rename,
//! completion and mistakes in the editor, the explorer's reading,
//! comparison, requests and endpoints in code, and what a hostile
//! document cannot do.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ide_core::api_contracts::tools::compare::Effect;
use ide_core::api_contracts::{Against, EXTENSION, SHOW, SOURCE, VIEW};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::transaction::EditProposal;
use ide_core::{Ide, IdeEvent, IdeOptions};
use ide_text::{EditCommand, Selection};

const API: &str = "\
openapi: 3.1.0
info: {title: Shop, version: '1'}
servers:
  - url: http://127.0.0.1:PORT/v1
paths:
  /orders/{id}:
    get:
      operationId: getOrder
      parameters:
        - $ref: 'common.yaml#/Id'
      responses:
        '200':
          description: ok
          content:
            application/json:
              schema:
                $ref: '#/components/schemas/Order'
  /orders:
    post:
      responses:
        '201': {description: made}
components:
  schemas:
    Order:
      type: object
      required: [total]
      properties:
        total: {type: number}
        next: {$ref: '#/components/schemas/Order'}
    Left:
      type: string
";

const COMMON: &str = "\
# ä ö 𝄞: characters of several sizes
Id:
  name: id
  in: path
  required: true
  schema: {type: string}
Page:
  type: array
  items: {$ref: 'shop.yaml#/components/schemas/Order'}
";

struct Work {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
    said: Vec<String>,
}

fn work(files: &[(&str, &str)]) -> Work {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(base.join("config")).unwrap();
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.vcs.debounce = Duration::from_millis(20);
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    Work {
        _dir: dir,
        root,
        ide,
        said: Vec::new(),
    }
}

impl Work {
    /// Poll until an event or the state is there.
    fn until<T>(&mut self, what: &str, mut done: impl FnMut(&Ide, &[IdeEvent]) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let events = self.ide.poll(Instant::now());
            for e in &events {
                if let IdeEvent::Notice(n) = e {
                    self.said.push(n.text().to_owned());
                }
            }
            if let Some(found) = done(&self.ide, &events) {
                return found;
            }
            assert!(Instant::now() < end, "{what} never came: {:?}", self.said);
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    fn open(&mut self, file: &str) -> DocumentId {
        let id = self.ide.open_file(&self.root.join(file)).unwrap();
        self.until("the analysis", |ide, _| {
            ide.structured_analysis(id).map(|_| ())
        });
        id
    }

    fn at(&mut self, id: DocumentId, before: &str) {
        let text = self.ide.document(id).unwrap().text.text();
        let byte = text.find(before).unwrap_or_else(|| panic!("{before}")) + before.len();
        let at = text[..byte].chars().count();
        self.ide.set_selection(id, Selection::caret(at));
    }

    fn definition(&mut self, id: DocumentId, before: &str) -> (String, String) {
        self.at(id, before);
        self.ide.goto_definition(id).unwrap();
        let to = self.until("the definition", |_, events| {
            events.iter().find_map(|e| match e {
                IdeEvent::Navigate(to) => Some(*to),
                _ => None,
            })
        });
        let doc = self.ide.document(to).unwrap();
        let line = doc.text.char_to_line(doc.selection.head);
        let name = doc.path.file_name().unwrap().to_string_lossy().into_owned();
        (
            name,
            doc.text.line(line).unwrap().to_string().trim().to_owned(),
        )
    }

    fn rename(&mut self, id: DocumentId, before: &str, new: &str) -> EditProposal {
        self.at(id, before);
        self.ide.prepare_rename(id).unwrap();
        self.until("the name", |ide, _| ide.rename_target().map(|_| ()));
        assert_eq!(self.ide.rename_target().unwrap().placeholder, "Order");
        self.ide.rename(new).unwrap();
        self.until("the rename", |_, events| {
            events.iter().find_map(|e| match e {
                IdeEvent::Review(p) => Some((**p).clone()),
                _ => None,
            })
        })
    }

    fn mistakes(&mut self, id: DocumentId) -> Vec<(String, String)> {
        self.until("the check", |ide, _| {
            let all = &ide.document(id)?.diagnostics;
            let own: Vec<_> = (all.iter())
                .filter(|d| d.source.as_deref() == Some(SOURCE))
                .map(|d| (d.code.clone().unwrap(), d.message.clone()))
                .collect();
            (!own.is_empty()).then_some(own)
        })
    }

    fn show(&mut self, id: DocumentId) {
        self.ide.show_api(id);
        self.until("the description", |ide, _| {
            ide.shown_api()
                .filter(|s| !s.reading && s.api.is_some())
                .map(|_| ())
        });
    }

    fn text(&self, file: &str) -> String {
        let path = self.root.join(file);
        let open = self.ide.documents().find(|d| d.path == path);
        open.map_or_else(|| fs::read_to_string(&path).unwrap(), |d| d.text.text())
    }
}

#[test]
fn references_are_followed_found_and_renamed_across_files() {
    let mut w = work(&[
        ("shop.yaml", API),
        ("common.yaml", COMMON),
        ("other.yaml", "a: Order\n"),
    ]);
    let id = w.open("shop.yaml");
    assert_eq!(
        w.definition(id, "$ref: '#/comp"),
        ("shop.yaml".into(), "Order:".into())
    );
    assert_eq!(
        w.definition(id, "'common.yaml#"),
        ("common.yaml".into(), "Id:".into())
    );

    w.at(id, "  schemas:\n    Ord");
    w.ide.find_references(id).unwrap();
    w.until("the uses", |ide, _| ide.locations().map(|_| ()));
    let list = w.ide.locations().unwrap().clone();
    assert_eq!(list.title, "Order: 3 uses");
    assert_eq!(list.items.len(), 4);
    assert_eq!(
        list.items[1].preview.as_deref(),
        Some("items: {$ref: 'shop.yaml#/components/schemas/Order'}")
    );

    let proposal = w.rename(id, "schemas:\n    Ord", "Purchase");
    assert_eq!(proposal.title, "Rename Order to Purchase");
    w.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    assert!(
        !w.text("shop.yaml").contains("schemas/Order"),
        "{}",
        w.text("shop.yaml")
    );
    assert!(
        w.text("common.yaml")
            .contains("'shop.yaml#/components/schemas/Purchase'")
    );
    assert_eq!(w.text("other.yaml"), "a: Order\n");
}

#[test]
fn mistakes_are_problems_and_go_with_the_extension() {
    let wrong = API.replacen("schemas/Order'", "schemas/Ordr'", 1);
    let mut w = work(&[("shop.yaml", &wrong), ("common.yaml", COMMON)]);
    let id = w.open("shop.yaml");
    let found = w.mistakes(id);
    assert!(
        found.contains(&(
            "reference".into(),
            "`#/components/schemas/Ordr` is not in this document.".into()
        )),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|(c, m)| c == "unused" && m.contains("`Left`")),
        "{found:?}"
    );

    // Corrected: it goes. And what another file gives up is seen here.
    w.at(id, "schemas/Ord");
    w.ide.edit(id, EditCommand::Insert("e".into()));
    w.until("the correction", |ide, _| {
        let all = &ide.document(id)?.diagnostics;
        let codes: Vec<_> = all.iter().filter_map(|d| d.code.as_deref()).collect();
        (codes.contains(&"unused") && !codes.contains(&"reference")).then_some(())
    });
    let common = w.open("common.yaml");
    w.at(common, "\nId");
    w.ide.edit(common, EditCommand::Insert("2".into()));
    w.until("the loss", |ide, _| {
        let all = &ide.document(id)?.diagnostics;
        all.iter()
            .any(|d| d.message.contains("common.yaml has no #/Id"))
            .then_some(())
    });

    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    w.ide.poll(Instant::now());
    let all = &w.ide.document(id).unwrap().diagnostics;
    assert!(all.iter().all(|d| d.source.as_deref() != Some(SOURCE)));
    assert!(w.ide.presentation().view(VIEW).is_none());
    assert!(w.ide.commands().get(SHOW).is_none());
    w.ide.show_api(id);
    assert!(w.ide.shown_api().is_none());
    w.at(id, "$ref: '#/comp");
    assert!(w.ide.goto_definition(id).is_err() || w.ide.locations().is_none());
}

#[test]
fn a_reference_is_completed_with_what_fits() {
    let text = "openapi: 3.1.0\ncomponents:\n  schemas:\n    A: {type: string}\n  responses:\n    R: {description: x}\n  parameters:\n    P: {$ref: '#/components/parameters/Q'}\n    Q:\n      schema:\n        $ref: \n";
    let json = "{\"openapi\": \"3.1.0\", \"components\": {\"schemas\": {\"A\": {}, \"B\": {\"items\": {\"$ref\": \"#/comp\"}}}}}";
    let mut w = work(&[("a.yaml", text), ("b.json", json)]);
    let id = w.open("a.yaml");
    w.at(id, "        $ref: ");
    let offered = |w: &Work, id| -> Vec<(String, String)> {
        let (_, _, items) = w.ide.structured_completions(id).unwrap();
        let own = items.into_iter().filter(|i| i.label.starts_with('#'));
        own.map(|i| (i.label, i.insert)).collect()
    };
    let a = (
        "#/components/schemas/A".to_owned(),
        "'#/components/schemas/A'".to_owned(),
    );
    assert_eq!(offered(&w, id), [a]);
    let id = w.open("b.json");
    w.at(id, "#/comp");
    let offered = offered(&w, id);
    assert_eq!(offered.len(), 2);
    assert_eq!(
        offered[0],
        (
            "#/components/schemas/A".into(),
            "#/components/schemas/A\"".into()
        )
    );
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_explorer_follows_the_text_and_compares_with_a_revision_and_a_file() {
    let older = API.replace("type: number", "type: string");
    let mut w = work(&[
        ("shop.yaml", API),
        ("common.yaml", COMMON),
        ("old/shop.yaml", &older),
        ("old/common.yaml", COMMON),
    ]);
    git(&w.root, &["init", "-q"]);
    git(&w.root, &["add", "."]);
    git(&w.root, &["commit", "-q", "-m", "one"]);
    let id = w.open("shop.yaml");
    w.show(id);
    let api = w.ide.shown_api().unwrap().api.clone().unwrap();
    assert_eq!(api.title, "Shop");
    assert_eq!(api.operations.len(), 2);
    assert_eq!(api.operations[0].parameters[0].name, "id");
    let place = api.operations[0].parameters[0].place.clone().unwrap();
    assert_eq!(place.file, "common.yaml");

    // The text changes, and what is shown does too.
    w.at(id, "required: [total");
    w.ide.edit(id, EditCommand::Insert(", next".into()));
    w.until("the new text", |ide, _| {
        let api = ide.shown_api()?.api.as_ref()?;
        api.schemas
            .values()
            .any(|s| s.properties.iter().filter(|p| p.required).count() == 2)
            .then_some(())
    });
    w.ide.compare_api(Against::Revision("HEAD".into()));
    let compared = |w: &mut Work| {
        w.until("the comparison", |ide, _| {
            ide.shown_api()?.compared.as_ref()?.answer.clone()
        })
    };
    let found = compared(&mut w).unwrap();
    let said: Vec<&str> = found.changes.iter().map(|c| c.what.as_str()).collect();
    assert_eq!(
        said,
        ["The property `next` of the schema `Order` is required now"]
    );
    assert_eq!(found.changes[0].effect, Effect::Fits);
    // A name that is none is said to be none, also when it looks like an
    // option of a program.
    for name in ["no-such-branch", "--output=made.txt"] {
        w.ide.compare_api(Against::Revision(name.into()));
        compared(&mut w).unwrap_err();
    }
    assert!(!w.root.join("made.txt").exists());

    w.ide
        .compare_api(Against::File(w.root.join("old/shop.yaml")));
    let found = compared(&mut w).unwrap();
    assert_eq!(found.count(Effect::Breaks), 1);
    let old = found.changes[0].old.clone().unwrap();
    let mut events = w.ide.open_api_place(&old, true);
    if !events.iter().any(|e| matches!(e, IdeEvent::Navigate(_))) {
        events = w.until("the old place", |_, e| {
            e.iter()
                .any(|e| matches!(e, IdeEvent::Navigate(_)))
                .then(|| e.to_vec())
        });
    }
    let to = events.iter().find_map(|e| match e {
        IdeEvent::Navigate(to) => Some(*to),
        _ => None,
    });
    let doc = w.ide.document(to.unwrap()).unwrap();
    assert!(doc.path.ends_with("old/shop.yaml"));
    let line = doc.text.char_to_line(doc.selection.head);
    assert!(doc.text.line(line).unwrap().to_string().contains("Order"));
}

/// Answers every request with the same body, and counts them.
fn server(body: &'static str) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            counter.fetch_add(1, Ordering::SeqCst);
            let mut head = [0; 4096];
            let _ = stream.read(&mut head);
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            );
        }
    });
    (port, hits)
}

#[test]
fn a_request_is_written_sent_by_the_person_and_its_answer_checked() {
    let (port, hits) = server("{\n  \"next\": {\"total\": \"much\"}\n}");
    let api = API.replace("PORT", &port.to_string());
    let mut w = work(&[("shop.yaml", &api), ("common.yaml", COMMON)]);
    w.ide.set_workspace_trust(true).unwrap();
    let id = w.open("shop.yaml");
    w.show(id);
    let request = w.ide.new_api_request(0, 0).unwrap();
    let text = w.ide.document(request).unwrap().text.text();
    assert!(text.contains("GET {{baseUrl}}/orders/{{id}}"), "{text}");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "nothing is sent by writing it"
    );
    let index = w.ide.http_requests(request).unwrap().requests[0].index;
    let sent = w.ide.send_http_request(request, index).unwrap();
    w.until("the answer", |ide, _| ide.http_exchange(sent).map(|_| ()));
    assert_eq!(w.ide.last_http_answer(), Some(sent));
    w.ide.check_api_answer(sent);
    let check = w
        .until("the judgement", |ide, _| ide.shown_api()?.answer.clone())
        .1;
    assert_eq!(check.operation.as_deref(), Some("GET /orders/{id}"));
    assert_eq!(check.problems.len(), 2, "{check:?}");
    assert!(
        check
            .problems
            .iter()
            .any(|(line, m)| *line == Some(2) && m.contains("number")),
        "{check:?}"
    );
}

#[test]
fn endpoints_in_code_are_put_beside_the_operations() {
    let mut w = work(&[
        ("shop.yaml", &API.replace("/v1", "")),
        ("common.yaml", COMMON),
        (
            "pyproject.toml",
            "[project]\nname = \"api\"\nversion = \"1.0\"\ndependencies = [\"fastapi==0.168.4\"]\n",
        ),
        (
            "app/main.py",
            "from fastapi import FastAPI\n\napp = FastAPI()\n\n\n@app.get(\"/orders/{order_id}\")\ndef read_order(order_id: int):\n    return {}\n\n\n@app.get(\"/health\")\ndef health():\n    return {}\n",
        ),
    ]);
    w.ide.request_projects().unwrap();
    let projects = w.until("the projects", |ide, _| {
        Some(ide.api_code_projects()).filter(|p| !p.is_empty())
    });
    let id = w.open("shop.yaml");
    w.show(id);
    w.ide.find_api_in_code(&projects[0].0).unwrap();
    let (code, found) = w.until("the endpoints", |ide, _| ide.shown_api()?.code.clone());
    assert_eq!(found.both, [(0, 0)]);
    assert_eq!(found.not_found, [1]);
    assert_eq!(code.operations[found.undescribed[0]].name(), "GET /health");
    w.ide.open_api_code(0);
    w.until("the code", |ide, _| {
        ide.documents()
            .any(|d| d.path.ends_with("app/main.py"))
            .then_some(())
    });
}

#[test]
fn a_hostile_document_reaches_nothing_and_ends() {
    let (port, hits) = server("{}");
    let bomb: String = (1..12)
        .map(|i| {
            format!(
                "  a{i}: &a{i} [{}]\n",
                vec![format!("*a{}", i - 1); 10].join(", ")
            )
        })
        .collect();
    let bomb = format!("openapi: 3.1.0\npaths: {{}}\nx-a:\n  a0: &a0 [1, 2, 3]\n{bomb}");
    let out = format!(
        "openapi: 3.1.0\npaths:\n  /a: {{$ref: 'http://127.0.0.1:{port}/a.yaml'}}\n  /b: {{$ref: '../config/secret.json'}}\n  /c: {{$ref: 'link.json'}}\n  /d: {{$ref: '/etc/passwd'}}\n  /e: {{$ref: 'notes.txt'}}\n"
    );
    let deep = format!(
        "{{\"openapi\": \"3.1.0\", \"paths\": {{\"/a\": {}{}}}}}",
        "{\"a\":".repeat(5000) + "1",
        "}".repeat(5000)
    );
    let mut w = work(&[
        ("bomb.yaml", &bomb),
        ("out.yaml", &out),
        ("deep.json", &deep),
        ("notes.txt", "secret"),
    ]);
    fs::write(
        w.root.join("../config/secret.json"),
        "{\"get\": {\"summary\": \"secret\"}}",
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        w.root.join("../config/secret.json"),
        w.root.join("link.json"),
    )
    .unwrap();

    let id = w.open("out.yaml");
    w.show(id);
    let api = w.ide.shown_api().unwrap().api.clone().unwrap();
    assert!(api.operations.is_empty(), "{:?}", api.operations);
    assert!(!format!("{api:?}").contains("secret\""), "{api:?}");
    let found = w.mistakes(id);
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found.iter().any(|(c, _)| c == "remote-reference"));
    assert_eq!(hits.load(Ordering::SeqCst), 0, "no address is opened");

    for file in ["bomb.yaml", "deep.json"] {
        let started = Instant::now();
        let id = w.ide.open_file(&w.root.join(file)).unwrap();
        w.until("the analysis", |ide, _| {
            ide.structured_analysis(id).map(|_| ())
        });
        if w.ide.is_api_description(id) {
            w.ide.show_api(id);
            w.until("an end", |ide, _| {
                ide.shown_api()
                    .filter(|s| !s.reading && s.problem.is_some())
                    .map(|_| ())
            });
        }
        assert!(started.elapsed() < Duration::from_secs(15), "{file}");
    }
}
