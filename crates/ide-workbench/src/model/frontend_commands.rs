//! The Phase 3 035 commands a frontend carries out, as the native shell
//! decides them: which tabs a "close" command closes, the choices of the
//! status bar's pickers and the settings each choice writes. The core
//! registers the commands, their menus and groups; the host applies these
//! decisions with the core's own setters.

use std::path::Path;

use ide_core::Ide;
use ide_core::commands::ids;
use ide_core::settings_catalogue::SettingScope;
use ide_core::text::LineEnding;

/// Which tabs of a group `command` closes when run on the tab at `at`:
/// pinned tabs and tabs with unsaved changes stay (the second list), so
/// a bulk close never asks once per file or loses work.
pub fn tabs_to_close<K: Clone + PartialEq>(
    command: &str,
    tabs: &[K],
    at: usize,
    pinned: impl Fn(&K) -> bool,
    unsaved: impl Fn(&K) -> bool,
) -> (Vec<K>, Vec<K>) {
    let chosen: Vec<&K> = match command {
        ids::CLOSE_OTHERS => tabs
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != at)
            .map(|(_, k)| k)
            .collect(),
        ids::CLOSE_TO_THE_RIGHT => tabs.iter().skip(at + 1).collect(),
        ids::CLOSE_SAVED | ids::CLOSE_ALL => tabs.iter().collect(),
        _ => Vec::new(),
    };
    let mut close = Vec::new();
    let mut kept = Vec::new();
    for k in chosen {
        if pinned(k) {
            continue;
        }
        if unsaved(k) {
            if command != ids::CLOSE_SAVED {
                kept.push(k.clone());
            }
            continue;
        }
        close.push(k.clone());
    }
    (close, kept)
}

/// The line endings offered, with the current one marked.
pub fn line_ending_choices(current: LineEnding) -> Vec<(String, LineEnding)> {
    [
        (LineEnding::Lf, "LF (Linux, macOS)"),
        (LineEnding::Crlf, "CRLF (Windows)"),
    ]
    .into_iter()
    .map(|(e, label)| {
        let mark = if e == current { " (current)" } else { "" };
        (format!("{label}{mark}"), e)
    })
    .collect()
}

/// One indentation choice: spaces of a width, or tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indentation {
    pub spaces: bool,
    pub size: u32,
}

/// The indentation choices of the status bar's picker.
pub fn indentation_choices() -> Vec<(String, Indentation)> {
    let mut out = Vec::new();
    for size in [2, 4, 8] {
        out.push((
            format!("Spaces: {size}"),
            Indentation { spaces: true, size },
        ));
    }
    for size in [2, 4, 8] {
        out.push((
            format!("Tabs: {size}"),
            Indentation {
                spaces: false,
                size,
            },
        ));
    }
    out
}

/// Write an indentation for one language (`editor.insert_spaces` and
/// `editor.tab_size` in its language scope): files of that language take
/// it; an `.editorconfig` that applies still wins.
pub fn set_indentation(ide: &mut Ide, language: &str, choice: Indentation) -> Result<(), String> {
    let scope = SettingScope::Language(language.to_owned());
    ide.set_setting(
        "editor.insert_spaces",
        &scope,
        serde_json::Value::Bool(choice.spaces),
    )
    .map_err(|e| e.to_string())?;
    ide.set_setting(
        "editor.tab_size",
        &scope,
        serde_json::Value::from(choice.size),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The languages offered for "files like this one": (id, name), by name.
pub fn language_choices(ide: &Ide) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = ide
        .languages()
        .iter()
        .map(|l| (l.id.as_str().to_owned(), l.name.clone()))
        .collect();
    out.sort_by_key(|l| l.1.to_lowercase());
    out
}

/// The `files.associations` glob for files like `path`: its extension,
/// or its whole name when it has none (`Makefile`).
pub fn association_glob(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) if !name.starts_with('.') || name.matches('.').count() > 1 => {
            Some(format!("*.{ext}"))
        }
        _ => Some(name.to_owned()),
    }
}

/// The path of `path` relative to the workspace folder that holds it, with
/// `/` between parts; multi-root workspaces name the folder first.
pub fn relative_text(ide: &Ide, path: &Path) -> Option<String> {
    let key = super::explorer::Key::from_local(ide, path)?;
    Some(super::files::place_text(ide, &key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn bulk_closes_keep_pinned_and_unsaved_tabs() {
        let tabs = ["a", "b", "c", "d"];
        let pinned = |k: &&str| *k == "a";
        let unsaved = |k: &&str| *k == "c";
        let run = |id| tabs_to_close(id, &tabs, 1, pinned, unsaved);
        assert_eq!(run(ids::CLOSE_OTHERS), (vec!["d"], vec!["c"]));
        assert_eq!(run(ids::CLOSE_TO_THE_RIGHT), (vec!["d"], vec!["c"]));
        assert_eq!(run(ids::CLOSE_ALL), (vec!["b", "d"], vec!["c"]));
        // Close Saved leaves unsaved tabs by definition: nothing to report.
        assert_eq!(run(ids::CLOSE_SAVED), (vec!["b", "d"], vec![]));
        assert_eq!(run("tabs.unknown"), (vec![], vec![]));
    }

    #[test]
    fn choices_mark_the_current_line_ending() {
        let c = line_ending_choices(LineEnding::Crlf);
        assert_eq!(c[0].0, "LF (Linux, macOS)");
        assert_eq!(c[1].0, "CRLF (Windows) (current)");
        assert_eq!(indentation_choices().len(), 6);
    }

    #[test]
    fn associations_use_the_extension_or_the_name() {
        let glob = |p: &str| association_glob(&PathBuf::from(p));
        assert_eq!(glob("src/main.rs").as_deref(), Some("*.rs"));
        assert_eq!(glob("Makefile").as_deref(), Some("Makefile"));
        assert_eq!(glob(".bashrc").as_deref(), Some(".bashrc"));
        assert_eq!(glob(".env.local").as_deref(), Some("*.local"));
    }
}
