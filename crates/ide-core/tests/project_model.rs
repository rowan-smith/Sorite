//! P4-007: the logical project model through the session, against a
//! synthetic provider whose `*.mproj` files describe source sets,
//! references, groups and exclusions as JSON. Covered: the model is built
//! from provider contributions only, a file in two projects lists both and
//! routes by the explicit active context, consumers (tasks, debug
//! defaults, the AI project graph, search scopes) read the shared model,
//! generations advance on changes with stale queries refused, project
//! settings are layered and validated, and nothing runs while the folder
//! is restricted.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::wire::Invalidation;
use ide_core::languages::LanguageId;
use ide_core::languages::project_model::{
    EvaluatedModel, Evaluation, EvaluationOutput, EvaluationStep, FactOrigin, GroupKind,
    ProjectFacts, ProjectGroup, ReferenceKind, SourceSet, SourceSetKind,
};
use ide_core::languages::provider::{
    CancelToken, Invocation, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId,
    ProviderRole, RootMarker, WorkspaceSnapshot,
};
use ide_core::project_model::{EdgeKind, EvaluationStatus, Freshness, SettingLayer};
use ide_core::{Ide, IdeOptions, ProjectsState};

#[derive(Debug)]
struct Model {
    id: ProviderId,
    /// Evaluation steps asked for (the sentinel: zero while restricted).
    steps: Arc<AtomicUsize>,
}

impl LanguageProvider for Model {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn manifest_files(&self) -> &[RootMarker] {
        &[RootMarker::Suffix(".mproj")]
    }
    fn evaluation_consent(&self, project: &ProjectDescriptor) -> Option<String> {
        Some(format!(
            "runs the test program in {}",
            project.root.display()
        ))
    }
    /// One step: this test program listing its tests (absolute, on every
    /// platform, and harmless).
    fn evaluation_step(
        &self,
        project: &ProjectDescriptor,
        done: &[EvaluationOutput],
    ) -> Result<Option<EvaluationStep>, ProviderError> {
        self.steps.fetch_add(1, Ordering::SeqCst);
        if !done.is_empty() {
            return Ok(None);
        }
        Ok(Some(EvaluationStep {
            invocation: Invocation {
                program: std::env::current_exe().unwrap(),
                args: vec!["--list".into()],
                cwd: project.root.clone(),
                env: Default::default(),
            },
            label: "list".into(),
        }))
    }
    fn read_evaluation(
        &self,
        project: &ProjectDescriptor,
        outputs: &[EvaluationOutput],
    ) -> Result<EvaluatedModel, ProviderError> {
        let mut facts = project.model.clone();
        facts.origin = FactOrigin::Evaluated(Evaluation {
            tool: "test".into(),
            version: None,
            command: "test --list".into(),
        });
        let listed = outputs[0].success && outputs[0].stdout.contains("evaluated_models");
        facts
            .metadata
            .push(("test.listed".into(), listed.to_string()));
        let manifest = std::fs::read_dir(&project.root)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "mproj"))
            .unwrap();
        Ok(EvaluatedModel {
            facts,
            inputs: vec![manifest, PathBuf::from("relative/is/dropped")],
        })
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        let mut out = Vec::new();
        for e in snapshot
            .files()
            .filter(|e| e.file_name().ends_with(".mproj"))
        {
            let root = snapshot.absolute(e.folder());
            let text = fs::read_to_string(snapshot.absolute(&e.path)).unwrap_or_default();
            let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            let paths = |key: &str| -> Vec<PathBuf> {
                v[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str())
                    .map(|s| root.join(s))
                    .collect()
            };
            let mut facts = ProjectFacts::default();
            for (key, kind) in [
                ("main", SourceSetKind::Main),
                ("test", SourceSetKind::Test),
                ("generated", SourceSetKind::Generated),
            ] {
                for path in paths(key) {
                    facts.source_sets.push(SourceSet {
                        kind,
                        path,
                        target: None,
                    });
                }
            }
            for path in paths("references") {
                facts.add_reference(ReferenceKind::Project, path);
            }
            facts.exclusions = paths("exclude");
            facts.configurations = vec!["Debug".into(), "Release".into()];
            if let Some(group) = v["group"].as_str() {
                facts.group = Some(ProjectGroup {
                    kind: GroupKind::Solution,
                    name: group.into(),
                    file: snapshot.absolute(group),
                });
            }
            out.push(ProjectDescriptor {
                id: format!("{}#{}", self.id, e.path),
                provider: self.id.clone(),
                root,
                language: LanguageId::new("mlang"),
                targets: Vec::new(),
                toolchain: None,
                model: facts,
            });
        }
        Ok(out)
    }
}

const MANIFEST: &str = "manifest_version = 2\nid = \"test.mlang\"\nname = \"mlang\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
     [[contributes.languages]]\nid = \"mlang\"\nname = \"mlang\"\nextensions = [\"m\"]\n\
     providers = { project = \"test.mlang/p\" }\n";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
    steps: Arc<AtomicUsize>,
}

impl Fixture {
    /// Replace a file the way editors save (write aside, rename over), so
    /// its folder changes for the polling watcher too.
    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let aside = path.with_extension("saving");
        fs::write(&aside, text).unwrap();
        fs::rename(aside, path).unwrap();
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

/// app and lib share `shared/`; lib has tests and generated code; tool is
/// nested inside app's folder with the default layout; app -> lib -> app
/// is a cycle.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (path, text) in [
        (
            "app/app.mproj",
            r#"{"main": ["src", "../shared"], "references": ["../lib"], "group": "All.group"}"#,
        ),
        (
            "lib/lib.mproj",
            r#"{"main": ["src", "../shared"], "test": ["tests"], "generated": ["src/gen"],
                "exclude": ["src/vendored"], "references": ["../app"], "group": "All.group"}"#,
        ),
        ("app/tool/tool.mproj", "{}"),
        ("app/src/main.m", ""),
        ("app/tool/t.m", ""),
        ("lib/src/lib.m", ""),
        ("lib/tests/t.m", ""),
        ("shared/common.m", ""),
        ("All.group", ""),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    // Polling, so manifest changes are seen whatever the platform watcher
    // delivers in the test environment.
    options.watch.native = false;
    options.watch.poll_interval = Duration::from_millis(50);
    options.watch.debounce = Duration::from_millis(10);
    options.extra_extensions = vec![MANIFEST.to_owned()];
    let steps = Arc::new(AtomicUsize::new(0));
    options.providers = vec![Arc::new(Model {
        id: ProviderId::parse("test.mlang/p").unwrap(),
        steps: Arc::clone(&steps),
    }) as Arc<dyn LanguageProvider>];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    Fixture {
        _dir: dir,
        root,
        ide,
        steps,
    }
}

const APP: &str = "test.mlang/p#app/app.mproj";
const LIB: &str = "test.mlang/p#lib/lib.mproj";
const TOOL: &str = "test.mlang/p#app/tool/tool.mproj";

#[test]
fn the_model_is_assembled_from_provider_facts() {
    let f = fixture();
    let model = f.ide.project_model();
    assert_eq!(model.freshness, Freshness::Ready);
    assert_eq!(model.projects.len(), 3);
    assert_eq!(model.groups.len(), 1);
    assert_eq!(model.groups[0].projects.len(), 2);
    assert!(model.has_reference_cycle());
    let app = model.index_of(APP).unwrap();
    let lib = model.index_of(LIB).unwrap();
    assert!(model.edges.iter().any(|e| e.from == app
        && e.to == lib
        && e.kind == EdgeKind::Reference(ReferenceKind::Project)));
    assert!(
        model.edges.iter().any(|e| e.kind == EdgeKind::SharedSource),
        "{:?}",
        model.edges
    );
    assert_eq!(*model.project(APP).unwrap().origin(), FactOrigin::Static);
    // Membership: nested default layout, test and generated roles,
    // exclusions.
    assert_eq!(f.ide.projects_of(&f.root.join("app/tool/t.m")), [TOOL]);
    assert_eq!(f.ide.projects_of(&f.root.join("app/src/main.m")), [APP]);
    assert_eq!(
        f.ide.projects_of(&f.root.join("lib/src/vendored/x.m")),
        Vec::<String>::new()
    );
    assert_eq!(
        model.file_classification(&f.root.join("lib/tests/t.m")),
        Some("role.test")
    );
    // The whole-workspace graph lists project edges and says which
    // projects' packages were not read.
    let graph = f.ide.workspace_dependency_graph();
    assert_eq!(graph.generation, model.generation);
    assert_eq!(graph.packages_unread.len(), 3);
    assert!(!graph.edges.is_empty());
}

#[test]
fn a_file_in_two_projects_shows_both_and_routes_by_the_active_context() {
    let mut f = fixture();
    let common = f.root.join("shared/common.m");
    let both = f.ide.projects_of(&common);
    assert_eq!(both.len(), 2, "{both:?}");
    assert!(both.contains(&APP.to_owned()) && both.contains(&LIB.to_owned()));
    // Without a choice: the closest match, ties by discovery order.
    let default = f.ide.project_context_for(&common).unwrap().id.clone();
    assert_eq!(default, both[0]);
    let other = if default == APP { LIB } else { APP };
    f.ide.take_invalidations();
    f.ide.set_project_context(&common, other).unwrap();
    assert!(f.ide.take_invalidations().contains(&Invalidation::Projects));
    assert_eq!(f.ide.project_context_for(&common).unwrap().id, other);
    assert_eq!(
        f.ide.project_context_choices(),
        [(common.clone(), other.to_owned())]
    );
    // A project the file is not in is refused.
    assert!(f.ide.set_project_context(&common, TOOL).is_err());
    // Debugging the shared file defaults to the chosen project's root.
    assert_eq!(
        f.ide.project_context_for(&common).unwrap().root,
        f.root.join(if other == APP { "app" } else { "lib" })
    );
}

#[test]
fn generations_advance_and_stale_queries_are_refused() {
    let mut f = fixture();
    let first = f.ide.project_model().generation;
    assert!(f.ide.project_model_at(first).is_ok());
    // A change to a project file: the previous model stays, labelled
    // stale, until discovery (asked again, as a frontend does) finishes.
    let lib = f.root.join("lib");
    wait(&mut f.ide, "the project folders to be watched", |ide| {
        ide.watch_subscriptions().1.contains(&lib)
    });
    // Let the first poll take its baseline.
    f.ide.poll(Instant::now());
    f.write("lib/lib.mproj", r#"{"main": ["src"]}"#);
    let mut saw_stale = false;
    wait(&mut f.ide, "the new model", |ide| {
        let m = ide.project_model();
        if m.freshness == Freshness::Stale {
            saw_stale = true;
            assert_eq!(m.generation, first, "a stale model keeps its generation");
            assert_eq!(m.projects.len(), 3, "a stale model still routes");
        }
        m.freshness == Freshness::Ready && m.generation != first
            || matches!(ide.projects(), ProjectsState::NotRequested)
    });
    if matches!(f.ide.projects(), ProjectsState::NotRequested) {
        assert!(saw_stale || f.ide.project_model().freshness == Freshness::Stale);
        f.ide.request_projects().unwrap();
        wait(&mut f.ide, "the new model", |ide| {
            ide.project_model().freshness == Freshness::Ready
        });
    }
    let second = f.ide.project_model().generation;
    assert!(second > first);
    let stale = f.ide.project_model_at(first).unwrap_err();
    assert_eq!(stale.current, second);
    assert_eq!(f.ide.projects_of(&f.root.join("shared/common.m")), [APP]);
    // Discovering the same files again keeps the generation.
    let batches = f.ide.watch_status().batches;
    f.write(
        "app/app.mproj",
        &fs::read_to_string(f.root.join("app/app.mproj")).unwrap(),
    );
    wait(&mut f.ide, "the change to be seen", |ide| {
        ide.watch_status().batches > batches
    });
    let _ = f.ide.request_projects();
    wait(&mut f.ide, "the same model", |ide| {
        ide.project_model().freshness == Freshness::Ready
    });
    assert_eq!(f.ide.project_model().generation, second);
}

#[test]
fn project_settings_layer_and_validate() {
    let mut f = fixture();
    assert_eq!(f.ide.project_setting(APP, "project.configuration"), None);
    f.ide
        .set_project_setting(APP, "project.configuration", Some("Release"))
        .unwrap();
    assert_eq!(
        f.ide.project_setting(APP, "project.configuration"),
        Some(("Release".to_owned(), SettingLayer::Project))
    );
    assert!(
        f.ide
            .set_project_setting(APP, "project.configuration", Some("Nope"))
            .is_err()
    );
    assert!(
        f.ide
            .set_project_setting(APP, "editor.tab_size", Some("2"))
            .is_err()
    );
    assert!(
        f.ide
            .set_project_setting("unknown", "project.configuration", Some("Debug"))
            .is_err()
    );
    f.ide
        .set_project_setting(APP, "project.configuration", None)
        .unwrap();
    assert!(f.ide.project_settings_snapshot().is_empty());
}

#[test]
fn consumers_read_the_shared_model() {
    let f = fixture();
    // Search scope: the project's source sets, minus exclusions.
    let scope = f.ide.project_search_scope(LIB).unwrap();
    assert!(scope.include.contains(&"lib/src".to_owned()), "{scope:?}");
    assert!(scope.include.contains(&"shared".to_owned()), "{scope:?}");
    assert!(
        scope.exclude.contains(&"lib/src/vendored".to_owned()),
        "{scope:?}"
    );
    // A default layout excludes nested projects.
    let tool_parent = f.ide.project_search_scope(APP).unwrap();
    assert!(tool_parent.include.contains(&"app/src".to_owned()));
    // Debug and tests providers are looked up through the model.
    assert!(f.ide.project(APP).is_some());
    assert!(f.ide.project("nope").is_none());
}

#[test]
fn removing_the_folder_clears_the_model() {
    let mut f = fixture();
    let before = f.ide.project_model().generation;
    let id = f.ide.roots()[0].id();
    f.ide.remove_root(id).unwrap();
    let model = f.ide.project_model();
    assert!(model.projects.is_empty());
    assert_eq!(model.freshness, Freshness::Unavailable);
    assert!(model.generation > before);
}

#[test]
fn evaluated_models_need_permission_and_go_stale_when_an_input_changes() {
    let mut f = fixture();
    assert!(f.ide.project_evaluation_consent(APP).is_some());
    // Restricted: refused, and the provider was never asked for a step.
    let refused = f.ide.evaluate_project(APP).unwrap_err();
    assert!(refused.contains("trust"), "{refused}");
    assert_eq!(
        f.steps.load(Ordering::SeqCst),
        0,
        "sentinel: nothing evaluated"
    );
    assert_eq!(f.ide.project_evaluation(APP), EvaluationStatus::None);
    assert_eq!(
        f.ide.project_model().project(APP).unwrap().origin(),
        &FactOrigin::Static
    );

    f.ide.set_workspace_trust(true).unwrap();
    let before = f.ide.project_model().generation;
    f.ide.evaluate_project(APP).unwrap();
    assert!(matches!(
        f.ide.project_evaluation(APP),
        EvaluationStatus::Running { .. }
    ));
    wait(&mut f.ide, "the evaluation", |ide| {
        !matches!(
            ide.project_evaluation(APP),
            EvaluationStatus::Running { .. }
        )
    });
    assert_eq!(
        f.ide.project_evaluation(APP),
        EvaluationStatus::Ready {
            command: "test --list".into()
        }
    );
    let model = f.ide.project_model();
    assert!(model.generation > before);
    let app = model.project(APP).unwrap();
    assert!(app.origin().is_evaluated());
    assert_eq!(app.facts().meta("test.listed"), Some("true"));
    // Other projects keep their static facts.
    assert_eq!(model.project(LIB).unwrap().origin(), &FactOrigin::Static);

    // Editing a file the evaluation read: static facts again, with a note.
    let app_dir = f.root.join("app");
    wait(&mut f.ide, "the project folders to be watched", |ide| {
        ide.watch_subscriptions().1.contains(&app_dir)
    });
    f.ide.poll(Instant::now());
    f.write(
        "app/app.mproj",
        r#"{"main": ["src"], "references": ["../lib"], "group": "All.group"}"#,
    );
    wait(&mut f.ide, "the evaluation to go stale", |ide| {
        matches!(ide.project_evaluation(APP), EvaluationStatus::Stale { .. })
    });
    let _ = f.ide.request_projects();
    wait(&mut f.ide, "the new model", |ide| {
        ide.project_model().freshness == Freshness::Ready
    });
    let model = f.ide.project_model();
    let app = model.project(APP).unwrap();
    assert!(!app.origin().is_evaluated());
    assert!(
        app.facts().unresolved[0].contains("evaluate again"),
        "{:?}",
        app.facts().unresolved
    );

    // Forgetting it drops the note; trust taken away refuses again.
    f.ide.forget_project_evaluation(APP);
    assert_eq!(f.ide.project_evaluation(APP), EvaluationStatus::None);
    assert!(
        f.ide
            .project_model()
            .project(APP)
            .unwrap()
            .facts()
            .unresolved
            .is_empty()
    );
    f.ide.set_workspace_trust(false).unwrap();
    let steps = f.steps.load(Ordering::SeqCst);
    assert!(f.ide.evaluate_project(APP).is_err());
    assert_eq!(f.steps.load(Ordering::SeqCst), steps);
}

/// P4-012: generated sources (from the provider's source sets, with the
/// input their header names), dependency sources (read-only outside the
/// workspace) and source/test pairs by naming convention.
#[test]
fn generated_dependency_and_test_sources_are_told_apart() {
    use ide_core::semantics::SourceOrigin;
    let mut f = fixture();
    f.write("lib/src/gen/api.g.m", "// source: api.proto\nthing\n");
    f.write("lib/api.proto", "message A {}\n");
    f.write("lib/tests/lib_test.m", "test\n");
    let generated = f.root.join("lib/src/gen/api.g.m");
    assert_eq!(f.ide.source_origin(&generated), SourceOrigin::Generated);
    assert_eq!(
        f.ide.source_origin(&f.root.join("lib/src/lib.m")),
        SourceOrigin::Workspace
    );
    let doc = f.ide.open_file(&generated).unwrap();
    assert_eq!(
        f.ide.generator_input(doc),
        Some(f.root.join("lib/api.proto"))
    );
    assert!(!f.ide.is_read_only(doc), "generated files stay editable");

    // A crate in the Cargo registry, outside every open folder.
    let registry = f
        .root
        .parent()
        .unwrap()
        .join("home/.cargo/registry/src/idx/serde/lib.rs");
    fs::create_dir_all(registry.parent().unwrap()).unwrap();
    fs::write(&registry, "pub fn x() {}\n").unwrap();
    assert_eq!(
        f.ide.source_origin(&registry),
        SourceOrigin::Dependency {
            kind: "Rust crate",
            read_only: true
        }
    );
    let dep = f.ide.open_file(&registry).unwrap();
    assert!(f.ide.is_read_only(dep));
    f.ide
        .edit(dep, ide_core::text::EditCommand::Type("y".into()));
    assert_eq!(
        f.ide.document(dep).unwrap().text.text().to_string(),
        "pub fn x() {}\n"
    );
    assert!(f.ide.save(dep).is_err());
    // Vendored inside the workspace: labelled, still editable.
    assert_eq!(
        f.ide
            .source_origin(&f.root.join("app/node_modules/left-pad/index.m")),
        SourceOrigin::Dependency {
            kind: "npm package",
            read_only: false
        }
    );

    // Source to test and back, by name.
    let lib = f.ide.open_file(&f.root.join("lib/src/lib.m")).unwrap();
    f.ide.go_to_test_or_source(lib).unwrap();
    let test = f.root.join("lib/tests/lib_test.m");
    wait(&mut f.ide, "the test file", |ide| {
        ide.documents().any(|d| d.path == test)
    });
    let test_doc = f.ide.documents().find(|d| d.path == test).unwrap().id;
    f.ide.go_to_test_or_source(test_doc).unwrap();
    // The source is open: navigation reveals it.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let events = f.ide.poll(Instant::now());
        if events
            .iter()
            .any(|e| matches!(e, ide_core::IdeEvent::Navigate(d) if *d == lib))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out going back to the source"
        );
        f.ide.wait_for_background(Duration::from_millis(20));
    }
}

/// While discovery runs again the model is the one from before, itself and
/// not a copy, also when a manifest changes again before that search ends.
#[test]
fn the_model_stays_while_projects_are_found_again() {
    let mut f = fixture();
    let before = f.ide.project_model().clone();
    for _ in 0..2 {
        f.ide.drop_project_discovery_for_test();
        f.ide.request_projects().unwrap();
        let model = f.ide.project_model();
        assert_eq!(model.freshness, Freshness::Stale);
        assert_eq!(model.generation, before.generation);
        assert!(std::ptr::eq(&model.projects, &before.projects));
    }
    wait(&mut f.ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let model = f.ide.project_model();
    assert_eq!(model.freshness, Freshness::Ready);
    assert_eq!(model.generation, before.generation, "nothing changed");
    assert!(std::ptr::eq(&model.projects, &before.projects));
}

/// Measurement: the longest turns of the owner thread while a very large
/// workspace is discovered, and discovered again after a change.
#[test]
#[ignore = "measurement"]
fn measure_the_owner_thread_in_a_very_large_workspace() {
    let count: usize = std::env::var("SORITE_PROJECTS").map_or(3000, |v| v.parse().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    fs::create_dir_all(&root).unwrap();
    for i in 0..count {
        let folder = root.join(format!("g{}/p{i}", i % 64));
        let next = (i + 1) % count;
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join(format!("p{i}.csproj")),
            format!(
                "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup>\
                 <TargetFramework>net10.0</TargetFramework></PropertyGroup><ItemGroup>\
                 <ProjectReference Include=\"../../g{}/p{next}/p{next}.csproj\" />\
                 </ItemGroup></Project>\n",
                next % 64,
            ),
        )
        .unwrap();
        fs::write(folder.join("C.cs"), "class C { }\n").unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    for what in ["first", "again", "again"] {
        let started = Instant::now();
        let mut turns = Vec::new();
        while !matches!(ide.projects(), ProjectsState::Ready(_)) || turns.len() < 20 {
            let turn = Instant::now();
            ide.poll(turn);
            turns.push(turn.elapsed());
            std::thread::sleep(Duration::from_millis(2));
        }
        turns.sort();
        println!(
            "{what}: {} projects after {:?}, longest turns {:?}",
            ide.project_model().projects.len(),
            started.elapsed(),
            &turns[turns.len() - 3..]
        );
        let turn = Instant::now();
        ide.drop_project_discovery_for_test();
        let _ = ide.request_projects();
        println!("  asking again: {:?}", turn.elapsed());
        let turn = Instant::now();
        let units = ide.architecture_graph(false).units.len();
        println!("  a graph of {units} units: {:?}", turn.elapsed());
    }
}
