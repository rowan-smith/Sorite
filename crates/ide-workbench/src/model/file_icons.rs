//! File and folder icons from the core's appearance resolver (ADR 0065,
//! NF-R11; NF-023). The window chooses no icon by item kind: it asks the
//! core to classify the item and resolve its icon, and draws what comes
//! back (a built-in glyph, or a language badge, in a tint).
//!
//! The resolver reads the selected icon packs and the language modules'
//! badges (`icon = { badge, tone }` on `[[contributes.languages]]`,
//! NF-R10); a change of either is `Invalidation::Appearance`, after which
//! rows and tabs resolve again.

use std::path::Path;

use ide_core::Ide;
use ide_core::appearance::{Facts, Item};
use ide_core::contracts::IconTone;
use ide_core::contracts::appearance::{AssetRef, Glyph, IconRef, ItemKind, Tint};
use ide_core::languages::provider::TargetKind;

use super::explorer::Kind;
use super::icons::Icon;

/// What a file or folder row, or a tab, shows before its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIcon {
    /// The glyph to draw when there is no badge.
    pub glyph: Icon,
    /// A short badge drawn in place of the glyph (a language's).
    pub badge: Option<String>,
    /// A tone role; `None` draws in the secondary text colour.
    pub tone: Option<IconTone>,
    /// A small mark over the base (generated, excluded, a symlink).
    pub overlay: Option<Icon>,
}

impl FileIcon {
    /// The generic file icon (tabs that show no file: artifacts, diffs).
    pub fn file() -> Self {
        Self::of_glyph(Icon::File)
    }

    /// The generic folder icon.
    pub fn folder() -> Self {
        Self::of_glyph(Icon::Folder)
    }

    fn of_glyph(glyph: Icon) -> Self {
        Self {
            glyph,
            badge: None,
            tone: None,
            overlay: None,
        }
    }

    /// What the resolver answered, in the window's terms.
    pub fn from_ref(icon: &IconRef) -> Self {
        let (glyph, badge) = asset(&icon.base);
        Self {
            glyph,
            badge,
            tone: match icon.tint {
                Tint::Tone(tone) => Some(tone),
                Tint::Text | Tint::Original => None,
                #[allow(unreachable_patterns, reason = "the tint enum may grow")]
                _ => None,
            },
            overlay: icon.overlay.as_ref().map(|o| asset(o).0),
        }
    }
}

fn asset(asset: &AssetRef) -> (Icon, Option<String>) {
    match asset {
        AssetRef::Builtin { glyph, badge } => {
            (of_glyph(*glyph), badge.map(|b| b.as_str().to_owned()))
        }
        // Third-party pack assets arrive with manifest format 5 (P4-035).
        #[allow(unreachable_patterns, reason = "the asset enum is non-exhaustive")]
        _ => (Icon::File, None),
    }
}

/// The window's icon of a resolver glyph. The two sets carry the same
/// names (the prototype's); a glyph the window lacks draws as a file.
pub fn of_glyph(glyph: Glyph) -> Icon {
    Icon::ALL
        .iter()
        .copied()
        .find(|i| i.name() == glyph.as_str())
        .unwrap_or(Icon::File)
}

/// The icon of the file or folder at `path` (`open` for an expanded
/// folder).
pub fn of_path(ide: &Ide, path: &Path, folder: bool, open: bool) -> FileIcon {
    let class = ide.classify_path(path, folder);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    let icon = ide.appearance().resolve(
        &class,
        &Item {
            name,
            parent,
            open,
            unreadable: false,
        },
    );
    FileIcon::from_ref(&icon)
}

/// The icon of the file at `path`.
pub fn of_file(ide: &Ide, path: &Path) -> FileIcon {
    of_path(ide, path, false, false)
}

/// The icon of a logical row of the project tool window: projects,
/// groups and targets from the project icons, the rest from the
/// workbench icons. `None` for files and documents (their own icons).
pub fn of_logical(ide: &Ide, kind: Kind, target: Option<TargetKind>) -> Option<FileIcon> {
    let appearance = ide.appearance();
    let item = match kind {
        Kind::File | Kind::Document => return None,
        Kind::Root => ItemKind::Root,
        Kind::Project => ItemKind::Project,
        Kind::Group => ItemKind::ProjectGroup,
        Kind::Target => ItemKind::Target,
        Kind::Reference => {
            return Some(FileIcon::from_ref(
                &appearance.workbench(None, Glyph::Arrow),
            ));
        }
        Kind::Fact | Kind::Note => {
            return Some(FileIcon::from_ref(&appearance.workbench(None, Glyph::Info)));
        }
    };
    let class = appearance.classify(&Facts {
        kind: item,
        target,
        ..Facts::default()
    });
    Some(FileIcon::from_ref(
        &appearance.resolve(&class, &Item::default()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::IdeOptions;
    use ide_core::config::ConfigPaths;

    #[test]
    fn the_resolver_names_the_icons_and_the_rest_fall_back() {
        let dir = std::env::temp_dir().join(format!("nf-file-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
        let badge = |p: &str| {
            let i = of_file(&ide, Path::new(p));
            i.badge.map(|b| (b, i.tone))
        };
        // A bundled language module (Rust) and built-in formats.
        assert_eq!(
            badge("src/main.rs"),
            Some(("RS".into(), Some(IconTone::Orange)))
        );
        assert_eq!(
            badge("README.md"),
            Some(("M↓".into(), Some(IconTone::Blue)))
        );
        assert_eq!(
            badge("package.json"),
            Some(("{}".into(), Some(IconTone::Yellow)))
        );
        // No language icon: the file glyph.
        assert_eq!(of_file(&ide, Path::new("data.bin")).glyph, Icon::File);
        assert_eq!(of_file(&ide, Path::new("data.bin")).badge, None);
        assert_eq!(
            of_path(&ide, Path::new("src"), true, false).glyph,
            Icon::Folder
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_rows_take_the_project_icons() {
        let dir = std::env::temp_dir().join(format!("nf-logical-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
        let of = |k, t| of_logical(&ide, k, t).map(|i| (i.glyph, i.tone));
        assert_eq!(of(Kind::Project, None), Some((Icon::Box, None)));
        assert_eq!(of(Kind::Group, None), Some((Icon::Layers, None)));
        assert_eq!(
            of(Kind::Target, Some(TargetKind::Test)),
            Some((Icon::Check, Some(IconTone::Green)))
        );
        assert_eq!(
            of(Kind::Target, Some(TargetKind::Binary)),
            Some((Icon::Play, Some(IconTone::Green)))
        );
        assert_eq!(of(Kind::Reference, None), Some((Icon::Arrow, None)));
        assert_eq!(of(Kind::Note, None), Some((Icon::Info, None)));
        assert_eq!(of(Kind::File, None), None);
        assert_eq!(of(Kind::Document, None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_resolver_glyph_has_a_window_icon() {
        for g in Glyph::ALL {
            assert_eq!(of_glyph(*g).name(), g.as_str(), "{g:?}");
        }
    }
}
