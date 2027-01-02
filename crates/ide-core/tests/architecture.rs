//! P4-031: architecture graph and boundary rules. A three-member Cargo
//! workspace gives a graph of its members and their references; a rules
//! file forbidding one of them makes a violation that shows in Problems
//! and on the manifest line naming the forbidden member, and allowing
//! the reference makes it disappear. A broken rules file is reported,
//! never silently ignored.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::architecture::{RULES_FILE, SOURCE, UnitKind};
use ide_core::config::ConfigPaths;
use ide_core::watch::WatchLimits;
use ide_core::{Ide, IdeOptions, ProjectsState};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

const RULES: &str = "[groups]\nui = [\"web\"]\ndata = [\"db*\"]\nshared = [\"core\"]\n\n[[rules]]\nfrom = \"ui\"\nforbid = [\"data\"]\nreason = \"the UI goes through core\"\nseverity = \"error\"\n";

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("ws");
    write(
        &root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"core\", \"web\", \"dbstore\"]\nresolver = \"2\"\n",
    );
    let member = |name: &str, deps: &[&str]| {
        let mut text =
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        if !deps.is_empty() {
            text.push_str("\n[dependencies]\n");
            for d in deps {
                text.push_str(&format!("{d} = {{ path = \"../{d}\" }}\n"));
            }
        }
        write(&root, &format!("{name}/Cargo.toml"), &text);
        write(&root, &format!("{name}/src/lib.rs"), "pub fn f() {}\n");
    };
    member("core", &["dbstore"]);
    member("web", &["core", "dbstore"]);
    member("dbstore", &[]);
    write(&root, RULES_FILE, RULES);
    let mut options = IdeOptions::new(ConfigPaths::at(root.parent().unwrap().join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.watch = WatchLimits {
        debounce: Duration::from_millis(20),
        poll_interval: Duration::from_millis(100),
        ..WatchLimits::default()
    };
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            // A changed manifest waits until somebody asks, as the window does.
            let _ = self.ide.request_projects();
            if done(&self.ide) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
        }
    }
}

fn violations_in_problems(ide: &Ide) -> Vec<(PathBuf, String)> {
    ide.problems()
        .into_iter()
        .flat_map(|f| {
            let path = f.path.clone();
            f.problems
                .into_iter()
                .filter(|p| p.source.as_deref() == Some(SOURCE))
                .map(move |p| (path.clone(), p.message))
        })
        .collect()
}

#[test]
fn members_form_the_graph_and_a_forbidden_reference_is_reported_until_allowed() {
    let mut f = fixture();
    f.settle("the boundary check", |ide| {
        !ide.boundary_report().violations.is_empty()
    });
    // The graph: the workspace project and its three members.
    let graph = f.ide.architecture_graph(false);
    let names: Vec<(&str, UnitKind)> = graph
        .units
        .iter()
        .map(|u| (u.name.as_str(), u.kind))
        .collect();
    for member in ["core", "web", "dbstore"] {
        assert!(names.contains(&(member, UnitKind::Member)), "{names:?}");
    }
    let edge = |a: &str, b: &str| {
        let (a, b) = (graph.index_of(a).unwrap(), graph.index_of(b).unwrap());
        graph.edges.contains(&(a, b))
    };
    assert!(edge("web", "core") && edge("web", "dbstore") && edge("core", "dbstore"));
    assert!(!edge("dbstore", "core"));
    assert!(graph.cycles.is_empty());
    let web = &graph.units[graph.index_of("web").unwrap()];
    assert_eq!(web.group.as_deref(), Some("ui"));
    // Building the graph reads no file: the groups come from the rules
    // the check read on its worker (P4-034 checkpoint).
    let rules = fs::read_to_string(f.root.join(".sorite/architecture.toml")).unwrap();
    fs::remove_file(f.root.join(".sorite/architecture.toml")).unwrap();
    let again = f.ide.architecture_graph(false);
    assert_eq!(
        again.units[again.index_of("web").unwrap()].group.as_deref(),
        Some("ui")
    );
    fs::write(f.root.join(".sorite/architecture.toml"), rules).unwrap();
    assert_eq!(
        web.manifest().as_deref(),
        Some(f.root.join("web/Cargo.toml").as_path())
    );
    // Only web -> dbstore breaks the rule; core -> dbstore is allowed.
    let report = f.ide.boundary_report();
    assert_eq!(report.violations.len(), 1, "{report:?}");
    let v = &report.violations[0];
    assert_eq!((v.from.as_str(), v.to.as_str()), ("web", "dbstore"));
    assert!(
        v.message.contains("the UI goes through core"),
        "{}",
        v.message
    );
    assert_eq!(v.path, f.root.join("web/Cargo.toml"));
    // The line naming dbstore in web's manifest (zero-based).
    assert_eq!(v.line, 7);
    assert_eq!(
        f.ide.architecture_edge_place(
            &graph,
            graph.index_of("web").unwrap(),
            graph.index_of("dbstore").unwrap()
        ),
        Some((f.root.join("web/Cargo.toml"), 7))
    );
    // In Problems, and on that line of the open manifest.
    let problems = violations_in_problems(&f.ide);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, f.root.join("web/Cargo.toml"));
    let doc = f.ide.open_file(&f.root.join("web/Cargo.toml")).unwrap();
    f.settle("the manifest's diagnostics", |ide| {
        ide.document(doc)
            .unwrap()
            .diagnostics
            .iter()
            .any(|d| d.source.as_deref() == Some(SOURCE))
    });
    let d = f.ide.document(doc).unwrap();
    let diag = d
        .diagnostics
        .iter()
        .find(|d| d.source.as_deref() == Some(SOURCE))
        .unwrap();
    assert_eq!(d.text.char_to_line(diag.range.start), 7);
    assert_eq!(diag.code.as_deref(), Some("ui->data"));
    assert_eq!(diag.severity, ide_core::documents::Severity::Error);
    // Allow it: the violation disappears everywhere.
    write(
        &f.root,
        RULES_FILE,
        &RULES.replace("forbid = [\"data\"]", "allow = [\"shared\", \"data\"]"),
    );
    f.ide.check_boundaries().unwrap();
    f.settle("the violation to clear", |ide| {
        ide.boundary_report().violations.is_empty()
            && !ide
                .document(doc)
                .unwrap()
                .diagnostics
                .iter()
                .any(|d| d.source.as_deref() == Some(SOURCE))
    });
    assert!(violations_in_problems(&f.ide).is_empty());
    // `allow` forbids what it leaves out: core may not use web's group.
    write(
        &f.root,
        RULES_FILE,
        &format!("{RULES}\n[[rules]]\nfrom = \"shared\"\nallow = []\n"),
    );
    f.ide.check_boundaries().unwrap();
    f.settle("the allow rule", |ide| {
        ide.boundary_report().violations.len() == 2
    });
    let report = f.ide.boundary_report();
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.from == "core" && v.to == "dbstore")
    );
}

#[test]
fn a_cycle_is_reported_when_the_rules_allow_none() {
    let mut f = fixture();
    // The edit is one to a project that is known, not one in the middle of
    // the first search.
    f.settle("the projects", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
            && !ide.boundary_report().violations.is_empty()
    });
    // A Cargo workspace can have one through development dependencies.
    let manifest = "[package]\nname = \"dbstore\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dev-dependencies]\ncore = { path = \"../core\" }\n";
    write(&f.root, "dbstore/Cargo.toml", manifest);
    write(
        &f.root,
        RULES_FILE,
        &format!("cycles = \"warning\"\n{RULES}"),
    );
    f.settle("the cycle", |ide| {
        let report = ide.boundary_report();
        report.violations.iter().any(|v| v.code() == "cycle")
    });
    let report = f.ide.boundary_report();
    let cycle = report.violations.iter().find(|v| v.code() == "cycle");
    let cycle = cycle.unwrap();
    assert_eq!(
        cycle.message,
        "Reference cycle: core uses dbstore uses core"
    );
    assert_eq!(cycle.path, f.root.join("core/Cargo.toml"));
    assert_eq!(cycle.line, 6);
    // The rule is the core's: it holds without the graphs.
    f.ide
        .set_extension_enabled("sorite.architecture", false)
        .unwrap();
    assert!(violations_in_problems(&f.ide).len() >= 2);
    write(&f.root, RULES_FILE, RULES);
    f.ide.check_boundaries().unwrap();
    f.settle("cycles to be allowed", |ide| {
        let report = ide.boundary_report();
        report.violations.iter().all(|v| v.code() != "cycle") && !report.violations.is_empty()
    });
    write(&f.root, RULES_FILE, "cycles = \"never\"\n");
    f.ide.check_boundaries().unwrap();
    f.settle("the unknown word", |ide| {
        !ide.boundary_report().invalid.is_empty()
    });
}

#[test]
fn a_broken_rules_file_is_reported() {
    let mut f = fixture();
    write(
        &f.root,
        RULES_FILE,
        "[[rules]]\nfrom = \"nowhere\"\nforbid = [\"x\"]\n",
    );
    f.ide.check_boundaries().unwrap();
    f.settle("the invalid report", |ide| {
        !ide.boundary_report().invalid.is_empty()
    });
    let report = f.ide.boundary_report();
    assert!(report.violations.is_empty());
    assert!(
        report.invalid[0].1.contains("nowhere"),
        "{:?}",
        report.invalid
    );
    // Without a rules file the command says how to add one.
    fs::remove_file(f.root.join(RULES_FILE)).unwrap();
    let err = f.ide.check_boundaries().unwrap_err();
    assert!(err.contains(RULES_FILE), "{err}");
}
