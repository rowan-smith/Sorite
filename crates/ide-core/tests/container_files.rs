//! Dockerfiles and Compose files (DS-014) through the core: the analyser
//! of `sorite.container-files`, and the references and templates its
//! manifest declares. No engine, server or registry is asked.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::{Ide, IdeEvent, IdeOptions};
use ide_text::Selection;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
    said: Vec<String>,
}

/// A folder nobody trusted: none of this may need it.
fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
        said: Vec::new(),
    }
}

impl Fixture {
    fn open(&mut self, path: &str) -> DocumentId {
        let id = self.ide.open_file(&self.root.join(path)).unwrap();
        self.settle(id);
        id
    }

    /// Until what the text says is known.
    fn settle(&mut self, id: DocumentId) {
        let deadline = Instant::now() + Duration::from_secs(30);
        // The analyser takes a new document up in the next turn.
        let _ = self.ide.poll(Instant::now());
        self.ide.request_outline(id).unwrap();
        loop {
            let _ = self.ide.poll(Instant::now());
            let now = self.ide.document(id).unwrap().revision();
            if self
                .ide
                .outline(id)
                .is_some_and(|o| o.revision == now && !o.entries.is_empty())
            {
                return;
            }
            assert!(Instant::now() < deadline, "the text is not read");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Put the caret after `before` in the first place it stands.
    fn at(&mut self, id: DocumentId, before: &str) {
        let text = self.ide.document(id).unwrap().text.text();
        let byte = text.find(before).unwrap_or_else(|| panic!("{before}")) + before.len();
        let at = text[..byte].chars().count();
        self.ide.set_selection(id, Selection::caret(at));
    }

    /// Where Go to Definition leads: the file, and the line of the caret.
    /// `None` when it says why it leads nowhere (see [`Fixture::said`]).
    fn definition(&mut self, id: DocumentId, before: &str) -> Option<(String, String)> {
        self.at(id, before);
        self.ide.goto_definition(id).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        // Another file is read on a worker.
        let to = 'led: loop {
            for event in self.ide.poll(Instant::now()) {
                match event {
                    IdeEvent::Navigate(to) => break 'led to,
                    IdeEvent::Notice(notice) => {
                        self.said.push(notice.text().to_owned());
                        return None;
                    }
                    _ => {}
                }
            }
            assert!(Instant::now() < deadline, "nothing came of {before}");
            std::thread::sleep(Duration::from_millis(5));
        };
        let doc = self.ide.document(to).unwrap();
        let line = doc.text.char_to_line(doc.selection.head);
        Some((
            doc.path.file_name().unwrap().to_string_lossy().into_owned(),
            doc.text.line(line).unwrap().to_string().trim().to_owned(),
        ))
    }

    fn uses(&mut self, id: DocumentId, before: &str) -> (String, Vec<String>) {
        self.at(id, before);
        self.ide.close_locations();
        self.ide.find_references(id).unwrap();
        let list = self.ide.locations().expect("a list");
        let lines = list.items.iter().map(|i| i.preview.clone().unwrap());
        (list.title.clone(), lines.collect())
    }

    fn offered(&mut self, id: DocumentId, before: &str) -> Vec<(String, String)> {
        self.at(id, before);
        let (_, _, items) = self.ide.structured_completions(id).unwrap();
        items.into_iter().map(|i| (i.label, i.insert)).collect()
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.said)
    }
}

const DOCKERFILE: &str = "\
ARG BASE=rust:1
FROM $BASE AS build
RUN cargo build
FROM scratch AS out
COPY --from=build /app /app
MAINTAINER ana
";

#[test]
fn a_dockerfile_is_checked_and_navigated_without_a_server() {
    let mut f = fixture(&[("Dockerfile", DOCKERFILE), ("web.Dockerfile", "FROM a\n")]);
    let id = f.open("Dockerfile");
    assert_eq!(
        f.definition(id, "--from=bui"),
        Some(("Dockerfile".into(), "FROM $BASE AS build".into()))
    );
    assert_eq!(
        f.definition(id, "FROM $BA"),
        Some(("Dockerfile".into(), "ARG BASE=rust:1".into()))
    );
    assert_eq!(f.definition(id, "RUN car"), None);
    assert_eq!(f.said(), ["No definition found"]);
    // The definition and its use give the same list.
    for from in ["AS bui", "--from=bui"] {
        assert_eq!(
            f.uses(id, from),
            (
                "build: 1 uses".into(),
                vec![
                    "FROM $BASE AS build".into(),
                    "COPY --from=build /app /app".into()
                ]
            )
        );
    }

    f.ide.poll(Instant::now());
    let found: Vec<_> = f.ide.document(id).unwrap().diagnostics.clone();
    let codes: Vec<_> = found.iter().filter_map(|d| d.code.as_deref()).collect();
    assert_eq!(codes, ["MaintainerDeprecated"]);
    // The quick fix is an edit the person reviews and can undo.
    f.at(id, "MAINT");
    f.ide.request_code_actions(id).unwrap();
    let actions = f.ide.code_actions().unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Change to a label");
    assert!(actions[0].disabled.is_none());

    // Text that moved on is not answered from what was read before.
    f.ide.set_selection(id, Selection::caret(0));
    f.ide
        .edit(id, ide_core::text::EditCommand::Insert("# new\n".into()));
    f.at(id, "--from=bui");
    let early = f.ide.goto_definition(id);
    assert!(early.is_err(), "{early:?}");
    f.settle(id);
    assert!(f.definition(id, "--from=bui").is_some());

    let other = f.open("web.Dockerfile");
    let language = f.ide.document(other).unwrap().language.clone();
    assert_eq!(language.as_str(), "dockerfile");
}

const COMPOSE: &str = "\
include:
  - more/compose.yaml
services:
  web:
    build:
      context: ./web
      dockerfile: web.Dockerfile
    depends_on: [db]
    networks:
      front: {}
    env_file: .env
    secrets: [word]
    volumes:
      - data:/data
      - ./web:/src
  worker:
    build: worker
    depends_on:
      db:
        condition: service_healthy
      gone:
        condition: service_started
    network_mode: \"service:web\"
  db:
    image: postgres
    volumes: [\"data:/x\", \"/etc/hosts:/h\", \"../../outside:/o\"]
  apart:
    extends:
      file: more/compose.yaml
      service: db
networks:
  front:
volumes:
  data:
secrets:
  word:
    file: ./word.txt
";

fn compose() -> Fixture {
    fixture(&[
        ("compose.yaml", COMPOSE),
        (
            "other.yaml",
            "services: { a: { depends_on: [b] }, b: {} }\n",
        ),
        ("web/web.Dockerfile", "FROM a\n"),
        ("worker/Dockerfile", "FROM worker\n"),
        ("more/compose.yaml", "services: {}\n"),
        (".env", "A=1\n"),
        ("word.txt", "plum\n"),
    ])
}

#[test]
fn compose_names_and_files_lead_where_they_mean() {
    let mut f = compose();
    let id = f.open("compose.yaml");
    let here = |line: &str| Some(("compose.yaml".to_owned(), line.to_owned()));
    for (caret, line) in [
        ("depends_on: [d", "db:"),
        ("depends_on:\n      d", "db:"),
        ("network_mode: \"service:w", "web:"),
        ("networks:\n      fro", "front:"),
        ("- da", "data:"),
        ("volumes: [\"da", "data:"),
        ("secrets: [wo", "word:"),
    ] {
        assert_eq!(f.definition(id, caret), here(line), "{caret}");
    }
    for (caret, file) in [
        ("context: ./w", "web.Dockerfile"),
        ("dockerfile: web", "web.Dockerfile"),
        ("build: wor", "Dockerfile"),
        ("env_file: .e", ".env"),
        ("- more/com", "compose.yaml"),
        ("file: more", "compose.yaml"),
        ("file: ./wo", "word.txt"),
    ] {
        let (found, _) = f
            .definition(id, caret)
            .unwrap_or_else(|| panic!("{caret}: {:?}", f.said));
        assert_eq!(found, file, "{caret}");
    }
    f.said();
    // Nothing is guessed: another file can define it, and nothing outside
    // the folder is looked at.
    for (caret, says) in [
        ("- ./w", "./web is a folder"),
        ("\"/etc/ho", "/etc/hosts is outside the workspace folder"),
        ("../../out", "../../outside is outside the workspace folder"),
    ] {
        assert_eq!(f.definition(id, caret), None, "{caret}");
        assert_eq!(f.said(), [says], "{caret}");
    }

    assert_eq!(
        f.uses(id, "\n  d"),
        (
            "db: 2 uses".into(),
            vec!["db:".into(), "depends_on: [db]".into(), "db:".into()]
        )
    );
    assert_eq!(f.uses(id, "- da").1.len(), 3);

    // A YAML file with the same words that is no Compose file.
    let id = f.open("other.yaml");
    f.at(id, "[b");
    let _ = f.ide.goto_definition(id);
    let events = f.ide.poll(Instant::now());
    assert!(!events.iter().any(|e| matches!(e, IdeEvent::Navigate(_))));
}

#[test]
fn compose_names_are_offered_where_they_fit() {
    let mut f = compose();
    let id = f.open("compose.yaml");
    let names = |found: &[(String, String)], n: usize| -> Vec<String> {
        found.iter().take(n).map(|(l, _)| l.clone()).collect()
    };
    let services = ["web", "worker", "db", "apart"];
    assert_eq!(names(&f.offered(id, "depends_on: ["), 4), services);
    // As a key it ends like one.
    let keys = f.offered(id, "depends_on:\n      ");
    assert_eq!(names(&keys, 4), services);
    assert_eq!(keys[0].1, "web: ");
    assert_eq!(names(&f.offered(id, "\"service:"), 4), services);
    assert_eq!(names(&f.offered(id, "secrets: ["), 1), ["word"]);
    // Elsewhere there are only the words of the schema.
    let at_image = f.offered(id, "image: ");
    assert!(!at_image.iter().any(|(l, _)| l == "web"), "{at_image:?}");
}

#[test]
fn templates_of_an_extension_come_after_the_persons_own() {
    let mut f = compose();
    let prefixes = |f: &Fixture, id| -> Vec<String> {
        let all = f.ide.templates_for(id);
        all.into_iter().map(|t| t.prefix).collect()
    };
    let compose = f.open("compose.yaml");
    let other = f.open("other.yaml");
    let dockerfile = f.open("worker/Dockerfile");
    assert!(prefixes(&f, compose).contains(&"service".to_owned()));
    assert!(!prefixes(&f, other).contains(&"service".to_owned()));
    let of_dockerfile = prefixes(&f, dockerfile);
    assert!(
        of_dockerfile.contains(&"stages".to_owned()),
        "{of_dockerfile:?}"
    );
    assert!(!of_dockerfile.contains(&"service".to_owned()));

    let index = f.ide.templates_for(dockerfile);
    let index = index.iter().find(|t| t.prefix == "cache").unwrap().index;
    f.ide.expand_template(dockerfile, index, 0..0).unwrap();
    let text = f.ide.document(dockerfile).unwrap().text.text();
    assert!(
        text.starts_with("RUN --mount=type=cache,target=/root/.cache command"),
        "{text}"
    );

    // Off with the extension, and so are the references.
    f.ide
        .set_extension_enabled("sorite.container-files", false)
        .unwrap();
    f.ide.poll(Instant::now());
    assert!(!prefixes(&f, compose).contains(&"service".to_owned()));
    f.at(compose, "depends_on: [d");
    let _ = f.ide.goto_definition(compose);
    let events = f.ide.poll(Instant::now());
    assert!(!events.iter().any(|e| matches!(e, IdeEvent::Navigate(_))));
}

/// The language server a person can install and allow, for real: version
/// 0.20.2 is what this was written against. What it does not offer still
/// comes from the text.
#[test]
#[ignore = "needs docker-language-server on PATH"]
fn the_real_server_joins_what_the_text_says() {
    let mut f = fixture(&[
        ("Dockerfile", DOCKERFILE),
        ("docker-bake.hcl", "target \"web\" { context = \".\" }\n"),
    ]);
    f.ide.set_workspace_trust(true).unwrap();
    let id = f.open("Dockerfile");
    let bake = f.ide.open_file(&f.root.join("docker-bake.hcl")).unwrap();
    let messages = |ide: &Ide| -> Vec<(String, String)> {
        let all = ide.document(id).unwrap().diagnostics.iter();
        all.map(|d| (d.message.clone(), d.source.clone().unwrap_or_default()))
            .collect()
    };
    let before = messages(&f.ide);
    assert_eq!(before.len(), 1, "{before:?}");
    assert_eq!(f.ide.services_spawned(), 0);

    f.ide
        .grant_extension("sorite.container-files", true)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !messages(&f.ide)
        .iter()
        .any(|(_, source)| source.starts_with("docker-language-server"))
    {
        assert!(Instant::now() < deadline, "{:?}", f.ide.service_statuses());
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    // It says the same as the text did, so that is not said twice.
    let now = messages(&f.ide);
    assert_eq!(now.len(), 1, "{now:?}");
    // One server for both kinds of file.
    assert_eq!(f.ide.service_statuses().len(), 1);
    assert_eq!(f.ide.service_statuses()[0].documents, 2);
    assert_eq!(
        f.ide.document(bake).unwrap().language.as_str(),
        "dockerbake"
    );
    let from = Some(("Dockerfile".into(), "FROM $BASE AS build".into()));
    let led = f.definition(id, "--from=bui");
    assert_eq!(led, from, "{:?}", f.said);
    assert_eq!(f.uses(id, "--from=bui").1.len(), 2);

    f.ide.revoke_extension("sorite.container-files").unwrap();
    f.settle(id);
    while !f.ide.service_statuses().is_empty() || messages(&f.ide) != before {
        assert!(Instant::now() < deadline, "{:?}", messages(&f.ide));
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
}
