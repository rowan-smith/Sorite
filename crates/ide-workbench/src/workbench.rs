//! The workbench model of the comparison slice (Stage C3, C10): where the
//! panels are docked, the menus, keyboard focus, and the completion popup.
//! Hosts render it and forward keys; they keep none of this state, so the
//! behaviour is the same in every host and can be tested without one.
//!
//! The layout is the core's own `WorkbenchLayout`, stored with the core's
//! `WorkbenchState` in a file of its own in the configuration folder, so
//! the experiment never writes the product's `workbench.toml`.

use std::path::{Path, PathBuf};

use ide_core::config::{WorkbenchLayout, WorkbenchState};

pub const TREE: &str = "explorer";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Tree,
    Editor,
    Panel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ToggleTree,
    MoveTree,
    TogglePanel,
    ToggleDiff,
    Complete,
    CloseTab,
    NextTab,
    Undo,
    Redo,
    SelectAll,
    NextFocus,
    Quit,
}

#[derive(Debug)]
pub struct Item {
    pub label: &'static str,
    pub shortcut: &'static str,
    pub command: Command,
}

#[derive(Debug)]
pub struct Menu {
    pub title: &'static str,
    pub items: &'static [Item],
}

const fn item(label: &'static str, shortcut: &'static str, command: Command) -> Item {
    Item {
        label,
        shortcut,
        command,
    }
}

pub const MENUS: &[Menu] = &[
    Menu {
        title: "File",
        items: &[
            item("Close Tab", "Ctrl+W", Command::CloseTab),
            item("Next Tab", "Ctrl+Tab", Command::NextTab),
            item("Quit", "Ctrl+Q", Command::Quit),
        ],
    },
    Menu {
        title: "Edit",
        items: &[
            item("Undo", "Ctrl+Z", Command::Undo),
            item("Redo", "Ctrl+Shift+Z", Command::Redo),
            item("Select All", "Ctrl+A", Command::SelectAll),
            item("Complete Word", "Ctrl+Space", Command::Complete),
        ],
    },
    Menu {
        title: "View",
        items: &[
            item("Toggle Explorer", "Ctrl+B", Command::ToggleTree),
            item(
                "Move Explorer to Other Side",
                "Ctrl+Shift+B",
                Command::MoveTree,
            ),
            item("Toggle Problems", "Ctrl+J", Command::TogglePanel),
            item("Compare with Saved", "Ctrl+D", Command::ToggleDiff),
            item("Focus Next Region", "F6", Command::NextFocus),
        ],
    },
];

/// Keys the workbench itself understands. A host maps its own key type to
/// this and asks [`Workbench::key`] before the focused region sees the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Enter,
    Escape,
    F6,
    F10,
    Tab,
    Space,
    Char(char),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handled {
    /// Not for the workbench: give it to the focused region.
    No,
    /// Used; redraw.
    Yes,
    Run(Command),
    /// The popup's choice: type this text at the caret.
    Insert(String),
}

/// A list anchored at the caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popup {
    pub items: Vec<String>,
    pub selected: usize,
    /// Bytes of each item already typed before the caret.
    pub typed: usize,
}

#[derive(Debug)]
pub struct Workbench {
    file: PathBuf,
    root: PathBuf,
    state: WorkbenchState,
    pub layout: WorkbenchLayout,
    /// Open menu and highlighted item.
    pub menu: Option<(usize, usize)>,
    pub popup: Option<Popup>,
    pub focus: Focus,
    /// Highlighted tree row, moved by the arrow keys when the tree has
    /// focus.
    pub tree_cursor: usize,
    /// Times the layout was written to disk.
    pub saves: u64,
}

impl Workbench {
    /// `config` is the configuration folder, `root` the workspace folder
    /// whose layout this is.
    pub fn load(config: &Path, root: &Path) -> Self {
        let file = config.join("workbench-experiment.toml");
        let state = WorkbenchState::load(&file);
        let layout = state.layout_for(Some(root));
        Self {
            file,
            root: root.to_owned(),
            state,
            layout,
            menu: None,
            popup: None,
            focus: Focus::Editor,
            tree_cursor: 0,
            saves: 0,
        }
    }

    pub fn tree_side(&self) -> Side {
        if self.layout.docks.get(TREE).is_some_and(|d| d == "right") {
            Side::Right
        } else {
            Side::Left
        }
    }

    pub fn tree_visible(&self) -> bool {
        !self.layout.zen
            && match self.tree_side() {
                Side::Left => self.layout.sidebar_visible,
                Side::Right => self.layout.right_visible,
            }
    }

    pub fn tree_width(&self) -> f32 {
        (match self.tree_side() {
            Side::Left => self.layout.sidebar_width,
            Side::Right => self.layout.right_width,
        }) as f32
    }

    pub fn panel_visible(&self) -> bool {
        !self.layout.zen && self.layout.panel_visible
    }

    pub fn panel_height(&self) -> f32 {
        self.layout.panel_height as f32
    }

    /// Set the tree's width from a splitter drag. Stored when the drag
    /// ends ([`Workbench::save`]), not on every motion.
    pub fn set_tree_width(&mut self, width: f32) {
        let w = width.max(0.0) as u32;
        match self.tree_side() {
            Side::Left => self.layout.sidebar_width = w,
            Side::Right => self.layout.right_width = w,
        }
        self.layout = self.layout.clone().clamped();
    }

    pub fn set_panel_height(&mut self, height: f32) {
        self.layout.panel_height = height.max(0.0) as u32;
        self.layout = self.layout.clone().clamped();
    }

    pub fn save(&mut self) {
        self.state.set_layout(Some(&self.root), self.layout.clone());
        if self.state.save(&self.file).is_ok() {
            self.saves += 1;
        }
    }

    /// Layout commands are done here; the rest are returned to the host's
    /// session glue ([`crate::session::Session::run`]).
    pub fn run(&mut self, command: Command) -> bool {
        match command {
            Command::ToggleTree => match self.tree_side() {
                Side::Left => self.layout.sidebar_visible = !self.layout.sidebar_visible,
                Side::Right => self.layout.right_visible = !self.layout.right_visible,
            },
            Command::MoveTree => {
                let shown = self.tree_visible();
                let width = self.tree_width() as u32;
                match self.tree_side() {
                    Side::Left => {
                        self.layout.docks.insert(TREE.into(), "right".into());
                        self.layout.sidebar_visible = false;
                        self.layout.right_visible = shown;
                        self.layout.right_width = width;
                        self.layout.right_activity = TREE.into();
                    }
                    Side::Right => {
                        self.layout.docks.remove(TREE);
                        self.layout.right_visible = false;
                        self.layout.sidebar_visible = shown;
                        self.layout.sidebar_width = width;
                        self.layout.activity = TREE.into();
                    }
                }
            }
            Command::TogglePanel => self.layout.panel_visible = !self.layout.panel_visible,
            Command::NextFocus => {
                let order = [Focus::Tree, Focus::Editor, Focus::Panel];
                let shown = |f: &Focus| match f {
                    Focus::Tree => self.tree_visible(),
                    Focus::Editor => true,
                    Focus::Panel => self.panel_visible(),
                };
                let at = order.iter().position(|f| *f == self.focus).unwrap_or(1);
                self.focus = (1..=3)
                    .map(|i| order[(at + i) % 3])
                    .find(shown)
                    .unwrap_or(Focus::Editor);
                return true;
            }
            _ => return false,
        }
        if !self.tree_visible() && self.focus == Focus::Tree
            || !self.panel_visible() && self.focus == Focus::Panel
        {
            self.focus = Focus::Editor;
        }
        self.save();
        true
    }

    /// A key press, before the focused region sees it. `ctrl` and `shift`
    /// are the modifiers held.
    pub fn key(&mut self, key: Key, ctrl: bool, shift: bool) -> Handled {
        if let Some((menu, at)) = self.menu {
            let items = MENUS[menu].items.len();
            match key {
                Key::Escape | Key::F10 => self.menu = None,
                Key::Left => self.menu = Some(((menu + MENUS.len() - 1) % MENUS.len(), 0)),
                Key::Right => self.menu = Some(((menu + 1) % MENUS.len(), 0)),
                Key::Up => self.menu = Some((menu, (at + items - 1) % items)),
                Key::Down => self.menu = Some((menu, (at + 1) % items)),
                Key::Enter | Key::Space => {
                    self.menu = None;
                    return Handled::Run(MENUS[menu].items[at].command);
                }
                // A menu is modal: other keys do not reach the editor.
                _ => {}
            }
            return Handled::Yes;
        }
        if let Some(popup) = &mut self.popup {
            match key {
                Key::Escape => self.popup = None,
                Key::Up => {
                    popup.selected = (popup.selected + popup.items.len() - 1) % popup.items.len()
                }
                Key::Down => popup.selected = (popup.selected + 1) % popup.items.len(),
                Key::Enter | Key::Tab => {
                    let text = popup.items[popup.selected][popup.typed..].to_owned();
                    self.popup = None;
                    return Handled::Insert(text);
                }
                _ => {
                    // Any other key closes the list and goes on to the
                    // editor.
                    self.popup = None;
                    return self.key(key, ctrl, shift);
                }
            }
            return Handled::Yes;
        }
        let command = match key {
            Key::F10 => {
                self.menu = Some((0, 0));
                return Handled::Yes;
            }
            Key::F6 => Command::NextFocus,
            Key::Char('b') if ctrl && shift => Command::MoveTree,
            Key::Char('b') if ctrl => Command::ToggleTree,
            Key::Char('j') if ctrl => Command::TogglePanel,
            Key::Char('d') if ctrl => Command::ToggleDiff,
            Key::Char('w') if ctrl => Command::CloseTab,
            Key::Char('q') if ctrl => Command::Quit,
            Key::Tab if ctrl => Command::NextTab,
            Key::Space if ctrl => Command::Complete,
            _ => return Handled::No,
        };
        Handled::Run(command)
    }

    /// A click on a menu title.
    pub fn click_menu(&mut self, menu: usize) {
        self.menu = if self.menu.is_some_and(|m| m.0 == menu) {
            None
        } else {
            Some((menu, 0))
        };
    }

    /// Where a host puts the popup: below the caret when it fits in the
    /// editor of the given height, else above. Returns x, y, width, height
    /// in editor pixels.
    pub fn popup_rect(
        &self,
        caret: (f32, f32, f32, f32),
        editor: (f32, f32),
        row: f32,
    ) -> Option<(f32, f32, f32, f32)> {
        let popup = self.popup.as_ref()?;
        let rows = popup.items.len().min(8) as f32;
        let (w, h) = (280.0f32.min(editor.0), rows * row + 4.0);
        let x = caret.0.min(editor.0 - w).max(0.0);
        let below = caret.1 + caret.3;
        let y = if below + h <= editor.1 {
            below
        } else {
            (caret.1 - h).max(0.0)
        };
        Some((x, y, w, h))
    }
}

/// One key press for the whole slice: the workbench first, then whatever
/// it asks of the session. Returns `None` when the key is for the focused
/// region, and `Some(true)` when the application should quit.
pub fn press(
    w: &mut Workbench,
    s: &mut crate::session::Session,
    key: Key,
    ctrl: bool,
    shift: bool,
) -> Option<bool> {
    match w.key(key, ctrl, shift) {
        Handled::No => return None,
        Handled::Yes => {}
        Handled::Insert(text) => s.act(ide_editor_view::Action::Text(text)),
        Handled::Run(c) => return Some(run(w, s, c)),
    }
    Some(false)
}

/// Run a command from a key or a menu click. Returns whether to quit.
pub fn run(w: &mut Workbench, s: &mut crate::session::Session, c: Command) -> bool {
    w.menu = None;
    match c {
        Command::Quit => return true,
        Command::Complete => w.popup = s.complete(),
        _ => {
            if !w.run(c) {
                s.run(c);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sorite-wb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn docking_survives_a_restart_and_is_kept_per_workspace() {
        let config = temp("dock");
        let (a, b) = (PathBuf::from("/work/a"), PathBuf::from("/work/b"));
        let mut w = Workbench::load(&config, &a);
        assert_eq!(w.tree_side(), Side::Left);
        assert!(w.run(Command::MoveTree));
        w.set_tree_width(333.0);
        w.set_panel_height(210.0);
        let shown = w.panel_visible();
        w.run(Command::TogglePanel);
        assert_eq!(w.tree_side(), Side::Right);
        let again = Workbench::load(&config, &a);
        assert_eq!(again.tree_side(), Side::Right);
        assert!(again.tree_visible());
        assert_eq!(again.tree_width(), 333.0);
        assert_eq!(again.panel_height(), 210.0);
        assert_eq!(again.panel_visible(), !shown);
        // Another workspace starts from the last layout used but then keeps
        // its own.
        let mut other = Workbench::load(&config, &b);
        other.run(Command::MoveTree);
        assert_eq!(other.tree_side(), Side::Left);
        assert_eq!(Workbench::load(&config, &a).tree_side(), Side::Right);
        assert_eq!(Workbench::load(&config, &b).tree_side(), Side::Left);
    }

    #[test]
    fn menus_are_walked_with_the_keyboard() {
        let mut w = Workbench::load(&temp("menu"), Path::new("/work/a"));
        assert_eq!(w.key(Key::Char('x'), false, false), Handled::No);
        assert_eq!(w.key(Key::F10, false, false), Handled::Yes);
        assert_eq!(w.menu, Some((0, 0)));
        w.key(Key::Right, false, false);
        w.key(Key::Right, false, false);
        w.key(Key::Down, false, false);
        w.key(Key::Down, false, false);
        assert_eq!(w.menu, Some((2, 2)));
        // Modal: a letter is swallowed.
        assert_eq!(w.key(Key::Char('x'), false, false), Handled::Yes);
        assert_eq!(
            w.key(Key::Enter, false, false),
            Handled::Run(Command::TogglePanel)
        );
        assert_eq!(w.menu, None);
        w.key(Key::F10, false, false);
        w.key(Key::Left, false, false);
        w.key(Key::Up, false, false);
        assert_eq!(w.menu, Some((2, 4)));
        w.key(Key::Escape, false, false);
        assert_eq!(w.menu, None);
    }

    #[test]
    fn focus_skips_hidden_regions() {
        let mut w = Workbench::load(&temp("focus"), Path::new("/work/a"));
        w.layout.sidebar_visible = true;
        w.layout.panel_visible = true;
        assert_eq!(
            w.key(Key::F6, false, false),
            Handled::Run(Command::NextFocus)
        );
        w.run(Command::NextFocus);
        assert_eq!(w.focus, Focus::Panel);
        w.run(Command::NextFocus);
        assert_eq!(w.focus, Focus::Tree);
        w.run(Command::ToggleTree);
        assert_eq!(w.focus, Focus::Editor);
        w.run(Command::TogglePanel);
        w.run(Command::NextFocus);
        assert_eq!(w.focus, Focus::Editor);
    }

    #[test]
    fn the_popup_takes_the_arrows_and_gives_back_the_rest_of_the_word() {
        let mut w = Workbench::load(&temp("popup"), Path::new("/work/a"));
        w.popup = Some(Popup {
            items: vec!["value".into(), "valid".into(), "vault".into()],
            selected: 0,
            typed: 2,
        });
        assert_eq!(w.key(Key::Down, false, false), Handled::Yes);
        assert_eq!(
            w.key(Key::Enter, false, false),
            Handled::Insert("lid".into())
        );
        assert_eq!(w.popup, None);
        w.popup = Some(Popup {
            items: vec!["value".into()],
            selected: 0,
            typed: 2,
        });
        assert_eq!(w.key(Key::Char('x'), false, false), Handled::No);
        assert_eq!(w.popup, None);
        w.popup = Some(Popup {
            items: vec!["value".into(); 20],
            selected: 0,
            typed: 0,
        });
        // Below the caret when there is room, above when there is not.
        assert_eq!(
            w.popup_rect((10.0, 20.0, 2.0, 18.0), (800.0, 600.0), 20.0),
            Some((10.0, 38.0, 280.0, 164.0))
        );
        assert_eq!(
            w.popup_rect((700.0, 560.0, 2.0, 18.0), (800.0, 600.0), 20.0),
            Some((520.0, 396.0, 280.0, 164.0))
        );
    }
}
