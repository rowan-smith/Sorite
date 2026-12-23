//! Keyboard shortcuts: defaults plus the user's overrides from
//! `settings.toml` (`[keybindings]`).
//!
//! Chords are written `Ctrl+Shift+F`. `Ctrl`, `Cmd` and `Mod` all mean the
//! platform's primary modifier (Command on macOS, Control elsewhere). An
//! empty override removes a default.

use std::collections::BTreeMap;
use std::fmt;

/// Default shortcuts: command id → chord.
pub const DEFAULT_BINDINGS: &[(&str, &str)] = &[
    ("file.new", "Ctrl+N"),
    ("file.openFolder", "Ctrl+O"),
    ("file.save", "Ctrl+S"),
    ("file.saveAll", "Ctrl+Alt+S"),
    ("file.saveAs", "Ctrl+Shift+S"),
    ("file.close", "Ctrl+W"),
    ("edit.undo", "Ctrl+Z"),
    ("edit.redo", "Ctrl+Shift+Z"),
    ("edit.selectAll", "Ctrl+A"),
    ("edit.find", "Ctrl+F"),
    ("edit.replace", "Ctrl+H"),
    ("search.findInFiles", "Ctrl+Shift+F"),
    ("go.quickOpen", "Ctrl+P"),
    ("go.toLine", "Ctrl+G"),
    ("go.back", "Ctrl+Alt+ArrowLeft"),
    ("language.goToTestOrSource", "Ctrl+Shift+T"),
    ("go.forward", "Ctrl+Alt+ArrowRight"),
    ("view.commandPalette", "Ctrl+Shift+P"),
    ("view.toggleProblems", "Ctrl+Shift+M"),
    ("language.gotoDefinition", "F12"),
    ("language.findReferences", "Shift+F12"),
    ("language.renameSymbol", "F2"),
    ("language.formatDocument", "Shift+Alt+F"),
    ("edit.expandSelection", "Ctrl+Shift+Alt+ArrowRight"),
    ("edit.shrinkSelection", "Ctrl+Shift+Alt+ArrowLeft"),
    ("language.quickFix", "Ctrl+Period"),
    ("editor.triggerSuggest", "Ctrl+Space"),
    ("editor.signatureHelp", "Ctrl+Shift+Space"),
    ("editor.showHover", "Ctrl+K"),
    ("tasks.build", "Ctrl+Shift+B"),
    ("view.toggleTasks", "Ctrl+Shift+U"),
    ("terminal.new", "Ctrl+Shift+Backtick"),
    ("debug.startOrContinue", "F5"),
    ("debug.stop", "Shift+F5"),
    ("debug.pause", "F6"),
    ("debug.stepOver", "F10"),
    ("debug.stepInto", "F11"),
    ("debug.stepOut", "Shift+F11"),
    ("debug.toggleBreakpoint", "F9"),
    ("view.toggleDebug", "Ctrl+Shift+D"),
    ("run.run", "Ctrl+F5"),
    ("run.rerun", "Ctrl+Shift+F5"),
    ("run.stop", "Ctrl+F2"),
    ("view.focusEditor", "Ctrl+1"),
    ("app.nextTab", "Ctrl+Tab"),
    ("app.previousTab", "Ctrl+Shift+Tab"),
    ("ai.toggleChat", "Ctrl+Shift+I"),
    ("ai.inlineSuggest", "Alt+Backslash"),
];

/// Keys accepted in chords (names as egui spells them).
const KEYS: &[&str] = &[
    "Tab",
    "Enter",
    "Escape",
    "Space",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "Minus",
    "Plus",
    "Equals",
    "Comma",
    "Period",
    "Slash",
    "Backslash",
    "Semicolon",
    "Backtick",
];

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyChord {
    /// Command on macOS, Control elsewhere.
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
    /// Key name: a letter `A`–`Z`, a digit, or one of the named keys.
    pub key: String,
}

impl KeyChord {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut chord = KeyChord {
            primary: false,
            shift: false,
            alt: false,
            key: String::new(),
        };
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let (key, modifiers) = parts.split_last().ok_or("empty shortcut")?;
        for m in modifiers {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "cmd" | "mod" | "command" | "control" => chord.primary = true,
                "shift" => chord.shift = true,
                "alt" | "option" => chord.alt = true,
                other => return Err(format!("unknown modifier `{other}` in `{text}`")),
            }
        }
        let key = if key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric()) {
            key.to_ascii_uppercase()
        } else if let Some(name) = KEYS.iter().find(|k| k.eq_ignore_ascii_case(key)) {
            (*name).to_owned()
        } else {
            return Err(format!("unknown key `{key}` in `{text}`"));
        };
        chord.key = key;
        Ok(chord)
    }

    fn modifier_count(&self) -> usize {
        usize::from(self.primary) + usize::from(self.shift) + usize::from(self.alt)
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let primary = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        for (on, name) in [
            (self.primary, primary),
            (self.shift, "Shift"),
            (self.alt, "Alt"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&self.key)
    }
}

/// A base keymap an extension contributes (`contributes.keymaps`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseKeymap {
    /// `publisher.extension/id`, the value of the `keymap` setting.
    pub id: String,
    pub label: String,
    pub description: String,
    pub extension: String,
    /// Command id to chord; an empty chord unbinds.
    pub bindings: BTreeMap<String, String>,
}

/// The effective shortcuts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    by_command: BTreeMap<String, KeyChord>,
}

impl Keymap {
    /// Defaults with `overrides` applied. `known` says which command ids
    /// exist. Problems are returned as messages; the rest still applies.
    pub fn build(
        overrides: &BTreeMap<String, String>,
        known: impl Fn(&str) -> bool,
    ) -> (Self, Vec<String>) {
        Self::build_with(overrides, &[], known)
    }

    /// [`Keymap::build`] with frontend and extension commands' default
    /// keys, which give way to built-in defaults (and to earlier entries)
    /// using the same chord.
    pub fn build_with(
        overrides: &BTreeMap<String, String>,
        contributed_defaults: &[(String, String)],
        known: impl Fn(&str) -> bool,
    ) -> (Self, Vec<String>) {
        Self::build_layered(overrides, contributed_defaults, None, known)
    }

    /// [`Keymap::build_with`] over a base keymap (an extension's
    /// `contributes.keymaps`, chosen with the `keymap` setting). The base
    /// replaces the default chords of the commands it lists and takes its
    /// chords from any other command; an empty chord unbinds. The user's
    /// overrides still win. Entries for commands not registered yet are
    /// skipped quietly (a frontend registers its own after start-up);
    /// unreadable chords are reported.
    pub fn build_layered(
        overrides: &BTreeMap<String, String>,
        contributed_defaults: &[(String, String)],
        base: Option<(&str, &BTreeMap<String, String>)>,
        known: impl Fn(&str) -> bool,
    ) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let mut by_command: BTreeMap<String, KeyChord> = DEFAULT_BINDINGS
            .iter()
            .map(|(c, k)| ((*c).to_owned(), KeyChord::parse(k).expect("valid defaults")))
            .collect();
        for (command, chord) in contributed_defaults {
            match KeyChord::parse(chord) {
                Ok(chord) => {
                    if let Some((other, _)) = by_command.iter().find(|(_, k)| **k == chord) {
                        warnings.push(format!(
                            "keybindings: `{chord}` of `{command}` is already used by `{other}`"
                        ));
                    } else {
                        by_command.insert(command.clone(), chord);
                    }
                }
                Err(err) => warnings.push(format!("keybindings: `{command}`: {err}")),
            }
        }
        if let Some((name, base)) = base {
            for (command, chord) in base {
                if !known(command) {
                    continue;
                }
                if chord.trim().is_empty() {
                    by_command.remove(command);
                    continue;
                }
                match KeyChord::parse(chord) {
                    Ok(chord) => {
                        by_command.retain(|c, k| *k != chord || c == command);
                        by_command.insert(command.clone(), chord);
                    }
                    Err(err) => warnings.push(format!("keymap {name}: `{command}`: {err}")),
                }
            }
        }
        for (command, chord) in overrides {
            if !known(command) {
                // Reported by `unknown_overrides` once every command is
                // registered: a frontend registers its own after start-up.
                continue;
            }
            if chord.trim().is_empty() {
                by_command.remove(command);
                continue;
            }
            match KeyChord::parse(chord) {
                Ok(chord) => {
                    // The override wins over a default using the same chord.
                    let taken: Vec<String> = by_command
                        .iter()
                        .filter(|(c, k)| **k == chord && *c != command)
                        .map(|(c, _)| c.clone())
                        .collect();
                    for other in taken {
                        if overrides.contains_key(&other) {
                            warnings.push(format!(
                                "keybindings: `{chord}` is set for both `{other}` and `{command}`; using `{command}`"
                            ));
                        }
                        by_command.remove(&other);
                    }
                    by_command.insert(command.clone(), chord);
                }
                Err(err) => warnings.push(format!("keybindings: {err}")),
            }
        }
        (Self { by_command }, warnings)
    }

    /// Warnings for overrides naming no command `known` accepts.
    pub fn unknown_overrides(
        overrides: &BTreeMap<String, String>,
        known: impl Fn(&str) -> bool,
    ) -> Vec<String> {
        overrides
            .keys()
            .filter(|command| !known(command))
            .map(|command| format!("keybindings: unknown command `{command}`"))
            .collect()
    }

    pub fn chord_for(&self, command: &str) -> Option<&KeyChord> {
        self.by_command.get(command)
    }

    pub fn command_for(&self, chord: &KeyChord) -> Option<&str> {
        self.by_command
            .iter()
            .find(|(_, k)| *k == chord)
            .map(|(c, _)| c.as_str())
    }

    /// Bindings with more modifiers first, so `Ctrl+Shift+S` is tried
    /// before `Ctrl+S`.
    pub fn bindings(&self) -> Vec<(&str, &KeyChord)> {
        let mut all: Vec<_> = self
            .by_command
            .iter()
            .map(|(c, k)| (c.as_str(), k))
            .collect();
        all.sort_by_key(|(c, k)| (std::cmp::Reverse(k.modifier_count()), *c));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_parse_case_insensitively_and_reject_junk() {
        let c = KeyChord::parse("cmd+shift+f").unwrap();
        assert!(c.primary && c.shift && !c.alt);
        assert_eq!(c.key, "F");
        assert_eq!(KeyChord::parse("F12").unwrap().key, "F12");
        assert_eq!(KeyChord::parse("Ctrl+pageup").unwrap().key, "PageUp");
        for bad in ["", "Ctrl+", "Hyper+X", "Ctrl+NotAKey"] {
            assert!(KeyChord::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn overrides_rebind_unbind_and_resolve_conflicts() {
        let overrides = BTreeMap::from([
            ("edit.find".to_owned(), "Ctrl+Shift+F".to_owned()),
            ("go.toLine".to_owned(), String::new()),
            ("no.such".to_owned(), "Ctrl+Q".to_owned()),
            ("file.save".to_owned(), "Hyper+S".to_owned()),
        ]);
        let (map, warnings) = Keymap::build(&overrides, |c| c != "no.such");
        let find = KeyChord::parse("Ctrl+Shift+F").unwrap();
        assert_eq!(map.command_for(&find), Some("edit.find"));
        assert!(
            map.chord_for("search.findInFiles").is_none(),
            "the default it displaced is unbound"
        );
        assert!(map.chord_for("go.toLine").is_none());
        assert_eq!(
            map.chord_for("file.save"),
            Some(&KeyChord::parse("Ctrl+S").unwrap()),
            "an invalid override keeps the default"
        );
        assert_eq!(warnings.len(), 1, "only the invalid chord: {warnings:?}");
        assert_eq!(
            Keymap::unknown_overrides(&overrides, |c| c != "no.such"),
            ["keybindings: unknown command `no.such`"]
        );
        let order: Vec<_> = map
            .bindings()
            .into_iter()
            .map(|(_, k)| k.modifier_count())
            .collect();
        assert!(order.windows(2).all(|w| w[0] >= w[1]));
    }
}
