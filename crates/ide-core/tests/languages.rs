//! Bundled language registrations, provider references, enable/disable and
//! lazy project discovery, with fake providers where a real one is not
//! needed.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::extensions::ExtensionState;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::languages::provider::{
    CancelToken, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId, ProviderRole,
    RootMarker, SemanticConfig, WorkspaceSnapshot,
};
use ide_core::languages::{CapabilitySet, LanguageId};
use ide_core::{Ide, IdeEvent, IdeOptions, Notice, ProjectsState};

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// Semantic provider that names the fake language server.
#[derive(Debug)]
struct FakeSemantic(ProviderId);

impl LanguageProvider for FakeSemantic {
    fn id(&self) -> &ProviderId {
        &self.0
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Semantic]
    }
    fn semantic(&self) -> Result<SemanticConfig, ProviderError> {
        Ok(SemanticConfig {
            server: ServerConfig {
                id: "fake-lsp".into(),
                command: fake_server(),
                args: Vec::new(),
                settings: None,
                inherit_env: Vec::new(),
                runtimes: Vec::new(),
                runtime_gap: None,
                env: Vec::new(),
                initialization_options: None,
                approved: None,
                client_commands: Vec::new(),
                startup: None,
                save_check: None,
                readiness: ide_core::languages::lsp::ServerReadiness::Running,
            },
            capabilities: CapabilitySet::empty(),
        })
    }
}

/// Project provider that panics, to prove isolation.
#[derive(Debug)]
struct Crashing(ProviderId);

impl LanguageProvider for Crashing {
    fn id(&self) -> &ProviderId {
        &self.0
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn root_markers(&self) -> &[RootMarker] {
        &[]
    }
    fn discover_projects(
        &self,
        _: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        panic!("injected provider bug")
    }
}

fn pid(text: &str) -> ProviderId {
    ProviderId::parse(text).unwrap()
}

fn manifest(id: &str, body: &str) -> String {
    format!(
        "manifest_version = 2\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n{body}"
    )
}

fn language(id: &str, ext: &str, providers: &str) -> String {
    format!(
        "[[contributes.languages]]\nid = \"{id}\"\nname = \"{id}\"\nextensions = [\"{ext}\"]\nproviders = {{ {providers} }}\n"
    )
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::create_dir_all(&root).unwrap();
    let config = dir.path().join("config");
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config,
        _dir: dir,
    }
}

fn ide_with(f: &Fixture, extra: Vec<String>, providers: Vec<Arc<dyn LanguageProvider>>) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "rust-analyzer".into(),
            command: fake_server(),
            args: Vec::new(),
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: ide_core::languages::lsp::ServerReadiness::Running,
        }),
    )];
    options.extra_extensions = extra;
    options.providers = providers;
    Ide::new(options)
}

fn poll_until(ide: &mut Ide, mut done: impl FnMut(&Ide) -> bool) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    loop {
        all.extend(ide.poll(Instant::now()));
        if done(ide) {
            return all;
        }
        assert!(Instant::now() < deadline, "timed out; events: {all:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn language_of(ide: &Ide, id: ide_core::documents::DocumentId) -> String {
    ide.document(id).unwrap().language.to_string()
}

fn warnings(events: &[IdeEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            IdeEvent::Notice(Notice::Warning(text)) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn bundled_languages_are_independent_and_toggle_without_restart() {
    let f = fixture(&[
        ("a.rs", "fn a() {}\n"),
        ("b.cs", "class B {}\n"),
        ("c.py", "x = 1\n"),
    ]);
    let mut ide = ide_with(&f, Vec::new(), Vec::new());
    ide.open_workspace(&f.root).unwrap();
    let rs = ide.open_file(&f.root.join("a.rs")).unwrap();
    let cs = ide.open_file(&f.root.join("b.cs")).unwrap();
    let py = ide.open_file(&f.root.join("c.py")).unwrap();
    assert_eq!(
        [
            language_of(&ide, rs),
            language_of(&ide, cs),
            language_of(&ide, py)
        ],
        ["rust", "csharp", "python"]
    );
    // The legacy format 1 bundled extensions still load beside format 2.
    assert!(
        ide.extensions()
            .get("sorite.todo-highlights")
            .unwrap()
            .is_active()
    );

    ide.set_extension_enabled("sorite.csharp", false).unwrap();
    assert_eq!(language_of(&ide, cs), "plaintext");
    assert_eq!(language_of(&ide, rs), "rust", "others untouched");
    assert_eq!(language_of(&ide, py), "python");
    ide.set_extension_enabled("sorite.csharp", true).unwrap();
    assert_eq!(language_of(&ide, cs), "csharp", "back without a restart");

    ide.syntax_spans(rs, 0..1);
    assert!(ide.wait_for_syntax(Duration::from_secs(10)));
    assert!(!ide.syntax_spans(rs, 0..1).is_empty());
    ide.set_extension_enabled("sorite.rust", false).unwrap();
    assert_eq!(language_of(&ide, rs), "plaintext");
    assert!(
        ide.syntax_spans(rs, 0..1).is_empty(),
        "highlighting removed"
    );
    ide.set_extension_enabled("sorite.rust", true).unwrap();
    ide.syntax_spans(rs, 0..1);
    assert!(ide.wait_for_syntax(Duration::from_secs(10)));
    assert!(
        !ide.syntax_spans(rs, 0..1).is_empty(),
        "highlighting restored"
    );
    assert_eq!(ide.services_spawned(), 0, "untrusted: nothing started");
}

#[test]
fn disabling_a_language_stops_its_service_and_enabling_restarts_it_on_demand() {
    let f = fixture(&[("x.fk", "hello\n")]);
    let extension = manifest(
        "test.fakelang",
        &language("fakelang", "fk", "semantic = \"test.fake/semantic\""),
    );
    let mut ide = ide_with(
        &f,
        vec![extension],
        vec![Arc::new(FakeSemantic(pid("test.fake/semantic")))],
    );
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let doc = ide.open_file(&f.root.join("x.fk")).unwrap();
    assert_eq!(language_of(&ide, doc), "fakelang");
    assert_eq!(
        ide.services_spawned(),
        1,
        "started when the document needed it"
    );
    poll_until(&mut ide, |ide| {
        ide.service_statuses()
            .iter()
            .any(|s| s.key.server_id == "fake-lsp" && s.state == ServiceState::Running)
    });

    ide.set_extension_enabled("test.fakelang", false).unwrap();
    assert_eq!(language_of(&ide, doc), "plaintext");
    assert_eq!(
        ide.language_status(doc).semantic,
        ide_core::SemanticStatus::NoServer
    );
    poll_until(&mut ide, |ide| {
        ide.service_statuses()
            .iter()
            .all(|s| s.key.server_id != "fake-lsp" || matches!(s.state, ServiceState::Stopped))
    });

    ide.set_extension_enabled("test.fakelang", true).unwrap();
    assert_eq!(language_of(&ide, doc), "fakelang");
    assert_eq!(ide.services_spawned(), 2, "restarted for the open document");
    poll_until(&mut ide, |ide| {
        ide.service_statuses()
            .iter()
            .any(|s| s.key.server_id == "fake-lsp" && s.state == ServiceState::Running)
    });
}

#[test]
fn invalid_references_and_conflicts_are_reported_and_isolated() {
    let f = fixture(&[("a.rs", "fn a() {}\n"), ("g.good", "")]);
    let extra = vec![
        manifest(
            "test.unknown",
            &language("bad-one", "b1", "project = \"sorite.go/project\""),
        ),
        manifest(
            "test.role",
            &language("bad-two", "b2", "semantic = \"sorite.rust/project\""),
        ),
        manifest(
            "test.contract",
            &format!(
                "{}provider_contract = 99\n",
                language("bad-three", "b3", "project = \"sorite.rust/project\"")
            ),
        ),
        manifest(
            "test.conflict",
            &language("rusty", "rs", "project = \"sorite.rust/project\""),
        ),
        manifest(
            "test.good",
            &language("good", "good", "project = \"sorite.python/project\""),
        ),
    ];
    let mut ide = ide_with(&f, extra, Vec::new());
    let events = ide.poll(Instant::now());
    let warnings = warnings(&events);
    for expected in [
        "unknown project provider `sorite.go/project`",
        "does not offer semantic",
        "needs provider contract 99",
        "`.rs` is already mapped to `rust`",
    ] {
        assert!(
            warnings.iter().any(|w| w.contains(expected)),
            "{expected}: {warnings:?}"
        );
    }
    let ids: Vec<_> = ide.languages().iter().map(|l| l.id.to_string()).collect();
    for absent in ["bad-one", "bad-two", "bad-three", "rusty"] {
        assert!(!ids.contains(&absent.to_owned()), "{absent} in {ids:?}");
    }
    assert!(
        ids.contains(&"good".to_owned()),
        "a valid language still loads"
    );
    ide.open_workspace(&f.root).unwrap();
    let rs = ide.open_file(&f.root.join("a.rs")).unwrap();
    assert_eq!(language_of(&ide, rs), "rust", "existing mapping kept");
}

#[test]
fn project_discovery_is_lazy_mixed_isolated_and_follows_enablement() {
    let f = fixture(&[
        ("Cargo.toml", "[package]\nname = \"app\"\n"),
        ("dotnet/App.csproj", "<Project />"),
        ("py/pyproject.toml", "[project]\nname = \"tool\"\n"),
        ("py/setup.py", "raise SystemExit('must never run')\n"),
    ]);
    let extra = vec![manifest(
        "test.crashy",
        &language("crashy", "crash", "project = \"test.crashy/project\""),
    )];
    let mut ide = ide_with(
        &f,
        extra,
        vec![Arc::new(Crashing(pid("test.crashy/project")))],
    );
    ide.open_workspace(&f.root).unwrap();
    assert_eq!(*ide.projects(), ProjectsState::NotRequested, "lazy");
    std::thread::sleep(Duration::from_millis(50));
    ide.poll(Instant::now());
    assert_eq!(
        *ide.projects(),
        ProjectsState::NotRequested,
        "nothing ran on open"
    );

    ide.request_projects().unwrap();
    let events = poll_until(&mut ide, |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ProjectsState::Ready(report) = ide.projects().clone() else {
        unreachable!()
    };
    let found: Vec<_> = report
        .projects
        .iter()
        .map(|p| (p.language.to_string(), p.root.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("csharp".to_owned(), f.root.join("dotnet")),
            ("python".to_owned(), f.root.join("py")),
            ("rust".to_owned(), f.root.clone()),
        ]
    );
    assert!(
        warnings(&events)
            .iter()
            .any(|w| w.contains("test.crashy/project") && w.contains("panicked")),
        "the failing provider is reported: {events:?}"
    );
    assert_eq!(ide.services_spawned(), 0, "discovery starts no service");

    // Only a provider that says so offers a single source file as a debug
    // target (Python); the innermost project wins.
    let script = f.root.join("py/tool/main.py");
    assert_eq!(
        ide.single_file_debug_project(&script)
            .map(|p| p.root.clone()),
        Some(f.root.join("py"))
    );
    assert!(
        ide.single_file_debug_project(&f.root.join("src/main.rs"))
            .is_none()
    );
    assert!(
        ide.single_file_debug_project(&f.root.join("dotnet/Program.cs"))
            .is_none()
    );
    // Lens commands come from the generic list and the providers.
    let lenses = ide.client_lens_commands();
    assert!(lenses.contains(&"editor.action.showReferences"));
    assert!(lenses.contains(&"rust-analyzer.showReferences"));
    assert!(!lenses.contains(&"rust-analyzer.runSingle"));

    // Disabling a language re-runs discovery without its provider.
    ide.set_extension_enabled("sorite.python", false).unwrap();
    assert_eq!(*ide.projects(), ProjectsState::Discovering);
    poll_until(&mut ide, |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ProjectsState::Ready(report) = ide.projects().clone() else {
        unreachable!()
    };
    assert!(
        report
            .projects
            .iter()
            .all(|p| p.language.as_str() != "python")
    );
    assert_eq!(report.projects.len(), 2);

    // Another workspace starts over, lazily.
    let other = fixture(&[]);
    ide.open_workspace(&other.root).unwrap();
    assert_eq!(*ide.projects(), ProjectsState::NotRequested);
}

#[test]
fn root_lookup_uses_only_active_providers() {
    let f = fixture(&[
        ("svc/App.csproj", "<Project />"),
        ("svc/src/Program.cs", ""),
    ]);
    let mut ide = ide_with(&f, Vec::new(), Vec::new());
    let file = f.root.join("svc/src/Program.cs");
    assert_eq!(ide.project_root_for(&file), f.root.join("svc"));
    ide.set_extension_enabled("sorite.csharp", false).unwrap();
    assert_eq!(ide.project_root_for(&file), f.root.join("svc/src"));
}

#[test]
fn dependants_wait_for_disabled_languages_and_settings_follow_activation() {
    let f = fixture(&[]);
    let extra = vec![manifest(
        "test.addon",
        "requires = [\"sorite.rust\"]\n[[contributes.settings]]\nid = \"depth\"\ntitle = \"Depth\"\nvalue = { integer = { default = 2, min = 1, max = 5 } }\n",
    )];
    let mut ide = ide_with(&f, extra, Vec::new());
    assert!(ide.extensions().get("test.addon").unwrap().is_active());
    // Only the add-on's settings: bundled modules contribute their own
    // (sorite.sql/dialect).
    let addon = |ide: &ide_core::Ide| -> Vec<String> {
        ide.contributed_settings()
            .iter()
            .map(|s| s.qualified_id(&s.item.id))
            .filter(|id| id.starts_with("test.addon/"))
            .collect()
    };
    assert_eq!(addon(&ide), ["test.addon/depth"]);

    ide.set_extension_enabled("sorite.rust", false).unwrap();
    assert!(matches!(
        ide.extensions().get("test.addon").unwrap().state,
        ExtensionState::MissingDependency(_)
    ));
    assert!(addon(&ide).is_empty(), "unregistered with its extension");
    ide.set_extension_enabled("sorite.rust", true).unwrap();
    assert!(ide.extensions().get("test.addon").unwrap().is_active());
    assert_eq!(addon(&ide), ["test.addon/depth"]);
}

#[test]
fn file_type_icons_come_from_language_modules_and_the_supporting_formats() {
    use ide_core::languages::IconTone;
    let f = fixture(&[]);
    let mut extra = manifest(
        "example.icons",
        &language("iconic", "icn", "").replace(
            "providers = {  }\n",
            "icon = { badge = \"IC\", tone = \"teal\" }\n",
        ),
    );
    extra = extra
        .replace("manifest_version = 2", "manifest_version = 4")
        .replace("engine = \"^0.1\"", "[host]\napi = \"^0.1\"");
    let ide = ide_with(&f, vec![extra], Vec::new());
    let icon = |path: &str| {
        ide.languages()
            .detect(std::path::Path::new(path))
            .icon
            .as_ref()
            .map(|i| (i.badge().to_owned(), i.tone()))
    };
    for (path, badge, tone) in [
        ("main.rs", "RS", IconTone::Orange),
        ("Program.cs", "C#", IconTone::Green),
        ("App.java", "J", IconTone::Red),
        ("app.py", "PY", IconTone::Blue),
        ("index.js", "JS", IconTone::Yellow),
        ("index.ts", "TS", IconTone::Blue),
        ("main.c", "C", IconTone::Blue),
        ("main.cpp", "C++", IconTone::Blue),
        ("package.json", "{}", IconTone::Yellow),
        ("README.md", "M↓", IconTone::Blue),
        ("Cargo.toml", "TML", IconTone::Muted),
        ("x.icn", "IC", IconTone::Teal),
    ] {
        assert_eq!(icon(path), Some((badge.to_owned(), tone)), "{path}");
    }
    // No icon: frontends draw their generic one.
    assert_eq!(icon("notes.txt"), None);
    assert_eq!(icon("unknown.zzz"), None);
}

#[test]
fn a_manifest_with_an_invalid_icon_is_refused_and_says_why() {
    let f = fixture(&[]);
    let extra = manifest(
        "example.icons",
        &language("iconic", "icn", "").replace(
            "providers = {  }\n",
            "icon = { badge = \"ICONIC\", tone = \"#00ff00\" }\n",
        ),
    )
    .replace("manifest_version = 2", "manifest_version = 4")
    .replace("engine = \"^0.1\"", "[host]\napi = \"^0.1\"");
    let ide = ide_with(&f, vec![extra], Vec::new());
    let states: Vec<_> = ide
        .extensions()
        .records()
        .iter()
        .map(|r| (r.id.clone(), r.state.clone()))
        .collect();
    assert!(
        states
            .iter()
            .any(|(_, s)| matches!(s, ExtensionState::Invalid(why) if why.contains("icon"))),
        "a manifest with an invalid icon is refused like any invalid contribution: {states:?}"
    );
    assert!(
        ide.languages()
            .detect(std::path::Path::new("x.icn"))
            .id
            .is_plain_text()
    );
}
