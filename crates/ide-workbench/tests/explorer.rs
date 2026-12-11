//! The Explorer model against a real core: lazy listing, one and several
//! folders, keys, and a large folder (NF-012). No window.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::explorer::{Explorer, Key, Nav, Run, View};

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nf-explorer-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("config")).unwrap();
    dir
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Refresh until no folder waits to be read (the host's loop).
fn settle(ide: &mut Ide, e: &mut Explorer) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let load = e.refresh(ide);
        let waiting = (0..ide.roots().len()).any(|i| {
            let t = &ide.roots()[i].tree;
            t.node(t.root()).loading
        });
        if load.is_empty() && !waiting && !any_loading(ide) && !ide.roots_pending() {
            return;
        }
        for (root, node) in load {
            ide.expand_root_directory(root, node).unwrap();
        }
        ide.wait_for_background(Duration::from_millis(50));
        assert!(Instant::now() < deadline, "the trees never settled");
    }
}

fn any_loading(ide: &Ide) -> bool {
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

fn names(ide: &Ide, e: &Explorer) -> Vec<String> {
    (0..e.len())
        .map(|i| {
            let r = e.row(ide, i, None).unwrap();
            format!("{}{}", "  ".repeat(r.depth), r.name)
        })
        .collect()
}

#[test]
fn folders_are_read_when_expanded_and_keys_walk_the_tree() {
    let d = dir("walk");
    let ws = d.join("ws");
    write(&ws.join("src/main.rs"), "fn main() {}\n");
    write(&ws.join("src/model/mod.rs"), "\n");
    write(&ws.join("README.md"), "# x\n");
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(d.join("config"))));
    ide.open_workspace(&ws).unwrap();
    let mut e = Explorer::new(View::Files);
    settle(&mut ide, &mut e);
    assert_eq!(names(&ide, &e), ["src", "README.md"]);
    let root = ide.roots()[0].id();

    // Right expands; the folder is read; Right again enters it.
    assert_eq!(e.nav(&ide, Nav::Right), Run::Moved);
    settle(&mut ide, &mut e);
    assert_eq!(
        names(&ide, &e),
        ["src", "  model", "  main.rs", "README.md"]
    );
    e.nav(&ide, Nav::Right);
    assert_eq!(e.focus(), Some(&Key::new(root, "src/model")));
    e.nav(&ide, Nav::Down);
    assert_eq!(
        e.nav(&ide, Nav::Enter),
        Run::Open(Key::new(root, "src/main.rs"))
    );
    // Left on a file goes to its folder; on an open folder collapses it.
    e.nav(&ide, Nav::Left);
    assert_eq!(e.focus(), Some(&Key::new(root, "src")));
    e.nav(&ide, Nav::Left);
    e.refresh(&ide);
    assert_eq!(names(&ide, &e), ["src", "README.md"]);
    e.nav(&ide, Nav::End);
    assert_eq!(
        e.nav(&ide, Nav::Menu),
        Run::Menu(Key::new(root, "README.md"))
    );

    // An open file with unsaved changes is marked, the active one too.
    let doc = ide.open_file(&ws.join("README.md")).unwrap();
    ide.edit(doc, EditCommand::Type("more ".into()));
    let row = e.row(&ide, 1, Some(doc)).unwrap();
    assert!(row.dirty && row.active && row.focused);
    assert_eq!(row.accessible_name(), "README.md, modified");

    // Nothing changed: no new flattening.
    let n = e.flattens;
    e.refresh(&ide);
    assert_eq!(e.flattens, n);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn several_folders_are_top_level_rows_with_their_state() {
    let d = dir("multi");
    write(&d.join("app/a.rs"), "\n");
    write(&d.join("lib/b.rs"), "\n");
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(d.join("config"))));
    ide.open_workspace(&d.join("app")).unwrap();
    ide.add_roots(vec![d.join("lib")]).unwrap();
    let mut e = Explorer::new(View::Files);
    settle(&mut ide, &mut e);
    assert_eq!(names(&ide, &e), ["app", "lib"]);
    let row = e.row(&ide, 1, None).unwrap();
    assert!(row.folder && !row.expanded);
    assert_eq!(row.root_badge, "restricted");
    let lib = row.key.clone();
    e.toggle(&lib, Some(true));
    settle(&mut ide, &mut e);
    assert_eq!(names(&ide, &e), ["app", "lib", "  b.rs"]);
    // Left from a file reaches its folder row.
    e.set_focus(&ide, Key::new(lib.root, "b.rs"));
    e.nav(&ide, Nav::Left);
    assert_eq!(e.focus(), Some(&lib));
    // A removed folder is forgotten.
    ide.remove_root(lib.root).unwrap();
    e.retain_roots(&ide);
    settle(&mut ide, &mut e);
    assert_eq!(names(&ide, &e), ["a.rs"]);
    assert!(!e.is_expanded(&lib));
    let _ = std::fs::remove_dir_all(&d);
}
