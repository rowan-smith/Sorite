//! Phase 3 028: dependency graphs against each ecosystem's real tool. Each
//! slice reads the graph statically (no process), resolves it with the
//! ecosystem's tool on request, and compares the two; the project's files
//! are never changed by resolving.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --test dependencies_real
//! -- --ignored --test-threads=1`. A slice whose tools are missing says so
//! and stops, unless `DEPENDENCIES_REAL_REQUIRED` is set, as the
//! real-toolchains CI job does.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::dependencies::{DependencyView, Facts, ReadState, ResolveState};
use ide_core::{Ide, IdeOptions, ProjectsState};

#[path = "tests_support/tool_name.rs"]
mod tool_name;
use tool_name::tool;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Fixture {
    /// A copy of `source` (a fixture folder in the repository).
    fn copy(name: &str, source: &Path) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(name);
        copy_dir(source, &root);
        Fixture {
            root: ide_core::workspace::canonicalize(&root).unwrap(),
            config: dir.path().join("config"),
            _dir: dir,
        }
    }

    fn open(&self) -> Ide {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&self.config)));
        ide.open_workspace(&self.root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        ide.request_projects().unwrap();
        wait(&mut ide, "project discovery", 60, |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
        });
        ide
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn wait(ide: &mut Ide, what: &str, seconds: u64, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether `program args` runs; when not, the slice stops (or fails in CI).
fn have(program: &str, args: &[&str]) -> bool {
    let ok = std::process::Command::new(tool(program))
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var_os("DEPENDENCIES_REAL_REQUIRED").is_none(),
            "`{program} {}` is needed here",
            args.join(" ")
        );
        eprintln!("`{program} {}` not available; skipped", args.join(" "));
    }
    ok
}

fn run(program: &str, args: &[&str], cwd: &Path) {
    run_with(program, args, cwd, &[]);
}

fn run_with(program: &str, args: &[&str], cwd: &Path, env: &[(&str, &str)]) {
    let out = std::process::Command::new(tool(program))
        .args(args)
        .envs(env.iter().copied())
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The project with a dependencies provider at `rel` (`""` for the root).
fn project(ide: &Ide, root: &Path, rel: &str) -> String {
    let want = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    ide.dependency_projects()
        .into_iter()
        .find(|p| p.root == want)
        .unwrap_or_else(|| {
            panic!(
                "no dependencies project at {rel:?}: {:?}",
                ide.dependency_projects()
            )
        })
        .id
}

fn read(ide: &mut Ide, project: &str) -> std::sync::Arc<DependencyView> {
    ide.request_dependencies(project).unwrap();
    wait(ide, "the static graph", 60, |ide| {
        ide.dependency_projects()
            .iter()
            .any(|p| p.id == project && matches!(p.state, ReadState::Ready | ReadState::Failed(_)))
    });
    let state = ide
        .dependency_projects()
        .into_iter()
        .find(|p| p.id == project)
        .unwrap()
        .state;
    assert_eq!(state, ReadState::Ready);
    ide.declared_dependency_graph(project).unwrap()
}

fn resolve(ide: &mut Ide, project: &str, seconds: u64) -> ResolveState {
    ide.resolve_dependencies(project).unwrap();
    wait(ide, "the resolution", seconds, |ide| {
        ide.dependency_projects()
            .iter()
            .any(|p| p.id == project && !matches!(p.resolve, ResolveState::Running))
    });
    ide.dependency_projects()
        .into_iter()
        .find(|p| p.id == project)
        .unwrap()
        .resolve
}

/// `name@version` of every package, and `from -> to` of every edge.
fn shape(view: &DependencyView) -> (BTreeSet<String>, BTreeSet<String>) {
    let g = &view.graph;
    let name = |i: usize| {
        let p = &g.packages[i];
        format!("{}@{}", p.name, p.version.as_deref().unwrap_or("?"))
    };
    (
        (0..g.packages.len()).map(name).collect(),
        g.edges
            .iter()
            .map(|e| format!("{} -> {} {:?}", name(e.from), name(e.to), e.kind))
            .collect(),
    )
}

/// Every file under `root`, with its text (to check nothing was written).
fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| {
                    ![
                        "target",
                        "node_modules",
                        ".venv",
                        "obj",
                        "bin",
                        ".gradle",
                        "build",
                    ]
                    .contains(&n.to_str().unwrap_or(""))
                }) {
                    stack.push(path);
                }
            } else {
                let bytes = fs::read(&path).unwrap();
                out.push((path, bytes));
            }
        }
    }
    out.sort();
    out
}

/// Where `name`'s files are, per the resolved graph: (archive, inside the
/// open folders), and its stated licence.
fn files_of(ide: &Ide, project: &str, name: &str) -> (bool, bool, Option<String>) {
    let view = ide.dependency_graph(project).unwrap();
    let i = view
        .graph
        .packages
        .iter()
        .position(|p| p.name == name)
        .unwrap_or_else(|| panic!("no {name}"));
    let details = ide.dependency_package(project, i).unwrap();
    let files = details
        .files
        .unwrap_or_else(|| panic!("{name}: no files ({:?})", details.info.files));
    (files.archive, files.inside, details.info.license)
}

#[test]
#[ignore = "needs Cargo"]
fn cargo_metadata_resolves_what_the_lockfile_pins() {
    if !have("cargo", &["--version"]) {
        return;
    }
    let f = Fixture::copy(
        "cargo",
        &repo("extensions/languages/rust/tests/fixtures/dependencies/paths"),
    );
    // Path dependencies only: no network.
    run("cargo", &["generate-lockfile", "--offline"], &f.root);
    let before = files(&f.root);
    let mut ide = f.open();
    let project = project(&ide, &f.root, "");
    let locked = read(&mut ide, &project);
    assert_eq!(locked.graph.facts, Facts::Locked);
    assert_eq!(resolve(&mut ide, &project, 120), ResolveState::Done);
    let resolved = ide.dependency_graph(&project).unwrap();
    assert_eq!(resolved.graph.facts, Facts::Resolved);
    assert_eq!(shape(&locked), shape(&resolved));
    assert!(shape(&resolved).1.contains("cli@1.0.0 -> macros@0.1.0 Dev"));
    // cargo metadata says where each package's sources are.
    let (archive, inside, _) = files_of(&ide, &project, "macros");
    assert!(!archive && inside);
    assert!(
        shape(&resolved)
            .1
            .contains("core-lib@1.0.0 -> macros@0.1.0 Build")
    );
    assert_eq!(files(&f.root), before, "resolving changed no file");

    // A lockfile Cargo would have to update: resolving fails with Cargo's
    // reason and the lockfile stays as it was.
    let manifest = f.root.join("crates/macros/Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("0.1.0", "0.2.0")).unwrap();
    let lock = fs::read(f.root.join("Cargo.lock")).unwrap();
    let mut ide = f.open();
    let project = self::project(&ide, &f.root, "");
    read(&mut ide, &project);
    let ResolveState::Failed(why) = resolve(&mut ide, &project, 120) else {
        panic!("an out-of-date lockfile resolves only by rewriting it");
    };
    assert!(why.contains("lock"), "{why}");
    assert_eq!(fs::read(f.root.join("Cargo.lock")).unwrap(), lock);
}

/// Install with `install` (the lockfile frozen), then compare the locked
/// graph with what the package manager lists.
fn node_slice(fixture: &str, program: &str, install: &[&str]) {
    if !have(program, &["--version"]) {
        return;
    }
    let f = Fixture::copy(
        fixture,
        &repo("extensions/languages/javascript/tests/fixtures/dependencies").join(fixture),
    );
    run(program, install, &f.root);
    let before = files(&f.root);
    let mut ide = f.open();
    let project = project(&ide, &f.root, "");
    let locked = read(&mut ide, &project);
    assert_eq!(locked.graph.facts, Facts::Locked);
    assert_eq!(resolve(&mut ide, &project, 180), ResolveState::Done);
    let resolved = ide.dependency_graph(&project).unwrap();
    assert_eq!(resolved.graph.facts, Facts::Resolved);
    assert_eq!(
        shape(&locked),
        shape(&resolved),
        "{fixture}: {:?}",
        resolved.graph.notes
    );
    assert!(
        shape(&resolved)
            .1
            .contains("shop@1.0.0 -> is-odd@3.0.1 Dev")
    );
    assert_eq!(files(&f.root), before, "listing changed no file");
}

#[test]
#[ignore = "needs npm and the registry"]
fn npm_ls_lists_what_the_lockfile_pins() {
    node_slice(
        "npm",
        "npm",
        &["ci", "--ignore-scripts", "--no-audit", "--no-fund"],
    );
}

#[test]
#[ignore = "needs pnpm and the registry"]
fn pnpm_list_lists_what_the_lockfile_pins() {
    node_slice(
        "pnpm",
        "pnpm",
        &["install", "--frozen-lockfile", "--ignore-scripts"],
    );
}

#[test]
#[ignore = "needs Yarn 1 and the registry"]
fn yarn_list_lists_what_the_lockfile_pins() {
    node_slice(
        "yarn",
        "yarn",
        &[
            "install",
            "--frozen-lockfile",
            "--ignore-scripts",
            "--no-progress",
        ],
    );
}

/// Install the locked packages into the project's `.venv` with `install`,
/// then compare what the interpreter has installed with the locked graph:
/// every installed package and edge is locked (the lock may hold more,
/// for other Python versions and extras).
fn python_slice(fixture: &str, program: &str, install: &[&str], env: &[(&str, &str)]) {
    if !have(program, &["--version"]) {
        return;
    }
    let f = Fixture::copy(
        fixture,
        &repo("extensions/languages/python/tests/fixtures/dependencies").join(fixture),
    );
    run_with(program, install, &f.root, env);
    let before = files(&f.root);
    let mut ide = f.open();
    let project = project(&ide, &f.root, "");
    let locked = read(&mut ide, &project);
    assert_eq!(locked.graph.facts, Facts::Locked);
    assert_eq!(resolve(&mut ide, &project, 120), ResolveState::Done);
    let resolved = ide.dependency_graph(&project).unwrap();
    assert_eq!(resolved.graph.facts, Facts::Resolved);
    let (locked_packages, locked_edges) = shape(&locked);
    let (packages, edges) = shape(&resolved);
    assert!(
        packages.is_subset(&locked_packages),
        "{packages:?} not in {locked_packages:?}"
    );
    assert!(
        edges.is_subset(&locked_edges),
        "{edges:?} not in {locked_edges:?}"
    );
    for edge in [
        "shop@1.0.0 -> attrs@26.1.0 Normal",
        "shop@1.0.0 -> python-dateutil@2.9.0.post0 Normal",
        "python-dateutil@2.9.0.post0 -> six@1.17.0 Normal",
    ] {
        assert!(edges.contains(edge), "{edge}: {edges:?}");
    }
    assert!(
        resolved.graph.missing.is_empty(),
        "{:?}",
        resolved.graph.missing
    );
    // The environment says where each package is installed, and its licence.
    let (archive, _, license) = files_of(&ide, &project, "attrs");
    assert!(!archive);
    assert_eq!(license.as_deref(), Some("MIT"));
    assert_eq!(files(&f.root), before, "listing changed no file");
}

#[test]
#[ignore = "needs uv and the package index"]
fn a_uv_environment_holds_what_uv_lock_pins() {
    python_slice("uv", "uv", &["sync", "--frozen"], &[]);
}

#[test]
#[ignore = "needs Poetry and the package index"]
fn a_poetry_environment_holds_what_poetry_lock_pins() {
    python_slice(
        "poetry",
        "poetry",
        &["install", "--no-root", "--no-interaction"],
        &[("POETRY_VIRTUALENVS_IN_PROJECT", "true")],
    );
}

/// What each of the project's own packages reaches, by `name@version`.
fn reach(view: &DependencyView) -> BTreeSet<String> {
    let g = &view.graph;
    let name = |i: usize| {
        let p = &g.packages[i];
        match &p.version {
            Some(v) => format!("{}@{v}", p.name),
            None => p.name.clone(),
        }
    };
    let mut out = BTreeSet::new();
    for root in &view.analysis.roots {
        let mut seen = BTreeSet::new();
        let mut stack = vec![*root];
        while let Some(i) = stack.pop() {
            for e in g.edges.iter().filter(|e| e.from == i) {
                if seen.insert(e.to) {
                    stack.push(e.to);
                }
            }
        }
        for i in seen {
            out.insert(format!("{} reaches {}", name(*root), name(i)));
        }
    }
    out
}

#[test]
#[ignore = "needs the .NET SDK and nuget.org"]
fn dotnet_list_reports_what_the_lockfiles_pin() {
    if !have("dotnet", &["--version"]) {
        return;
    }
    let f = Fixture::copy(
        "shop",
        &repo("extensions/languages/dotnet/tests/fixtures/dependencies/shop"),
    );
    run("dotnet", &["restore", "--locked-mode"], &f.root);
    let before = files(&f.root);
    let mut ide = f.open();
    let project = project(&ide, &f.root, "");
    let locked = read(&mut ide, &project);
    assert_eq!(
        locked.graph.facts,
        Facts::Locked,
        "{:?}",
        locked.graph.notes
    );
    assert_eq!(resolve(&mut ide, &project, 300), ResolveState::Done);
    let resolved = ide.dependency_graph(&project).unwrap();
    assert_eq!(resolved.graph.facts, Facts::Resolved);
    // dotnet list does not say which package brings a transitive one: the
    // graphs agree on what each project reaches.
    assert_eq!(shape(&locked).0, shape(&resolved).0);
    assert_eq!(reach(&locked), reach(&resolved));
    assert!(
        reach(&resolved)
            .contains("App reaches Microsoft.Extensions.DependencyInjection.Abstractions@8.0.0")
    );
    // The restore's package folder, outside the open folders.
    let (archive, inside, _) = files_of(&ide, &project, "Newtonsoft.Json");
    assert!(!archive && !inside);
    assert_eq!(files(&f.root), before, "listing changed no file");
}

/// Edges that are not [`Edge::indirect`], as [`shape`] names them.
///
/// [`Edge::indirect`]: ide_core::languages::dependencies::Edge::indirect
fn direct(view: &DependencyView) -> BTreeSet<String> {
    let g = &view.graph;
    let name = |i: usize| {
        let p = &g.packages[i];
        format!("{}@{}", p.name, p.version.as_deref().unwrap_or("?"))
    };
    g.edges
        .iter()
        .filter(|e| !e.indirect)
        .map(|e| format!("{} -> {} {:?}", name(e.from), name(e.to), e.kind))
        .collect()
}

fn jvm_slice(
    fixture: &str,
    program: &str,
) -> (
    std::sync::Arc<DependencyView>,
    std::sync::Arc<DependencyView>,
) {
    let f = Fixture::copy(
        fixture,
        &repo("extensions/languages/java/tests/fixtures/dependencies").join(fixture),
    );
    let before = files(&f.root);
    let mut ide = f.open();
    let project = project(&ide, &f.root, "");
    let declared = read(&mut ide, &project);
    assert_eq!(
        resolve(&mut ide, &project, 600),
        ResolveState::Done,
        "{program}"
    );
    let resolved = ide.dependency_graph(&project).unwrap();
    assert_eq!(resolved.graph.facts, Facts::Resolved);
    assert!(
        resolved.graph.missing.is_empty(),
        "{:?}",
        resolved.graph.missing
    );
    // Every edge the build files state directly is one the tool resolved.
    let resolved_edges = direct(&resolved);
    for edge in direct(&declared) {
        assert!(
            resolved_edges.contains(&edge),
            "{edge} not in {resolved_edges:?}"
        );
    }
    if program == "mvn" {
        // The JAR Maven put in its local repository: an archive outside the
        // open folders, so inspecting it is refused with the reason.
        let (archive, inside, _) = files_of(&ide, &project, "commons-lang3");
        assert!(archive && !inside);
        let i = resolved
            .graph
            .packages
            .iter()
            .position(|p| p.name == "commons-lang3")
            .unwrap();
        let why = ide.inspect_dependency(&project, i).unwrap_err();
        assert!(why.contains("outside the open folders"), "{why}");
    }
    assert_eq!(files(&f.root), before, "resolving changed no file");
    (declared, resolved)
}

#[test]
#[ignore = "needs Maven and Maven Central"]
fn maven_resolves_what_the_poms_declare() {
    if !have("mvn", &["--version"]) {
        return;
    }
    let (declared, resolved) = jvm_slice("maven", "mvn");
    assert_eq!(declared.graph.facts, Facts::Declared);
    // Mediation: the library's commons-text gets the app's commons-lang3.
    assert!(
        direct(&resolved).contains("commons-text@1.12.0 -> commons-lang3@3.17.0 Normal"),
        "{:?}",
        direct(&resolved)
    );
}

#[test]
#[ignore = "needs Gradle and Maven Central"]
fn gradle_resolves_what_its_lockfiles_pin() {
    if !have("gradle", &["--version"]) {
        return;
    }
    let (locked, resolved) = jvm_slice("gradle", "gradle");
    assert_eq!(locked.graph.facts, Facts::Locked);
    let (locked_packages, _) = shape(&locked);
    let (packages, _) = shape(&resolved);
    assert_eq!(packages, locked_packages);
}

fn native_slice(
    fixture: &str,
) -> (
    std::sync::Arc<DependencyView>,
    std::sync::Arc<DependencyView>,
) {
    let f = Fixture::copy(
        fixture,
        &repo("extensions/languages/cpp/tests/fixtures/dependencies").join(fixture),
    );
    let before = files(&f.root);
    let mut ide = f.open();
    let project = project(&ide, &f.root, "");
    let declared = read(&mut ide, &project);
    assert_eq!(resolve(&mut ide, &project, 600), ResolveState::Done);
    let resolved = ide.dependency_graph(&project).unwrap();
    assert_eq!(resolved.graph.facts, Facts::Resolved);
    assert!(
        resolved.graph.missing.is_empty(),
        "{:?}",
        resolved.graph.missing
    );
    assert_eq!(files(&f.root), before, "resolving changed no file");
    (declared, resolved)
}

/// `name` of each package the project itself depends on, with the kind.
fn own(view: &DependencyView, optional: bool) -> BTreeSet<String> {
    let g = &view.graph;
    g.edges
        .iter()
        .filter(|e| g.packages[e.from].origin == ide_core::dependencies::Origin::Member)
        .filter(|e| {
            !e.indirect && (optional || e.kind != ide_core::dependencies::DependencyKind::Optional)
        })
        .map(|e| format!("{} {:?}", g.packages[e.to].name, e.kind))
        .collect()
}

#[test]
#[ignore = "needs Conan 2 with a default profile and Conan Center"]
fn conan_graph_info_resolves_what_conan_lock_pins() {
    if !have("conan", &["profile", "path", "default"]) {
        return;
    }
    let (locked, resolved) = native_slice("conan");
    assert_eq!(locked.graph.facts, Facts::Locked);
    let resolved_edges = direct(&resolved);
    for edge in direct(&locked) {
        assert!(
            resolved_edges.contains(&edge),
            "{edge} not in {resolved_edges:?}"
        );
    }
    let (locked_packages, _) = shape(&locked);
    let (packages, _) = shape(&resolved);
    assert_eq!(packages, locked_packages);
    // The edge the lockfile cannot record, from Conan's graph.
    assert!(
        direct(&resolved).contains("spdlog@1.14.1 -> fmt@10.2.1 Normal"),
        "{:?}",
        direct(&resolved)
    );
}

#[test]
#[ignore = "needs vcpkg (VCPKG_ROOT) and its registry"]
fn vcpkg_depend_info_resolves_what_vcpkg_json_declares() {
    if !have("vcpkg", &["version"]) {
        return;
    }
    let (declared, resolved) = native_slice("vcpkg");
    assert_eq!(declared.graph.facts, Facts::Declared);
    // The feature is not asked for, so its gtest is not resolved.
    assert_eq!(own(&resolved, true), own(&declared, false));
    assert!(
        reach(&resolved).iter().any(|p| p.contains(" reaches fmt@")),
        "{:?}",
        reach(&resolved)
    );
}
