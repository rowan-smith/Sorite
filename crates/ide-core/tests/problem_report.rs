//! P4-040: the report a person asks for says what Sorite knows of itself
//! and not who they are, what they work on or what they keep secret.

use std::fs;

use ide_core::config::ConfigPaths;
use ide_core::notifications::{NotificationLevel, NotificationSource, NotificationSpec};
use ide_core::{Ide, IdeOptions};

#[test]
fn a_report_names_no_folder_and_no_secret_and_stores_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let (config, project) = (base.join("config-of-ann"), base.join("client-acme"));
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(
        config.join("settings.toml"),
        "font_size = 15.0\n\n[ai]\n\n[[ai.providers]]\nid = \"private-gateway\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\"]\n",
    )
    .unwrap();
    let file = project.join("plan.txt");
    fs::write(&file, "the text of the file\n").unwrap();

    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&project).unwrap();
    ide.open_file(&file).unwrap();
    let mut say = |level, title: &str, text: String| {
        ide.notify(NotificationSpec::new(
            level,
            NotificationSource::Subsystem("core"),
            title,
            text,
        ))
    };
    say(
        NotificationLevel::Error,
        "Not saved",
        format!("{} is read-only\nsecond line", file.display()),
    );
    say(
        NotificationLevel::Warning,
        "Push refused",
        "https://ann:hunter2hunter2@git.example/acme.git said no".into(),
    );
    say(NotificationLevel::Info, "Only news", "not a problem".into());

    let mut before: Vec<_> = fs::read_dir(&config)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    before.sort();
    let id = ide.open_problem_report(&[("Drawn with", "glow".into())]);
    let doc = ide.document(id).unwrap();
    assert!(doc.untitled && !doc.is_dirty());
    let text = doc.text.text().to_string();

    for hidden in [
        base.to_str().unwrap(),
        "client-acme",
        "config-of-ann",
        "hunter2",
        "private-gateway",
        "the text of the file",
        "Only news",
    ] {
        assert!(!text.contains(hidden), "{hidden:?} in:\n{text}");
    }
    let end = std::path::MAIN_SEPARATOR;
    for said in [
        "Drawn with: glow",
        "Folders: 1 (0 trusted)",
        "ai, font_size",
        "plan.txt is read-only second line",
        &format!("<folder>{end}plan.txt"),
        "Push refused https://[redacted]@git.example",
        "sorite.",
    ] {
        assert!(text.contains(said), "{said:?} not in:\n{text}");
    }
    let mut after: Vec<_> = fs::read_dir(&config)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    after.sort();
    assert_eq!(before, after, "nothing is written for it");
}
