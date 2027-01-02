//! What Sorite Architecture lists and says of a graph, against a real
//! core: groups, problems first, limits, the scale a diagram begins with,
//! and a comparison as lines (P4E-002). No window.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::architecture_graphs::contract::{Basis, Edge, Graph, Node, NodeKind, Relation};
use ide_core::architecture_graphs::tools::compare::compare;
use ide_core::architecture_graphs::{Drawn, Scope};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::architecture::{
    ArchitectureView, MAX_LISTED, about, changed, list, notes, summary,
};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn open(root: &Path, config: &Path) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.to_path_buf())));
    ide.open_workspace(root).unwrap();
    ide.request_projects().unwrap();
    ide
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < end, "timed out: {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

/// What `view` asks for, once its graph is known.
fn drawn(ide: &mut Ide, view: &ArchitectureView, nodes: usize) -> Arc<Drawn> {
    let question = view.question.clone();
    let mut found = None;
    wait(ide, "the graph", |ide| {
        ide.draw_architecture(&question);
        let now = ide.drawn_architecture();
        found = now
            .filter(|d| d.question == question && d.source.graph.nodes.len() == nodes)
            .cloned();
        found.is_some()
    });
    found.unwrap()
}

fn member(root: &Path, name: &str, uses: &[&str]) {
    let uses: String = (uses.iter())
        .map(|u| format!("{u} = {{ path = \"../{u}\" }}\n"))
        .collect();
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{uses}"
    );
    write(root, &format!("{name}/Cargo.toml"), &manifest);
    write(root, &format!("{name}/src/lib.rs"), "");
}

#[test]
fn the_list_has_groups_and_puts_problems_first() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    write(
        &root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"app\", \"base\", \"store\"]\nresolver = \"2\"\n",
    );
    member(&root, "app", &["base", "store"]);
    member(&root, "base", &[]);
    member(&root, "store", &["base"]);
    write(
        &root,
        ".sorite/architecture.toml",
        "[groups]\ntop = [\"app\"]\nlow = [\"base\"]\ndata = [\"store\"]\n\n[[rules]]\nfrom = \"top\"\nforbid = [\"data\"]\n",
    );
    let mut ide = open(&root, &dir.path().join("config"));
    let mut view = ArchitectureView::default();
    let mut d = drawn(&mut ide, &view, 4);
    wait(&mut ide, "the rules", |ide| {
        ide.draw_architecture(&view.question);
        d = Arc::clone(ide.drawn_architecture().unwrap());
        !d.source.forbidden.is_empty()
    });
    let report = ide.boundary_report();

    let sections = list(&d);
    let titles: Vec<&str> = sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["data", "low", "top", "Ungrouped"]);
    assert_eq!(sections[1].rows[0].name, "base");
    assert_eq!(sections[1].rows[0].detail, "member, used by 2");
    let app = &sections[2].rows[0];
    let uses: Vec<(&str, bool)> = app.uses.iter().map(|u| (&*u.name, u.violation)).collect();
    assert_eq!(uses, [("store", true), ("base", false)]);
    assert!(app.violation && !app.cycle);
    let said = summary(&d, &report);
    assert_eq!(
        said,
        "4 units, 3 references, 1 boundary violation (declared)"
    );
    assert!(notes(&d, &report).is_empty(), "{:?}", notes(&d, &report));

    view.selected = Some(d.source.graph.nodes[app.unit].key.clone());
    let counts = view.counts(&d).unwrap();
    let facts = about(&d, app.unit, &counts);
    assert!(facts.contains(&"Uses 2".to_owned()), "{facts:?}");

    // Another question forgets what was chosen in this one.
    view.collapsed.insert("low".into());
    view.show(Scope::Hierarchy);
    assert_eq!(view.selected, None);
    assert!(view.collapsed.contains("low"));
}

#[test]
fn many_packages_stay_bounded_and_begin_readable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    write(
        &root,
        "Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\np0 = \"1\"\n",
    );
    write(&root, "src/lib.rs", "");
    let count = MAX_LISTED + 40;
    let mut lock = String::from("version = 4\n\n");
    let all: String = (0..count).map(|i| format!(" \"p{i}\",\n")).collect();
    lock.push_str(&format!(
        "[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n{all}]\n\n"
    ));
    for i in 0..count {
        lock.push_str(&format!("[[package]]\nname = \"p{i}\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n"));
    }
    write(&root, "Cargo.lock", &lock);
    let mut ide = open(&root, &dir.path().join("config"));
    wait(&mut ide, "the project", |ide| {
        !ide.dependency_projects().is_empty()
    });
    let project = ide.dependency_projects()[0].id.clone();
    let mut view = ArchitectureView::default();
    view.show(Scope::Project(project));
    let d = drawn(&mut ide, &view, count + 1);
    let sections = list(&d);
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].rows.len(), MAX_LISTED);
    assert_eq!(sections[0].more, 41);

    // Once, as large as fits, and never too small to read.
    assert!(view.frame(&d, 1000.0));
    assert_eq!(view.scale(), 0.67);
    view.zoom(true);
    assert!(!view.frame(&d, 1000.0), "the person's choice stays");
    assert_eq!(view.scale(), 0.8);
    view.fit((d.layout.width, d.layout.height), (1000.0, 1000.0));
    assert!(view.scale() < 0.67, "asked for, all of it is shown");
}

#[test]
fn a_comparison_is_said_by_kind_of_change() {
    let graph = |nodes: &[(&str, &str)], edges: &[(usize, usize)]| {
        let mut g = Graph::default();
        for (name, version) in nodes {
            g.nodes.push(Node {
                key: (*name).into(),
                name: (*name).into(),
                kind: NodeKind::Package,
                group: None,
                version: Some((*version).into()),
            });
        }
        for (from, to) in edges {
            g.edges.push(Edge {
                from: *from,
                to: *to,
                relation: Relation::Uses,
                basis: Basis::Locked,
                asked: None,
            });
        }
        g
    };
    let was = graph(&[("a", "1"), ("b", "1"), ("c", "1")], &[(0, 1), (0, 2)]);
    let now = graph(
        &[("a", "1"), ("b", "2"), ("d", "1")],
        &[(0, 1), (1, 0), (0, 2)],
    );
    let lines = changed(&compare(&was, &now));
    let titles: Vec<&str> = lines.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(
        titles,
        [
            "New cycles (1)",
            "New packages (1)",
            "Packages that are gone (1)",
            "Other versions (1)",
            "New relations (2)",
            "Relations that are gone (1)",
        ]
    );
    assert_eq!(lines[3].1, ["b: 1, now 2"]);
    assert_eq!(lines[5].1, ["a uses c"]);
}
