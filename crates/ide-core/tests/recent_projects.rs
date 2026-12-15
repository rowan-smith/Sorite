//! Recent projects (Phase 3 035): survive a restart, report missing and
//! moved projects, keep pins and labels, merge aliases, clear without
//! touching any project, migrate the old list, and merge two windows'
//! changes instead of one overwriting the other.

use std::fs;
use std::path::{Path, PathBuf};

use ide_core::config::{ConfigPaths, WorkbenchState};
use ide_core::recent_projects::{Availability, MAX_RECENT, RecentKind, StartupPlan, project_id};
use ide_core::settings_catalogue::SettingScope;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("config")
    }

    fn project(&self, name: &str) -> PathBuf {
        let p = self.dir.path().join("projects").join(name);
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("README.md"), "# hi\n").unwrap();
        ide_core::workspace::canonicalize(&p).unwrap()
    }

    fn ide(&self) -> Ide {
        Ide::new(IdeOptions::new(ConfigPaths::at(self.config())))
    }
}

fn names(ide: &Ide) -> Vec<String> {
    ide.recent_projects()
        .into_iter()
        .map(|p| p.entry.name)
        .collect()
}

#[test]
fn opened_projects_survive_a_restart_newest_first_with_pins_and_labels() {
    let f = Fixture::new();
    let (a, b, c) = (f.project("alpha"), f.project("beta"), f.project("gamma"));
    {
        let mut ide = f.ide();
        assert!(ide.recent_projects().is_empty());
        for p in [&a, &b, &c] {
            ide.open_workspace(p).unwrap();
        }
        assert_eq!(names(&ide), ["gamma", "beta", "alpha"]);
        ide.pin_recent_project(&project_id(&a), true).unwrap();
        ide.label_recent_project(&project_id(&b), Some("  work\u{7}  "))
            .unwrap();
    }
    let ide = f.ide();
    let list = ide.recent_projects();
    assert_eq!(names(&ide), ["alpha", "gamma", "beta"], "pinned first");
    assert!(list[0].entry.pinned);
    assert_eq!(list[2].entry.label.as_deref(), Some("  work  "));
    assert!(
        list.iter()
            .all(|p| p.availability == Availability::Available)
    );
    assert_eq!(ide.search_recent_projects("WORK").len(), 1);
    assert_eq!(ide.search_recent_projects("gam")[0].entry.name, "gamma");
    assert!(ide.recent_projects_problem().is_none());
}

#[test]
fn a_missing_project_is_reported_and_can_be_relocated_with_its_tabs() {
    let f = Fixture::new();
    let a = f.project("alpha");
    let mut ide = f.ide();
    ide.open_workspace(&a).unwrap();
    let id = project_id(&a);
    ide.remember_recent_tabs(
        &id,
        &[a.join("README.md"), PathBuf::from("/elsewhere/x.rs")],
        Some(&a.join("README.md")),
    )
    .unwrap();
    assert_eq!(ide.recent_projects()[0].entry.tabs, [a.join("README.md")]);

    let moved = f.dir.path().join("projects").join("alpha-moved");
    fs::rename(&a, &moved).unwrap();
    assert_eq!(ide.recent_projects()[0].availability, Availability::Missing);

    // Not a folder: refused.
    let file = f.dir.path().join("note.txt");
    fs::write(&file, "x").unwrap();
    assert!(ide.relocate_recent_project(&id, &file).is_err());

    ide.relocate_recent_project(&id, &moved).unwrap();
    let list = ide.recent_projects();
    assert_eq!(list.len(), 1);
    let e = &list[0].entry;
    assert_eq!(e.name, "alpha-moved");
    assert_eq!(list[0].availability, Availability::Available);
    assert_eq!(e.tabs, [moved.join("README.md")]);
    assert_eq!(e.active_tab.as_deref(), Some(&*moved.join("README.md")));
    assert_eq!(e.id, project_id(&moved));
}

#[test]
fn one_folder_reached_two_ways_is_one_entry() {
    let f = Fixture::new();
    let a = f.project("alpha");
    let mut ide = f.ide();
    ide.open_workspace(&a).unwrap();
    // Through a trailing separator and a `..` detour.
    ide.remember_recent_project(&a.join("..").join("alpha"))
        .unwrap();
    let mut with_slash = a.clone().into_os_string();
    with_slash.push(std::path::MAIN_SEPARATOR_STR);
    ide.remember_recent_project(Path::new(&with_slash)).unwrap();
    #[cfg(unix)]
    {
        let link = f.dir.path().join("link-to-alpha");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        ide.remember_recent_project(&link).unwrap();
    }
    assert_eq!(ide.recent_projects().len(), 1);
}

#[test]
fn clearing_and_removing_change_only_the_list_and_keep_pins() {
    let f = Fixture::new();
    let (a, b) = (f.project("alpha"), f.project("beta"));
    let mut ide = f.ide();
    ide.open_workspace(&a).unwrap();
    ide.open_workspace(&b).unwrap();
    ide.pin_recent_project(&project_id(&a), true).unwrap();
    ide.clear_recent_projects().unwrap();
    assert_eq!(names(&ide), ["alpha"], "pinned entries stay");
    ide.remove_recent_project(&project_id(&a)).unwrap();
    assert!(ide.recent_projects().is_empty());
    assert!(ide.remove_recent_project(&project_id(&a)).is_err());
    // The projects themselves are untouched.
    assert!(a.join("README.md").is_file() && b.join("README.md").is_file());
}

#[test]
fn the_list_is_bounded_and_keeps_pinned_entries() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let first = f.project("p-first");
    ide.remember_recent_project(&first).unwrap();
    ide.pin_recent_project(&project_id(&first), true).unwrap();
    for i in 0..MAX_RECENT + 5 {
        ide.remember_recent_project(&f.project(&format!("p{i}")))
            .unwrap();
    }
    let list = ide.recent_projects();
    assert_eq!(list.len(), MAX_RECENT);
    assert_eq!(list[0].entry.name, "p-first");
    assert!(!names(&ide).contains(&"p0".to_owned()), "oldest dropped");
}

#[test]
fn two_windows_merge_their_changes() {
    let f = Fixture::new();
    let (a, b) = (f.project("alpha"), f.project("beta"));
    let mut one = f.ide();
    let mut two = f.ide();
    one.open_workspace(&a).unwrap();
    // The second window has not re-read yet; its change still keeps the
    // first window's entry.
    two.open_workspace(&b).unwrap();
    assert_eq!(names(&two), ["beta", "alpha"]);
    one.pin_recent_project(&project_id(&a), true).unwrap();
    two.reload_recent_projects();
    assert!(two.recent_projects()[0].entry.pinned);
    assert_eq!(names(&f.ide()), ["alpha", "beta"]);

    // A lock left by a window that died is taken over once stale; a
    // fresh one makes the change wait and then fail politely.
    let lock = f.config().join("recent-projects.lock");
    fs::write(&lock, "").unwrap();
    let err = one.clear_recent_projects().unwrap_err();
    assert!(err.contains("another Sorite window"), "{err}");
    assert_eq!(one.recent_projects_problem(), Some(err.as_str()));
    fs::remove_file(&lock).unwrap();
    one.clear_recent_projects().unwrap();
    assert!(one.recent_projects_problem().is_none());
}

#[test]
fn the_old_list_is_migrated_once_and_damage_or_newer_formats_are_handled() {
    let f = Fixture::new();
    let (a, b) = (f.project("alpha"), f.project("beta"));
    let paths = ConfigPaths::at(f.config());
    fs::create_dir_all(f.config()).unwrap();
    let legacy = WorkbenchState {
        recent: vec![b.clone(), a.clone(), PathBuf::from("relative/is/dropped")],
        ..WorkbenchState::default()
    };
    legacy.save(&paths.workbench_state()).unwrap();
    let mut ide = f.ide();
    assert_eq!(names(&ide), ["beta", "alpha"], "most recent first");
    // Imported for good on the first change; later changes of the old
    // list are not imported again.
    ide.pin_recent_project(&project_id(&a), true).unwrap();
    WorkbenchState::default()
        .save(&paths.workbench_state())
        .unwrap();
    assert_eq!(names(&f.ide()), ["alpha", "beta"]);

    // A file from a newer Sorite is shown but never rewritten.
    let file = paths.recent_projects();
    let newer = fs::read_to_string(&file)
        .unwrap()
        .replace("version = 1", "version = 99");
    fs::write(&file, &newer).unwrap();
    let mut ide = f.ide();
    assert_eq!(ide.recent_projects().len(), 2);
    assert!(ide.recent_projects_problem().unwrap().contains("newer"));
    assert!(ide.clear_recent_projects().is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);

    // A damaged file is set aside, with a notice, and the list restarts.
    fs::write(&file, "version = [[[").unwrap();
    let ide = f.ide();
    assert!(ide.recent_projects().is_empty());
    assert!(ide.recent_projects_problem().unwrap().contains("set aside"));
    assert!(file.with_extension("toml.damaged").is_file());
}

#[test]
fn listing_on_the_welcome_page_starts_no_services() {
    let f = Fixture::new();
    let a = f.project("alpha");
    fs::write(a.join("Cargo.toml"), "[package]\nname = \"a\"\n").unwrap();
    {
        let mut ide = f.ide();
        ide.open_workspace(&a).unwrap();
    }
    let ide = f.ide();
    assert_eq!(ide.recent_projects().len(), 1);
    assert!(ide.roots().is_empty(), "nothing opened");
    assert_eq!(ide.services_spawned(), 0);
}

#[test]
fn startup_follows_the_setting_and_an_explicit_folder_always_wins() {
    let f = Fixture::new();
    let (a, b) = (f.project("alpha"), f.project("beta"));
    fs::write(a.join("main.rs"), "fn main() {}\n").unwrap();
    {
        let mut ide = f.ide();
        ide.open_workspace(&a).unwrap();
        ide.remember_recent_tabs(
            &project_id(&a),
            &[a.join("main.rs"), a.join("README.md")],
            Some(&a.join("main.rs")),
        )
        .unwrap();
    }
    let mut ide = f.ide();
    assert_eq!(ide.startup_plan(None), StartupPlan::Welcome { note: None });
    assert_eq!(
        ide.startup_plan(Some(&b)),
        StartupPlan::Open {
            path: b.clone(),
            kind: RecentKind::Folder,
            tabs: vec![],
            active: None
        }
    );

    ide.set_setting(
        "startup.mode",
        &SettingScope::Application,
        "reopenLast".into(),
    )
    .unwrap();
    assert!(
        ide.set_setting(
            "startup.mode",
            &SettingScope::Application,
            "everything".into()
        )
        .is_err()
    );
    let mut ide = f.ide();
    assert_eq!(
        ide.startup_plan(None),
        StartupPlan::Open {
            path: a.clone(),
            kind: RecentKind::Folder,
            tabs: vec![],
            active: None
        }
    );

    ide.set_setting(
        "startup.mode",
        &SettingScope::Application,
        "restoreSession".into(),
    )
    .unwrap();
    // A tab whose file is gone is not restored.
    fs::remove_file(a.join("README.md")).unwrap();
    let ide = f.ide();
    assert_eq!(
        ide.startup_plan(None),
        StartupPlan::Open {
            path: a.clone(),
            kind: RecentKind::Folder,
            tabs: vec![a.join("main.rs")],
            active: Some(a.join("main.rs")),
        }
    );
    assert_eq!(ide.services_spawned(), 0, "planning starts nothing");

    // The last project is gone: the welcome page, saying why.
    fs::remove_dir_all(&a).unwrap();
    match f.ide().startup_plan(None) {
        StartupPlan::Welcome { note: Some(note) } => assert!(note.contains("alpha"), "{note}"),
        other => panic!("{other:?}"),
    }
}

/// Revealing in the file manager (NF-R26) refuses what does not exist and
/// never waits for the opener.
#[test]
fn reveal_refuses_a_missing_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide_core::Ide::new(ide_core::IdeOptions::new(
        ide_core::config::ConfigPaths::at(dir.path().join("config")),
    ));
    assert!(ide.reveal_in_os(&dir.path().join("missing")).is_err());
}
