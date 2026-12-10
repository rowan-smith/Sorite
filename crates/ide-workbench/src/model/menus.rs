//! Menus and popups as state: which menu is open, the highlighted item,
//! the anchor and the placement that keeps it inside the window, and
//! keyboard walking. The menu bar, context menus and the completion list
//! use the same [`Menu`]. Items run through the command path; the menu
//! only says which one was chosen.

use super::geometry::{Point, Rect, Size};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Command {
        id: String,
        label: String,
        shortcut: Option<String>,
        enabled: bool,
    },
    Separator,
}

impl Item {
    pub fn command(id: &str, label: &str, enabled: bool) -> Self {
        Item::Command {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            enabled,
        }
    }

    fn selectable(&self) -> bool {
        matches!(self, Item::Command { enabled: true, .. })
    }

    fn label(&self) -> Option<&str> {
        match self {
            Item::Command { label, .. } => Some(label),
            Item::Separator => None,
        }
    }
}

/// Where a menu opens relative to its anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Below the anchor (menu bar titles, keyboard context menus, the
    /// completion list at the caret).
    Below,
    /// Above it (flipped when there is no room below).
    Above,
    /// At the anchor's corner (a pointer position).
    At,
}

/// Which kind of menu is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Title `index` of the menu bar.
    Bar(usize),
    Context,
    /// A list at the caret (completion); typing continues in the editor.
    Popup,
}

/// Keys a menu understands. The host maps its own keys to these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Enter,
    Space,
    Escape,
    Tab,
    Char(char),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Not for the menu (the popup lets typing reach the editor).
    Ignored,
    /// Highlight moved; redraw.
    Moved,
    /// Run this command, then close.
    Run(String),
    /// Closed without a choice; focus goes back where it was.
    Closed,
    /// Open the bar menu at this index instead.
    SwitchBar(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub kind: Kind,
    pub items: Vec<Item>,
    pub highlighted: Option<usize>,
    pub anchor: Rect,
    pub placement: Placement,
}

impl Menu {
    /// A menu with the first selectable item highlighted.
    pub fn open(kind: Kind, items: Vec<Item>, anchor: Rect, placement: Placement) -> Self {
        let highlighted = items.iter().position(Item::selectable);
        Self {
            kind,
            items,
            highlighted,
            anchor,
            placement,
        }
    }

    /// Move the highlight by `delta` selectable items, wrapping.
    pub fn step(&mut self, delta: isize) {
        let n = self.items.len() as isize;
        if n == 0 {
            return;
        }
        let from = self.highlighted.map_or(-delta.signum(), |h| h as isize);
        for i in 1..=n {
            let next = (from + delta * i).rem_euclid(n) as usize;
            if self.items[next].selectable() {
                self.highlighted = Some(next);
                return;
            }
        }
    }

    fn edge(&mut self, last: bool) {
        let mut found = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.selectable());
        let pick = if last {
            found.next_back()
        } else {
            found.next()
        };
        if let Some((i, _)) = pick {
            self.highlighted = Some(i);
        }
    }

    /// The next item whose label starts with `c` (case-insensitive).
    fn jump(&mut self, c: char) -> bool {
        let n = self.items.len();
        let start = self.highlighted.unwrap_or(n.saturating_sub(1));
        let lower: String = c.to_lowercase().collect();
        for i in 1..=n {
            let k = (start + i) % n;
            let item = &self.items[k];
            if item.selectable()
                && item
                    .label()
                    .is_some_and(|l| l.to_lowercase().starts_with(&lower))
            {
                self.highlighted = Some(k);
                return true;
            }
        }
        false
    }

    /// Hover or click: highlight `index` if it can be chosen.
    pub fn hover(&mut self, index: usize) {
        if self.items.get(index).is_some_and(Item::selectable) {
            self.highlighted = Some(index);
        }
    }

    /// A click on `index`: run it if enabled.
    pub fn click(&mut self, index: usize) -> Outcome {
        match self.items.get(index) {
            Some(Item::Command {
                id, enabled: true, ..
            }) => Outcome::Run(id.clone()),
            _ => Outcome::Ignored,
        }
    }

    /// `bar` is the number of menu bar titles (for Left/Right).
    pub fn key(&mut self, key: Key, bar: usize) -> Outcome {
        let popup = self.kind == Kind::Popup;
        match key {
            Key::Down => self.step(1),
            Key::Up => self.step(-1),
            Key::Home if !popup => self.edge(false),
            Key::End if !popup => self.edge(true),
            Key::Escape => return Outcome::Closed,
            Key::Enter | Key::Tab if popup => return self.choose(),
            Key::Enter | Key::Space if !popup => return self.choose(),
            Key::Left | Key::Right => {
                return match self.kind {
                    Kind::Bar(i) if bar > 0 => {
                        let d = if key == Key::Left { bar - 1 } else { 1 };
                        Outcome::SwitchBar((i + d) % bar)
                    }
                    Kind::Popup => Outcome::Closed,
                    _ => Outcome::Ignored,
                };
            }
            Key::Char(c) if !popup => {
                if !self.jump(c) {
                    return Outcome::Ignored;
                }
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Moved
    }

    fn choose(&self) -> Outcome {
        match self.highlighted.and_then(|h| self.items.get(h)) {
            Some(Item::Command {
                id, enabled: true, ..
            }) => Outcome::Run(id.clone()),
            _ => Outcome::Ignored,
        }
    }

    /// Where to draw a menu of `size` inside `window`: the preferred side,
    /// flipped above when there is no room below, then clamped.
    pub fn position(&self, size: Size, window: Rect) -> (Point, Placement) {
        place(self.anchor, size, window, self.placement)
    }
}

/// Place a box of `size` next to `anchor`, inside `window`.
pub fn place(anchor: Rect, size: Size, window: Rect, prefer: Placement) -> (Point, Placement) {
    let below = match prefer {
        Placement::At => anchor.y,
        _ => anchor.bottom(),
    };
    let mut placement = prefer;
    let mut y = if prefer == Placement::Above {
        anchor.y - size.h
    } else {
        below
    };
    if prefer != Placement::Above && y + size.h > window.bottom() && anchor.y - size.h >= window.y {
        y = anchor.y - size.h;
        placement = Placement::Above;
    } else if prefer == Placement::Above && y < window.y && below + size.h <= window.bottom() {
        y = below;
        placement = Placement::Below;
    }
    let y = y.clamp(window.y, (window.bottom() - size.h).max(window.y));
    let x = anchor
        .x
        .clamp(window.x, (window.right() - size.w).max(window.x));
    (Point { x, y }, placement)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<Item> {
        vec![
            Item::command("a", "Alpha", true),
            Item::Separator,
            Item::command("b", "Beta", false),
            Item::command("c", "Copy", true),
            Item::command("d", "Cut", true),
        ]
    }

    fn menu(kind: Kind) -> Menu {
        Menu::open(
            kind,
            items(),
            Rect::new(10.0, 10.0, 40.0, 20.0),
            Placement::Below,
        )
    }

    #[test]
    fn arrows_skip_separators_and_disabled_items_and_wrap() {
        let mut m = menu(Kind::Context);
        assert_eq!(m.highlighted, Some(0));
        assert_eq!(m.key(Key::Down, 0), Outcome::Moved);
        assert_eq!(m.highlighted, Some(3));
        m.key(Key::Down, 0);
        m.key(Key::Down, 0);
        assert_eq!(m.highlighted, Some(0), "wraps");
        m.key(Key::Up, 0);
        assert_eq!(m.highlighted, Some(4));
        m.key(Key::Home, 0);
        assert_eq!(m.highlighted, Some(0));
        m.key(Key::End, 0);
        assert_eq!(m.highlighted, Some(4));
    }

    #[test]
    fn letters_jump_enter_runs_and_escape_closes() {
        let mut m = menu(Kind::Context);
        m.key(Key::Char('C'), 0);
        assert_eq!(m.highlighted, Some(3));
        m.key(Key::Char('c'), 0);
        assert_eq!(m.highlighted, Some(4));
        assert_eq!(m.key(Key::Char('b'), 0), Outcome::Ignored, "disabled");
        assert_eq!(m.key(Key::Enter, 0), Outcome::Run("d".into()));
        assert_eq!(m.click(2), Outcome::Ignored);
        m.hover(2);
        assert_eq!(m.highlighted, Some(4));
        assert_eq!(m.key(Key::Escape, 0), Outcome::Closed);
    }

    #[test]
    fn the_menu_bar_walks_sideways() {
        let mut m = menu(Kind::Bar(0));
        assert_eq!(m.key(Key::Right, 3), Outcome::SwitchBar(1));
        assert_eq!(m.key(Key::Left, 3), Outcome::SwitchBar(2));
        assert_eq!(menu(Kind::Context).key(Key::Left, 3), Outcome::Ignored);
    }

    #[test]
    fn the_popup_takes_arrows_and_enter_and_lets_typing_through() {
        let mut m = menu(Kind::Popup);
        assert_eq!(m.key(Key::Char('x'), 0), Outcome::Ignored);
        assert_eq!(m.key(Key::Space, 0), Outcome::Ignored);
        m.key(Key::Down, 0);
        assert_eq!(m.key(Key::Tab, 0), Outcome::Run("c".into()));
        assert_eq!(m.key(Key::Left, 0), Outcome::Closed);
    }

    #[test]
    fn a_menu_with_nothing_enabled_highlights_nothing() {
        let mut m = Menu::open(
            Kind::Context,
            vec![Item::Separator, Item::command("x", "X", false)],
            Rect::default(),
            Placement::At,
        );
        assert_eq!(m.highlighted, None);
        m.key(Key::Down, 0);
        assert_eq!(m.highlighted, None);
        assert_eq!(m.key(Key::Enter, 0), Outcome::Ignored);
    }

    #[test]
    fn menus_stay_inside_the_window() {
        let window = Rect::new(0.0, 0.0, 800.0, 600.0);
        let size = Size { w: 200.0, h: 150.0 };
        // Room below: below the anchor.
        let (p, pl) = place(
            Rect::new(10.0, 100.0, 50.0, 20.0),
            size,
            window,
            Placement::Below,
        );
        assert_eq!((p, pl), (Point { x: 10.0, y: 120.0 }, Placement::Below));
        // No room below: flipped above.
        let (p, pl) = place(
            Rect::new(700.0, 550.0, 50.0, 20.0),
            size,
            window,
            Placement::Below,
        );
        assert_eq!((p, pl), (Point { x: 600.0, y: 400.0 }, Placement::Above));
        // A pointer near the bottom-right corner.
        let (p, _) = place(
            Rect::at(Point { x: 790.0, y: 590.0 }),
            size,
            window,
            Placement::At,
        );
        assert_eq!(p, Point { x: 600.0, y: 440.0 });
        // Above preferred but no room: below.
        let (p, pl) = place(
            Rect::new(0.0, 20.0, 10.0, 10.0),
            size,
            window,
            Placement::Above,
        );
        assert_eq!((p.y, pl), (30.0, Placement::Below));
        // Bigger than the window: pinned to its top-left.
        let (p, _) = place(
            Rect::new(5.0, 5.0, 1.0, 1.0),
            Size { w: 900.0, h: 900.0 },
            window,
            Placement::Below,
        );
        assert_eq!(p, Point { x: 0.0, y: 0.0 });
    }
}
