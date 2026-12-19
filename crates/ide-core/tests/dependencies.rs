//! Phase 3 028: dependency graphs against two synthetic dependencies
//! providers, so nothing depends on one ecosystem.
//!
//! `depa` reads a JSON manifest (`deps.json`) and lockfile
//! (`deps.lock.json`, with each package's dependencies), places
//! requirements and lockfile entries by key path, and resolves through a
//! tool that writes its graph to a file. `depb` reads a line manifest
//! (`deps.txt`, `name requirement` per line), places requirements by byte
//! range, has no lockfile, and resolves through a tool that prints its
//! graph. Covered: lazy reads that run nothing, facts labelled declared,
//! locked and resolved, duplicates, cycles, depth and paths, navigation
//! between manifest and lockfile both ways, re-reads on file changes,
//! stale marking, trust and cancellation of resolutions, refused and
//! invalid graphs, and the commands.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::dependencies::{
    DependencyKind, Facts, Origin, PackageInfo, PackageInspection, ReadState, ResolveState,
};
use ide_core::languages::LanguageId;
use ide_core::languages::dependencies::{
    DependencyFile, DependencyGraph, DependencySource, FileRole, GraphBuilder, Location,
    ResolveCommand, ResolvedOutput,
};
use ide_core::languages::provider::{
    CancelToken, Invocation, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId,
    ProviderRole, WorkspaceSnapshot,
};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions, ProjectsState};

fn built(package: &str, bin: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", package, "--bin", bin])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

#[derive(Debug)]
struct Deps {
    id: ProviderId,
    lang: &'static str,
    proc: PathBuf,
}

impl Deps {
    fn json(
        &self,
        b: &mut GraphBuilder,
        files: &[DependencySource<'_>],
    ) -> Result<(), ProviderError> {
        let manifest = files
            .iter()
            .find(|f| f.path == "deps.json")
            .ok_or_else(|| ProviderError::Invalid("no deps.json".into()))?;
        let m: serde_json::Value = serde_json::from_str(manifest.text)
            .map_err(|e| ProviderError::Invalid(format!("deps.json: {e}")))?;
        let name = m["name"].as_str().unwrap_or("app");
        let app = b
            .package(name, name, m["version"].as_str(), Origin::Member)
            .unwrap();
        b.locate(app, Location::key("deps.json", &["name"]));
        let lock = files.iter().find(|f| f.path == "deps.lock.json");
        let locked: Option<serde_json::Value> = match lock {
            Some(l) => Some(
                serde_json::from_str(l.text)
                    .map_err(|e| ProviderError::Invalid(format!("deps.lock.json: {e}")))?,
            ),
            None => None,
        };
        if let Some(lock) = &locked {
            b.facts(Facts::Locked);
            let packages = lock["packages"].as_object().cloned().unwrap_or_default();
            // `name@version` keys; each lists `name@version` dependencies.
            for (key, p) in &packages {
                let (n, v) = key.split_once('@').unwrap_or((key, ""));
                let i = b.package(key, n, Some(v), Origin::Registry(None)).unwrap();
                b.locate(i, Location::key("deps.lock.json", &["packages", key]));
                let _ = p;
            }
            for (key, p) in &packages {
                let from = b.get(key).unwrap();
                for dep in p["dependencies"].as_array().cloned().unwrap_or_default() {
                    let dep = dep.as_str().unwrap_or_default();
                    match b.get(dep) {
                        Some(to) => b.edge(from, to, DependencyKind::Normal, None, None),
                        None => b.missing(
                            from,
                            dep,
                            None,
                            DependencyKind::Normal,
                            "not in the lockfile",
                            None,
                        ),
                    }
                }
            }
        }
        for (table, kind) in [
            ("dependencies", DependencyKind::Normal),
            ("devDependencies", DependencyKind::Dev),
        ] {
            for (dep, req) in m[table].as_object().cloned().unwrap_or_default() {
                let req = req.as_str().unwrap_or("*");
                let location = Location::key("deps.json", &[table, &dep]);
                let pinned = locked
                    .as_ref()
                    .and_then(|l| l["direct"][&dep].as_str().map(|v| format!("{dep}@{v}")));
                match pinned.as_deref().and_then(|k| b.get(k)) {
                    Some(to) => b.edge(app, to, kind, Some(req), Some(location)),
                    None if locked.is_some() => b.missing(
                        app,
                        &dep,
                        Some(req),
                        kind,
                        "not in the lockfile",
                        Some(location),
                    ),
                    None => {
                        let to = b
                            .package(&format!("{dep} {req}"), &dep, None, Origin::Unknown)
                            .unwrap();
                        b.edge(app, to, kind, Some(req), Some(location));
                    }
                }
            }
        }
        Ok(())
    }

    fn lines(
        &self,
        b: &mut GraphBuilder,
        files: &[DependencySource<'_>],
    ) -> Result<(), ProviderError> {
        let manifest = files
            .iter()
            .find(|f| f.path == "deps.txt")
            .ok_or_else(|| ProviderError::Invalid("no deps.txt".into()))?;
        let app = b.package("tools", "tools", None, Origin::Member).unwrap();
        let mut at = 0;
        for line in manifest.text.split_inclusive('\n') {
            let body = line.trim_end();
            if let Some((name, req)) = body.split_once(' ') {
                let to = b.package(name, name, None, Origin::Unknown).unwrap();
                b.edge(
                    app,
                    to,
                    DependencyKind::Normal,
                    Some(req),
                    Some(Location::bytes("deps.txt", at..at + name.len())),
                );
            }
            at += line.len();
        }
        Ok(())
    }
}

impl LanguageProvider for Deps {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Dependencies]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        let marker = format!("{}.proj", self.lang);
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == marker)
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new(self.lang),
                model: Default::default(),
                toolchain: None,
                targets: Vec::new(),
            })
            .collect())
    }
    fn dependency_files(
        &self,
        _: &ProjectDescriptor,
        snapshot: &WorkspaceSnapshot,
    ) -> Vec<DependencyFile> {
        let wanted: &[(&str, FileRole)] = if self.lang == "depa" {
            &[
                ("deps.json", FileRole::Manifest),
                ("deps.lock.json", FileRole::Lockfile),
            ]
        } else {
            &[("deps.txt", FileRole::Manifest)]
        };
        snapshot
            .files()
            .filter_map(|e| {
                wanted
                    .iter()
                    .find(|(n, _)| e.path == *n)
                    .map(|(_, role)| DependencyFile {
                        path: e.path.clone(),
                        role: *role,
                    })
            })
            .collect()
    }
    fn read_dependencies(
        &self,
        _: &ProjectDescriptor,
        files: &[DependencySource<'_>],
    ) -> Result<DependencyGraph, ProviderError> {
        let mut b = GraphBuilder::new(Facts::Declared);
        if self.lang == "depa" {
            self.json(&mut b, files)?;
        } else {
            self.lines(&mut b, files)?;
        }
        let mut graph = b.finish();
        // `.broken` asks for an invalid graph (an edge to nowhere).
        if files.iter().any(|f| f.text.contains("\"broken\"")) {
            graph.edges[0].to = 999;
        }
        Ok(graph)
    }
    fn resolve_dependencies(
        &self,
        project: &ProjectDescriptor,
        folder: &Path,
    ) -> Result<ResolveCommand, ProviderError> {
        let sleep = fs::read_to_string(project.root.join(".sleep")).unwrap_or_default();
        let mut args = vec!["script".to_owned(), format!("sleep:{}", sleep.trim())];
        let output_file = if self.lang == "depa" {
            args.push(format!(
                "copy:{}=>{}",
                project.root.join(".resolved.json").display(),
                folder.join("graph.json").display()
            ));
            Some("graph.json".to_owned())
        } else {
            for line in fs::read_to_string(project.root.join(".resolved.txt"))
                .unwrap_or_default()
                .lines()
            {
                args.push(format!("out:{line}"));
            }
            None
        };
        Ok(ResolveCommand {
            invocation: Invocation {
                program: self.proc.clone(),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            output_file,
            requires: format!("the {} tool", self.lang),
        })
    }
    fn read_resolved(
        &self,
        _: &ProjectDescriptor,
        output: &ResolvedOutput<'_>,
    ) -> Result<DependencyGraph, ProviderError> {
        let mut b = GraphBuilder::new(Facts::Resolved);
        let root = b
            .package(
                "root",
                if self.lang == "depa" { "app" } else { "tools" },
                None,
                Origin::Member,
            )
            .unwrap();
        // `name version` per line (depa: a JSON array of such strings).
        let lines: Vec<String> = if self.lang == "depa" {
            serde_json::from_str::<Vec<String>>(output.text)
                .map_err(|e| ProviderError::Invalid(format!("the graph: {e}")))?
        } else {
            output.text.lines().map(str::to_owned).collect()
        };
        // An optional third word says where the package's files are.
        for line in lines {
            let mut words = line.split(' ');
            let n = words.next().unwrap_or("");
            let v = words.next().unwrap_or("");
            let p = b
                .package(&format!("{n}@{v}"), n, Some(v), Origin::Registry(None))
                .unwrap();
            b.info(
                p,
                PackageInfo {
                    license: Some("MIT".into()),
                    files: words.next().map(str::to_owned),
                    ..PackageInfo::default()
                },
            );
            b.edge(root, p, DependencyKind::Normal, None, None);
        }
        Ok(b.finish())
    }
}

fn manifest(lang: &str) -> String {
    format!(
        "manifest_version = 2\nid = \"test.{lang}\"\nname = \"{lang}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
         [[contributes.languages]]\nid = \"{lang}\"\nname = \"{lang}\"\nextensions = [\"{lang}x\"]\n\
         providers = {{ project = \"test.{lang}/p\", dependencies = \"test.{lang}/p\" }}\n"
    )
}

const APP: &str = "test.depa/p#app";
const TOOLS: &str = "test.depb/p#tools";

const DEPS_JSON: &str = r#"{
  "name": "app",
  "version": "0.1.0",
  "dependencies": {
    "left": "^1",
    "right": "^2"
  },
  "devDependencies": {
    "gone": "^9"
  }
}
"#;

/// app -> left@1.2.0 -> shared@1.0.0; app -> right@2.0.0 -> shared@2.0.0;
/// loop@1 <-> knot@1 (a cycle nothing reaches); left also needs `ghost`.
const DEPS_LOCK: &str = r#"{
  "direct": { "left": "1.2.0", "right": "2.0.0" },
  "packages": {
    "left@1.2.0": { "dependencies": ["shared@1.0.0", "ghost@1"] },
    "right@2.0.0": { "dependencies": ["shared@2.0.0"] },
    "shared@1.0.0": {},
    "shared@2.0.0": {},
    "loop@1": { "dependencies": ["knot@1"] },
    "knot@1": { "dependencies": ["loop@1"] }
  }
}
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

impl Fixture {
    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

fn fixture(trusted: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (path, text) in [
        ("app/depa.proj", ""),
        ("app/deps.json", DEPS_JSON),
        ("app/deps.lock.json", DEPS_LOCK),
        ("tools/depb.proj", ""),
        ("tools/deps.txt", "lint ^3\nfmt ~1\n"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let proc = built("ide-process", "ide-fake-proc");
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.extra_extensions = ["depa", "depb"].iter().map(|l| manifest(l)).collect();
    options.providers = ["depa", "depb"]
        .into_iter()
        .map(|lang| {
            Arc::new(Deps {
                id: ProviderId::parse(&format!("test.{lang}/p")).unwrap(),
                lang,
                proc: proc.clone(),
            }) as Arc<dyn LanguageProvider>
        })
        .collect();
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_)) && ide.dependency_projects().len() == 2
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn read(f: &mut Fixture, project: &str) {
    f.ide.request_dependencies(project).unwrap();
    let p = project.to_owned();
    wait(&mut f.ide, "the graph", |ide| {
        ide.dependency_projects()
            .iter()
            .any(|d| d.id == p && matches!(d.state, ReadState::Ready | ReadState::Failed(_)))
    });
}

fn state(f: &Fixture, project: &str) -> ide_core::dependencies::DependencyProject {
    f.ide
        .dependency_projects()
        .into_iter()
        .find(|p| p.id == project)
        .unwrap()
}

fn index(view: &ide_core::dependencies::DependencyView, id: &str) -> usize {
    view.graph.find(id).unwrap_or_else(|| panic!("no {id}"))
}

/// The open document at `path`.
fn doc_at(ide: &mut Ide, path: &Path) -> ide_core::documents::DocumentId {
    wait(ide, "the file to open", |ide| {
        ide.documents().any(|d| d.path == path)
    });
    ide.documents()
        .find(|d| d.path == path)
        .map(|d| d.id)
        .unwrap()
}

/// The char offset of the first `needle` in `text`.
fn at(text: &str, needle: &str) -> usize {
    text[..text.find(needle).unwrap()].chars().count()
}

#[test]
fn graphs_are_read_only_when_asked_and_say_what_their_facts_are() {
    let mut f = fixture(false);
    // Nothing is read on open.
    let projects = f.ide.dependency_projects();
    assert_eq!(
        projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        [APP, TOOLS]
    );
    assert!(
        projects
            .iter()
            .all(|p| p.state == ReadState::NotRead && p.facts.is_none())
    );
    assert!(f.ide.dependency_graph(APP).is_none());

    // Reading runs nothing, so it needs no trust.
    read(&mut f, APP);
    read(&mut f, TOOLS);
    let app = state(&f, APP);
    assert_eq!(
        (app.state.clone(), app.facts),
        (ReadState::Ready, Some(Facts::Locked)),
        "{app:?}"
    );
    let tools = state(&f, TOOLS);
    assert_eq!(tools.facts, Some(Facts::Declared));

    let view = f.ide.dependency_graph(APP).unwrap();
    let g = &view.graph;
    let left = index(&view, "left@1.2.0");
    let shared1 = index(&view, "shared@1.0.0");
    assert_eq!(view.analysis.roots, [index(&view, "app")]);
    assert_eq!(view.analysis.depth[left], Some(1));
    assert_eq!(view.analysis.depth[shared1], Some(2));
    assert_eq!(
        view.analysis.depth[index(&view, "loop@1")],
        None,
        "nothing reaches it"
    );
    // Requested and resolved versions side by side.
    let edge = g.edges.iter().find(|e| e.to == left).unwrap();
    assert_eq!(edge.requested.as_deref(), Some("^1"));
    assert_eq!(g.packages[left].version.as_deref(), Some("1.2.0"));
    // Duplicates and cycles.
    assert_eq!(view.analysis.duplicates.len(), 1);
    assert_eq!(view.analysis.duplicates[0].name, "shared");
    assert_eq!(view.analysis.cycles.len(), 1);
    assert_eq!(view.analysis.cycles[0].len(), 2);
    // What could not be matched stays visible, with the reason.
    let mut missing: Vec<(&str, &str)> = g
        .missing
        .iter()
        .map(|m| (m.name.as_str(), m.reason.as_str()))
        .collect();
    missing.sort();
    assert_eq!(
        missing,
        [
            ("ghost@1", "not in the lockfile"),
            ("gone", "not in the lockfile")
        ]
    );
    // Why `shared@2.0.0` is here.
    let shared2 = index(&view, "shared@2.0.0");
    let paths = f.ide.dependency_paths(APP, shared2);
    assert_eq!(
        paths,
        [vec![
            index(&view, "app"),
            index(&view, "right@2.0.0"),
            shared2
        ]]
    );
    // The completion hook: versions in the graph.
    assert_eq!(f.ide.dependency_versions(APP, "shared"), ["1.0.0", "2.0.0"]);
    assert!(
        f.ide.dependency_versions(APP, "app").is_empty(),
        "members are not offered"
    );

    // The second registrant: declared requirements, no versions.
    let tools = f.ide.dependency_graph(TOOLS).unwrap();
    let lint = index(&tools, "lint");
    assert_eq!(tools.graph.packages[lint].version, None);
    assert_eq!(tools.graph.edges[0].requested.as_deref(), Some("^3"));
}

#[test]
fn manifests_and_lockfiles_navigate_to_each_other() {
    let mut f = fixture(false);
    read(&mut f, APP);
    read(&mut f, TOOLS);
    let manifest_path = f.root.join("app/deps.json");
    let lock_path = f.root.join("app/deps.lock.json");

    // From the requirement in the manifest to its lockfile entry.
    let hit = f
        .ide
        .dependency_at_path(&manifest_path, at(DEPS_JSON, "\"left\"") + 2)
        .unwrap();
    let view = f.ide.dependency_graph(APP).unwrap();
    assert_eq!(view.graph.packages[hit.package].id, "left@1.2.0");
    assert!(hit.edge.is_some());
    let doc = f.ide.open_file(&manifest_path).unwrap();
    let spots = f
        .ide
        .dependency_counterparts(doc, at(DEPS_JSON, "\"left\"") + 2);
    assert_eq!(spots.len(), 1, "{spots:?}");
    assert_eq!(spots[0].path, lock_path);
    assert_eq!(spots[0].role, FileRole::Lockfile);
    let entry = at(DEPS_LOCK, "\"left@1.2.0\"");
    assert_eq!(spots[0].chars.start, entry);

    // Go to Definition does the same.
    f.ide
        .set_selection(doc, Selection::caret(at(DEPS_JSON, "\"right\"") + 1));
    f.ide.goto_definition(doc).unwrap();
    let lock_doc = doc_at(&mut f.ide, &lock_path);
    let head = f.ide.document(lock_doc).unwrap().selection.head;
    assert_eq!(head, at(DEPS_LOCK, "\"right@2.0.0\""));

    // And back: from the lockfile entry to the requirement.
    let back = f.ide.dependency_counterparts(lock_doc, head + 1);
    assert_eq!(back.len(), 1, "{back:?}");
    assert_eq!(back[0].path, manifest_path);
    assert_eq!(back[0].chars.start, at(DEPS_JSON, "\"right\""));

    // A package the lockfile pins but no manifest asks for: nothing to go to.
    let shared = f
        .ide
        .dependency_counterparts(lock_doc, at(DEPS_LOCK, "\"shared@1.0.0\": {}") + 1);
    assert!(shared.is_empty(), "{shared:?}");

    // Byte ranges of the line manifest.
    let txt = f.root.join("tools/deps.txt");
    let hit = f.ide.dependency_at_path(&txt, 9).unwrap();
    let tools = f.ide.dependency_graph(TOOLS).unwrap();
    assert_eq!(tools.graph.packages[hit.package].name, "fmt");
    assert_eq!(hit.spot.chars, 8..11);
    assert!(
        f.ide.dependency_at_path(&txt, 5).is_none(),
        "the requirement text is not the name"
    );
}

#[test]
fn file_changes_read_again_and_edits_mark_stale() {
    let mut f = fixture(false);
    read(&mut f, APP);
    assert!(!state(&f, APP).stale);
    // On disk: read again.
    f.write("app/deps.lock.json", &DEPS_LOCK.replace("1.2.0", "1.3.0"));
    wait(&mut f.ide, "the new graph", |ide| {
        ide.dependency_graph(APP)
            .is_some_and(|v| v.graph.find("left@1.3.0").is_some())
    });
    assert!(!state(&f, APP).stale);
    // In the editor: stale until saved.
    let doc = f.ide.open_file(&f.root.join("app/deps.json")).unwrap();
    f.ide.edit(doc, EditCommand::Insert(" ".into()));
    assert!(state(&f, APP).stale);
    // A project never asked for stays unread.
    f.write("tools/deps.txt", "lint ^4\n");
    for _ in 0..20 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(10));
    }
    assert_eq!(state(&f, TOOLS).state, ReadState::NotRead);
}

#[test]
fn invalid_and_refused_graphs_fail_with_a_reason() {
    let mut f = fixture(false);
    f.write("app/deps.lock.json", "{ not json");
    read(&mut f, APP);
    match state(&f, APP).state {
        ReadState::Failed(reason) => assert!(reason.contains("deps.lock.json"), "{reason}"),
        other => panic!("{other:?}"),
    }
    // A graph whose edge names no package is refused, not shown.
    f.write(
        "app/deps.lock.json",
        &DEPS_LOCK.replace("\"direct\"", "\"broken\": 1, \"direct\""),
    );
    wait(&mut f.ide, "the check", |ide| {
        ide.dependency_projects()
            .iter()
            .any(|p| p.id == APP && matches!(&p.state, ReadState::Failed(r) if r.contains("edge")))
    });
    assert!(f.ide.dependency_graph(APP).is_none());
}

#[test]
fn resolving_needs_trust_runs_the_tool_and_goes_stale_without_rerunning() {
    let mut f = fixture(false);
    let refused = f.ide.resolve_dependencies(APP).unwrap_err();
    assert!(refused.contains("trust"), "{refused}");
    assert!(f.ide.execute_command("dependencies.resolve", None).is_err());

    let mut f = fixture(true);
    read(&mut f, APP);
    f.write("app/.resolved.json", r#"["left 1.4.0", "shared 1.0.0"]"#);
    f.write("tools/.resolved.txt", "lint 3.1.0\nfmt 1.0.2\n");
    f.ide.execute_command("dependencies.resolve", None).unwrap();
    wait(&mut f.ide, "resolutions", |ide| {
        ide.dependency_projects()
            .iter()
            .all(|p| !matches!(p.resolve, ResolveState::Running | ResolveState::None))
    });
    for project in [APP, TOOLS] {
        let s = state(&f, project);
        assert_eq!(
            (s.resolve.clone(), s.facts),
            (ResolveState::Done, Some(Facts::Resolved)),
            "{s:?}"
        );
    }
    let resolved = f.ide.dependency_graph(APP).unwrap();
    assert_eq!(
        resolved
            .graph
            .find("left@1.4.0")
            .map(|i| resolved.graph.packages[i].version.clone()),
        Some(Some("1.4.0".into()))
    );
    // The read graph is still there, labelled.
    assert_eq!(
        f.ide.declared_dependency_graph(APP).unwrap().graph.facts,
        Facts::Locked
    );
    let lint = f.ide.dependency_graph(TOOLS).unwrap();
    assert!(lint.graph.find("lint@3.1.0").is_some());

    // A file change marks the resolution stale; the tool does not run again.
    f.write("app/deps.json", &DEPS_JSON.replace("^2", "^3"));
    wait(&mut f.ide, "stale", |ide| {
        ide.dependency_projects()
            .iter()
            .any(|p| p.id == APP && p.stale)
    });
    assert_eq!(state(&f, APP).resolve, ResolveState::Done);
    assert_eq!(
        f.ide.dependency_graph(APP).unwrap().graph.facts,
        Facts::Resolved
    );

    // Forgetting it shows the read graph again.
    f.ide.clear_resolved_dependencies(APP);
    assert_eq!(state(&f, APP).facts, Some(Facts::Locked));
}

#[test]
fn a_resolution_can_be_cancelled_and_a_failed_one_says_what_it_needs() {
    let mut f = fixture(true);
    f.write("app/.sleep", "20000");
    f.ide.resolve_dependencies(APP).unwrap();
    assert_eq!(state(&f, APP).resolve, ResolveState::Running);
    std::thread::sleep(Duration::from_millis(100));
    f.ide.execute_command("dependencies.cancel", None).unwrap();
    wait(&mut f.ide, "the cancel", |ide| {
        ide.dependency_projects()
            .iter()
            .any(|p| p.id == APP && p.resolve == ResolveState::Cancelled)
    });
    assert!(f.ide.dependency_graph(APP).is_none(), "nothing was read");

    // No output file: the failure names what resolving needs.
    fs::remove_file(f.root.join("app/.sleep")).unwrap();
    f.ide.resolve_dependencies(APP).unwrap();
    wait(&mut f.ide, "the failure", |ide| {
        ide.dependency_projects()
            .iter()
            .any(|p| p.id == APP && matches!(p.resolve, ResolveState::Failed(_)))
    });
    match state(&f, APP).resolve {
        ResolveState::Failed(reason) => assert!(reason.contains("the depa tool"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_commands_read_every_project() {
    let mut f = fixture(false);
    f.ide.execute_command("dependencies.refresh", None).unwrap();
    wait(&mut f.ide, "both graphs", |ide| {
        ide.dependency_projects()
            .iter()
            .all(|p| p.state == ReadState::Ready)
    });
    assert!(
        f.ide.execute_command("dependencies.cancel", None).is_err(),
        "nothing runs"
    );
    let doc = f.ide.open_file(&f.root.join("app/deps.json")).unwrap();
    f.ide
        .set_selection(doc, Selection::caret(at(DEPS_JSON, "\"left\"") + 1));
    f.ide
        .execute_command("dependencies.goToCounterpart", Some(doc))
        .unwrap();
    let lock = doc_at(&mut f.ide, &f.root.join("app/deps.lock.json"));
    assert_eq!(
        f.ide.document(lock).unwrap().selection.head,
        at(DEPS_LOCK, "\"left@1.2.0\"")
    );
}

#[test]
fn package_details_say_where_the_files_are_and_inspect_them() {
    let mut f = fixture(true);
    let outside = tempfile::tempdir().unwrap();
    let far = outside.path().join("far.jar");
    let jar = {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        w.start_file("a.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"a").unwrap();
        w.finish().unwrap().into_inner()
    };
    fs::write(&far, &jar).unwrap();
    f.write("tools/vendor/near.jar", "");
    fs::write(f.root.join("tools/vendor/near.jar"), &jar).unwrap();
    f.write("tools/vendor/dir/x.txt", "x");
    f.write(
        "tools/.resolved.txt",
        &format!(
            "near 1.0 vendor/near.jar\ndir 1.0 vendor/dir\ngone 1.0 vendor/none\nfar 1.0 {}\nbare 1.0\n",
            far.display()
        ),
    );
    read(&mut f, TOOLS);
    f.ide.resolve_dependencies(TOOLS).unwrap();
    wait(&mut f.ide, "the resolution", |ide| {
        ide.dependency_projects()
            .iter()
            .any(|p| p.id == TOOLS && p.resolve == ResolveState::Done)
    });
    let view = f.ide.dependency_graph(TOOLS).unwrap();
    let details =
        |f: &Fixture, id: &str| f.ide.dependency_package(TOOLS, index(&view, id)).unwrap();
    let near = details(&f, "near@1.0");
    assert_eq!(near.info.license.as_deref(), Some("MIT"));
    let files = near.files.unwrap();
    assert_eq!(
        (files.path.clone(), files.archive, files.inside),
        (f.root.join("tools/vendor/near.jar"), true, true)
    );
    // Files that are not there, or not said, are not offered.
    assert_eq!(details(&f, "gone@1.0").files, None);
    assert_eq!(details(&f, "bare@1.0").files, None);

    // An archive in the open folders goes to the artifact inspectors; a
    // folder is handed to the frontend; a cache outside is refused.
    let near = index(&view, "near@1.0");
    assert!(matches!(
        f.ide.inspect_dependency(TOOLS, near),
        Ok(PackageInspection::Artifact(_))
    ));
    assert_eq!(
        f.ide.inspect_dependency(TOOLS, index(&view, "dir@1.0")),
        Ok(PackageInspection::Folder(f.root.join("tools/vendor/dir")))
    );
    let far_err = f
        .ide
        .inspect_dependency(TOOLS, index(&view, "far@1.0"))
        .unwrap_err();
    assert!(far_err.contains("outside the open folders"), "{far_err}");
    let gone_err = f
        .ide
        .inspect_dependency(TOOLS, index(&view, "gone@1.0"))
        .unwrap_err();
    assert!(gone_err.contains("not on this machine"), "{gone_err}");
}

#[test]
fn package_documentation_shows_what_the_graph_knows_and_a_local_readme_safely() {
    let mut f = fixture(true);
    f.write(
        "tools/vendor/dir/README.md",
        "# Dir\n\nUse it.\n\n<script>alert(1)</script>\n",
    );
    f.write("tools/.resolved.txt", "dir 1.0 vendor/dir\nbare 1.0\n");
    read(&mut f, TOOLS);
    f.ide.resolve_dependencies(TOOLS).unwrap();
    wait(&mut f.ide, "the resolution", |ide| {
        ide.dependency_projects()
            .iter()
            .any(|p| p.id == TOOLS && p.resolve == ResolveState::Done)
    });
    let view = f.ide.dependency_graph(TOOLS).unwrap();
    let page = f
        .ide
        .dependency_documentation(TOOLS, index(&view, "dir@1.0"))
        .unwrap();
    assert_eq!(page.title, "dir 1.0");
    assert!(page.html.contains("MIT"), "{}", page.html);
    assert!(
        page.html.contains("Use it."),
        "the README is shown: {}",
        page.html
    );
    assert!(!page.html.contains("<script"), "{}", page.html);
    let bare = f
        .ide
        .dependency_documentation(TOOLS, index(&view, "bare@1.0"))
        .unwrap();
    assert!(!bare.html.contains("Use it."));
    assert!(f.ide.dependency_documentation(TOOLS, 10_000).is_err());
}

/// 036: the AI context of a project's manifests, lockfiles and graph is
/// what the provider read, bounded, with paths shared only where allowed.
#[test]
fn dependency_context_carries_the_graph_files_and_findings() {
    use ide_core::ai::host::{AiHost, ContextRequest, HostError};
    let mut f = fixture(false);
    let request = ContextRequest::Dependencies {
        project: APP.into(),
    };
    assert!(matches!(
        f.ide.ai_context(&request),
        Err(HostError::Unavailable(m)) if m.contains("not been read")
    ));
    assert!(matches!(
        f.ide.ai_context(&ContextRequest::Dependencies { project: "nope".into() }),
        Err(HostError::Unavailable(m)) if m.contains("no project")
    ));
    read(&mut f, APP);
    let item = f.ide.ai_context(&request).unwrap();
    let text = &item.text;
    assert!(
        text.starts_with(&format!("dependencies of {APP} (depa, app): ")),
        "{text}"
    );
    assert!(text.contains("as locked"), "{text}");
    assert!(text.contains("app/deps.json (manifest)"), "{text}");
    assert!(text.contains("app/deps.lock.json (lockfile)"), "{text}");
    assert!(text.contains("left 1.2.0 ["), "{text}");
    assert!(text.contains("depth 1]"), "{text}");
    assert!(text.contains("requested as normal ^1"), "{text}");
    assert!(text.contains("loop 1") || text.contains("loop@1"), "{text}");
    assert!(text.contains("unreached"), "{text}");
    assert!(text.contains("not matched to a package:\n"), "{text}");
    assert!(text.contains("not in the lockfile"), "{text}");
    assert!(
        text.contains("in more than one version:\n  shared: 1.0.0, 2.0.0"),
        "{text}"
    );
    assert!(text.contains("cycles:\n"), "{text}");
    // The same graph gives the same revision; a change gives a new one.
    assert_eq!(f.ide.ai_context(&request).unwrap().revision, item.revision);

    // Paths are relative to the open folder, never absolute.
    assert!(!text.contains(f.root.to_str().unwrap()), "{text}");
}
