//! New projects from templates (Phase 3 035): the bundled providers, a
//! synthetic second registrant, refusal of unsafe scaffolds, never
//! writing into an existing folder, and nothing run.

use std::fs;
use std::sync::Arc;

use ide_core::config::ConfigPaths;
use ide_core::project_templates::CreatedProject;
use ide_core::{Ide, IdeOptions};
use ide_languages::project_templates::{
    CONTRACT_VERSION, ProjectTemplate, Registration, Scaffold, ScaffoldFile, TemplateProvider,
};

#[derive(Debug)]
struct Synthetic {
    id: &'static str,
    path: &'static str,
    version: ide_contracts::ContractVersion,
}

impl TemplateProvider for Synthetic {
    fn id(&self) -> &str {
        self.id
    }
    fn label(&self) -> &str {
        "Synthetic"
    }
    fn contract_version(&self) -> ide_contracts::ContractVersion {
        self.version
    }
    fn templates(&self) -> Vec<ProjectTemplate> {
        vec![ProjectTemplate {
            id: "one".into(),
            name: "One file".into(),
            description: String::new(),
            languages: vec!["synthetic".into()],
            kind: ide_languages::project_templates::TemplateKind::Files,
        }]
    }
    fn scaffold(&self, _template: &str, name: &str) -> Result<Scaffold, String> {
        Ok(Scaffold {
            files: vec![ScaffoldFile {
                path: self.path.into(),
                text: format!("{name}\n"),
            }],
            open: None,
        })
    }
}

fn synthetic(id: &'static str, path: &'static str) -> Registration {
    Registration::built_in(
        "test.synthetic",
        Arc::new(Synthetic {
            id,
            path,
            version: CONTRACT_VERSION,
        }),
    )
}

fn ide(dir: &tempfile::TempDir) -> Ide {
    Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))))
}

#[test]
fn bundled_templates_make_a_project_that_opens_and_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide(&dir);
    let ids: Vec<String> = ide.project_templates().into_iter().map(|t| t.id).collect();
    for expected in [
        "sorite.templates/basic#empty",
        "sorite.rust/project#binary",
        "sorite.rust/project#library",
        "sorite.python/project#application",
        "sorite.javascript/project#node",
    ] {
        assert!(ids.iter().any(|i| i == expected), "{expected} in {ids:?}");
    }

    let parent = dir.path().join("work");
    fs::create_dir(&parent).unwrap();
    let CreatedProject { path, open } = ide
        .create_project("sorite.rust/project#binary", "hello-app", &parent)
        .unwrap();
    assert_eq!(path.file_name().unwrap(), "hello-app");
    assert!(
        fs::read_to_string(path.join("Cargo.toml"))
            .unwrap()
            .contains("name = \"hello-app\"")
    );
    assert_eq!(open, Some(path.join("src").join("main.rs")));
    assert!(open.unwrap().is_file());
    // Only the project: no staging folder is left behind, no target/.
    let left: Vec<_> = fs::read_dir(&parent).unwrap().collect();
    assert_eq!(left.len(), 1);
    assert!(!path.join("target").exists());
    assert_eq!(ide.services_spawned(), 0);

    ide.open_workspace(&path).unwrap();
    assert_eq!(ide.recent_projects()[0].entry.name, "hello-app");
}

#[test]
fn an_existing_folder_bad_names_and_unknown_templates_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide(&dir);
    let parent = dir.path().join("work");
    fs::create_dir_all(parent.join("taken")).unwrap();
    fs::write(parent.join("taken").join("keep.txt"), "mine").unwrap();
    let t = "sorite.templates/basic#empty";
    let err = ide.create_project(t, "taken", &parent).unwrap_err();
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(
        fs::read_to_string(parent.join("taken").join("keep.txt")).unwrap(),
        "mine"
    );
    assert!(ide.create_project(t, "../escape", &parent).is_err());
    assert!(
        ide.create_project(t, "ok", std::path::Path::new("relative"))
            .is_err()
    );
    assert!(
        ide.create_project("sorite.templates/basic#nope", "ok", &parent)
            .is_err()
    );
    assert!(ide.create_project("nope", "ok", &parent).is_err());
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 1, "nothing made");
}

#[test]
fn a_second_registrant_is_admitted_and_an_unsafe_scaffold_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide(&dir);
    assert!(ide.register_project_template_provider(synthetic("good", "notes/a.txt")));
    assert!(ide.register_project_template_provider(synthetic("escaping", "../outside.txt")));
    // Duplicate id and a newer contract are refused, with a reason.
    assert!(!ide.register_project_template_provider(synthetic("good", "x")));
    let newer = Registration::built_in(
        "test.synthetic",
        Arc::new(Synthetic {
            id: "future",
            path: "x",
            version: ide_contracts::ContractVersion::new(CONTRACT_VERSION.major + 1, 0),
        }),
    );
    assert!(!ide.register_project_template_provider(newer));
    let reasons: Vec<String> = ide
        .project_template_refusals()
        .iter()
        .map(|r| r.reason.clone())
        .collect();
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(reasons[1].contains("contract version"), "{reasons:?}");

    let parent = dir.path().join("work");
    fs::create_dir(&parent).unwrap();
    let made = ide
        .create_project("test.synthetic/good#one", "syn", &parent)
        .unwrap();
    assert_eq!(
        fs::read_to_string(made.path.join("notes").join("a.txt")).unwrap(),
        "syn\n"
    );

    let err = ide
        .create_project("test.synthetic/escaping#one", "esc", &parent)
        .unwrap_err();
    assert!(err.contains("unsafe path"), "{err}");
    assert!(!dir.path().join("outside.txt").exists());
    assert!(!parent.join("esc").exists());
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
}

// ---- Tool-based templates (035 amendment) -----------------------------------

use ide_core::project_templates::{GeneratorRunId, GeneratorState};
use ide_languages::project_templates::{ToolTemplate, ToolTemplates};

fn wait_generator(ide: &mut Ide, id: GeneratorRunId) -> GeneratorState {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        ide.poll(std::time::Instant::now());
        let run = ide
            .project_generator_runs()
            .into_iter()
            .find(|r| r.id == id)
            .expect("the run is listed");
        if run.state != GeneratorState::Running {
            return run.state;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the generator finished"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Nothing but the project may be left in `parent`.
fn only(parent: &std::path::Path, names: &[&str]) {
    let mut found: Vec<String> = fs::read_dir(parent)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    assert_eq!(found, names, "no staging folder is left behind");
}

#[test]
fn cargo_new_runs_only_with_consent_to_the_command_shown() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("projects");
    fs::create_dir(&parent).unwrap();
    let parent = ide_core::workspace::canonicalize(&parent).unwrap();
    let mut ide = ide(&dir);
    let template = "sorite.rust/cargo-new#binary";
    assert!(ide.project_templates().iter().any(|t| t.id == template
        && t.template.kind == ide_languages::project_templates::TemplateKind::Tool));
    // A tool template has no files to write without running.
    assert!(ide.create_project(template, "demo", &parent).is_err());
    // A file template has nothing to preview.
    assert!(
        ide.preview_project_generator("sorite.rust/project#binary", "demo", &parent)
            .is_err()
    );

    let preview = ide
        .preview_project_generator(template, "demo", &parent)
        .unwrap();
    assert_eq!(preview.destination, parent.join("demo"));
    assert!(preview.working_folder.starts_with(&parent));
    assert_ne!(preview.working_folder, preview.destination);
    assert!(preview.program.is_absolute(), "{preview:?}");
    assert!(preview.args.iter().any(|a| a == "--offline"), "{preview:?}");
    assert!(
        preview.args.iter().any(|a| a == "none"),
        "no version control folder"
    );
    assert!(!preview.disclosure.is_empty());
    // Previewing runs nothing and makes nothing.
    only(&parent, &[]);

    // Anything other than what was shown is refused.
    let mut changed = preview.clone();
    changed.args.push("--edition=2015".into());
    assert!(
        ide.run_project_generator(&changed)
            .unwrap_err()
            .contains("changed since it was shown")
    );
    let mut elsewhere = preview.clone();
    elsewhere.program = std::path::PathBuf::from("/bin/sh");
    assert!(ide.run_project_generator(&elsewhere).is_err());
    only(&parent, &[]);

    let id = ide.run_project_generator(&preview).unwrap();
    match wait_generator(&mut ide, id) {
        GeneratorState::Created(created) => {
            assert_eq!(created.path, parent.join("demo"));
            assert_eq!(
                created.open,
                Some(parent.join("demo").join("src").join("main.rs"))
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(parent.join("demo/Cargo.toml").is_file());
    assert!(!parent.join("demo/.git").exists(), "no repository made");
    assert!(!parent.join("demo/target").exists(), "nothing built");
    only(&parent, &["demo"]);
    // Never into an existing folder.
    assert!(
        ide.preview_project_generator(template, "demo", &parent)
            .unwrap_err()
            .contains("already exists")
    );
    // Nothing was opened or trusted.
    assert!(ide.workspace().is_none() && ide.roots().is_empty());
}

static FAILING: ToolTemplates = ToolTemplates {
    id: "failing",
    label: "Failing",
    templates: &[ToolTemplate {
        id: "bad",
        name: "Bad flag",
        description: "",
        languages: &[],
        program: "cargo",
        args: &["new", "--no-such-flag", "{{name}}"],
        env: &[],
        open: None,
        disclosure: &["fails"],
    }],
};

#[test]
fn a_failing_or_cancelled_generator_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let parent = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("p");
    fs::create_dir(&parent).unwrap();
    let mut ide = ide(&dir);
    assert!(
        ide.register_project_template_provider(Registration::built_in(
            "test.tools",
            Arc::new(&FAILING),
        ))
    );
    let preview = ide
        .preview_project_generator("test.tools/failing#bad", "demo", &parent)
        .unwrap();
    let id = ide.run_project_generator(&preview).unwrap();
    match wait_generator(&mut ide, id) {
        GeneratorState::Failed(reason) => assert!(reason.contains("cargo"), "{reason}"),
        other => panic!("{other:?}"),
    }
    let run = ide.project_generator_runs().pop().unwrap();
    assert!(!run.output.is_empty(), "the tool's own message is kept");
    only(&parent, &[]);
}

#[cfg(unix)]
static UNIX_TOOLS: ToolTemplates = ToolTemplates {
    id: "unix",
    label: "Unix",
    templates: &[
        ToolTemplate {
            id: "slow",
            name: "Slow",
            description: "",
            languages: &[],
            program: "sh",
            args: &["-c", "mkdir {{name}} && sleep 60"],
            env: &[],
            open: None,
            disclosure: &["sleeps"],
        },
        ToolTemplate {
            id: "link",
            name: "Link",
            description: "",
            languages: &[],
            program: "sh",
            args: &["-c", "mkdir {{name}} && ln -s / {{name}}/root"],
            env: &[],
            open: None,
            disclosure: &["links"],
        },
    ],
};

#[cfg(unix)]
#[test]
fn a_generator_is_cancellable_and_a_project_with_links_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let parent = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("p");
    fs::create_dir(&parent).unwrap();
    let mut ide = ide(&dir);
    assert!(
        ide.register_project_template_provider(Registration::built_in(
            "test.tools",
            Arc::new(&UNIX_TOOLS),
        ))
    );
    let preview: ide_core::project_templates::GeneratorPreview = ide
        .preview_project_generator("test.tools/unix#slow", "demo", &parent)
        .unwrap();
    let id = ide.run_project_generator(&preview).unwrap();
    // One run per destination.
    assert!(ide.run_project_generator(&preview).is_err());
    std::thread::sleep(std::time::Duration::from_millis(300));
    ide.cancel_project_generator(id);
    assert_eq!(wait_generator(&mut ide, id), GeneratorState::Cancelled);
    only(&parent, &[]);

    let preview = ide
        .preview_project_generator("test.tools/unix#link", "demo", &parent)
        .unwrap();
    let id = ide.run_project_generator(&preview).unwrap();
    match wait_generator(&mut ide, id) {
        GeneratorState::Failed(reason) => assert!(reason.contains("symbolic link"), "{reason}"),
        other => panic!("{other:?}"),
    }
    only(&parent, &[]);
}

#[test]
#[ignore = "needs the .NET SDK; run with --ignored"]
fn dotnet_new_makes_a_console_project_without_restoring() {
    let dir = tempfile::tempdir().unwrap();
    let parent = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("p");
    fs::create_dir(&parent).unwrap();
    let mut ide = ide(&dir);
    let preview =
        match ide.preview_project_generator("sorite.dotnet/dotnet-new#console", "Demo", &parent) {
            Ok(preview) => preview,
            Err(e) => {
                assert!(
                    std::env::var_os("TEMPLATES_REAL_REQUIRED").is_none(),
                    "the .NET SDK is needed here: {e}"
                );
                eprintln!("dotnet not found; skipped");
                return;
            }
        };
    assert!(preview.args.iter().any(|a| a == "--no-restore"));
    assert!(preview.args.iter().any(|a| a == "--no-update-check"));
    let id = ide.run_project_generator(&preview).unwrap();
    match wait_generator(&mut ide, id) {
        GeneratorState::Created(created) => {
            assert!(created.path.join("Demo.csproj").is_file());
            assert!(created.open.is_some_and(|o| o.ends_with("Program.cs")));
        }
        other => panic!("{other:?}"),
    }
    assert!(!parent.join("Demo/obj").exists(), "not restored");
    only(&parent, &["Demo"]);
}
