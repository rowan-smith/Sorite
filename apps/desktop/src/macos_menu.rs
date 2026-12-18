//! The native macOS menu bar (muda, macOS only).
//!
//! Nothing here decides what the menu holds: [`app_menu::bar`] resolves
//! the shared menu structure against the command registry, the keymap,
//! command availability (workspace, trust) and the keyboard focus, and the
//! in-window menu draws the same structure. This module only mirrors that
//! value into an `NSMenu` when it changes and hands picked entries back as
//! [`app_menu::Action`]s, which the app carries out through the same calls
//! as the in-window menu (`SoriteApp::apply_bar_action`): no command
//! handler, shortcut table or state of its own.
//!
//! Key equivalents. A menu key equivalent takes the key before the window
//! sees it, so the bar sets one only where the key would run the same
//! command in the current focus ([`ide_workbench::keys::allowed`]), and
//! [`MenuBar::note_shortcut`] drops a menu pick that repeats a shortcut
//! the window already ran in the same instant: one key press runs a
//! command once whichever path it took.
//!
//! [`app_menu::bar`]: ide_workbench::model::app_menu::bar
//! [`app_menu::Action`]: ide_workbench::model::app_menu::Action

use ide_core::keybindings::KeyChord;

/// muda's accelerator text for `chord` with the macOS primary modifier
/// (Command), or `None` where the menu should not claim the key: a key
/// muda cannot name, or a bare key other than a function key (typing
/// keys such as Escape, Tab or the arrows stay with the window).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn accelerator_text(chord: &KeyChord) -> Option<String> {
    let key = match chord.key.as_str() {
        "Equals" => "EQUAL".to_owned(),
        "Backtick" => "BACKQUOTE".to_owned(),
        // `+` is Shift+= on most layouts; the menu cannot show it faithfully.
        "Plus" => return None,
        other => other.to_ascii_uppercase(),
    };
    let function_key =
        key.len() >= 2 && key.starts_with('F') && key[1..].chars().all(|c| c.is_ascii_digit());
    if !chord.primary && !chord.alt && !function_key {
        return None;
    }
    let mut text = String::new();
    for (on, name) in [
        (chord.primary, "Cmd+"),
        (chord.shift, "Shift+"),
        (chord.alt, "Alt+"),
    ] {
        if on {
            text.push_str(name);
        }
    }
    text.push_str(&key);
    Some(text)
}

/// A menu title as AppKit shows it: muda reads `&` as a mnemonic marker.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn title_text(title: &str) -> String {
    title.replace('&', "&&")
}

#[cfg(target_os = "macos")]
pub(crate) use imp::MenuBar;

#[cfg(target_os = "macos")]
mod imp {
    use super::{accelerator_text, title_text};
    use ide_core::keybindings::{KeyChord, Keymap};
    use ide_workbench::model::app_menu::{APP_MENU, Action, BarItem};
    use muda::accelerator::Accelerator;
    use muda::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    /// How close a menu pick must follow the same shortcut to be its echo.
    const ECHO: Duration = Duration::from_millis(300);

    /// The installed menu bar and what it shows.
    pub(crate) struct MenuBar {
        menu: Option<Menu>,
        shown: Vec<BarItem>,
        reserved: Vec<KeyChord>,
        actions: HashMap<MenuId, Action>,
        last_shortcut: Option<(String, Instant)>,
    }

    impl MenuBar {
        pub(crate) fn new() -> Self {
            Self {
                menu: None,
                shown: Vec::new(),
                reserved: Vec::new(),
                actions: HashMap::new(),
                last_shortcut: None,
            }
        }

        /// Show `bar`, rebuilding the native menu only when it changed.
        /// `keymap` says which system keys (Hide, Minimize, Quit) are free.
        pub(crate) fn sync(&mut self, bar: Vec<BarItem>, keymap: &Keymap) {
            let reserved: Vec<KeyChord> = keymap
                .bindings()
                .into_iter()
                .map(|(_, c)| c.clone())
                .collect();
            if self.menu.is_some() && bar == self.shown && reserved == self.reserved {
                return;
            }
            let mut actions = HashMap::new();
            let mut next = 0u32;
            let menu = Menu::new();
            for (index, item) in bar.iter().enumerate() {
                let BarItem::Submenu(title, items) = item else {
                    continue;
                };
                let submenu = Submenu::new(title_text(title), true);
                let is_app = index == 0 && title == APP_MENU;
                if is_app {
                    // About first, as every macOS application.
                    let _ = submenu.append(&PredefinedMenuItem::about(
                        Some(&format!("About {APP_MENU}")),
                        None,
                    ));
                    let _ = submenu.append(&PredefinedMenuItem::separator());
                }
                fill(&submenu, items, &mut actions, &mut next, &reserved, is_app);
                if is_app {
                    let _ = submenu.append(&PredefinedMenuItem::separator());
                    let _ = submenu.append(&PredefinedMenuItem::services(None));
                    let _ = submenu.append(&PredefinedMenuItem::separator());
                    // System items with fixed keys only where the keymap
                    // leaves those keys free (Cmd+H is Replace by default).
                    if free(&reserved, "H", false) {
                        let _ = submenu.append(&PredefinedMenuItem::hide(None));
                    }
                    if free(&reserved, "H", true) {
                        let _ = submenu.append(&PredefinedMenuItem::hide_others(None));
                    }
                    let _ = submenu.append(&PredefinedMenuItem::show_all(None));
                }
                let _ = menu.append(&submenu);
            }
            let window = Submenu::new("Window", true);
            if free(&reserved, "M", false) {
                let _ = window.append(&PredefinedMenuItem::minimize(None));
            }
            let _ = window.append(&PredefinedMenuItem::maximize(None));
            let _ = window.append(&PredefinedMenuItem::fullscreen(None));
            let _ = menu.append(&window);
            menu.init_for_nsapp();
            window.set_as_windows_menu_for_nsapp();
            self.menu = Some(menu);
            self.shown = bar;
            self.reserved = reserved;
            self.actions = actions;
        }

        /// The window ran `command` from a key press.
        pub(crate) fn note_shortcut(&mut self, command: &str) {
            self.last_shortcut = Some((command.to_owned(), Instant::now()));
        }

        /// Entries picked since the last call, in order.
        pub(crate) fn take_picks(&mut self) -> Vec<Action> {
            let mut picks = Vec::new();
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                let Some(action) = self.actions.get(&event.id).cloned() else {
                    continue;
                };
                if let (Action::Command(id), Some((last, at))) = (&action, &self.last_shortcut)
                    && id == last
                    && at.elapsed() < ECHO
                {
                    continue; // the key press already ran it
                }
                picks.push(action);
            }
            picks
        }
    }

    fn free(reserved: &[KeyChord], key: &str, alt: bool) -> bool {
        !reserved
            .iter()
            .any(|c| c.primary && !c.shift && c.alt == alt && c.key == key)
    }

    fn fill(
        submenu: &Submenu,
        items: &[BarItem],
        actions: &mut HashMap<MenuId, Action>,
        next: &mut u32,
        reserved: &[KeyChord],
        app_menu: bool,
    ) {
        for item in items {
            match item {
                BarItem::Separator => {
                    let _ = submenu.append(&PredefinedMenuItem::separator());
                }
                BarItem::Submenu(title, items) => {
                    let child = Submenu::new(title_text(title), true);
                    fill(&child, items, actions, next, reserved, false);
                    let _ = submenu.append(&child);
                }
                BarItem::Item {
                    title,
                    action,
                    enabled,
                    checked,
                    key,
                } => {
                    *next += 1;
                    let id = MenuId::new(format!("sorite.{next}"));
                    let mut accelerator = key
                        .as_ref()
                        .and_then(accelerator_text)
                        .and_then(|text| text.parse::<Accelerator>().ok());
                    // Quit keeps the platform's Cmd+Q unless the keymap
                    // gave Exit a key or took Cmd+Q for something else.
                    let quit = app_menu && *action == Action::Command("app.exit".into());
                    if quit && accelerator.is_none() && free(reserved, "Q", false) {
                        accelerator = "Cmd+Q".parse::<Accelerator>().ok();
                    }
                    let title = if quit {
                        format!("Quit {APP_MENU}")
                    } else {
                        title_text(title)
                    };
                    match checked {
                        Some(on) => {
                            let _ = submenu.append(&CheckMenuItem::with_id(
                                id.clone(),
                                title,
                                *enabled,
                                *on,
                                accelerator,
                            ));
                        }
                        None => {
                            let _ = submenu.append(&MenuItem::with_id(
                                id.clone(),
                                title,
                                *enabled,
                                accelerator,
                            ));
                        }
                    }
                    actions.insert(id, action.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> KeyChord {
        KeyChord::parse(text).unwrap()
    }

    #[test]
    fn accelerators_follow_the_chord_and_leave_typing_keys_alone() {
        assert_eq!(accelerator_text(&chord("Ctrl+S")).as_deref(), Some("Cmd+S"));
        assert_eq!(
            accelerator_text(&chord("Ctrl+Shift+F5")).as_deref(),
            Some("Cmd+Shift+F5")
        );
        assert_eq!(
            accelerator_text(&chord("Alt+Backslash")).as_deref(),
            Some("Alt+BACKSLASH")
        );
        assert_eq!(
            accelerator_text(&chord("Ctrl+Equals")).as_deref(),
            Some("Cmd+EQUAL")
        );
        assert_eq!(
            accelerator_text(&chord("Ctrl+Backtick")).as_deref(),
            Some("Cmd+BACKQUOTE")
        );
        assert_eq!(
            accelerator_text(&chord("Ctrl+PageDown")).as_deref(),
            Some("Cmd+PAGEDOWN")
        );
        assert_eq!(accelerator_text(&chord("F5")).as_deref(), Some("F5"));
        assert_eq!(
            accelerator_text(&chord("Shift+F12")).as_deref(),
            Some("Shift+F12")
        );
        assert_eq!(accelerator_text(&chord("Escape")), None);
        assert_eq!(accelerator_text(&chord("Shift+Tab")), None);
        assert_eq!(accelerator_text(&chord("Ctrl+Plus")), None);
    }

    #[test]
    fn ampersands_are_not_mnemonics() {
        assert_eq!(title_text("Find & Replace"), "Find && Replace");
    }
}
