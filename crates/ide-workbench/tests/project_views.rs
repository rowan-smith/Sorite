//! The project tool window's three views against a real core: the focused
//! view from the project providers of each ecosystem, the honest fallback
//! of a folder no provider describes, Open Files from the tab model, the
//! options stored per workspace and Follow Active File (UI-007). No
//! window.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions, ProjectsState};
use ide_workbench::model::explorer::{
    Explorer, FOLLOW_OPTION, Key, Kind, Nav, Run, VIEW_OPTION, View,
};
use ide_workbench::model::tabs::Groups;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ui-projects-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("config")).unwrap();
    dir
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn open(d: &Path, ws: &[&Path]) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(d.join("config"))));
    ide.open_workspace(ws[0]).unwrap();
    for extra in &ws[1..] {
        ide.add_roots(vec![extra.to_path_buf()]).unwrap();
    }
    ide
}

/// Discover projects, then refresh until no folder waits to be read.
fn settle(ide: &mut Ide, e: &mut Explorer, tabs: &Groups<ide_workbench::model::shell::TabKey>) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        // Changing the folders forgets the projects: ask again.
        ide.request_projects().unwrap();
        // As the host does: a `Tasks` mark means the projects may have
        // changed.
        if ide
            .take_invalidations()
            .contains(&ide_core::contracts::Invalidation::Tasks)
        {
            e.projects_changed();
        }
        let load = e.refresh_with(ide, tabs);
        let discovering = !matches!(
            ide.projects(),
            ProjectsState::Ready(_) | ProjectsState::Failed(_)
        );
        if load.is_empty() && !discovering && !ide.roots_pending() && !loading(ide) {
            return;
        }
        for (root, node) in load {
            ide.expand_root_directory(root, node).unwrap();
        }
        ide.wait_for_background(Duration::from_millis(50));
        assert!(Instant::now() < deadline, "never settled");
    }
}

fn loading(ide: &Ide) -> bool {
    ide.roots().iter().any(|r| {
        let t = &r.tree;
        let mut stack = vec![t.root()];
        while let Some(id) = stack.pop() {
            let n = t.node(id);
            if n.loading {
                return true;
            }
            if let Some(c) = &n.children {
                stack.extend(c.iter().copied());
            }
        }
        false
    })
}

fn rows(ide: &Ide, e: &Explorer) -> Vec<String> {
    (0..e.len())
        .map(|i| {
            let r = e.row(ide, i, None).unwrap();
            let detail = if r.detail.is_empty() {
                String::new()
            } else {
                format!(" [{}]", r.detail)
            };
            format!("{}{}{detail}", "  ".repeat(r.depth), r.name)
        })
        .collect()
}

fn find(ide: &Ide, e: &Explorer, name: &str) -> usize {
    (0..e.len())
        .find(|i| e.row(ide, *i, None).unwrap().name == name)
        .unwrap_or_else(|| panic!("no row {name}: {:#?}", rows(ide, e)))
}

/// Open the row named `name` (a project, the targets, a target).
fn expand(ide: &mut Ide, e: &mut Explorer, name: &str) {
    let i = find(ide, e, name);
    let key = e.row(ide, i, None).unwrap().key;
    e.toggle(&key, Some(true));
    settle(ide, e, &Groups::default());
}

#[test]
fn a_rust_workspace_shows_its_packages_targets_and_files() {
    let d = dir("rust");
    let ws = d.join("ws");
    write(
        &ws.join("Cargo.toml"),
        "[workspace]\nmembers = [\"app\", \"core\"]\nresolver = \"2\"\n",
    );
    write(
        &ws.join("app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\ncore = { path = \"../core\" }\n",
    );
    write(&ws.join("app/src/main.rs"), "fn main() {}\n");
    write(
        &ws.join("core/Cargo.toml"),
        "[package]\nname = \"core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&ws.join("core/src/lib.rs"), "\n");
    let mut ide = open(&d, &[&ws]);
    let mut e = Explorer::new(View::Project);
    settle(&mut ide, &mut e, &Groups::default());
    let shown = rows(&ide, &e);
    // The project row, open, its targets (closed), then its files.
    let project = e.row(&ide, 0, None).unwrap();
    assert_eq!(project.kind, Kind::Project, "{shown:#?}");
    assert!(project.detail.starts_with("rust · "), "{shown:#?}");
    assert!(project.expanded);
    assert!(
        shown.iter().any(|r| r.starts_with("  Targets")),
        "{shown:#?}"
    );
    assert!(shown.contains(&"  app".to_string()), "{shown:#?}");
    assert!(shown.contains(&"  Cargo.toml".to_string()), "{shown:#?}");
    expand(&mut ide, &mut e, "Targets");
    let shown = rows(&ide, &e);
    assert!(
        shown
            .iter()
            .any(|r| r.starts_with("    app [") && r.contains("package")),
        "{shown:#?}"
    );
    // A package's references, when the provider read them.
    let app = find(&ide, &e, "app");
    let row = e.row(&ide, app, None).unwrap();
    assert_eq!(row.kind, Kind::Target);
    if row.folder {
        expand(&mut ide, &mut e, "app");
        let shown = rows(&ide, &e);
        assert!(
            shown
                .iter()
                .any(|r| r.trim_start().starts_with("core [referenced]")),
            "{shown:#?}"
        );
    }
    // A logical row has no local path and never opens as a file.
    let key = e.row(&ide, 0, None).unwrap().key;
    assert!(key.is_logical() && key.to_local(&ide).is_none());
    let _ = std::fs::remove_dir_all(&d);
}

/// Projects that share a folder, or lie in one another: every row has a
/// key of its own, or the keyboard and a screen reader see one row where
/// there are two.
#[test]
fn a_file_is_listed_once_whatever_projects_share_its_folder() {
    let d = dir("shared");
    let ws = d.join("ws");
    write(
        &ws.join("App.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk\" />\n",
    );
    for package in ["package.json", "apps/web/package.json"] {
        write(
            &ws.join(package),
            "{\"name\":\"web\",\"version\":\"1.0.0\"}\n",
        );
    }
    write(&ws.join("apps/web/a.js"), "\n");
    write(&ws.join("apps/notes.md"), "\n");
    let mut ide = open(&d, &[&ws]);
    let mut e = Explorer::new(View::Project);
    settle(&mut ide, &mut e, &Groups::default());
    expand(&mut ide, &mut e, "apps");
    let shown = rows(&ide, &e);
    let mut keys: Vec<_> = (0..e.len())
        .map(|i| e.row(&ide, i, None).unwrap().key.rel)
        .collect();
    let count = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), count, "{shown:#?}");
    let projects = (0..count)
        .filter(|i| e.row(&ide, *i, None).unwrap().kind == Kind::Project)
        .count();
    assert_eq!(projects, 3, "{shown:#?}");
    // The nested project has its own files and the folder above the rest.
    for name in ["a.js", "notes.md", "App.csproj"] {
        find(&ide, &e, name);
    }
    assert!(
        shown
            .iter()
            .any(|r| r.contains("The files of this folder are under csharp above.")),
        "{shown:#?}"
    );
    // A file is found below the project that lists it.
    let first = e.row(&ide, 0, None).unwrap().key;
    e.toggle(&first, Some(false));
    settle(&mut ide, &mut e, &Groups::default());
    let root = ide.roots()[0].id();
    for file in ["App.csproj", "apps/web/a.js"] {
        e.reveal(Key::new(root, file), false);
        settle(&mut ide, &mut e, &Groups::default());
        assert!(e.focus_index(&ide).is_some(), "{file}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// An ecosystem, its language id and its files.
type Fixture = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// One fixture per ecosystem with a provider: the focused view names the
/// project and its language. Which ecosystems answer depends on the
/// bundled providers of this build, so the ones that found nothing are
/// listed in the failure.
#[test]
fn every_ecosystem_with_a_provider_shows_a_project() {
    let d = dir("eco");
    let cases: [Fixture; 5] = [
        (
            "rust",
            "rust",
            &[
                (
                    "Cargo.toml",
                    "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
                ),
                ("src/main.rs", "fn main() {}\n"),
            ],
        ),
        (
            "dotnet",
            "csharp",
            &[
                (
                    "App/App.csproj",
                    "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><OutputType>Exe</OutputType></PropertyGroup></Project>\n",
                ),
                ("App/Program.cs", "class P { static void Main() {} }\n"),
            ],
        ),
        (
            "java",
            "java",
            &[
                (
                    "pom.xml",
                    "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>demo</artifactId><version>1</version></project>\n",
                ),
                (
                    "src/main/java/demo/App.java",
                    "package demo; class App {}\n",
                ),
            ],
        ),
        (
            "javascript",
            "javascript",
            &[
                (
                    "package.json",
                    "{\"name\":\"web\",\"version\":\"1.0.0\",\"scripts\":{\"build\":\"node build.js\"}}\n",
                ),
                ("index.js", "\n"),
            ],
        ),
        (
            "cpp",
            "cpp",
            &[
                (
                    "CMakeLists.txt",
                    "cmake_minimum_required(VERSION 3.20)\nproject(demo CXX)\nadd_executable(demo main.cpp)\n",
                ),
                ("main.cpp", "int main() {}\n"),
            ],
        ),
    ];
    let mut missing = Vec::new();
    for (name, language, files) in cases {
        let ws = d.join(name);
        for (path, text) in files {
            write(&ws.join(path), text);
        }
        let mut ide = open(&d, &[&ws]);
        let mut e = Explorer::new(View::Project);
        settle(&mut ide, &mut e, &Groups::default());
        let projects: Vec<_> = (0..e.len())
            .map(|i| e.row(&ide, i, None).unwrap())
            .filter(|r| r.kind == Kind::Project)
            .collect();
        if !projects
            .iter()
            .any(|p| p.detail.starts_with(&format!("{language} · ")))
        {
            missing.push(format!("{name}: {:#?}", rows(&ide, &e)));
        }
        // Whatever the provider knows, the files are there.
        assert!(
            (0..e.len()).any(|i| e.row(&ide, i, None).unwrap().kind == Kind::File),
            "{name}: no files {:#?}",
            rows(&ide, &e)
        );
    }
    assert!(missing.is_empty(), "no project found for {missing:#?}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_folder_no_provider_describes_says_so_and_shows_its_files() {
    let d = dir("plain");
    let ws = d.join("notes");
    write(&ws.join("a.txt"), "a\n");
    write(&ws.join("docs/b.md"), "b\n");
    let mut ide = open(&d, &[&ws]);
    let mut e = Explorer::new(View::Project);
    settle(&mut ide, &mut e, &Groups::default());
    assert_eq!(
        rows(&ide, &e),
        [
            "No project provider describes this folder. Showing its files.",
            "docs",
            "a.txt",
        ]
    );
    assert_eq!(e.row(&ide, 0, None).unwrap().kind, Kind::Note);
    // Enter on the note does nothing; on a file it opens it.
    e.focus_row(&ide, 0);
    assert_eq!(e.nav(&ide, Nav::Enter), Run::Nothing);
    e.nav(&ide, Nav::End);
    assert_eq!(
        e.nav(&ide, Nav::Enter),
        Run::Open(Key::new(ide.roots()[0].id(), "a.txt"))
    );
    // All Files is the plain tree.
    e.set_view(View::Files);
    settle(&mut ide, &mut e, &Groups::default());
    assert_eq!(rows(&ide, &e), ["docs", "a.txt"]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn open_files_come_from_the_tab_model_grouped_by_project_or_folder() {
    let d = dir("open");
    let ws = d.join("ws");
    write(
        &ws.join("Cargo.toml"),
        "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&ws.join("src/main.rs"), "fn main() {}\n");
    let other = d.join("other");
    write(&other.join("notes.txt"), "n\n");
    let mut ide = open(&d, &[&ws, &other]);
    let main = ide.open_file(&ws.join("src/main.rs")).unwrap();
    let notes = ide.open_file(&other.join("notes.txt")).unwrap();
    let mut tabs = Groups::default();
    tabs.open(notes.into());
    tabs.open(main.into());
    tabs.pin(0, &main.into(), true);
    let mut e = Explorer::new(View::Open);
    settle(&mut ide, &mut e, &tabs);
    let shown = rows(&ide, &e);
    assert_eq!(
        shown,
        // Tab order: the pinned tab first.
        [
            "ws [project]",
            "  main.rs [src]",
            "other [folder]",
            "  notes.txt",
        ],
        "{shown:#?}"
    );
    let main_row = e.row(&ide, 1, Some(main)).unwrap();
    assert!(main_row.pinned && main_row.active && main_row.kind == Kind::Document);
    assert_eq!(main_row.doc, Some(main));
    assert_eq!(e.document_of(&main_row.key), Some(main));
    assert_eq!(main_row.accessible_name(), "main.rs, src, pinned");
    // Closing a tab removes the row: the view keeps no list of its own.
    tabs.close(0, &notes.into());
    settle(&mut ide, &mut e, &tabs);
    assert_eq!(rows(&ide, &e), ["ws [project]", "  main.rs [src]"]);
    // Enter opens the document; Left goes to its group.
    e.focus_row(&ide, 1);
    assert_eq!(e.nav(&ide, Nav::Enter), Run::Open(main_row.key.clone()));
    e.nav(&ide, Nav::Left);
    assert_eq!(e.focus_index(&ide), Some(0));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_view_and_follow_are_stored_as_layout_options() {
    let mut e = Explorer::default();
    e.load_options(&BTreeMap::new());
    assert_eq!(e.view(), View::Project);
    assert!(e.follow, "following is on by default");
    e.set_view(View::Open);
    e.follow = false;
    let mut options = BTreeMap::new();
    e.save_options(&mut options);
    assert_eq!(options[VIEW_OPTION], "open");
    assert_eq!(options[FOLLOW_OPTION], "false");
    let mut back = Explorer::default();
    back.load_options(&options);
    assert_eq!((back.view(), back.follow), (View::Open, false));
    // A damaged value gives the default.
    options.insert(VIEW_OPTION.into(), "nonsense".into());
    back.load_options(&options);
    assert_eq!(back.view(), View::Project);
}

#[test]
fn follow_active_file_opens_only_the_path_to_the_file() {
    let d = dir("follow");
    let ws = d.join("ws");
    write(&ws.join("a/b/c.txt"), "c\n");
    write(&ws.join("a/other/d.txt"), "d\n");
    write(&ws.join("z/e.txt"), "e\n");
    let mut ide = open(&d, &[&ws]);
    let root = ide.roots()[0].id();
    let mut e = Explorer::new(View::Files);
    settle(&mut ide, &mut e, &Groups::default());
    let doc = ide.open_file(&ws.join("a/b/c.txt")).unwrap();
    e.follow_active(&ide, Some(doc));
    settle(&mut ide, &mut e, &Groups::default());
    assert!(e.is_expanded(&Key::new(root, "a")) && e.is_expanded(&Key::new(root, "a/b")));
    assert!(!e.is_expanded(&Key::new(root, "a/other")) && !e.is_expanded(&Key::new(root, "z")));
    assert_eq!(e.focus(), Some(&Key::new(root, "a/b/c.txt")));
    // Selected and scrolled to, but keyboard focus stays in the editor.
    assert!(e.scroll_requested && !e.focus_requested);
    // The same document again changes nothing; following off ignores it.
    e.toggle(&Key::new(root, "a"), Some(false));
    e.follow_active(&ide, Some(doc));
    assert!(!e.is_expanded(&Key::new(root, "a")));
    e.follow = false;
    let other = ide.open_file(&ws.join("z/e.txt")).unwrap();
    e.follow_active(&ide, Some(other));
    assert!(!e.is_expanded(&Key::new(root, "z")));
    // Reveal Active File works with following off, and takes focus.
    e.reveal_active(&ide, Some(other));
    assert!(e.is_expanded(&Key::new(root, "z")));
    assert!(e.focus_requested);
    // Collapse All closes everything.
    e.collapse_all();
    assert!(!e.is_expanded(&Key::new(root, "z")) && !e.is_expanded(&Key::new(root, "a/b")));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn follow_in_the_focused_view_opens_the_project_and_the_folders_inside_it() {
    let d = dir("follow-project");
    let ws = d.join("ws");
    write(
        &ws.join("lib/Cargo.toml"),
        "[package]\nname = \"lib\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&ws.join("lib/src/deep/x.rs"), "\n");
    write(&ws.join("README.md"), "r\n");
    let mut ide = open(&d, &[&ws]);
    let root = ide.roots()[0].id();
    let mut e = Explorer::new(View::Project);
    settle(&mut ide, &mut e, &Groups::default());
    let shown = rows(&ide, &e);
    // The project, then the folder itself for the files outside it.
    assert_eq!(
        e.row(&ide, 0, None).unwrap().kind,
        Kind::Project,
        "{shown:#?}"
    );
    assert!(shown.last().unwrap() == "ws", "{shown:#?}");
    let project = e.row(&ide, 0, None).unwrap().key;
    e.collapse_all();
    settle(&mut ide, &mut e, &Groups::default());
    assert!(!e.is_expanded(&project));
    let doc = ide.open_file(&ws.join("lib/src/deep/x.rs")).unwrap();
    e.follow_active(&ide, Some(doc));
    settle(&mut ide, &mut e, &Groups::default());
    assert!(e.is_expanded(&project));
    assert!(e.is_expanded(&Key::new(root, "lib/src")));
    assert!(e.is_expanded(&Key::new(root, "lib/src/deep")));
    // Above the project's folder nothing opens: not `lib`, not the root.
    assert!(!e.is_expanded(&Key::new(root, "lib")));
    assert!(!e.is_expanded(&Key::new(root, "")));
    let i = e.focus_index(&ide).unwrap();
    assert_eq!(
        e.row(&ide, i, None).unwrap().name,
        "x.rs",
        "{:#?}",
        rows(&ide, &e)
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// NF-018 review of the projects fingerprint: a frame does not scan the
/// discovery report; only the core's `Tasks` mark makes the view read the
/// projects again.
#[test]
fn the_projects_are_read_again_only_after_the_core_marks_them() {
    let d = dir("gate");
    let ws = d.join("app");
    write(&ws.join("pyproject.toml"), "[project]\nname = \"app\"\n");
    write(&ws.join("main.py"), "print(1)\n");
    let mut ide = open(&d, &[&ws]);
    let mut e = Explorer::new(View::Project);
    settle(&mut ide, &mut e, &Groups::default());
    let scans = e.project_scans;
    for _ in 0..100 {
        e.refresh_with(&ide, &Groups::default());
    }
    assert_eq!(e.project_scans, scans, "frames do not scan the projects");
    e.projects_changed();
    e.refresh_with(&ide, &Groups::default());
    assert_eq!(e.project_scans, scans + 1);
}
