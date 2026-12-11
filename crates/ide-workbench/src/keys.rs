//! The key map model: from a key press to a command, the same way on every
//! host (NF-006). A port of the WebView workbench's `keys.ts` and of its
//! shortcut rules in `App.tsx`.
//!
//! The chords and the user's overrides live in the core
//! ([`ide_core::keybindings::Keymap`]); a conflict between them is reported
//! there as a notice when the map is built. This module adds what a host
//! needs on top: matching a press against a chord with the platform's
//! primary modifier, labels as each platform writes them, and the
//! when-contexts that decide whether a focused widget keeps a key.
//!
//! Key handling goes platform event, [`route`], command: a view never
//! matches raw keys for commands.

use ide_core::keybindings::{KeyChord, Keymap};

/// Which modifier is "primary": Command on macOS, Control elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Other,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Other
        }
    }
}

/// Physical modifier keys held with a press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Command on macOS (the Windows or Super key elsewhere, where a host
    /// reports it).
    pub meta: bool,
}

/// A key press as the core names keys: a letter `A`-`Z`, a digit, `F1`-
/// `F12`, or a named key (`Enter`, `ArrowUp`, `Backtick`, ...). Hosts
/// give the physical key where they know it, so shortcuts do not move
/// with the keyboard layout (as `KeyboardEvent.code` in the WebView).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Press {
    pub key: String,
    pub mods: Mods,
}

impl Press {
    /// `key` as the core names it, or as a host names the arrows (`Up`,
    /// `Down`, `Left`, `Right`: egui's names), which become `ArrowUp`...
    pub fn new(key: &str, mods: Mods) -> Self {
        let key = match key {
            "Up" => "ArrowUp",
            "Down" => "ArrowDown",
            "Left" => "ArrowLeft",
            "Right" => "ArrowRight",
            other => other,
        };
        Self {
            key: key.to_owned(),
            mods,
        }
    }
}

/// Whether `press` is `chord` on `platform`. The other platform's primary
/// modifier must not be held (Control+S is not Save on macOS).
pub fn matches(chord: &KeyChord, press: &Press, platform: Platform) -> bool {
    let (primary, other) = match platform {
        Platform::Mac => (press.mods.meta, press.mods.ctrl),
        Platform::Other => (press.mods.ctrl, press.mods.meta),
    };
    !other
        && primary == chord.primary
        && press.mods.shift == chord.shift
        && press.mods.alt == chord.alt
        && press.key == chord.key
}

/// How a key is written for people on `platform` (its title): the
/// core's key names (`Backtick`, `ArrowUp`) are for settings files.
pub fn key_title(key: &str, platform: Platform) -> &str {
    let mac = platform == Platform::Mac;
    match key {
        "Backtick" => "`",
        "Minus" => "-",
        "Plus" => "+",
        "Equals" => "=",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "ArrowUp" if mac => "↑",
        "ArrowDown" if mac => "↓",
        "ArrowLeft" if mac => "←",
        "ArrowRight" if mac => "→",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "Escape" if mac => "⎋",
        "Escape" => "Esc",
        "Enter" if mac => "↩",
        "Backspace" if mac => "⌫",
        "Delete" if mac => "⌦",
        "Tab" if mac => "⇥",
        "PageUp" => "Page Up",
        "PageDown" => "Page Down",
        other => other,
    }
}

/// How a chord reads on `platform`: `Ctrl+Shift+P`, or `⌘⇧P` on macOS,
/// with each key's title.
pub fn label(chord: &KeyChord, platform: Platform) -> String {
    let key = key_title(&chord.key, platform);
    match platform {
        Platform::Mac => format!(
            "{}{}{}{}",
            if chord.primary { "⌘" } else { "" },
            if chord.alt { "⌥" } else { "" },
            if chord.shift { "⇧" } else { "" },
            key
        ),
        Platform::Other => {
            let mut parts = Vec::new();
            if chord.primary {
                parts.push("Ctrl");
            }
            if chord.alt {
                parts.push("Alt");
            }
            if chord.shift {
                parts.push("Shift");
            }
            parts.push(key);
            parts.join("+")
        }
    }
}

/// Where the keyboard focus is: the when-context of a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// A text editor of a document.
    Editor,
    /// The terminal: it gets plain primary+letter (Ctrl+C, Ctrl+R, ...).
    Terminal,
    /// A single-purpose text field (palette, quick open, a form).
    TextField,
    /// A field of the find bar: find and replace keys still apply.
    FindBar,
    /// A modal dialog: it owns the keyboard.
    Dialog,
    /// Anything else, or nothing.
    Other,
}

/// The command a press runs in `focus`, if any. `None` leaves the key to
/// the focused widget.
///
/// The rules of the WebView workbench:
/// - a dialog owns the keyboard;
/// - a text field keeps its keys, except for opening the command palette,
///   and the find bar keeps find and replace working;
/// - editing commands (`edit.*` other than find and replace) act on an
///   editor only: elsewhere the focused widget keeps the key (Ctrl+A in a
///   field selects the field's text);
/// - a terminal gets primary+letter itself.
pub fn route<'a>(
    keymap: &'a Keymap,
    press: &Press,
    focus: Focus,
    platform: Platform,
) -> Option<&'a str> {
    if focus == Focus::Dialog {
        return None;
    }
    // Most modifiers first, so Ctrl+Shift+S is not taken by Ctrl+S.
    let (command, chord) = keymap
        .bindings()
        .into_iter()
        .find(|(_, chord)| matches(chord, press, platform))?;
    allowed(command, chord, focus).then_some(command)
}

/// Whether `command`'s `chord` runs it in `focus`, or the key stays with
/// the focused widget: the rules of [`route`]. The macOS menu bar gives an
/// item its key equivalent only when this holds, so a key reaches the same
/// command whether the menu or the window sees it first.
pub fn allowed(command: &str, chord: &KeyChord, focus: Focus) -> bool {
    let finding = command == "edit.find" || command == "edit.replace";
    let editing = (command.starts_with("edit.")
        || crate::model::shell::line_command(command).is_some())
        && !finding;
    match focus {
        Focus::Dialog => false,
        Focus::Editor => true,
        Focus::Terminal => {
            !(chord.primary && !chord.shift && !chord.alt && chord.key.len() == 1) && !editing
        }
        Focus::TextField => command == "view.commandPalette",
        Focus::FindBar => command == "view.commandPalette" || finding,
        Focus::Other => !editing,
    }
}

/// One line of the keyboard reference: command, its title and its chord as
/// `platform` writes it, sorted by command id.
pub fn reference(
    keymap: &Keymap,
    title: impl Fn(&str) -> Option<String>,
    platform: Platform,
) -> Vec<(String, String, String)> {
    let mut rows: Vec<_> = keymap
        .bindings()
        .into_iter()
        .map(|(command, chord)| {
            (
                command.to_owned(),
                title(command).unwrap_or_default(),
                label(chord, platform),
            )
        })
        .collect();
    rows.sort();
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn chord(text: &str) -> KeyChord {
        KeyChord::parse(text).unwrap()
    }

    fn mods(ctrl: bool, shift: bool, alt: bool, meta: bool) -> Mods {
        Mods {
            ctrl,
            shift,
            alt,
            meta,
        }
    }

    // What keys.ts does (it has no test file of its own): the primary
    // modifier per platform, exact modifiers, the other platform's
    // modifier refused.
    #[test]
    fn primary_is_command_on_macos_and_control_elsewhere() {
        let save = chord("Ctrl+S");
        let ctrl_s = Press::new("S", mods(true, false, false, false));
        let cmd_s = Press::new("S", mods(false, false, false, true));
        assert!(matches(&save, &ctrl_s, Platform::Other));
        assert!(!matches(&save, &cmd_s, Platform::Other));
        assert!(matches(&save, &cmd_s, Platform::Mac));
        assert!(!matches(&save, &ctrl_s, Platform::Mac));
        // Both held: the other platform's primary is not allowed.
        let both = Press::new("S", mods(true, false, false, true));
        assert!(!matches(&save, &both, Platform::Other));
        assert!(!matches(&save, &both, Platform::Mac));
    }

    #[test]
    fn modifiers_must_match_exactly() {
        let palette = chord("Ctrl+Shift+P");
        assert!(matches(
            &palette,
            &Press::new("P", mods(true, true, false, false)),
            Platform::Other
        ));
        assert!(!matches(
            &palette,
            &Press::new("P", mods(true, false, false, false)),
            Platform::Other
        ));
        assert!(!matches(
            &palette,
            &Press::new("P", mods(true, true, true, false)),
            Platform::Other
        ));
        let f12 = chord("F12");
        assert!(matches(
            &f12,
            &Press::new("F12", Mods::default()),
            Platform::Mac
        ));
        assert!(!matches(
            &f12,
            &Press::new("F12", mods(false, true, false, false)),
            Platform::Mac
        ));
    }

    #[test]
    fn labels_follow_the_platform() {
        let c = chord("Ctrl+Shift+P");
        assert_eq!(label(&c, Platform::Other), "Ctrl+Shift+P");
        assert_eq!(label(&c, Platform::Mac), "⌘⇧P");
        let c = chord("Alt+Backslash");
        assert_eq!(label(&c, Platform::Other), "Alt+\\");
        assert_eq!(label(&c, Platform::Mac), "⌥\\");
        assert_eq!(label(&chord("Ctrl+Alt+S"), Platform::Other), "Ctrl+Alt+S");
    }

    fn defaults() -> Keymap {
        Keymap::build(&BTreeMap::new(), |_| true).0
    }

    fn press(text: &str) -> Press {
        let c = chord(text);
        Press::new(&c.key, mods(c.primary, c.shift, c.alt, false))
    }

    #[test]
    fn arrow_keys_match_by_either_name() {
        let c = chord("Alt+ArrowUp");
        let alt = mods(false, false, true, false);
        assert!(matches(&c, &Press::new("Up", alt), Platform::Other));
        assert!(matches(&c, &Press::new("ArrowUp", alt), Platform::Other));
        assert!(!matches(&c, &Press::new("Down", alt), Platform::Other));
    }

    #[test]
    fn the_longest_chord_wins() {
        let map = defaults();
        let p = Platform::Other;
        assert_eq!(
            route(&map, &press("Ctrl+S"), Focus::Editor, p),
            Some("file.save")
        );
        assert_eq!(
            route(&map, &press("Ctrl+Shift+S"), Focus::Editor, p),
            Some("file.saveAs")
        );
        assert_eq!(route(&map, &press("Ctrl+Q"), Focus::Editor, p), None);
    }

    #[test]
    fn when_contexts_decide_who_keeps_a_key() {
        let map = defaults();
        let p = Platform::Other;
        // Select All: the editor's command, a field's own key.
        assert_eq!(
            route(&map, &press("Ctrl+A"), Focus::Editor, p),
            Some("edit.selectAll")
        );
        assert_eq!(route(&map, &press("Ctrl+A"), Focus::TextField, p), None);
        assert_eq!(route(&map, &press("Ctrl+A"), Focus::Other, p), None);
        // The palette opens from anywhere but a dialog.
        for focus in [
            Focus::Editor,
            Focus::TextField,
            Focus::FindBar,
            Focus::Terminal,
            Focus::Other,
        ] {
            assert_eq!(
                route(&map, &press("Ctrl+Shift+P"), focus, p),
                Some("view.commandPalette"),
                "{focus:?}"
            );
        }
        assert_eq!(route(&map, &press("Ctrl+Shift+P"), Focus::Dialog, p), None);
        // Find works in the find bar, not in another field.
        assert_eq!(
            route(&map, &press("Ctrl+F"), Focus::FindBar, p),
            Some("edit.find")
        );
        assert_eq!(route(&map, &press("Ctrl+F"), Focus::TextField, p), None);
        // Save from a field is the field's (WebView: text fields keep keys).
        assert_eq!(route(&map, &press("Ctrl+S"), Focus::TextField, p), None);
        // Save with nothing focused runs.
        assert_eq!(
            route(&map, &press("Ctrl+S"), Focus::Other, p),
            Some("file.save")
        );
        // The terminal keeps Ctrl+letter but not Ctrl+Shift+letter or F-keys.
        assert_eq!(route(&map, &press("Ctrl+S"), Focus::Terminal, p), None);
        assert_eq!(
            route(&map, &press("Ctrl+Shift+F"), Focus::Terminal, p),
            Some("search.findInFiles")
        );
        assert_eq!(
            route(&map, &press("F5"), Focus::Terminal, p),
            Some("debug.startOrContinue")
        );
    }

    #[test]
    fn overrides_and_platforms_reach_the_router() {
        let overrides = BTreeMap::from([("go.toLine".to_owned(), "Ctrl+Alt+L".to_owned())]);
        let (map, _) = Keymap::build(&overrides, |_| true);
        let ctrl_alt_l = Press::new("L", mods(true, false, true, false));
        let cmd_alt_l = Press::new("L", mods(false, false, true, true));
        assert_eq!(
            route(&map, &ctrl_alt_l, Focus::Editor, Platform::Other),
            Some("go.toLine")
        );
        assert_eq!(
            route(&map, &cmd_alt_l, Focus::Editor, Platform::Mac),
            Some("go.toLine")
        );
        assert_eq!(route(&map, &ctrl_alt_l, Focus::Editor, Platform::Mac), None);
        assert_eq!(
            route(&map, &press("Ctrl+G"), Focus::Editor, Platform::Other),
            None
        );
    }

    #[test]
    fn the_reference_lists_every_binding_with_its_label() {
        let map = defaults();
        let rows = reference(&map, |c| Some(format!("title of {c}")), Platform::Mac);
        assert_eq!(rows.len(), map.bindings().len());
        let save = rows.iter().find(|r| r.0 == "file.save").unwrap();
        assert_eq!(save.2, "⌘S");
        assert!(rows.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn keys_are_written_with_their_titles() {
        assert_eq!(
            label(&chord("Ctrl+Shift+Backtick"), Platform::Other),
            "Ctrl+Shift+`"
        );
        assert_eq!(label(&chord("Ctrl+Shift+Backtick"), Platform::Mac), "⌘⇧`");
        assert_eq!(label(&chord("Alt+ArrowUp"), Platform::Other), "Alt+Up");
        assert_eq!(label(&chord("Alt+ArrowUp"), Platform::Mac), "⌥↑");
        assert_eq!(label(&chord("Ctrl+Period"), Platform::Other), "Ctrl+.");
        assert_eq!(label(&chord("F5"), Platform::Other), "F5");
    }
}
