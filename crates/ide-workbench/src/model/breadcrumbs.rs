//! The editor's breadcrumb row (UI-007): where the active file is, from
//! its workspace folder down, with the folder of a project the providers
//! found marked as the project. Each place is a key of the project tool
//! window, so choosing it reveals it there. Bounded to [`MAX_CRUMBS`].

use std::path::Path;

use ide_core::{Ide, ProjectsState};

use ide_core::contracts::appearance::Glyph;

use super::explorer::{Key, Kind};
use super::file_icons::{self, FileIcon};
use super::icons::Icon;

/// The most places shown; deeper paths keep the folder and the nearest
/// places, with an ellipsis between.
pub const MAX_CRUMBS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrumbKind {
    /// The workspace folder.
    Root,
    /// A folder that is a project the providers found.
    Project,
    Folder,
    File,
    /// Places left out between the folder and the nearest ones.
    Elided,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    pub label: String,
    pub kind: CrumbKind,
    /// Where it is in the project tool window (none for a file outside
    /// the workspace or an elision).
    pub key: Option<Key>,
}

/// The glyph drawn before a crumb, from the core's appearance resolver
/// (the workspace folder and a file from the workbench icons, a project
/// from the project icons); folders and elisions have none.
pub fn icon(ide: &Ide, kind: CrumbKind) -> Option<Icon> {
    let workbench = |glyph| FileIcon::from_ref(&ide.appearance().workbench(None, glyph)).glyph;
    match kind {
        CrumbKind::Root => Some(workbench(Glyph::Layers)),
        CrumbKind::Project => {
            file_icons::of_logical(ide, Kind::Project, None, &[]).map(|i| i.glyph)
        }
        CrumbKind::File => Some(workbench(Glyph::File)),
        CrumbKind::Folder | CrumbKind::Elided => None,
    }
}

/// The places of `path`; `untitled` documents have their name only.
pub fn breadcrumbs(ide: &Ide, path: &Path, untitled: bool) -> Vec<Crumb> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let file = |key| Crumb {
        label: name.clone(),
        kind: CrumbKind::File,
        key,
    };
    if untitled {
        return vec![file(None)];
    }
    let Some(key) = Key::from_local(ide, path) else {
        // Outside the workspace: its folder, as text. Where Sorite keeps
        // scratches says nothing to the person.
        let mut out = Vec::new();
        if ide.is_scratch_path(path) {
            return vec![
                Crumb {
                    label: "Scratchpads".into(),
                    kind: CrumbKind::Folder,
                    key: None,
                },
                file(None),
            ];
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            out.push(Crumb {
                label: parent.display().to_string(),
                kind: CrumbKind::Folder,
                key: None,
            });
        }
        out.push(file(None));
        return out;
    };
    let project_dirs: Vec<&Path> = match ide.projects() {
        ProjectsState::Ready(r) => r.projects.iter().map(|p| p.root.as_path()).collect(),
        _ => Vec::new(),
    };
    let root = ide.roots().iter().find(|r| r.id() == key.root);
    let mut out = vec![Crumb {
        label: root.map_or_else(String::new, |r| r.label().to_string()),
        kind: CrumbKind::Root,
        key: Some(Key::new(key.root, "")),
    }];
    let parts: Vec<&str> = key.rel.split('/').filter(|p| !p.is_empty()).collect();
    let mut rel = String::new();
    let mut local = root.map(|r| r.root().to_path_buf());
    for (i, part) in parts.iter().enumerate() {
        if !rel.is_empty() {
            rel.push('/');
        }
        rel.push_str(part);
        if let Some(l) = local.as_mut() {
            l.push(part);
        }
        let last = i + 1 == parts.len();
        let kind = if last {
            CrumbKind::File
        } else if local.as_deref().is_some_and(|l| project_dirs.contains(&l)) {
            CrumbKind::Project
        } else {
            CrumbKind::Folder
        };
        out.push(Crumb {
            label: (*part).to_string(),
            kind,
            key: Some(Key::new(key.root, rel.clone())),
        });
    }
    if out.len() > MAX_CRUMBS {
        let keep = MAX_CRUMBS - 2;
        let tail = out.split_off(out.len() - keep);
        out.truncate(1);
        out.push(Crumb {
            label: "…".into(),
            kind: CrumbKind::Elided,
            key: None,
        });
        out.extend(tail);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::IdeOptions;
    use ide_core::config::ConfigPaths;

    fn ide(name: &str) -> (Ide, std::path::PathBuf, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("ui-crumbs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let ws = d.join("ws");
        std::fs::create_dir_all(ws.join("a/b/c/d/e/f/g/h")).unwrap();
        std::fs::create_dir_all(d.join("config")).unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(d.join("config"))));
        ide.open_workspace(&ws).unwrap();
        let ws = ide.roots()[0].root().to_path_buf();
        (ide, d, ws)
    }

    #[test]
    fn a_file_reads_from_its_folder_down() {
        let (ide, d, ws) = ide("plain");
        let crumbs = breadcrumbs(&ide, &ws.join("a/b/x.rs"), false);
        let labels: Vec<_> = crumbs.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["ws", "a", "b", "x.rs"]);
        assert_eq!(crumbs[0].kind, CrumbKind::Root);
        assert_eq!(crumbs[3].kind, CrumbKind::File);
        let root = ide.roots()[0].id();
        assert_eq!(crumbs[2].key, Some(Key::new(root, "a/b")));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn deep_paths_are_bounded_and_others_have_no_place() {
        let (ide, d, ws) = ide("deep");
        let crumbs = breadcrumbs(&ide, &ws.join("a/b/c/d/e/f/g/h/x.rs"), false);
        assert_eq!(crumbs.len(), MAX_CRUMBS);
        assert_eq!(crumbs[0].label, "ws");
        assert_eq!(crumbs[1].kind, CrumbKind::Elided);
        assert_eq!(crumbs.last().unwrap().label, "x.rs");
        let outside = breadcrumbs(&ide, Path::new("/elsewhere/y.txt"), false);
        assert!(outside.iter().all(|c| c.key.is_none()));
        assert_eq!(outside.last().unwrap().label, "y.txt");
        let untitled = breadcrumbs(&ide, Path::new("Untitled-1"), true);
        assert_eq!(untitled.len(), 1);
        let _ = std::fs::remove_dir_all(d);
    }
}
