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
