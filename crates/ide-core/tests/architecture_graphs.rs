//! Sorite Architecture (P4E-002): graphs of the workspace, of the
//! packages of a project and of a hierarchy, from what Sorite knows
//! already, and the packages compared with an older revision.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::architecture_graphs::contract::{Basis, NodeKind, Relation};
use ide_core::architecture_graphs::tools::export::Format;
use ide_core::architecture_graphs::{
    Drawn, EXTENSION, Focus, Question, SHOW_PACKAGES, Scope, Standing,
};
use ide_core::config::ConfigPaths;
use ide_core::dependencies::ResolveState;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A lock file: `web` and `core` are of the workspace, the others not.
fn lock(log: &str, more: &str) -> String {
    let outside = |name: &str, version: &str, deps: &str| {
        format!(
            "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n{deps}\n"
        )
    };
    format!(
        "version = 4\n\n{}[[package]]\nname = \"core\"\nversion = \"0.1.0\"\ndependencies = [\n \"log\",\n]\n\n{}{more}[[package]]\nname = \"web\"\nversion = \"0.1.0\"\ndependencies = [\n \"core\",\n \"http\",\n]\n",
        outside("bytes", "1.0.0", ""),
        outside("http", "1.0.0", "dependencies = [\n \"bytes\",\n]\n") + &outside("log", log, ""),
    )
}

fn fixture(before: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("ws");
    write(
        &root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"core\", \"web\"]\nresolver = \"2\"\n",
    );
    let member = |name: &str, deps: &str| {
        let text = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{deps}"
        );
        write(&root, &format!("{name}/Cargo.toml"), &text);
        write(&root, &format!("{name}/src/lib.rs"), "pub fn f() {}\n");
    };
    member("core", "log = \"0.4\"\n");
    member("web", "core = { path = \"../core\" }\nhttp = \"1\"\n");
    write(&root, "Cargo.lock", &lock("0.4.1", ""));
    before(&root);
    let mut options = IdeOptions::new(ConfigPaths::at(root.parent().unwrap().join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    let mut f = Fixture {
        _dir: dir,
        root,
        ide,
    };
    f.until("the projects", |ide| {
        !ide.dependency_projects().is_empty() && ide.architecture_offered()
    });
    f
}

impl Fixture {
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&mut self.ide) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:?} {:?}",
                self.ide.architecture_standing(),
                self.ide.dependency_projects().first()
            );
        }
    }

    fn draw(&mut self, question: &Question) -> Arc<Drawn> {
        self.until("the graph", |ide| {
            ide.draw_architecture(question);
            *ide.architecture_standing() == Standing::Idle
        });
        let drawn = self.ide.drawn_architecture().unwrap();
        assert_eq!(drawn.question, *question);
        drawn.part.graph.check().unwrap();
        Arc::clone(drawn)
    }

    fn project(&self) -> String {
        self.ide.dependency_projects()[0].id.clone()
    }
}

/// Measures a real folder, named by `SORITE_MEASURE_FOLDER`, for the
/// ledger.
#[test]
#[ignore = "measures a folder of this machine"]
fn a_real_folder_is_measured() {
    let Some(folder) = std::env::var_os("SORITE_MEASURE_FOLDER") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    let root = ide_core::workspace::canonicalize(Path::new(&folder)).unwrap();
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    let mut f = Fixture {
        _dir: dir,
        root,
        ide,
    };
    f.until("the projects", |ide| !ide.dependency_projects().is_empty());
    let all = f.ide.dependency_projects().into_iter();
    let outer = all.min_by_key(|p| p.root.components().count());
    let first = outer.unwrap().id;
    let mut tell = |what: &str, q: &Question| {
        let started = Instant::now();
        let drawn = f.draw(q);
        println!(
            "{what}: {:?}, {} of {} nodes, {} relations, {} cycles, {} in several versions, {} crossings, {:?}",
            started.elapsed(),
            drawn.part.graph.nodes.len(),
            drawn.source.graph.nodes.len(),
            drawn.source.graph.edges.len(),
            drawn.source.cycles.len(),
            drawn.source.several.len(),
            drawn.layout.crossings(),
            drawn.left_out,
        );
        drawn
    };
    tell(
        "workspace",
        &Question::new(Scope::Workspace { packages: false }),
    );
    let project = std::env::var("SORITE_MEASURE_PROJECT").unwrap_or(first);
    let mut q = Question::new(Scope::Project(project));
    let all = tell("packages", &q);
    q.filter = "serde".into();
    tell("filter", &q);
    q.filter.clear();
    let last = all.source.graph.nodes.len() - 1;
    q.focus = Some(Focus {
        key: all.source.graph.nodes[last].key.clone(),
        uses: false,
        used_by: true,
        steps: 99,
    });
    tell("what uses the last", &q);
}

fn names(drawn: &Drawn) -> Vec<&str> {
    let mut names: Vec<&str> = drawn
        .part
        .graph
        .nodes
        .iter()
        .map(|n| n.name.as_str())
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn the_workspace_and_its_packages_are_drawn_once_for_the_same_facts() {
    let mut f = fixture(|_| {});
    let mut q = Question::new(Scope::Workspace { packages: false });
    let first = f.draw(&q);
    assert_eq!(names(&first), ["core", "web", "ws"]);
    assert!(
        first
            .source
            .graph
            .edges
            .iter()
            .all(|e| e.basis == Basis::Declared)
    );
    // Asked again, nothing is worked out anew.
    f.ide.draw_architecture(&q);
    assert!(Arc::ptr_eq(&first, f.ide.drawn_architecture().unwrap()));
    // Another question to the same facts keeps what is known of them.
    q.filter = "WEB".into();
    let found = f.draw(&q);
    assert_eq!(names(&found), ["web"]);
    assert!(Arc::ptr_eq(&first.source, &found.source));
    q.filter.clear();
    // The packages of the projects are read for it, and no tool is run.
    q.scope = Scope::Workspace { packages: true };
    f.until("the packages", |ide| {
        ide.draw_architecture(&q);
        let drawn = ide.drawn_architecture();
        drawn.is_some_and(|d| {
            d.source
                .graph
                .nodes
                .iter()
                .any(|n| n.kind == NodeKind::Package)
        })
    });
    assert_eq!(f.ide.dependency_projects()[0].resolve, ResolveState::None);
    f.ide.close_architecture();
    assert!(!f.ide.architecture_shown());
}

#[test]
fn the_packages_of_a_project_are_followed_and_traced() {
    let mut f = fixture(|root| {
        let more = "[[package]]\nname = \"log\"\nversion = \"0.3.9\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n";
        write(
            root,
            "Cargo.lock",
            &lock("0.4.1", more).replace("\"log\",", "\"log 0.4.1\","),
        );
    });
    let mut q = Question::new(Scope::Project(f.project()));
    let all = f.draw(&q);
    assert_eq!(names(&all), ["bytes", "core", "http", "log", "log", "web"]);
    assert!(
        all.source
            .graph
            .edges
            .iter()
            .all(|e| e.basis == Basis::Locked)
    );
    let (name, several) = &all.source.several[0];
    assert!(name == "log" && several.len() == 2);
    let key = |name: &str| {
        let node = all.source.graph.nodes.iter().find(|n| n.name == name);
        node.unwrap().key.clone()
    };
    q.focus = Some(Focus {
        key: key("bytes"),
        uses: false,
        used_by: true,
        steps: 1,
    });
    assert_eq!(names(&f.draw(&q)), ["bytes", "http"]);
    q.focus.as_mut().unwrap().steps = 2;
    assert_eq!(names(&f.draw(&q)), ["bytes", "http", "web"]);
    q.focus = None;
    q.between = Some((key("web"), key("bytes")));
    let way = f.draw(&q);
    assert_eq!((names(&way).len(), way.ways.len()), (3, 1));
    q.between = None;
    q.own_only = true;
    assert_eq!(names(&f.draw(&q)), ["core", "web"]);
    q.own_only = false;
    q.problems_only = true;
    assert_eq!(names(&f.draw(&q)), ["log", "log"]);
    q.problems_only = false;
    q.without = BTreeSet::from([Relation::Uses]);
    assert!(f.draw(&q).part.graph.edges.is_empty());
    // To the line that asks for it.
    q.without.clear();
    let all = f.draw(&q);
    let at = |name: &str| all.source.graph.nodes.iter().position(|n| n.name == name);
    f.ide
        .open_architecture_relation(at("web").unwrap(), at("http").unwrap());
    let manifest = f.root.join("web/Cargo.toml");
    f.until("the manifest", |ide| {
        let doc = ide.documents().find(|d| d.path == manifest);
        doc.is_some_and(|d| d.text.char_to_line(d.selection.head) == 7)
    });
    // As a new document that nobody wrote anywhere.
    let (doc, holds) = f.ide.export_architecture(Format::Json).unwrap();
    assert!(holds.contains("6 with their versions"), "{holds}");
    let text = f.ide.document(doc).unwrap().text.rope().to_string();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["nodes"].as_array().unwrap().len(), 6);
    assert!(!text.contains(f.root.to_str().unwrap()));
    assert!(f.ide.document(doc).unwrap().untitled);
}

#[test]
fn packages_are_compared_with_an_older_revision() {
    let mut f = fixture(|root| {
        git(root, &["init", "-q"]);
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "first"]);
        let more = "[[package]]\nname = \"rand\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n";
        let now = lock("0.4.9", more).replace(" \"log\",", " \"log\",\n \"rand\",");
        write(root, "Cargo.lock", &now);
    });
    let project = f.project();
    f.draw(&Question::new(Scope::Project(project.clone())));
    let done = |ide: &mut Ide| ide.older_architecture().is_some_and(|o| o.answer.is_some());
    f.ide.compare_architecture(&project, "HEAD");
    f.until("the comparison", done);
    let older = f.ide.older_architecture().unwrap();
    let found = older.answer.clone().unwrap().unwrap();
    let d = &found.0;
    assert_eq!(d.new_nodes.len(), 1);
    assert_eq!(d.new_nodes[0].name, "rand");
    assert!(d.gone_nodes.is_empty());
    assert_eq!(d.versions.len(), 1);
    assert_eq!(
        (d.versions[0].0.name.as_str(), d.versions[0].1.as_str()),
        ("log", "0.4.1")
    );
    assert_eq!(
        d.new_edges,
        [("core".to_owned(), "rand".to_owned(), Relation::Uses)]
    );
    assert!(d.gone_edges.is_empty() && d.new_cycles.is_empty());
    // A revision that is none, and one that looks like an option.
    for none in ["nowhere", "--all"] {
        f.ide.compare_architecture(&project, none);
        f.until("the refusal", done);
        let older = f.ide.older_architecture().unwrap();
        assert!(older.answer.clone().unwrap().is_err(), "{none}");
    }
    f.ide.end_architecture_comparison();
    assert!(f.ide.older_architecture().is_none());
}

#[test]
fn switched_off_nothing_is_drawn_and_nothing_is_kept() {
    let mut f = fixture(|_| {});
    let q = Question::new(Scope::Workspace { packages: false });
    f.draw(&q);
    let listed = |ide: &Ide| ide.commands().iter().any(|c| c.id == SHOW_PACKAGES);
    assert!(listed(&f.ide));
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    f.until("it to go", |ide| !ide.architecture_shown());
    f.ide.draw_architecture(&q);
    assert!(f.ide.drawn_architecture().is_none() && !f.ide.architecture_shown());
    assert!(!listed(&f.ide));
    let show = ide_core::commands::ids::SHOW_ARCHITECTURE;
    let why = f.ide.execute_command(show, None).unwrap_err();
    assert!(why.contains("Sorite Architecture is off"), "{why}");
    // The core keeps the units and the rules.
    assert!(f.ide.architecture_offered());
    assert_eq!(f.ide.architecture_graph(false).units.len(), 3);
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert_eq!(names(&f.draw(&q)).len(), 3);
    // No hierarchy is open, and that is said.
    f.ide.draw_architecture(&Question::new(Scope::Hierarchy));
    let standing = f.ide.architecture_standing();
    assert!(matches!(standing, Standing::Nothing(why) if why.contains("No hierarchy")));
}
