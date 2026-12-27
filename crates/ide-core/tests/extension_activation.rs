//! Lazy activation of the bundled extensions (EM-007): detection works
//! while a language extension is inactive, `onWorkspaceContains`,
//! `onLanguage` and `onProject` wake it, a disabled extension is never
//! woken by detection, and the activation facts for recommendations
//! (P4-035) activate nothing.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::extensions::Lifecycle;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::ProviderRole;
use ide_core::{Ide, IdeOptions, ProjectsState};

/// Each bundled language extension, a language it contributes, a file of
/// that language and the project kinds it declares.
const BUNDLED: &[(&str, &str, &str, &[&str])] = &[
    ("sorite.rust", "rust", "a.rs", &["rust"]),
    ("sorite.cpp", "cpp", "a.cpp", &["c", "cpp"]),
    ("sorite.csharp", "csharp", "a.cs", &["csharp"]),
    ("sorite.java", "java", "A.java", &["java"]),
    (
        "sorite.javascript",
        "typescript",
        "a.ts",
        &["javascript", "typescript"],
    ),
    ("sorite.python", "python", "a.py", &["python"]),
    ("sorite.sql", "sql", "a.sql", &[]),
    ("sorite.container-files", "dockerfile", "Dockerfile", &[]),
];

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    fs::create_dir_all(&root).unwrap();
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn open_ide(f: &Fixture) -> Ide {
    Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)))
}

fn lifecycle(ide: &Ide, id: &str) -> Lifecycle {
    ide.extensions().get(id).unwrap().lifecycle
}

fn poll_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Per bundled language: nothing activates at start-up, yet the language,
/// its highlighting grammar and its project provider are registered (the
/// detection data), and opening one of its files activates it.
#[test]
fn every_bundled_language_detects_while_inactive_and_wakes_on_its_language() {
    let files: Vec<(&str, &str)> = BUNDLED
        .iter()
        .map(|(_, _, file, _)| (*file, "x\n"))
        .collect();
    let f = fixture(&files);
    let mut ide = open_ide(&f);
    ide.open_workspace(&f.root).unwrap();
    for (id, language, file, _) in BUNDLED {
        assert_eq!(lifecycle(&ide, id), Lifecycle::Inactive, "{id} at start-up");
        let registered = ide
            .languages()
            .get(&LanguageId::new(language))
            .unwrap_or_else(|| panic!("{language} registered while {id} is inactive"));
        if !["sql", "dockerfile"].contains(language) {
            assert!(
                registered.providers.get(ProviderRole::Project).is_some(),
                "{language}: project provider is detection data"
            );
        }
        let doc = ide.open_file(&f.root.join(file)).unwrap();
        assert_eq!(ide.document(doc).unwrap().language.to_string(), *language);
        assert_eq!(lifecycle(&ide, id), Lifecycle::Active, "{id} on {file}");
    }
    // Always-on extensions (decorations over every file, themes,
    // keymaps) still start at start-up.
    for id in ["sorite.todo-highlights", "sorite.solarized"] {
        assert_eq!(lifecycle(&ide, id), Lifecycle::Active, "{id}");
    }
}

/// A build marker at a folder root wakes its extension
/// (`onWorkspaceContains`, including a `*` pattern); others stay asleep.
#[test]
fn a_build_marker_in_a_folder_wakes_only_its_extension() {
    let f = fixture(&[
        ("Cargo.toml", "[package]\nname = \"app\"\n"),
        ("App.csproj", "<Project />"),
    ]);
    let mut ide = open_ide(&f);
    ide.open_workspace(&f.root).unwrap();
    poll_until(&mut ide, "the markers", |ide| {
        lifecycle(ide, "sorite.rust") == Lifecycle::Active
            && lifecycle(ide, "sorite.csharp") == Lifecycle::Active
    });
    for id in [
        "sorite.python",
        "sorite.java",
        "sorite.cpp",
        "sorite.javascript",
    ] {
        assert_eq!(lifecycle(&ide, id), Lifecycle::Inactive, "{id}");
    }
    assert_eq!(
        *ide.projects(),
        ProjectsState::NotRequested,
        "no discovery ran"
    );
}

/// Discovery finds a project below the folder root while its extension is
/// inactive (detection data), then `onProject` wakes it. A disabled
/// extension stays disabled and its projects are not reported. The
/// activation facts list the kinds and declarers and activate nothing.
#[test]
fn discovery_works_while_inactive_and_on_project_wakes_but_never_a_disabled_one() {
    let f = fixture(&[
        ("services/api/pyproject.toml", "[project]\nname = \"api\"\n"),
        ("tools/gen/Cargo.toml", "[package]\nname = \"gen\"\n"),
    ]);
    let mut ide = open_ide(&f);
    ide.set_extension_enabled("sorite.rust", false).unwrap();
    ide.open_workspace(&f.root).unwrap();
    ide.poll(Instant::now());
    assert_eq!(lifecycle(&ide, "sorite.python"), Lifecycle::Inactive);
    assert!(ide.extension_activation_facts().project_kinds.is_empty());

    ide.request_projects().unwrap();
    poll_until(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ProjectsState::Ready(report) = ide.projects().clone() else {
        unreachable!()
    };
    let kinds: Vec<String> = report
        .projects
        .iter()
        .map(|p| p.language.to_string())
        .collect();
    assert_eq!(kinds, ["python"], "a disabled extension detects nothing");
    assert_eq!(
        lifecycle(&ide, "sorite.python"),
        Lifecycle::Active,
        "onProject"
    );
    assert_eq!(lifecycle(&ide, "sorite.rust"), Lifecycle::Disabled);

    let generation = ide.extensions().generation();
    let facts = ide.extension_activation_facts();
    assert_eq!(facts.project_kinds.iter().collect::<Vec<_>>(), ["python"]);
    assert!(facts.service_kinds.is_empty());
    assert_eq!(facts.declared.len(), 1);
    assert_eq!(facts.declared[0].extension, "sorite.python");
    assert_eq!(facts.declared[0].event, "onProject:python");
    assert_eq!(
        facts.declared[0].status,
        ide_core::extensions::Status::Active
    );
    assert_eq!(
        ide.extensions().generation(),
        generation,
        "facts activate nothing"
    );

    // Re-enabling makes its projects discoverable again (detection data
    // returns with the record) and the next report wakes it.
    ide.set_extension_enabled("sorite.rust", true).unwrap();
    assert_eq!(lifecycle(&ide, "sorite.rust"), Lifecycle::Inactive);
    poll_until(&mut ide, "rediscovery", |ide| match ide.projects() {
        ProjectsState::Ready(report) => report.projects.len() == 2,
        _ => false,
    });
    assert_eq!(lifecycle(&ide, "sorite.rust"), Lifecycle::Active);
}

/// Advisory timings (EM-007 acceptance): start-up with every bundled
/// language inactive, the first file of a language (activation plus the
/// registry rebuild) and a second file of a language already active.
/// `cargo test -p ide-core --features testing --release --test
/// extension_activation measure -- --ignored --nocapture`
#[test]
#[ignore]
fn measure_activation_latency() {
    let files: Vec<(&str, &str)> = BUNDLED
        .iter()
        .flat_map(|(_, _, file, _)| [(*file, "x\n"), (*file, "x\n")])
        .collect();
    let mut f = fixture(&files);
    for (_, _, file, _) in BUNDLED {
        fs::write(f.root.join(format!("second-{file}")), "x\n").unwrap();
    }
    let mut start = Vec::new();
    let mut first = Vec::new();
    let mut warm = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        let mut ide = open_ide(&f);
        ide.open_workspace(&f.root).unwrap();
        start.push(t.elapsed());
        for (id, _, file, _) in BUNDLED {
            let t = Instant::now();
            ide.open_file(&f.root.join(file)).unwrap();
            first.push(t.elapsed());
            assert_eq!(lifecycle(&ide, id), Lifecycle::Active);
            let t = Instant::now();
            ide.open_file(&f.root.join(format!("second-{file}")))
                .unwrap();
            warm.push(t.elapsed());
        }
        f.config = f._dir.path().join(format!("config-{}", start.len()));
    }
    let median = |v: &mut Vec<Duration>| {
        v.sort();
        v[v.len() / 2]
    };
    println!(
        "start-up (Ide::new + open_workspace) median {:?}; first file of a language (activation) median {:?}; file of an active language median {:?}",
        median(&mut start),
        median(&mut first),
        median(&mut warm)
    );
}
