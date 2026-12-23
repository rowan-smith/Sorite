//! The native key map (UI-005): every shortcut the native workbench
//! answers to and every shortcut it shows comes from here, so no key and
//! no key title is written into a view.
//!
//! The core owns the key map: its default chords, the defaults commands
//! bring when they are registered, and the user's overrides (`settings
//! [keybindings]`, [`ide_core::keybindings::Keymap`], edited with
//! `Ide::set_keybinding`). The native shell registers its own commands
//! with defaults ([`FRONTEND_DEFAULTS`]: Run, Search Everywhere, tool
//! windows, NF-R6); they give way to the core's defaults on a clash, and
//! the user's overrides apply to them like to any other. This module
//! keeps a copy for the frame and writes chords the platform's way.

use ide_core::Ide;
use ide_core::keybindings::Keymap;

use crate::keys::{self, Platform};

/// Default chords of the native shell's own commands.
pub const FRONTEND_DEFAULTS: &[(&str, &str)] = &[
    // F5 stays Start Debugging; Run is the core's `run.run` on Ctrl+F5
    // and Rerun its `run.rerun` on Ctrl+Shift+F5 (owner, UI-001).
    ("search.everywhere", "Ctrl+Shift+A"),
    ("view.toggleProject", "Alt+1"),
    ("view.toggleTerminal", "Alt+F12"),
    // Line operations: CodeMirror's default keys, as in the WebView editor.
    ("editor.moveLineUp", "Alt+ArrowUp"),
    ("editor.moveLineDown", "Alt+ArrowDown"),
    ("editor.copyLineUp", "Shift+Alt+ArrowUp"),
    ("editor.duplicateLine", "Shift+Alt+ArrowDown"),
    ("editor.deleteLine", "Ctrl+Shift+K"),
    // Comment toggles: the WebView editor's keys (CodeMirror defaults).
    ("editor.toggleLineComment", "Ctrl+Slash"),
    ("editor.toggleBlockComment", "Shift+Alt+A"),
    // Moving between change marks: the WebView editor's keys (changes.ts).
    ("vcs.nextChange", "Alt+F5"),
    ("vcs.previousChange", "Shift+Alt+F5"),
];

/// The key map in use: the core's, copied when it changes (a comparison
/// of tens of entries a frame).
#[derive(Debug, Default)]
pub struct NativeKeymap {
    keymap: Keymap,
    /// Times copied (tests: not every frame).
    pub builds: u64,
}

impl NativeKeymap {
    /// The key map for `ide` now.
    pub fn get(&mut self, ide: &Ide) -> &Keymap {
        if self.builds == 0 || &self.keymap != ide.keymap() {
            self.keymap = ide.keymap().clone();
            self.builds += 1;
        }
        &self.keymap
    }

    /// The key map as last copied (call [`NativeKeymap::get`] once a
    /// frame first).
    pub fn current(&self) -> &Keymap {
        &self.keymap
    }

    /// How `command`'s shortcut reads on `platform`, if it has one.
    pub fn label(&self, command: &str, platform: Platform) -> Option<String> {
        shortcut_label(&self.keymap, command, platform)
    }
}

/// `command`'s shortcut as `platform` writes it.
pub fn shortcut_label(keymap: &Keymap, command: &str, platform: Platform) -> Option<String> {
    keymap
        .chord_for(command)
        .map(|chord| keys::label(chord, platform))
}

/// A title with its shortcut in brackets, for tooltips and accessible
/// names: `Run (Ctrl+F5)`.
pub fn titled(title: &str, shortcut: Option<&str>) -> String {
    match shortcut {
        Some(s) => format!("{title} ({s})"),
        None => title.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::IdeOptions;
    use ide_core::config::ConfigPaths;

    fn session(name: &str, settings: &str) -> (Ide, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nf-keymap-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config")).unwrap();
        std::fs::write(dir.join("config/settings.toml"), settings).unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
        crate::model::shell::register_commands(&mut ide);
        (ide, dir)
    }

    #[test]
    fn frontend_defaults_join_the_core_map_and_overrides_apply_to_them() {
        let (ide, dir) = session("defaults", "");
        let mut map = NativeKeymap::default();
        map.get(&ide);
        assert_eq!(
            map.label("run.run", Platform::Other).as_deref(),
            Some("Ctrl+F5")
        );
        assert_eq!(map.label("run.run", Platform::Mac).as_deref(), Some("⌘F5"));
        assert_eq!(
            map.label("debug.startOrContinue", Platform::Other)
                .as_deref(),
            Some("F5"),
            "F5 stays Debug"
        );
        assert_eq!(
            map.label("view.toggleProject", Platform::Other).as_deref(),
            Some("Alt+1")
        );
        // Built once, not every frame.
        map.get(&ide);
        assert_eq!(map.builds, 1);
        let _ = std::fs::remove_dir_all(&dir);

        let (ide, dir) = session(
            "overrides",
            "[keybindings]\n\"run.run\" = \"Ctrl+Alt+R\"\n\"view.toggleProject\" = \"\"\n",
        );
        let mut map = NativeKeymap::default();
        map.get(&ide);
        assert_eq!(
            map.label("run.run", Platform::Other).as_deref(),
            Some("Ctrl+Alt+R")
        );
        assert_eq!(
            map.label("view.toggleProject", Platform::Other),
            None,
            "unbound"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_edit_through_the_core_reaches_the_native_map() {
        let (mut ide, dir) = session("edit", "");
        let mut map = NativeKeymap::default();
        map.get(&ide);
        ide.set_keybinding("run.run", Some("Ctrl+Alt+F5")).unwrap();
        map.get(&ide);
        assert_eq!(
            map.label("run.run", Platform::Other).as_deref(),
            Some("Ctrl+Alt+F5")
        );
        assert_eq!(map.builds, 2);
        ide.set_keybinding("run.run", None).unwrap();
        map.get(&ide);
        assert_eq!(
            map.label("run.run", Platform::Other).as_deref(),
            Some("Ctrl+F5"),
            "back to the default"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_frontend_default_is_a_shell_command_and_parses() {
        for (id, chord) in FRONTEND_DEFAULTS {
            assert!(
                crate::model::shell::SHELL_COMMANDS
                    .iter()
                    .any(|(c, ..)| c == id),
                "{id} is not a shell command"
            );
            ide_core::keybindings::KeyChord::parse(chord).unwrap();
        }
        // None takes a core default's chord (they would give way silently).
        let core: Vec<_> = ide_core::keybindings::DEFAULT_BINDINGS
            .iter()
            .map(|(_, c)| ide_core::keybindings::KeyChord::parse(c).unwrap())
            .collect();
        for (id, chord) in FRONTEND_DEFAULTS {
            let chord = ide_core::keybindings::KeyChord::parse(chord).unwrap();
            assert!(!core.contains(&chord), "{id}: {chord} is a core default");
        }
    }

    #[test]
    fn titles_carry_the_shortcut() {
        assert_eq!(titled("Run", Some("Ctrl+F5")), "Run (Ctrl+F5)");
        assert_eq!(titled("Run", None), "Run");
    }
}
