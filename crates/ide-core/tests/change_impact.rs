//! P4-030: change impact. For the working changes of a Git repository
//! holding a two-crate Cargo workspace, the analysis lists the changed
//! declarations (with the public ones as API changes), the crate that
//! depends on the changed one from the project model, the files of that
//! crate naming the changed symbols, and what it could not compare. A
//! revision is analysed from the repository alone; cancelling stops it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::change_impact::{
    ApiChange, Confidence, ImpactReport, ImpactSource, ImpactState, SymbolChange,
};
use ide_core::config::ConfigPaths;
use ide_core::watch::WatchLimits;
use ide_core::{Ide, IdeOptions};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

const CORE: &str = "pub fn total(values: &[i32]) -> i32 {\n    values.iter().sum()\n}\n\npub fn average(values: &[i32]) -> i32 {\n    total(values) / values.len() as i32\n}\n\nfn helper() -> i32 {\n    1\n}\n\npub fn obsolete() {}\n";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("ws");
    let write = |rel: &str, text: &str| {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"core\", \"app\", \"other\"]\nresolver = \"2\"\n",
    );
    write(
        "core/Cargo.toml",
        "[package]\nname = \"core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write("core/src/lib.rs", CORE);
    write(
        "app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\ncore = { path = \"../core\" }\n",
    );
    write(
        "app/src/main.rs",
        "fn main() {\n    println!(\"{}\", core::average(&[1, 2]));\n}\n",
    );
    write("app/src/unrelated.rs", "pub fn nothing() {}\n");
    write(
        "other/Cargo.toml",
        "[package]\nname = \"other\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    // Names `total` but depends on nothing: not a dependent.
    write("other/src/lib.rs", "pub fn total() -> i32 {\n    0\n}\n");
    write("notes.bin", "\u{0}\u{1}");
    git(&root, &["init", "-q"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "init"]);
    let mut options = IdeOptions::new(ConfigPaths::at(root.parent().unwrap().join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.watch = WatchLimits {
        debounce: Duration::from_millis(20),
        poll_interval: Duration::from_millis(100),
        ..WatchLimits::default()
    };
    options.vcs.debounce = Duration::from_millis(20);
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    ide.set_setting(
        "experiments.change_impact",
        &ide_core::settings_catalogue::SettingScope::Application,
        serde_json::json!(true),
    )
    .unwrap();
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
            if done(&self.ide) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:?} {:?}",
                self.ide.projects(),
                self.ide
                    .project_model()
                    .projects
                    .iter()
                    .map(|p| p.id().to_owned())
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn report(&mut self) -> std::sync::Arc<ImpactReport> {
        self.settle("the analysis", |ide| {
            !matches!(
                ide.change_impact().map(|v| &v.state),
                Some(ImpactState::Computing)
            )
        });
        match &self.ide.change_impact().unwrap().state {
            ImpactState::Ready(r) => r.clone(),
            other => panic!("analysis did not finish: {other:?}"),
        }
    }

    /// Edit `core`: change `total`'s signature, `helper`'s body, remove
    /// `obsolete`, add `median`.
    fn edit_core(&mut self) {
        let edited = CORE
            .replace(
                "pub fn total(values: &[i32]) -> i32",
                "pub fn total(values: &[i64]) -> i64",
            )
            .replace("    1\n", "    2\n")
            .replace("pub fn obsolete() {}\n", "pub fn median() {}\n");
        fs::write(self.root.join("core/src/lib.rs"), edited).unwrap();
        fs::write(self.root.join("notes.bin"), "\u{0}\u{2}").unwrap();
        self.ide.vcs_activate();
        let root = self.root.clone();
        self.settle("the changes", move |ide| {
            ide.vcs_repositories()
                .iter()
                .any(|r| ide.vcs_changes(&r.provider, &r.root).len() == 2 && r.root == root)
        });
        self.settle("the project model", |ide| {
            ide.project_model().projects.len() == 1
        });
    }
}

fn project(id: &Option<String>) -> &str {
    id.as_deref().unwrap_or("-")
}

#[test]
fn working_changes_list_symbols_api_changes_dependent_projects_and_files() {
    let mut f = fixture();
    f.edit_core();
    f.ide
        .request_change_impact(ImpactSource::WorkingChanges)
        .unwrap();
    let report = f.report();
    let lib = f.root.join("core/src/lib.rs");
    let by = |name: &str| {
        report
            .symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("{name} missing: {:#?}", report.symbols))
    };
    assert_eq!(by("total").change, SymbolChange::Signature);
    assert_eq!(by("total").api, Some(ApiChange::MaybeBreaking));
    assert_eq!(by("total").path, lib);
    assert!(
        project(&by("total").project).contains("core"),
        "{:?}",
        by("total")
    );
    assert_eq!(by("helper").change, SymbolChange::Body);
    assert_eq!(by("helper").api, None);
    assert_eq!(by("obsolete").api, Some(ApiChange::Breaking));
    assert_eq!(by("median").api, Some(ApiChange::Addition));
    assert!(
        report.symbols.iter().all(|s| s.name != "average"),
        "untouched: {:#?}",
        report.symbols
    );
    assert_eq!(report.api_changes().count(), 3);
    // The binary file is not compared, and says so.
    assert!(
        report.skipped.iter().any(|(p, _)| p.ends_with("notes.bin")),
        "{:?}",
        report.skipped
    );
    // app depends on core; other does not.
    assert_eq!(report.projects.len(), 1, "{:?}", report.projects);
    assert!(report.projects[0].project.contains("app"));
    assert_eq!(report.projects[0].confidence, Confidence::Structural);
    // app/src/main.rs names `total`? No: it names `average`, which did
    // not change. Only files naming a changed name are listed, and only in
    // core and its dependents.
    let paths: Vec<&Path> = report.dependents.iter().map(|d| d.path.as_path()).collect();
    assert!(
        !paths.iter().any(|p| p.starts_with(f.root.join("other"))),
        "other is not a dependent: {paths:?}"
    );
    assert!(
        !paths.contains(&lib.as_path()),
        "changed files are not listed"
    );
    // Make app name a changed symbol: it is listed with the line.
    fs::write(
        f.root.join("app/src/main.rs"),
        "fn main() {\n    println!(\"{}\", core::average(&[1, 2]));\n    let _ = core::total(&[3]);\n}\n",
    )
    .unwrap();
    // Commit it so only core is changed again (the changed files stay
    // core/src/lib.rs and notes.bin; main.rs is read from disk).
    git(&f.root, &["add", "app/src/main.rs"]);
    git(&f.root, &["commit", "-q", "-m", "use total"]);
    f.ide
        .request_change_impact(ImpactSource::WorkingChanges)
        .unwrap();
    let report = f.report();
    let main = report
        .dependents
        .iter()
        .find(|d| d.path.ends_with("app/src/main.rs"))
        .unwrap_or_else(|| panic!("{:#?}", report.dependents));
    assert_eq!(main.names, ["total"]);
    assert_eq!(main.line, 2);
    assert_eq!(main.preview, "let _ = core::total(&[3]);");
    assert_eq!(main.confidence, Confidence::ModuleMatch);
    assert!(project(&main.project).contains("app"));
    assert!(
        report
            .dependents
            .iter()
            .all(|d| !d.path.ends_with("unrelated.rs")),
        "{:#?}",
        report.dependents
    );
}

#[test]
fn files_that_likely_use_a_changed_symbol_come_first() {
    let mut f = fixture();
    // Eleven files have the name by chance, one uses the changed module,
    // and one of the notes has it too.
    for i in 0..11 {
        fs::write(
            f.root.join(format!("app/src/a{i}.rs")),
            "pub fn sum() -> i32 {\n    let total = 1;\n    total\n}\n",
        )
        .unwrap();
    }
    fs::write(
        f.root.join("app/src/z.rs"),
        "use core::total;\n\npub fn z() -> i32 {\n    total(&[1])\n}\n",
    )
    .unwrap();
    fs::write(f.root.join("app/src/old.rs"), "// see obsolete\n").unwrap();
    fs::write(f.root.join("app/notes.txt"), "obsolete\n").unwrap();
    git(&f.root, &["add", "app"]);
    git(&f.root, &["commit", "-q", "-m", "more"]);
    f.edit_core();
    f.ide
        .request_change_impact(ImpactSource::WorkingChanges)
        .unwrap();
    let report = f.report();
    let of = |name: &str| {
        let at = report
            .dependents
            .iter()
            .position(|d| d.path.ends_with(name))
            .unwrap_or_else(|| panic!("{name}: {:#?}", report.dependents));
        (at, report.dependents[at].confidence)
    };
    assert_eq!(of("app/src/z.rs").1, Confidence::ModuleMatch);
    assert_eq!(of("app/src/old.rs").1, Confidence::RareName);
    assert!(of("app/src/z.rs").0 < 2 && of("app/src/old.rs").0 < 2);
    // Nothing is left out: the others follow.
    assert_eq!(of("app/src/a0.rs").1, Confidence::NameMatch);
    assert_eq!(of("app/notes.txt").1, Confidence::NameMatch);
    assert_eq!(report.dependents.len(), 14);
}

#[test]
fn a_name_private_to_its_file_says_nothing_about_others() {
    let mut f = fixture();
    fs::write(f.root.join("app/src/own.rs"), "fn helper() {}\n").unwrap();
    git(&f.root, &["add", "app"]);
    git(&f.root, &["commit", "-q", "-m", "a helper of its own"]);
    f.edit_core();
    let lib = f.root.join("core/src/lib.rs");
    let text = fs::read_to_string(&lib).unwrap();
    fs::write(&lib, text.replace("fn helper()", "fn helper(_: u8)")).unwrap();
    f.ide
        .request_change_impact(ImpactSource::WorkingChanges)
        .unwrap();
    let report = f.report();
    let own = report
        .dependents
        .iter()
        .find(|d| d.path.ends_with("app/src/own.rs"))
        .unwrap_or_else(|| panic!("{:#?}", report.dependents));
    assert_eq!(own.names, ["helper"]);
    assert_eq!(own.confidence, Confidence::NameMatch);
}

#[test]
fn a_revision_is_analysed_from_the_repository_alone() {
    let mut f = fixture();
    f.edit_core();
    git(&f.root, &["commit", "-q", "-am", "edit core"]);
    let head = git(&f.root, &["rev-parse", "HEAD"]);
    // The working tree moves on: the revision's own contents are used.
    fs::write(f.root.join("core/src/lib.rs"), "pub fn later() {}\n").unwrap();
    f.ide
        .request_change_impact(ImpactSource::Revision {
            repo: f.root.clone(),
            revision: head,
            paths: Vec::new(),
        })
        .unwrap();
    let report = f.report();
    let names: Vec<(&str, SymbolChange)> = report
        .symbols
        .iter()
        .map(|s| (s.name.as_str(), s.change))
        .collect();
    assert!(
        names.contains(&("total", SymbolChange::Signature)),
        "{names:?}"
    );
    assert!(
        names.contains(&("obsolete", SymbolChange::Removed)),
        "{names:?}"
    );
    assert!(!names.iter().any(|(n, _)| *n == "later"), "{names:?}");
}

#[test]
fn nothing_runs_until_asked_and_cancelling_stops_the_analysis() {
    let mut f = fixture();
    assert!(f.ide.change_impact().is_none());
    // Off: the experiment says where to turn it on.
    f.ide
        .set_setting(
            "experiments.change_impact",
            &ide_core::settings_catalogue::SettingScope::Application,
            serde_json::json!(false),
        )
        .unwrap();
    let off = f
        .ide
        .request_change_impact(ImpactSource::WorkingChanges)
        .unwrap_err();
    assert!(off.contains("experiment"), "{off}");
    f.ide
        .set_setting(
            "experiments.change_impact",
            &ide_core::settings_catalogue::SettingScope::Application,
            serde_json::json!(true),
        )
        .unwrap();
    // No changes: refused with the reason.
    f.ide.vcs_activate();
    f.settle("discovery", |ide| !ide.vcs_repositories().is_empty());
    let err = f
        .ide
        .request_change_impact(ImpactSource::WorkingChanges)
        .unwrap_err();
    assert!(err.contains("no changed files"), "{err}");
    assert!(
        f.ide
            .request_change_impact(ImpactSource::Refactoring)
            .unwrap_err()
            .contains("no refactoring preview")
    );
    f.edit_core();
    f.ide
        .request_change_impact(ImpactSource::WorkingChanges)
        .unwrap();
    f.ide.cancel_change_impact();
    assert_eq!(f.ide.change_impact().unwrap().state, ImpactState::Cancelled);
    f.ide.clear_change_impact();
    assert!(f.ide.change_impact().is_none());
}

#[test]
fn a_refactoring_preview_is_analysed_before_it_is_applied() {
    use ide_core::transaction::{
        ChangeKind, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
    };
    let mut f = fixture();
    fs::write(
        f.root.join("app/src/main.rs"),
        "fn main() {\n    let _ = core::total(&[3]);\n}\n",
    )
    .unwrap();
    f.settle("the project model", |ide| {
        ide.project_model().projects.len() == 1
    });
    let lib = f.root.join("core/src/lib.rs");
    // Rename `total` in its declaration only (the preview the person sees
    // may leave uses out; the analysis lists who still names it).
    let at = CORE.find("total").unwrap();
    let proposal = EditProposal {
        kind: ChangeKind::Semantic,
        title: "Rename total".into(),
        source: ProposalSource::LanguageServer("test".into()),
        explanation: String::new(),
        evidence: Vec::new(),
        resources: Vec::new(),
        changes: vec![FileChange {
            target: ChangeTarget::File {
                path: lib.clone(),
                version: None,
            },
            edits: vec![TextChange::chars(at..at + 5, "sum_of").expecting("total")],
        }],
    };
    f.ide.open_refactoring(proposal).unwrap();
    f.ide
        .request_change_impact(ImpactSource::Refactoring)
        .unwrap();
    let report = f.report();
    assert_eq!(report.files, std::slice::from_ref(&lib));
    let changes: Vec<(&str, Option<ApiChange>)> = report
        .symbols
        .iter()
        .map(|s| (s.name.as_str(), s.api))
        .collect();
    assert!(
        changes.contains(&("total", Some(ApiChange::Breaking))),
        "{changes:?}"
    );
    assert!(
        changes.contains(&("sum_of", Some(ApiChange::Addition))),
        "{changes:?}"
    );
    let main = report
        .dependents
        .iter()
        .find(|d| d.path.ends_with("app/src/main.rs"))
        .unwrap_or_else(|| panic!("{:#?}", report.dependents));
    assert_eq!(main.names, ["total"]);
    // Nothing was applied.
    assert_eq!(fs::read_to_string(&lib).unwrap(), CORE);
}

#[test]
fn an_upgrade_preview_lists_links_usages_and_what_is_not_known() {
    let mut f = fixture();
    fs::write(
        f.root.join("app/src/main.rs"),
        "use serde_json::Value;\n\nfn main() {\n    let _: Value = serde_json::from_str(\"1\").unwrap();\n}\n",
    )
    .unwrap();
    // A different crate whose name ends the same is not a use.
    fs::write(f.root.join("other/src/lib.rs"), "use my_serde_json::X;\n").unwrap();
    f.settle("the project model", |ide| {
        ide.project_model().projects.len() == 1
    });
    let project = f.ide.project_model().projects[0].id().to_owned();
    assert!(
        f.ide
            .request_change_impact(ImpactSource::Upgrade {
                project: "nope".into(),
                package: "serde_json".into(),
            })
            .unwrap_err()
            .contains("no project")
    );
    f.ide
        .request_change_impact(ImpactSource::Upgrade {
            project: project.clone(),
            package: "serde_json".into(),
        })
        .unwrap();
    let report = f.report();
    assert!(report.symbols.is_empty() && report.files.is_empty());
    let upgrade = report.upgrade.as_ref().expect("an upgrade preview");
    assert_eq!(upgrade.package, "serde_json");
    assert_eq!(upgrade.project, project);
    // No Outdated or Audit answer was asked for: said, not guessed.
    assert_eq!(upgrade.current, None);
    assert!(upgrade.advisories.is_empty());
    let unknown = upgrade.unknown.join("; ");
    assert!(unknown.contains("Outdated"), "{unknown}");
    assert!(unknown.contains("Audit"), "{unknown}");
    assert!(unknown.contains("API differences"), "{unknown}");
    assert!(
        upgrade
            .links
            .iter()
            .any(|(_, url)| url == "https://crates.io/crates/serde_json"),
        "{:?}",
        upgrade.links
    );
    let paths: Vec<&Path> = upgrade.usages.iter().map(|u| u.path.as_path()).collect();
    assert_eq!(
        paths,
        [f.root.join("app/src/main.rs").as_path()],
        "{:#?}",
        upgrade.usages
    );
    assert_eq!(upgrade.usages[0].line, 0);
    assert_eq!(upgrade.usages[0].preview, "use serde_json::Value;");
    assert_eq!(upgrade.usages[0].confidence, Confidence::NameMatch);
}
