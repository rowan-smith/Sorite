//! Extensions suggested for a workspace (P4-035, ADR 0114): facts from the
//! project model and the projects' own files, a repository's advice that
//! decides nothing, suggestions that go when their reason goes, and a
//! person's choice as the only thing that turns an extension on.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::{ConfigPaths, Settings};
use ide_core::extension_scopes::EnablementScope;
use ide_core::extension_suggestions::{Availability, Hidden, MatchSource, Suggestions};
use ide_core::extensions::profiles::Level;
use ide_core::{Ide, IdeOptions, Notice, ProjectsState};

const EF_PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>\n  <ItemGroup>\n    <PackageReference Include=\"Microsoft.EntityFrameworkCore.Sqlite\" Version=\"10.0.0\" />\n  </ItemGroup>\n</Project>\n";
const PLAIN_PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>\n</Project>\n";
const PAPER_POM: &str = "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n  <modelVersion>4.0.0</modelVersion>\n  <groupId>acme</groupId><artifactId>plugin</artifactId><version>1</version>\n  <dependencies>\n    <dependency><groupId>io.papermc.paper</groupId><artifactId>paper-api</artifactId><version>1.21.4-R0.1-SNAPSHOT</version><scope>provided</scope></dependency>\n  </dependencies>\n</project>\n";
const FABRIC_GRADLE: &str = "plugins { id(\"java\") }\ndependencies {\n    implementation(\"net.fabricmc:fabric-loader:0.17.2\")\n}\n";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture(settings: &str, files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    for (path, text) in files {
        write(&root, path, text);
    }
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    Fixture {
        _dir: dir,
        root,
        config,
    }
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn ide(f: &Fixture) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    // Polling, so changes are seen whatever the platform watcher delivers
    // in the test environment.
    options.watch.native = false;
    options.watch.poll_interval = Duration::from_millis(50);
    options.watch.debounce = Duration::from_millis(10);
    Ide::new(options)
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Suggestions) -> bool) -> Suggestions {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        // As a frontend does after a manifest changed.
        if matches!(ide.projects(), ProjectsState::NotRequested) {
            let _ = ide.request_projects();
        }
        let now = ide.extension_suggestions();
        if now.ready && !now.reading && done(&now) {
            return now;
        }
        assert!(Instant::now() < deadline, "no {what}: {now:#?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Open the folder and wait for the suggestions discovery starts.
fn open(f: &Fixture) -> (Ide, Suggestions) {
    let mut ide = ide(f);
    ide.open_workspace(&f.root).unwrap();
    ide.request_projects().unwrap();
    let found = wait(&mut ide, "suggestions", |_| true);
    (ide, found)
}

/// Wait until a change in the workspace folder will be seen: it is watched,
/// and a round of polling recorded its project files as they are.
fn watched(ide: &mut Ide, f: &Fixture) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let polls = ide.watch_status().polls;
    while !ide.watch_subscriptions().1.contains(&f.root) || ide.watch_status().polls == polls {
        assert!(Instant::now() < deadline, "the folder is not watched");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn profiles(s: &Suggestions) -> Vec<&str> {
    s.profiles.iter().map(|p| p.id.as_str()).collect()
}

fn suggested(s: &Suggestions) -> Vec<&str> {
    s.open().map(|e| e.id.as_str()).collect()
}

fn notices(ide: &mut Ide) -> Vec<String> {
    ide.take_notices()
        .iter()
        .map(Notice::text)
        .filter(|t| t.starts_with("Suggested"))
        .map(str::to_owned)
        .collect()
}

fn saved(f: &Fixture) -> Settings {
    Settings::load(&f.config.join("settings.toml")).unwrap()
}

/// One extension is off that suits the projects here, so that each test
/// follows one suggestion. Two at once are in the workbench's tests.
const SQL_OFF: &str =
    "disabled_extensions = [\"sorite.sql\"]\nenabled_extensions = [\"sorite.dotnet.efcore\"]\n";

#[test]
fn a_package_fact_suggests_an_extension_once_and_a_person_turns_it_on() {
    let f = fixture(
        SQL_OFF,
        &[
            ("shop/Shop.csproj", EF_PROJECT),
            ("plugin/pom.xml", PAPER_POM),
            ("mod/build.gradle.kts", FABRIC_GRADLE),
        ],
    );
    let (mut ide, found) = open(&f);
    let ids = profiles(&found);
    for id in [
        "sorite.dotnet",
        "sorite.efcore",
        "sorite.java",
        "sorite.minecraft",
    ] {
        assert!(ids.contains(&id), "{id}: {found:#?}");
    }
    for id in ["sorite.python", "sorite.spring", "sorite.git"] {
        assert!(!ids.contains(&id), "{id}: {ids:?}");
    }
    let minecraft = found
        .profiles
        .iter()
        .find(|p| p.id == "sorite.minecraft")
        .unwrap();
    let mut evidence: Vec<String> = minecraft
        .projects
        .iter()
        .flat_map(|p| p.evidence.iter().map(|e| format!("{}: {e}", p.project)))
        .collect();
    evidence.sort();
    assert_eq!(
        evidence,
        [
            "mod: net.fabricmc:fabric-loader 0.17.2",
            "plugin: io.papermc.paper:paper-api 1.21.4-R0.1-SNAPSHOT",
        ]
    );

    // SQL is off, and the only thing to act on. What is on is listed too.
    assert_eq!(suggested(&found), ["sorite.sql"]);
    let sql = found.open().next().unwrap();
    assert_eq!((sql.level, sql.weak), (Level::Recommended, false));
    assert!(sql.reasons[0].0.contains("Entity Framework"));
    let csharp = found
        .extensions
        .iter()
        .find(|e| e.id == "sorite.csharp")
        .unwrap();
    assert_eq!(csharp.availability, Availability::On);
    assert_eq!(csharp.level, Level::Baseline);

    // Nothing changed by itself; one notice, never again for this folder.
    assert!(ide.settings().disabled_extensions.contains("sorite.sql"));
    assert_eq!(
        notices(&mut ide),
        ["Suggested for this workspace: SQL. Review them in the Extensions window."]
    );
    ide.request_extension_suggestions();
    wait(&mut ide, "a second read", |_| true);
    assert!(notices(&mut ide).is_empty());
    drop(ide);
    let (mut ide, found) = open(&f);
    assert_eq!(suggested(&found), ["sorite.sql"]);
    assert!(notices(&mut ide).is_empty(), "not repeated at every open");

    // The person's choice is an ordinary preference for this workspace.
    let results = ide.turn_on_extensions(&["sorite.sql".into()], EnablementScope::Workspace);
    assert_eq!(results, [("sorite.sql".to_owned(), Ok(()))]);
    assert!(suggested(&ide.extension_suggestions()).is_empty());
    let settings = saved(&f);
    assert!(
        settings.disabled_extensions.contains("sorite.sql"),
        "the choice for other workspaces stays"
    );
    assert_eq!(settings.workspace_extensions.len(), 1);
    // A second one that is not there fails alone.
    let results = ide.turn_on_extensions(
        &["acme.missing".into(), "sorite.rainbow-brackets".into()],
        EnablementScope::Workspace,
    );
    assert!(results[0].1.is_err());
    assert_eq!(results[1].1, Ok(()));
}

/// A project whose package goes loses the suggestion; the extension the
/// person turned on for it stays on.
#[test]
fn suggestions_follow_the_manifest_and_disable_nothing() {
    let f = fixture(SQL_OFF, &[("Shop.csproj", PLAIN_PROJECT)]);
    let (mut ide, found) = open(&f);
    assert!(suggested(&found).is_empty(), "{found:#?}");
    assert!(profiles(&found).contains(&"sorite.dotnet"));

    watched(&mut ide, &f);
    write(&f.root, "Shop.csproj", EF_PROJECT);
    wait(&mut ide, "the suggestion", |s| {
        suggested(s) == ["sorite.sql"]
    });
    ide.turn_on_extensions(&["sorite.sql".into()], EnablementScope::Global);
    write(&f.root, "Shop.csproj", PLAIN_PROJECT);
    wait(&mut ide, "the reason to go", |s| {
        !profiles(s).contains(&"sorite.efcore")
    });
    assert!(ide.extensions().get("sorite.sql").unwrap().is_enabled());
}

/// With its language extension off there is no project model to ask. The
/// file names still say what the folder may be, marked as such, with no
/// notice; nothing depends on the suggested extension being on.
#[test]
fn a_language_that_is_off_is_found_by_file_names_only() {
    let f = fixture(
        "disabled_extensions = [\"sorite.python\"]\n",
        &[("pyproject.toml", "[project]\nname = \"x\"\n")],
    );
    let (mut ide, found) = open(&f);
    let python = found
        .profiles
        .iter()
        .find(|p| p.id == "sorite.python")
        .unwrap();
    assert!(python.weak());
    assert_eq!(suggested(&found), ["sorite.python"]);
    assert!(found.open().all(|e| e.weak));
    assert!(notices(&mut ide).is_empty());
}

#[test]
fn putting_a_suggestion_away_lasts_as_long_as_the_person_said() {
    let f = fixture(SQL_OFF, &[("Shop.csproj", EF_PROJECT)]);
    let (mut ide, _) = open(&f);
    let hidden = |ide: &Ide| {
        ide.extension_suggestions()
            .extensions
            .iter()
            .find(|e| e.id == "sorite.sql")
            .unwrap()
            .hidden
    };
    ide.dismiss_extension_suggestion("sorite.sql").unwrap();
    assert_eq!(hidden(&ide), Some(Hidden::Dismissed));
    drop(ide);
    let (ide, found) = open(&f);
    assert!(suggested(&found).is_empty(), "kept over a restart");
    // Another profile names it: it is suggested again.
    drop(ide);
    write(
        &f.root,
        "web/pom.xml",
        &PAPER_POM
            .replace("io.papermc.paper", "jakarta.persistence")
            .replace("paper-api", "jakarta.persistence-api")
            .replace("1.21.4-R0.1-SNAPSHOT", "3.2.0"),
    );
    let (mut ide, found) = open(&f);
    assert_eq!(suggested(&found), ["sorite.sql"], "{found:#?}");
    ide.never_suggest_extension("sorite.sql").unwrap();
    assert_eq!(hidden(&ide), Some(Hidden::Never));
    // Elsewhere it is still suggested.
    let other = fixture("", &[("Other.csproj", EF_PROJECT)]);
    ide.open_workspace(&other.root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "the other folder", |s| {
        suggested(s) == ["sorite.sql"]
    });
    ide.open_workspace(&f.root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "the first folder", |s| suggested(s).is_empty());
    ide.reset_extension_suggestions().unwrap();
    assert_eq!(hidden(&ide), None);
}

/// A repository's file can name extensions and nothing else.
#[test]
fn a_repositorys_advice_changes_nothing_by_itself() {
    let f = fixture(
        SQL_OFF,
        &[
            ("Shop.csproj", EF_PROJECT),
            (
                ".sorite/extensions.toml",
                "format = 1\nprofiles = [\"sorite.reading\", \"acme.unknown\"]\nrecommend = [\"acme.lint\", \"sorite.todo-highlights\"]\nexclude = [\"sorite.sql\"]\n",
            ),
        ],
    );
    let before = saved(&f);
    let (mut ide, found) = open(&f);
    let reading = found
        .profiles
        .iter()
        .find(|p| p.id == "sorite.reading")
        .unwrap();
    assert_eq!(reading.source, MatchSource::Repository);
    let by = |id: &str| found.extensions.iter().find(|e| e.id == id).unwrap();
    assert_eq!(by("acme.lint").availability, Availability::NotInstalled);
    assert_eq!(by("acme.lint").reasons[0].0, "This repository");
    assert_eq!(by("sorite.sql").hidden, Some(Hidden::Repository));
    assert!(suggested(&found).is_empty(), "{:?}", suggested(&found));
    assert!(found.problems.iter().any(|p| p.contains("acme.unknown")));
    assert!(notices(&mut ide).is_empty());
    assert_eq!(saved(&f), before, "no setting changed");
    assert!(!ide.extensions().get("sorite.sql").unwrap().is_enabled());

    // More than names: the whole file is left out, and said so.
    write(
        &f.root,
        ".sorite/extensions.toml",
        "format = 1\nexclude = [\"sorite.sql\"]\nenable = [\"sorite.sql\"]\n",
    );
    let found = wait(&mut ide, "the refusal", |s| {
        s.problems.iter().any(|p| p.contains("enable"))
    });
    assert_eq!(
        suggested(&found),
        ["sorite.sql"],
        "its exclusion is gone too"
    );
}

#[cfg(unix)]
#[test]
fn advice_behind_a_link_is_not_read() {
    let f = fixture("", &[("Shop.csproj", PLAIN_PROJECT)]);
    let outside = f.config.join("outside.toml");
    fs::write(&outside, "format = 1\nrecommend = [\"acme.lint\"]\n").unwrap();
    fs::create_dir_all(f.root.join(".sorite")).unwrap();
    std::os::unix::fs::symlink(&outside, f.root.join(".sorite/extensions.toml")).unwrap();
    let (_ide, found) = open(&f);
    assert!(found.extensions.iter().all(|e| e.id != "acme.lint"));
}

#[test]
fn a_persons_profile_is_exported_reviewed_and_imported() {
    let f = fixture(
        "enabled_extensions = [\"sorite.rainbow-indents\"]\n",
        &[("Shop.csproj", PLAIN_PROJECT)],
    );
    let (ide, _) = open(&f);
    let file = f.config.join("team.toml");
    assert_eq!(ide.export_extension_profile(&file, "Team set").unwrap(), 1);
    drop(ide);

    let g = fixture("", &[("Shop.csproj", PLAIN_PROJECT)]);
    let (mut ide, _) = open(&g);
    assert!(
        ide.export_extension_profile(&g.config.join("none.toml"), "x")
            .is_err(),
        "only defaults are on"
    );
    let read = ide.check_profile_file(&file).unwrap();
    assert_eq!(
        (read[0].id.as_str(), read[0].name.as_str()),
        ("user.team-set", "Team set")
    );
    ide.import_extension_profiles(&read).unwrap();
    assert!(
        ide.import_extension_profiles(&read).is_err(),
        "not replaced"
    );
    wait(&mut ide, "the profile", |_| true);
    let plan = ide.extension_profile_plan("user.team-set").unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].1.availability, Availability::Off);
    assert!(plan[0].1.can_turn_on());
    assert!(
        !ide.extensions()
            .get("sorite.rainbow-indents")
            .unwrap()
            .is_enabled(),
        "importing turns nothing on"
    );
    for (text, what) in [
        ("format = 1\n", "no profile"),
        (
            "format = 1\n[[profile]]\nid = \"sorite.x\"\nname = \"x\"\nkind = \"user\"\n",
            "belong to Sorite",
        ),
        ("format = 7\n", "format 7"),
    ] {
        fs::write(&file, text).unwrap();
        let why = ide.check_profile_file(&file).unwrap_err();
        assert!(why.contains(what), "{why}");
    }
}

/// Another folder is opened while the first is read: its result is never
/// shown for the second, and nothing is left running.
#[test]
fn a_result_for_another_folder_is_dropped() {
    let f = fixture(SQL_OFF, &[("Shop.csproj", EF_PROJECT)]);
    let empty = fixture("", &[("notes.txt", "")]);
    let mut ide = ide(&f);
    for _ in 0..20 {
        ide.open_workspace(&f.root).unwrap();
        ide.request_extension_suggestions();
        ide.open_workspace(&empty.root).unwrap();
        assert!(!ide.extension_suggestions().ready);
        ide.request_extension_suggestions();
        let found = wait(&mut ide, "the empty folder", |_| true);
        assert!(found.profiles.is_empty(), "{found:#?}");
    }
}

/// A project's own files name its frameworks, so its row can show one:
/// the key is a registered one, and it
/// goes with the package that named it.
#[test]
fn a_projects_frameworks_give_it_an_icon() {
    use ide_core::appearance::{Facts, Item};
    use ide_core::contracts::appearance::{AssetRef, Family, ItemKind};

    let django = "[project]\nname = \"shop\"\nversion = \"1\"\ndependencies = [\"django==6.1\", \"sqlalchemy>=2\"]\n";
    let f = fixture("", &[("pyproject.toml", django), ("shop/__init__.py", "")]);
    let badge = |ide: &Ide, id: &str| {
        let keys: Vec<(Family, &str)> = ide
            .project_frameworks(id)
            .iter()
            .map(|f| (Family::Framework, f.id.as_str()))
            .collect();
        let class = ide.appearance().classify(&Facts {
            kind: ItemKind::Project,
            project: &keys,
            ..Facts::default()
        });
        match ide.appearance().resolve(&class, &Item::default()).base {
            AssetRef::Builtin { badge, .. } => badge.map(|b| b.as_str().to_owned()),
            other => panic!("{other:?}"),
        }
    };
    let (mut ide, _) = open(&f);
    let ProjectsState::Ready(report) = ide.projects() else {
        panic!("discovered");
    };
    let id = report.projects[0].id.clone();
    let found: Vec<(String, Option<String>)> = ide
        .project_frameworks(&id)
        .iter()
        .map(|f| (f.id.clone(), f.version.clone()))
        .collect();
    assert_eq!(found[0], ("django".into(), Some("6".into())), "{found:?}");
    assert_eq!(badge(&ide, &id).as_deref(), Some("DJ"));

    watched(&mut ide, &f);
    write(
        &f.root,
        "pyproject.toml",
        "[project]\nname = \"shop\"\nversion = \"1\"\ndependencies = []\n",
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ide.project_frameworks(&id).is_empty() {
        assert!(Instant::now() < deadline, "the framework to go");
        wait(&mut ide, "a result", |_| true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(badge(&ide, &id), None);
}

/// Measurement (P4H-009): when the suggestions of a folder are ready after
/// it opens, and again after a project file changed. Set
/// `SORITE_INDEX_CORPUS` to the folder.
#[test]
#[ignore = "measurement on a corpus entry"]
fn measure_when_suggestions_are_ready() {
    let corpus = std::env::var_os("SORITE_INDEX_CORPUS").expect("SORITE_INDEX_CORPUS");
    let root = ide_core::workspace::canonicalize(Path::new(&corpus)).unwrap();
    for _ in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
        let began = Instant::now();
        ide.open_workspace(&root).unwrap();
        ide.request_projects().unwrap();
        let mut longest = Duration::ZERO;
        for step in ["opened", "changed"] {
            let began = if step == "opened" {
                began
            } else {
                Instant::now()
            };
            let mut projects = None;
            let done = loop {
                let turn = Instant::now();
                ide.poll(turn);
                longest = longest.max(turn.elapsed());
                if matches!(ide.projects(), ide_core::ProjectsState::Ready(_)) {
                    projects.get_or_insert_with(|| began.elapsed());
                }
                let now = ide.extension_suggestions();
                if projects.is_some() && now.ready && !now.reading {
                    break began.elapsed();
                }
                assert!(began.elapsed() < Duration::from_secs(60));
                std::thread::sleep(Duration::from_millis(1));
            };
            println!(
                "{step}: projects after {projects:?}, suggestions after {done:?}, longest turn {longest:?}"
            );
            ide.drop_project_discovery_for_test();
            ide.request_projects().unwrap();
        }
    }
}
