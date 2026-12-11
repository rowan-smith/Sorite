//! The native key map (UI-005): every shortcut the native workbench
//! answers to and every shortcut it shows comes from here, so no key and
//! no key title is written into a view.
//!
//! The core owns the default chords and the user's overrides (`settings
//! [keybindings]`, [`ide_core::keybindings::Keymap`]). The native shell
//! adds defaults for its own commands ([`FRONTEND_DEFAULTS`]: Run, Search
//! Everywhere, tool windows); they give way to the core's defaults on a
//! clash, and the user's overrides apply to them like to any other.
//!
//! Adapter (NF-R6): until the core takes frontend defaults on
//! `CommandDescriptor`, they are passed to `Keymap::build_with` here next
//! to the extensions' defaults, which gives them the same rules.

use ide_core::Ide;
use ide_core::keybindings::Keymap;

use crate::keys::{self, Platform};

/// Default chords of the native shell's own commands.
pub const FRONTEND_DEFAULTS: &[(&str, &str)] = &[
    // F5 stays Start Debugging; Run has its own key (owner, UI-001).
    ("run.start", "Ctrl+F5"),
    ("run.restart", "Ctrl+Shift+F5"),
    ("run.stop", "Ctrl+F2"),
    ("search.everywhere", "Ctrl+Shift+A"),
    ("view.toggleProject", "Alt+1"),
    ("view.toggleTerminal", "Alt+F12"),
];

/// The key map in use, rebuilt when the core's key map or its commands
/// change (both are cheap to compare: tens of entries).
#[derive(Debug, Default)]
pub struct NativeKeymap {
    keymap: Keymap,
    /// What it was built from.
    core: Option<Keymap>,
    commands: usize,
    /// Times built (tests: not rebuilt every frame).
    pub builds: u64,
}

impl NativeKeymap {
    /// The key map for `ide` now.
    pub fn get(&mut self, ide: &Ide) -> &Keymap {
        let commands = ide.commands().iter().count();
        if self.core.as_ref() != Some(ide.keymap()) || self.commands != commands {
            self.keymap = build(ide);
            self.core = Some(ide.keymap().clone());
            self.commands = commands;
            self.builds += 1;
        }
        &self.keymap
    }

    /// The key map as last built (call [`NativeKeymap::get`] once a frame
    /// first).
    pub fn current(&self) -> &Keymap {
        &self.keymap
    }

    /// How `command`'s shortcut reads on `platform`, if it has one.
    pub fn label(&self, command: &str, platform: Platform) -> Option<String> {
        shortcut_label(&self.keymap, command, platform)
    }
}

/// The core's defaults and the user's overrides, with the frontend's own
/// defaults for the commands that are registered. Problems in the user's
/// overrides are the core's to report (it builds the same overrides).
pub fn build(ide: &Ide) -> Keymap {
    let registry = ide.commands();
    let mut defaults = registry.extension_defaults();
    defaults.extend(
        FRONTEND_DEFAULTS
            .iter()
            .filter(|(id, _)| registry.get(id).is_some())
            .map(|(id, chord)| ((*id).to_owned(), (*chord).to_owned())),
    );
    let (keymap, _) = Keymap::build_with(&ide.settings().keybindings, &defaults, |id| {
        registry.get(id).is_some()
    });
    keymap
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
            map.label("run.start", Platform::Other).as_deref(),
            Some("Ctrl+F5")
        );
        assert_eq!(
            map.label("run.start", Platform::Mac).as_deref(),
            Some("⌘F5")
        );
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
            "[keybindings]\n\"run.start\" = \"Ctrl+Alt+R\"\n\"view.toggleProject\" = \"\"\n",
        );
        let mut map = NativeKeymap::default();
        map.get(&ide);
        assert_eq!(
            map.label("run.start", Platform::Other).as_deref(),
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
