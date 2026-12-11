//! File-type icons (UI-008 owner decision): the badge a language module
//! registers for its language (`icon = { badge, tone }` on
//! `[[contributes.languages]]`, NF-R10), read from the core's language
//! registry by the file's path. Files of a language without an icon, and
//! files no language claims, take the generic file icon; folders take the
//! folder icon. Hosts draw the badge in its tone's token colour.

use std::path::Path;

use ide_core::Ide;
use ide_core::languages::LanguageIcon;

/// What a file or folder row, or a tab, shows before its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileIcon {
    /// The language module's badge.
    Language(LanguageIcon),
    /// A file with no language icon.
    File,
    /// A folder.
    Folder,
}

/// The icon of the file at `path`.
pub fn of_file(ide: &Ide, path: &Path) -> FileIcon {
    match &ide.languages().detect(path).icon {
        Some(icon) => FileIcon::Language(icon.clone()),
        None => FileIcon::File,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::IdeOptions;
    use ide_core::config::ConfigPaths;
    use ide_core::languages::IconTone;

    #[test]
    fn language_modules_name_the_icons_and_the_rest_fall_back() {
        let dir = std::env::temp_dir().join(format!("nf-file-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
        let badge = |p: &str| match of_file(&ide, Path::new(p)) {
            FileIcon::Language(i) => Some((i.badge().to_string(), i.tone())),
            _ => None,
        };
        // A bundled language module (Rust) and a built-in format.
        assert_eq!(badge("src/main.rs"), Some(("RS".into(), IconTone::Orange)));
        assert_eq!(badge("README.md"), Some(("M↓".into(), IconTone::Blue)));
        assert_eq!(badge("package.json"), Some(("{}".into(), IconTone::Yellow)));
        // No icon: plain text, unknown files.
        assert_eq!(of_file(&ide, Path::new("notes.txt")), FileIcon::File);
        assert_eq!(of_file(&ide, Path::new("data.bin")), FileIcon::File);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
