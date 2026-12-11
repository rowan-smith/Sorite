//! The native run configuration editor's model against a real core
//! (after NF-018, U15): forms are saved through the core into the shared
//! or private file, secrets go to the secrets file and never come back
//! into a form, renames keep the selection, changed forms ask before
//! they are left, and the selector and status item follow the core.

use std::fs;
use std::path::PathBuf;

use ide_core::config::ConfigPaths;
use ide_core::run_sessions::RunMode;
use ide_core::runconfig::{RunKind, Scope};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::run_configs::{Confirm, Editor, EnvRow, selector, status_item};

struct Rig {
    ide: Ide,
    root: PathBuf,
    config: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.py"), "print('hi')\n").unwrap();
    let config = base.join("config");
    let mut options = IdeOptions::new(ConfigPaths::at(config.clone()));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Rig {
        ide,
        root,
        config,
        _dir: dir,
    }
}

#[test]
fn a_new_shared_command_is_saved_to_the_project_file_and_selected() {
    let mut r = rig();
    let mut editor = Editor::open(&r.ide);
    assert!(editor.draft.is_none());
    editor.create(&r.ide, RunKind::Custom);
    let taken = Editor::taken_ids(&r.ide);
    let d = editor.draft.as_mut().unwrap();
    d.set_name("Say hello".into(), &taken);
    d.scope = Scope::Shared;
    d.program = "echo".into();
    d.args = "hello\nworld".into();
    assert!(editor.changed());
    assert_eq!(editor.apply(&mut r.ide).as_deref(), Some("say-hello"));
    assert!(editor.errors.is_empty(), "{:?}", editor.errors);
    assert!(!editor.changed());
    let file = fs::read_to_string(r.root.join(".sorite/run.toml")).unwrap();
    assert!(
        file.contains("id = \"say-hello\"") && file.contains("\"world\""),
        "{file}"
    );
    // The only configuration is the one the toolbar runs.
    let rows = selector(&r.ide);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].selected && rows[0].scope == Scope::Shared);
    // A restricted folder runs nothing: the status item says why.
    let status = status_item(&r.ide).unwrap();
    assert_eq!(status.text, "Say hello");
    assert!(
        status.problem && status.tooltip.contains("restricted"),
        "{status:?}"
    );
    r.ide.set_workspace_trust(true).unwrap();
    let status = status_item(&r.ide).unwrap();
    assert!(!status.problem, "{status:?}");
    // The preview shows what Run starts, without starting it.
    let preview = editor.preview(&r.ide, RunMode::Run).unwrap().unwrap();
    assert_eq!(preview.components[0].program, "echo");
    assert_eq!(preview.components[0].args, ["hello", "world"]);
    assert!(r.ide.run_sessions().is_empty());
}

#[test]
fn the_core_refuses_what_cannot_run_and_the_form_keeps_the_changes() {
    let mut r = rig();
    let mut editor = Editor::open(&r.ide);
    editor.create(&r.ide, RunKind::Launch);
    // A launch with neither target nor program.
    assert_eq!(editor.apply(&mut r.ide), None);
    assert!(editor.errors.iter().any(|e| e.contains("needs a target")));
    assert!(editor.changed());
    assert!(r.ide.run_configurations().is_empty());
}

#[test]
fn a_secret_goes_to_the_secrets_file_and_never_back_into_the_form() {
    let mut r = rig();
    let mut editor = Editor::open(&r.ide);
    editor.create(&r.ide, RunKind::Custom);
    let d = editor.draft.as_mut().unwrap();
    d.program = "env".into();
    d.env = vec![EnvRow {
        name: "API_TOKEN".into(),
        value: "s3cret-value".into(),
        secret: true,
        secret_name: String::new(),
    }];
    let id = editor.apply(&mut r.ide).unwrap();
    assert_eq!(r.ide.run_secret_names(), ["API_TOKEN"]);
    let d = editor.draft.as_ref().unwrap();
    assert!(d.env[0].secret && d.env[0].value.is_empty());
    // Neither the private configuration file nor a preview holds it.
    let private = fs::read_to_string(r.config.join("run-configurations.toml")).unwrap_or_default();
    assert!(!private.contains("s3cret-value"));
    let preview = r.ide.run_configuration_preview(&id, RunMode::Run).unwrap();
    assert!(!format!("{preview:?}").contains("s3cret-value"));
    // Applying again with the value left empty keeps the stored secret.
    editor.draft.as_mut().unwrap().name = "Print env".into();
    editor.apply(&mut r.ide).unwrap();
    assert_eq!(r.ide.run_secret_names(), ["API_TOKEN"]);
    assert!(
        r.ide.run_configuration(&id).unwrap().issues.is_empty(),
        "{:?}",
        r.ide.run_configuration(&id).unwrap().issues
    );
}

#[test]
fn renaming_keeps_the_selection_and_leaving_changes_asks_first() {
    let mut r = rig();
    let mut editor = Editor::open(&r.ide);
    for name in ["One", "Two"] {
        editor.create(&r.ide, RunKind::Custom);
        let taken = Editor::taken_ids(&r.ide);
        let d = editor.draft.as_mut().unwrap();
        d.set_name(name.into(), &taken);
        d.program = "true".into();
        editor.apply(&mut r.ide).unwrap();
    }
    r.ide.select_run_configuration("two").unwrap();
    // Change the id of the selected one.
    let d = editor.draft.as_mut().unwrap();
    d.id = "second".into();
    d.id_edited = true;
    editor.apply(&mut r.ide).unwrap();
    assert_eq!(
        r.ide.selected_run_configuration().unwrap().config.id,
        "second"
    );
    // A changed form asks before another is shown.
    editor.draft.as_mut().unwrap().args = "x".into();
    editor.select(&r.ide, "one");
    assert_eq!(editor.confirm, Some(Confirm::Discard(Some("one".into()))));
    assert_eq!(editor.shown(), Some("second"));
    assert!(!editor.discard(&r.ide));
    assert_eq!(editor.shown(), Some("one"));
    // Closing with changes asks too.
    editor.draft.as_mut().unwrap().args = "y".into();
    assert!(!editor.close());
    assert!(editor.discard(&r.ide));
}

#[test]
fn duplicate_and_delete_go_through_the_core_and_favourites_lead_the_selector() {
    let mut r = rig();
    let mut editor = Editor::open(&r.ide);
    editor.create(&r.ide, RunKind::Custom);
    editor.draft.as_mut().unwrap().program = "true".into();
    let first = editor.apply(&mut r.ide).unwrap();
    let copy = editor.duplicate(&mut r.ide).unwrap();
    assert_ne!(first, copy);
    assert_eq!(editor.shown(), Some(copy.as_str()));
    r.ide.set_run_favourite(&copy, true).unwrap();
    let rows = selector(&r.ide);
    assert_eq!(rows[0].id, copy);
    assert!(rows[0].favourite);
    editor.confirm = Some(Confirm::Delete);
    editor.delete(&mut r.ide);
    assert!(r.ide.run_configuration(&copy).is_none());
    assert_eq!(editor.shown(), Some(first.as_str()));
}
