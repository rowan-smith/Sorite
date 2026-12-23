//! Differential verification of the C# providers (ADR 0108 stage 2):
//! Sorite's own readings, csharp-ls, Microsoft's unmodified Roslyn
//! language server and the same server with Sorite's extension, each
//! through the core as the product uses it, against the reviewed fixture
//! `extensions/languages/dotnet/tests/fixtures/intelligence`.
//!
//! One provider at a time, each over a fresh copy with the same text, the
//! same unsaved edit and the same requests. The .NET compiler itself
//! confirms the expected diagnostics.
//!
//! Opt-in: needs the .NET SDK, `csharp-ls`, `roslyn-language-server`, and
//! `SORITE_ROSLYN_EXTENSION`, a folder with the built `Sorite.Roslyn.dll`
//! (`dotnet build extensions/languages/dotnet/roslyn/src -o <folder>`).
//! `SORITE_DIFFERENTIAL_REPORT` names a file for the tables.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::{Confidence, FactLocation, Position};
use ide_core::documents::{DocumentId, Severity};
use ide_core::languages::lsp::ServiceState;
use ide_core::languages::queries::{At, ReadQuery, ReadSource, ReadStep};
use ide_core::queries::Answer as Queries;
use ide_core::text::{EditCommand, Selection, Utf16Position};
use ide_core::{Ide, IdeOptions, ProjectsState, SemanticStatus};

#[path = "tests_support/csharp.rs"]
mod csharp;
#[path = "tests_support/differential.rs"]
mod differential;

use csharp::{DECLARATIONS, DEFINITIONS, DIAGNOSTICS, QUERIES, REFERENCES};
use differential::*;

const FRAMEWORK: &str = "net10.0";
const PROVIDERS: &[&str] = &["csharp-ls", "roslyn", "roslyn+sorite"];
/// Symbols whose every use in the fixture is marked: the text on the line
/// of the declaration, and the name.
const COUNTED: &[(&str, &str)] = &[
    ("Twice(int value)", "Twice"),
    ("Twice(string value)", "Twice"),
    ("T Same<T>", "Same"),
    ("private readonly string name", "name"),
    ("Shape(string name)", "name"),
    ("readonly int value", "value"),
    ("var value = Shape.Same(3)", "value"),
    ("var number =", "number"),
    ("int Local(int step)", "Local"),
];

fn wait(ide: &mut Ide, what: &str, seconds: u64, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        if name == "bin" || name == "obj" {
            continue;
        }
        if path.is_dir() {
            copy(&path, &to.join(name));
        } else {
            // One line ending everywhere, so offsets agree.
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(to.join(name), text.replace("\r\n", "\n")).unwrap();
        }
    }
}

fn dotnet(root: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new("dotnet")
        .args(args)
        .current_dir(root)
        .env("MSBUILDTERMINALLOGGER", "off")
        .env("DOTNET_CLI_UI_LANGUAGE", "en")
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
    )
}

/// The expected diagnostics are the compiler's: an independent check of
/// the fixture itself, and that everything else in it compiles.
fn the_compiler_agrees(root: &Path) {
    let (_, output) = dotnet(root, &["build", "--no-restore", "App", "-f", FRAMEWORK]);
    let mut errors: Vec<(String, u32, String)> = Vec::new();
    for line in output.lines().filter(|l| l.contains(": error ")) {
        let (place, rest) = line.split_once(": error ").unwrap();
        let (path, at) = place.trim().rsplit_once('(').unwrap();
        errors.push((
            path.rsplit(['/', '\\']).next().unwrap().to_owned(),
            at.split(',').next().unwrap().parse().unwrap(),
            rest.split(':').next().unwrap().to_owned(),
        ));
    }
    errors.sort();
    errors.dedup();
    let text = csharp::fixture_text("App/Broken.cs");
    let mut expected: Vec<_> = csharp::expected(DIAGNOSTICS, "App/Broken.cs", &text, FRAMEWORK)
        .into_iter()
        .map(|i| {
            let line = text[..i.key.byte].matches('\n').count() as u32 + 1;
            ("Broken.cs".to_owned(), line, i.key.name)
        })
        .collect();
    expected.sort();
    // Binding errors are not reported while syntax errors exist, so the
    // compiler confirms the errors it reaches; none may be unexpected.
    assert!(!errors.is_empty(), "{output}");
    assert!(
        errors.iter().all(|e| expected.contains(e)),
        "{errors:?}\n{output}"
    );
}

struct Provider {
    ide: Ide,
    root: PathBuf,
    name: String,
    has_queries: bool,
    calls: u64,
    _dir: tempfile::TempDir,
}

fn start(which: &str, extension: &Path) -> Provider {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    copy(&csharp::fixture(), &root);
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let (ok, output) = dotnet(&root, &["restore"]);
    assert!(ok, "{output}");
    if which == PROVIDERS[0] {
        the_compiler_agrees(&root);
    }
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    let has_queries = which == "roslyn+sorite";
    if has_queries {
        options.server_extensions = vec![extension.to_owned()];
    }
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    if which != "csharp-ls" {
        ide.set_experimental_server("sorite.csharp/roslyn", true)
            .unwrap();
    }
    ide.request_projects().unwrap();
    wait(&mut ide, "projects", 30, |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    Provider {
        ide,
        root,
        name: which.to_owned(),
        has_queries,
        calls: 0,
        _dir: dir,
    }
}

impl Provider {
    fn open(&mut self, file: &str) -> DocumentId {
        let id = self.ide.open_file(&self.root.join(file)).unwrap();
        wait(&mut self.ide, "the server", 180, |ide| {
            match ide.language_status(id).semantic {
                SemanticStatus::Service { state, .. } => match state {
                    ServiceState::Failed { message } => panic!("no server: {message}"),
                    state => state == ServiceState::Running,
                },
                _ => false,
            }
        });
        id
    }

    fn text(&self, id: DocumentId) -> String {
        self.ide.document(id).unwrap().text.text()
    }

    fn observation(&self, text: &str, answer: Answer) -> Observation {
        Observation {
            provider: self.name.clone(),
            native: false,
            confidence: Confidence::Authoritative,
            context: context(text),
            answer,
        }
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .map_or_else(|_| path.display().to_string(), |p| p.display().to_string())
            .replace('\\', "/")
    }

    fn locations(&mut self, id: DocumentId, at: usize, references: bool) -> Vec<Key> {
        let text = self.text(id);
        let line = text[..at].matches('\n').count() as u32;
        let from = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let character = text[from..at].encode_utf16().count() as u32;
        let position = Utf16Position { line, character };
        // A server still loading answers nothing at first.
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            self.calls += 1;
            let call = self.calls;
            self.ide
                .request_tool_locations(id, position, references, call)
                .unwrap();
            let mut answer = None;
            wait(&mut self.ide, "locations", 60, |ide| {
                answer = ide.take_tool_locations(call);
                answer.is_some()
            });
            let found = answer.unwrap().unwrap_or_default();
            if !found.is_empty() || Instant::now() > deadline {
                return found
                    .iter()
                    .map(|l| {
                        let file = self.relative(&l.path);
                        let open = self.ide.open_file(&l.path).ok();
                        let text = open.map(|d| self.text(d)).unwrap_or_default();
                        let byte = byte_at(&text, l.position.line, l.position.character);
                        Key {
                            path: file,
                            byte,
                            name: String::new(),
                        }
                    })
                    .collect();
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn declarations(&mut self, id: DocumentId, file: &str) -> Observation {
        self.ide.request_outline(id).unwrap();
        wait(&mut self.ide, "the outline", 60, |ide| {
            ide.outline(id).is_some()
        });
        let text = self.text(id);
        let doc = &self.ide.document(id).unwrap().text;
        let entries = &self.ide.outline(id).unwrap().entries;
        let mut containers: Vec<String> = Vec::new();
        let mut items = Vec::new();
        for e in entries {
            // A signature after the name is presentation: overloads are
            // told apart by their place.
            let byte = doc.char_to_byte(e.selection.start);
            let name: String = csharp::name_at(&text, byte, &e.name);
            containers.truncate(e.depth);
            let mut values = std::collections::BTreeMap::new();
            values.insert("kind", csharp::kind(e.kind).to_owned());
            if let Some(c) = containers.last() {
                values.insert("container", c.clone());
            }
            containers.push(name.clone());
            items.push(Item {
                key: Key {
                    path: file.into(),
                    byte,
                    name,
                },
                values,
            });
        }
        self.observation(
            &text,
            Answer::Items {
                items,
                partial: None,
            },
        )
    }

    fn diagnostics(&mut self, id: DocumentId, file: &str, expected: usize) -> Observation {
        let text = self.text(id);
        let path = self.root.join(file);
        let read = |ide: &Ide| -> Vec<Item> {
            let mut items: Vec<Item> = ide
                .problems()
                .iter()
                .filter(|f| f.path == path)
                .flat_map(|f| &f.problems)
                .filter(|p| p.severity == Severity::Error)
                .map(|p| Item {
                    key: Key {
                        path: file.into(),
                        byte: byte_at(&text, p.position.line, 0),
                        name: p.code.clone().unwrap_or_default(),
                    },
                    values: Default::default(),
                })
                .collect();
            items.sort();
            items
        };
        // Published more than once while projects load: what holds for
        // three seconds after the expected number, or after a minute.
        let started = Instant::now();
        let mut last = (Vec::new(), Instant::now());
        wait(&mut self.ide, "diagnostics", 120, |ide| {
            let now = read(ide);
            if now != last.0 {
                last = (now, Instant::now());
            }
            let settled = last.1.elapsed() > Duration::from_secs(3);
            settled && (last.0.len() >= expected || started.elapsed() > Duration::from_secs(60))
        });
        self.observation(
            &text,
            Answer::Items {
                items: last.0,
                partial: None,
            },
        )
    }

    fn queries(&mut self, id: DocumentId, file: &str) -> Observation {
        let text = self.text(id);
        self.ide.inspect_queries(id).unwrap();
        wait(&mut self.ide, "queries", 120, |ide| {
            ide.query_report()
                .is_some_and(|r| r.compiler != Queries::Waiting)
        });
        let answer = match &self.ide.query_report().unwrap().compiler {
            Queries::Ready(c) => {
                assert_eq!(c.context.as_deref(), Some(FRAMEWORK));
                let read: Vec<ReadQuery> = c.facts.iter().map(as_read).collect();
                Answer::Items {
                    items: csharp::query_items(file, &text, FRAMEWORK, &read),
                    partial: c.partial.clone(),
                }
            }
            Queries::Unavailable(why) if !self.has_queries => Answer::Unsupported(why.clone()),
            other => Answer::Failed(format!("{other:?}")),
        };
        self.observation(&text, answer)
    }
}

fn context(text: &str) -> Context {
    Context {
        text: text.to_owned(),
        build: FRAMEWORK.to_owned(),
    }
}

fn as_read(q: &ide_core::contracts::QueryFact) -> ReadQuery {
    let at = |p: Position| At {
        line: p.line,
        character: p.character,
    };
    let span = |l: &FactLocation| (at(l.start), at(l.end));
    let ((start, end), source) = (span(&q.location), span(&q.source.location));
    ReadQuery {
        start,
        end,
        form: q.form,
        source: ReadSource {
            start: source.0,
            end: source.1,
            type_name: q.source.type_name.clone(),
            element: q.source.element.clone(),
            flow: q.source.flow,
        },
        steps: q
            .steps
            .iter()
            .map(|s| ReadStep {
                name: s.name.clone(),
                start: at(s.location.start),
                end: at(s.location.end),
                type_name: s.type_name.clone(),
                element: s.element.clone(),
                flow: s.flow,
                execution: s.execution,
                evidence: s.evidence,
                ..Default::default()
            })
            .collect(),
        iterated: q.iterated,
        quoted: q.quoted,
    }
}

fn keyed(byte: usize, file: &str, name: &str, to: Option<(&str, usize)>) -> Item {
    Item {
        key: Key {
            path: file.into(),
            byte,
            name: name.into(),
        },
        values: to
            .map(|(path, byte)| ("declared", format!("{path}@{byte}")))
            .into_iter()
            .collect(),
    }
}

/// All capabilities of one provider over the texts now in its editor.
fn observe(p: &mut Provider, phase: &str, out: &mut Vec<(String, Verdict)>) {
    let shapes = p.open("App/Shapes.cs");
    let broken = p.open("App/Broken.cs");
    let mut push = |capability: &str, expected: &[Item], seen: &Observation, text: &str| {
        let v = judge(
            expected,
            &context(text),
            seen,
            csharp::rules(capability),
            csharp::accepted(capability),
        );
        out.push((format!("{capability}, {phase}"), v));
    };

    // Definitions first: they wait until the projects are loaded.
    let text = p.text(shapes);
    let order = csharp::fixture_text("Model/Order.cs");
    let texts = [("App/Shapes.cs", text.clone()), ("Model/Order.cs", order)];
    let uses = csharp::definitions(&text);
    let (mut expected, mut seen) = (Vec::new(), Vec::new());
    for (at, name, target) in &uses {
        let to = csharp::declared_at(&texts, name, target);
        expected.push(keyed(*at, "App/Shapes.cs", name, Some((&to.0, to.1))));
        for found in p.locations(shapes, *at, false) {
            let to = Some((found.path.as_str(), found.byte));
            seen.push(keyed(*at, "App/Shapes.cs", name, to));
        }
    }
    let answer = |items| Answer::Items {
        items,
        partial: None,
    };
    push(
        DEFINITIONS,
        &expected,
        &p.observation(&text, answer(seen)),
        &text,
    );

    let (mut expected, mut seen) = (Vec::new(), Vec::new());
    for (target, name) in COUNTED {
        let (file, at) = csharp::declared_at(&texts, name, target);
        let label = format!("{name} of {target}");
        expected.push(keyed(at, &file, &label, None));
        for (used, ..) in uses.iter().filter(|u| u.2 == *target) {
            expected.push(keyed(*used, "App/Shapes.cs", &label, None));
        }
        for found in p.locations(shapes, at, true) {
            seen.push(keyed(found.byte, &found.path, &label, None));
        }
    }
    push(
        REFERENCES,
        &expected,
        &p.observation(&text, answer(seen)),
        &text,
    );

    for (file, id) in [("App/Shapes.cs", shapes), ("App/Broken.cs", broken)] {
        let text = p.text(id);
        let expected = csharp::expected(DECLARATIONS, file, &text, FRAMEWORK);
        let seen = p.declarations(id, file);
        push(DECLARATIONS, &expected, &seen, &text);
        let expected = csharp::expected(DIAGNOSTICS, file, &text, FRAMEWORK);
        let seen = p.diagnostics(id, file, expected.len());
        push(DIAGNOSTICS, &expected, &seen, &text);
    }
    for file in csharp::files(QUERIES) {
        let id = p.open(file);
        let text = p.text(id);
        let expected = csharp::expected(QUERIES, file, &text, FRAMEWORK);
        let seen = p.queries(id, file);
        push(QUERIES, &expected, &seen, &text);
    }
}

/// The same unsaved edit for every provider: every place moves, and there
/// is one more query and one more error.
fn edit(p: &mut Provider) {
    let insert = |p: &mut Provider, file: &str, before: &str, text: &str| {
        let id = p.open(file);
        let at = p.text(id).find(before).unwrap();
        let at = p.ide.document(id).unwrap().text.byte_to_char(at);
        p.ide.set_selection(id, Selection::caret(at));
        p.ide.edit(id, EditCommand::Insert(text.into()));
    };
    insert(p, "App/Shapes.cs", "using System;", "/* 😀 edited */\n");
    insert(
        p,
        "App/Queries.cs",
        "        //= method sequence Order | Where",
        "        //= method sequence int | Skip streaming sequence int | ToHashSet collects sequence int\n        var added = numbers.Skip(1).ToHashSet();\n",
    );
    insert(
        p,
        "App/Broken.cs",
        "    public static void Last()",
        "    public static bool Added() => 1; //: method Added Broken //! CS0029\n\n",
    );
}

#[test]
#[ignore = "requires the .NET SDK, csharp-ls, roslyn-language-server and the built extension"]
fn csharp_providers_match_the_reviewed_fixture() {
    let extension = PathBuf::from(
        std::env::var("SORITE_ROSLYN_EXTENSION").expect("SORITE_ROSLYN_EXTENSION names a folder"),
    );
    let mut all = Vec::new();
    for which in PROVIDERS {
        let mut p = start(which, &extension);
        observe(&mut p, "saved text", &mut all);
        edit(&mut p);
        observe(&mut p, "unsaved edits", &mut all);
    }
    let mut capabilities: Vec<String> = all.iter().map(|(c, _)| c.clone()).collect();
    capabilities.sort();
    capabilities.dedup();
    let tables: String = capabilities
        .iter()
        .map(|c| {
            let verdicts: Vec<Verdict> = all
                .iter()
                .filter(|(of, _)| of == c)
                .map(|(_, v)| v.clone())
                .collect();
            report(c, &verdicts) + "\n"
        })
        .collect();
    println!("{tables}");
    if let Ok(path) = std::env::var("SORITE_DIFFERENTIAL_REPORT") {
        std::fs::write(path, &tables).unwrap();
    }
    let open: Vec<&Finding> = all
        .iter()
        .flat_map(|(_, v)| &v.findings)
        .filter(|f| !matches!(f.class, Class::ProviderDifference | Class::Unsupported))
        .filter(|f| {
            !csharp::KNOWN_REFERENCE
                .iter()
                .any(|(p, detail, _)| f.provider.starts_with(p) && f.detail.contains(detail))
        })
        .collect();
    assert!(open.is_empty(), "{} findings: {open:#?}", open.len());
}
