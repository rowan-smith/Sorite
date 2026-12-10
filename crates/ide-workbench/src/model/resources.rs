//! Resource identity for the workbench: an execution target plus a place
//! in it (`ide_contracts::wire::ResourceId`), never a bare local path.
//! Display, comparison, joining and relativising go through this module
//! only, so views make no separator or case assumption and a workspace on
//! another target (WSL, SSH, a container) needs no change in them.
//!
//! The core still keeps documents and roots as local paths. The one
//! crossing between the two is [`Resources::from_local`] and
//! [`Resources::to_local`]; when the core speaks resource ids itself
//! (P4-039), those two go and nothing else changes.

use std::path::{Path, PathBuf};

use ide_core::Ide;
use ide_core::contracts::{
    AppFileKind, ContractError, ExecutionTarget, LooseFileId, Place, RelPath, ResourceId, RootId,
};

/// Loose files (opened outside every root) given a token at once.
pub const MAX_LOOSE: usize = 256;

/// How a target spells its paths, for display and comparison only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathForm {
    /// `/`-separated, case-sensitive.
    Posix,
    /// `\`-separated, case-insensitive (ASCII), drive or UNC prefix.
    Windows,
}

impl PathForm {
    /// The form of a root as its host spells it.
    pub fn of(display: &str) -> Self {
        let b = display.as_bytes();
        let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
        if drive || display.starts_with("\\\\") {
            PathForm::Windows
        } else {
            PathForm::Posix
        }
    }

    pub fn separator(self) -> char {
        match self {
            PathForm::Posix => '/',
            PathForm::Windows => '\\',
        }
    }

    fn same(self, a: &str, b: &str) -> bool {
        match self {
            PathForm::Posix => a == b,
            PathForm::Windows => a.eq_ignore_ascii_case(b),
        }
    }
}

/// A workspace root as the workbench shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub id: RootId,
    pub label: String,
    pub target: ExecutionTarget,
    /// The root's path as its own host spells it (shown, never parsed as
    /// a local path).
    pub display: String,
    pub form: PathForm,
}

#[derive(Debug, Clone)]
struct Loose {
    id: LooseFileId,
    display: String,
    local: PathBuf,
}

#[derive(Debug, Default)]
pub struct Resources {
    roots: Vec<Root>,
    loose: Vec<Loose>,
    next_loose: u64,
}

impl Resources {
    pub fn set_roots(&mut self, roots: Vec<Root>) {
        self.roots = roots;
    }

    /// The roots of the core's open workspace, all on this machine.
    pub fn local_roots(ide: &Ide) -> Vec<Root> {
        ide.roots()
            .iter()
            .map(|w| {
                let display = w.root().display().to_string();
                Root {
                    id: RootId(w.id().0),
                    label: w.label().to_string(),
                    target: ExecutionTarget::Local,
                    form: PathForm::of(&display),
                    display,
                }
            })
            .collect()
    }

    pub fn roots(&self) -> &[Root] {
        &self.roots
    }

    pub fn root(&self, id: RootId) -> Option<&Root> {
        self.roots.iter().find(|r| r.id == id)
    }

    fn form(&self, place: &Place) -> PathForm {
        match place {
            Place::Workspace { root, .. } => self.root(*root).map_or(PathForm::Posix, |r| r.form),
            _ => PathForm::Posix,
        }
    }

    /// A short name for tabs and lists: the path in its folder, with the
    /// folder's label first when there are several; the target's name
    /// first when it is not this machine.
    pub fn label(&self, id: &ResourceId) -> String {
        let text = match &id.place {
            Place::Workspace { root, path } => {
                let label = self.root(*root).map_or("?", |r| r.label.as_str());
                if self.roots.len() > 1 && path.is_root() {
                    label.to_string()
                } else if self.roots.len() > 1 {
                    format!("{label}/{path}")
                } else if path.is_root() {
                    label.to_string()
                } else {
                    path.to_string()
                }
            }
            Place::Loose { id } => self.loose_display(*id).unwrap_or("?").to_string(),
            Place::Application { name, .. } => name.clone(),
            _ => "?".into(),
        };
        match &id.target {
            ExecutionTarget::Local => text,
            ExecutionTarget::Named { id } => format!("[{id}] {text}"),
            _ => text,
        }
    }

    /// The whole path as the target spells it (a tooltip, a copy action).
    pub fn full(&self, id: &ResourceId) -> String {
        match &id.place {
            Place::Workspace { root, path } => {
                let Some(r) = self.root(*root) else {
                    return path.to_string();
                };
                let sep = r.form.separator();
                let mut out = r.display.trim_end_matches(sep).to_string();
                for part in path.parts() {
                    out.push(sep);
                    out.push_str(part);
                }
                out
            }
            Place::Loose { id } => self.loose_display(*id).unwrap_or("?").to_string(),
            Place::Application { name, .. } => name.clone(),
            _ => "?".into(),
        }
    }

    /// The same resource: same target, same place, spelled by the
    /// target's rules (case-insensitive on a Windows-form root).
    pub fn same(&self, a: &ResourceId, b: &ResourceId) -> bool {
        if a.target != b.target {
            return false;
        }
        match (&a.place, &b.place) {
            (Place::Workspace { root: ra, path: pa }, Place::Workspace { root: rb, path: pb }) => {
                ra == rb && self.form(&a.place).same(pa.as_str(), pb.as_str())
            }
            _ => a.place == b.place,
        }
    }

    /// A child of a folder resource.
    pub fn join(&self, id: &ResourceId, name: &str) -> Result<ResourceId, ContractError> {
        let Place::Workspace { root, path } = &id.place else {
            return Err(ContractError::invalid(
                "resource",
                "not in a workspace folder",
            ));
        };
        if name.is_empty() || name.contains('/') {
            return Err(ContractError::invalid("file name", "empty or has a `/`"));
        }
        let joined = if path.is_root() {
            RelPath::parse(name)?
        } else {
            RelPath::parse(&format!("{path}/{name}"))?
        };
        Ok(ResourceId {
            target: id.target.clone(),
            place: Place::Workspace {
                root: *root,
                path: joined,
            },
        })
    }

    /// The containing folder (none for a root or a non-workspace place).
    pub fn parent(&self, id: &ResourceId) -> Option<ResourceId> {
        let Place::Workspace { root, path } = &id.place else {
            return None;
        };
        if path.is_root() {
            return None;
        }
        let parent = path.as_str().rsplit_once('/').map_or("", |(p, _)| p);
        Some(ResourceId {
            target: id.target.clone(),
            place: Place::Workspace {
                root: *root,
                path: RelPath::parse(parent).ok()?,
            },
        })
    }

    pub fn file_name<'a>(&'a self, id: &'a ResourceId) -> Option<&'a str> {
        match &id.place {
            Place::Workspace { path, .. } => path.parts().last(),
            Place::Loose { id } => self
                .loose_display(*id)
                .map(|d| d.rsplit(['/', '\\']).next().unwrap_or(d)),
            Place::Application { name, .. } => Some(name),
            _ => None,
        }
    }

    /// `id` relative to `ancestor` (a folder), when it is inside it.
    pub fn relative(&self, id: &ResourceId, ancestor: &ResourceId) -> Option<RelPath> {
        let (Place::Workspace { root: r, path: p }, Place::Workspace { root: ra, path: pa }) =
            (&id.place, &ancestor.place)
        else {
            return None;
        };
        if id.target != ancestor.target || r != ra {
            return None;
        }
        let form = self.form(&id.place);
        let mut parts = p.parts();
        for want in pa.parts() {
            if !form.same(parts.next()?, want) {
                return None;
            }
        }
        RelPath::parse(&parts.collect::<Vec<_>>().join("/")).ok()
    }

    fn loose_display(&self, id: LooseFileId) -> Option<&str> {
        self.loose
            .iter()
            .find(|l| l.id == id)
            .map(|l| l.display.as_str())
    }

    /// The resource of a path the local core reports. Outside every root
    /// it is a loose file with a token (bounded: past [`MAX_LOOSE`] the
    /// oldest token is forgotten).
    pub fn from_local(&mut self, ide: &Ide, path: &Path) -> Option<ResourceId> {
        if let Some((root, spelled)) = ide.owner_root_respelled(path) {
            let rel = spelled.strip_prefix(root.root()).ok()?;
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_str().map(str::to_string))
                .collect::<Option<_>>()?;
            return Some(ResourceId {
                target: ide.target_of(&spelled),
                place: Place::Workspace {
                    root: RootId(root.id().0),
                    path: RelPath::parse(&parts.join("/")).ok()?,
                },
            });
        }
        if let Some(l) = self.loose.iter().find(|l| l.local == path) {
            return Some(ResourceId {
                target: ExecutionTarget::Local,
                place: Place::Loose { id: l.id },
            });
        }
        self.next_loose += 1;
        let id = LooseFileId(self.next_loose);
        if self.loose.len() >= MAX_LOOSE {
            self.loose.remove(0);
        }
        self.loose.push(Loose {
            id,
            display: path.display().to_string(),
            local: path.to_path_buf(),
        });
        Some(ResourceId {
            target: ExecutionTarget::Local,
            place: Place::Loose { id },
        })
    }

    /// The local path the core uses for a resource, while the core still
    /// works on local paths.
    pub fn to_local(&self, ide: &Ide, id: &ResourceId) -> Option<PathBuf> {
        match &id.place {
            Place::Workspace { root, path } => {
                let w = ide.roots().iter().find(|w| w.id().0 == root.0)?;
                let mut out = w.root().to_path_buf();
                out.extend(path.parts());
                Some(out)
            }
            Place::Loose { id } => self
                .loose
                .iter()
                .find(|l| l.id == *id)
                .map(|l| l.local.clone()),
            Place::Application { .. } => None,
            _ => None,
        }
    }
}

/// An application file's resource (settings, keybindings).
pub fn application(file: AppFileKind, name: &str) -> ResourceId {
    ResourceId {
        target: ExecutionTarget::Local,
        place: Place::Application {
            file,
            name: name.into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::contracts::TargetId;

    fn at(root: u64, path: &str, target: &ExecutionTarget) -> ResourceId {
        ResourceId {
            target: target.clone(),
            place: Place::Workspace {
                root: RootId(root),
                path: RelPath::parse(path).unwrap(),
            },
        }
    }

    fn remote() -> ExecutionTarget {
        ExecutionTarget::Named {
            id: TargetId::parse("win-box").unwrap(),
        }
    }

    fn resources() -> Resources {
        let mut r = Resources::default();
        r.set_roots(vec![
            Root {
                id: RootId(1),
                label: "app".into(),
                target: remote(),
                display: "C:\\Users\\dev\\app\\".into(),
                form: PathForm::of("C:\\Users\\dev\\app\\"),
            },
            Root {
                id: RootId(2),
                label: "lib".into(),
                target: ExecutionTarget::Local,
                display: "/home/dev/lib".into(),
                form: PathForm::of("/home/dev/lib"),
            },
        ]);
        r
    }

    #[test]
    fn a_windows_form_root_on_a_unix_host_is_shown_and_compared_by_its_own_rules() {
        let r = resources();
        let main = at(1, "src/Main.rs", &remote());
        assert_eq!(r.full(&main), "C:\\Users\\dev\\app\\src\\Main.rs");
        assert_eq!(r.label(&main), "[win-box] app/src/Main.rs");
        assert!(r.same(&main, &at(1, "SRC/main.rs", &remote())));
        assert!(!r.same(&main, &at(1, "src/Main.rs", &ExecutionTarget::Local)));
        let lib = at(2, "src/Main.rs", &ExecutionTarget::Local);
        assert!(!r.same(&lib, &at(2, "src/main.rs", &ExecutionTarget::Local)));
        assert_eq!(r.full(&lib), "/home/dev/lib/src/Main.rs");
        assert_eq!(PathForm::of("\\\\server\\share"), PathForm::Windows);
    }

    #[test]
    fn join_parent_and_relative_stay_inside_the_place() {
        let r = resources();
        let src = at(1, "src", &remote());
        let file = r.join(&src, "lib.rs").unwrap();
        assert_eq!(file, at(1, "src/lib.rs", &remote()));
        assert!(r.join(&src, "../x").is_err());
        assert!(r.join(&src, "a/b").is_err());
        assert!(r.join(&src, "..").is_err());
        assert_eq!(r.parent(&file), Some(src.clone()));
        assert_eq!(r.parent(&src), Some(at(1, "", &remote())));
        assert_eq!(r.parent(&at(1, "", &remote())), None);
        assert_eq!(r.file_name(&file), Some("lib.rs"));
        assert_eq!(
            r.relative(&at(1, "SRC/a/b.rs", &remote()), &src)
                .map(|p| p.to_string()),
            Some("a/b.rs".into())
        );
        assert_eq!(
            r.relative(&at(2, "src/a.rs", &ExecutionTarget::Local), &src),
            None
        );
        assert_eq!(r.relative(&at(1, "srcx/a.rs", &remote()), &src), None);
        assert_eq!(
            r.join(&at(1, "", &remote()), "x").unwrap(),
            at(1, "x", &remote())
        );
    }

    #[test]
    fn application_files_and_single_folder_labels() {
        let mut r = Resources::default();
        r.set_roots(vec![Root {
            id: RootId(1),
            label: "app".into(),
            target: ExecutionTarget::Local,
            display: "/w/app".into(),
            form: PathForm::Posix,
        }]);
        assert_eq!(r.label(&at(1, "a/b.rs", &ExecutionTarget::Local)), "a/b.rs");
        assert_eq!(r.label(&at(1, "", &ExecutionTarget::Local)), "app");
        let settings = application(AppFileKind::Settings, "settings.toml");
        assert_eq!(r.label(&settings), "settings.toml");
        assert!(r.join(&settings, "x").is_err());
    }
}
