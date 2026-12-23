//! P4-010: workspace sessions. A closed folder comes back with its editor
//! arrangement and project choices, restoring opens nothing, files that
//! went away are dropped, manifests changed while closed are reported, and
//! a damaged session file gives an empty session with a notice.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::workspace_session::{EditorSession, GroupSession, TabSession};
use ide_core::{Ide, IdeOptions, ProjectsState};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    fs::create_dir_all(root.join("src")).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nfast = []\n",
    )
    .unwrap();
    for i in 0..20 {
        fs::write(
            root.join(format!("src/m{i}.rs")),
            format!("pub fn f{i}() {{}}\n"),
        )
        .unwrap();
    }
    fs::write(root.join("src/lib.rs"), "pub mod m0;\n").unwrap();
    Fixture {
        config: dir.path().join("config"),
        root,
        _dir: dir,
    }
}

fn open(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide.request_projects().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !matches!(ide.projects(), ProjectsState::Ready(_)) {
        assert!(Instant::now() < deadline, "project discovery timed out");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    ide
}

fn file(root: &Path, rel: &str, line: u32) -> TabSession {
    TabSession::File {
        path: root.join(rel),
        cursor: Some((line, 2)),
        top_line: line.saturating_sub(1),
        folds: Vec::new(),
    }
}

/// Two groups: twenty files on the left (two pinned, the fourth active),
/// a file and a conversation tab on the right.
fn arrangement(root: &Path) -> EditorSession {
    EditorSession {
        groups: vec![
            GroupSession {
                tabs: (0..20)
                    .map(|i| file(root, &format!("src/m{i}.rs"), i))
                    .collect(),
                pinned: 2,
                active: Some(3),
            },
            GroupSession {
                tabs: vec![
                    file(root, "src/lib.rs", 0),
                    TabSession::Contributed {
                        tab_type: "sorite.ai.conversation".into(),
                        token: "c-42".into(),
                    },
                ],
                pinned: 0,
                active: Some(1),
            },
        ],
        active_group: 1,
        ..Default::default()
    }
}

#[test]
fn a_session_comes_back_lazily_with_its_project_choices() {
    let f = fixture();
    let mut ide = open(&f);
    let variant = {
        let model = ide.project_model();
        let project = &model.projects[0];
        let id = project.id().to_owned();
        let configurations = &project.facts().configurations;
        assert!(configurations.len() > 1, "{configurations:?}");
        (id, configurations.last().unwrap().clone())
    };
    ide.set_project_setting(&variant.0, "project.configuration", Some(&variant.1))
        .unwrap();
    ide.store_session(arrangement(&f.root));
    ide.flush_session();
    assert_eq!(ide.session_write_status(), (1, None));
    // The same session again writes nothing.
    ide.store_session(arrangement(&f.root));
    ide.flush_session();
    assert_eq!(ide.session_write_status(), (1, None));
    ide.shutdown();
    drop(ide);

    let mut ide = open(&f);
    let started = Instant::now();
    let restored = ide.restore_session();
    let elapsed = started.elapsed();
    eprintln!("restore_session with 22 tabs: {elapsed:?}");
    assert_eq!(restored.notice, None);
    assert!(restored.missing.is_empty());
    assert!(
        restored.changed_while_closed.is_empty(),
        "{:?}",
        restored.changed_while_closed
    );
    assert_eq!(restored.editors, arrangement(&f.root));
    // Restoring opened nothing and started nothing.
    assert_eq!(ide.documents().count(), 0);
    assert!(ide.service_statuses().is_empty());
    // The project choice is back.
    let (value, _) = ide
        .project_setting(&variant.0, "project.configuration")
        .unwrap();
    assert_eq!(value, variant.1);
    ide.shutdown();
}

#[test]
fn moved_deleted_and_changed_files_and_metadata_changed_while_closed() {
    let f = fixture();
    let mut ide = open(&f);
    ide.store_session(arrangement(&f.root));
    ide.shutdown();
    drop(ide);

    // While closed: one file moved, one deleted, one changed, the manifest
    // edited.
    fs::rename(f.root.join("src/m5.rs"), f.root.join("src/moved.rs")).unwrap();
    fs::remove_file(f.root.join("src/m3.rs")).unwrap();
    fs::write(f.root.join("src/m1.rs"), "pub fn changed() {}\n").unwrap();
    std::thread::sleep(Duration::from_millis(20));
    let manifest = f.root.join("Cargo.toml");
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str("slow = []\n");
    fs::write(&manifest, text).unwrap();

    let mut ide = open(&f);
    let restored = ide.restore_session();
    assert_eq!(
        restored.missing,
        [f.root.join("src/m3.rs"), f.root.join("src/m5.rs")]
    );
    let left = &restored.editors.groups[0];
    assert_eq!(left.tabs.len(), 18);
    assert_eq!(left.pinned, 2);
    // The active file was deleted: the first tab is active instead.
    assert_eq!(left.active, Some(0));
    assert!(left.tabs.contains(&file(&f.root, "src/m1.rs", 1)));
    assert_eq!(restored.changed_while_closed, [manifest]);
    // The changed file reads its new text when its tab is opened.
    let doc = ide.open_file(&f.root.join("src/m1.rs")).unwrap();
    assert_eq!(
        ide.document(doc).unwrap().text.text().to_string(),
        "pub fn changed() {}\n"
    );
    ide.shutdown();
}

#[test]
fn a_damaged_session_file_gives_an_empty_session_with_a_notice() {
    let f = fixture();
    let mut ide = open(&f);
    ide.store_session(arrangement(&f.root));
    ide.flush_session();
    let sessions = ConfigPaths::at(&f.config).sessions();
    let file = fs::read_dir(&sessions)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    ide.shutdown();
    drop(ide);

    fs::write(&file, b"{ \"version\": 1, \"editors\": [ truncated").unwrap();
    let mut ide = open(&f);
    let restored = ide.restore_session();
    assert_eq!(restored.editors, EditorSession::default());
    let notice = restored.notice.unwrap();
    assert!(notice.contains("damaged"), "{notice}");
    // The next write replaces it.
    ide.store_session(arrangement(&f.root));
    ide.shutdown();
    drop(ide);
    let mut ide = open(&f);
    assert_eq!(ide.restore_session().editors, arrangement(&f.root));

    // A newer format is not read either.
    let text = fs::read_to_string(&file)
        .unwrap()
        .replacen("\"version\": 1", "\"version\": 99", 1);
    fs::write(&file, text).unwrap();
    ide.shutdown();
    drop(ide);
    let mut ide = open(&f);
    let restored = ide.restore_session();
    assert_eq!(restored.editors, EditorSession::default());
    assert!(restored.notice.unwrap().contains("newer"));
    ide.shutdown();
}

#[test]
fn another_folder_has_its_own_session_and_none_without_a_folder() {
    let f = fixture();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    assert_eq!(ide.restore_session().editors, EditorSession::default());
    ide.store_session(arrangement(&f.root));
    assert_eq!(ide.session_write_status(), (0, None));
    ide.open_workspace(&f.root).unwrap();
    ide.store_session(arrangement(&f.root));
    let other = f.root.parent().unwrap().join("other");
    fs::create_dir_all(&other).unwrap();
    ide.open_workspace(&other).unwrap();
    assert_eq!(ide.restore_session().editors, EditorSession::default());
    ide.open_workspace(&f.root).unwrap();
    assert_eq!(ide.restore_session().editors, arrangement(&f.root));
    ide.shutdown();
}
