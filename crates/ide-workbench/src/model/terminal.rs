//! The Terminal tool window (NF-016, a port of the WebView's
//! TerminalPanel.tsx and terminalKeys.ts): which terminal is shown, which
//! keys go to the program, how many cells fit, the text of a selection
//! and the links on a row. The core runs the shell and emulates the
//! screen; the editor view draws it ([`crate::term::TermSource`]).

use std::ops::Range;

use ide_core::Ide;
use ide_core::terminals::{ScreenSnapshot, TermKey, TerminalExit, TerminalId};
use ide_editor_view::Rgba;
use ide_terminal::{CellStyle, TermColor};

use super::tokens::Palette;

/// A key as the toolkit reports it, toolkit-free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub key: TermKey,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The platform's command key (macOS Cmd): always the workbench's.
    pub meta: bool,
    /// An input method is composing: the key is its.
    pub composing: bool,
}

/// The terminal input for a key, or `None` to leave it to the workbench
/// or to text input (`terminalInput`): plain text arrives as text (so
/// input methods work); Ctrl+Shift chords and Cmd belong to the
/// workbench (palette, copy, paste).
pub fn route(k: &KeyPress) -> Option<KeyPress> {
    if k.composing || k.meta || (k.ctrl && k.shift) {
        return None;
    }
    match k.key {
        TermKey::Char(c) => {
            let printable = c == ' ' || c.is_ascii_graphic();
            ((k.ctrl || k.alt) && printable).then(|| KeyPress {
                key: TermKey::Char(c.to_ascii_lowercase()),
                ..*k
            })
        }
        _ => Some(*k),
    }
}

/// Rows and columns that fit `width` x `height` of cells (`fitCells`):
/// 2 to 500 rows, 10 to 1000 columns.
pub fn fit_cells(width: f32, height: f32, cell_w: f32, cell_h: f32) -> (u16, u16) {
    let fit = |room: f32, cell: f32, lo: u16, hi: u16| -> u16 {
        if cell <= 0.0 || !room.is_finite() {
            return lo;
        }
        ((room / cell).floor().max(0.0) as u32).clamp(u32::from(lo), u32::from(hi)) as u16
    };
    (fit(height, cell_h, 2, 500), fit(width, cell_w, 10, 1000))
}

/// Where a cell column falls in a row's text: the byte, and how many
/// blank cells past the end of the text (rows drop trailing blanks, but
/// the cursor often sits after them, as after a prompt's space).
/// Characters of the East Asian wide ranges take two cells; combining
/// marks take none.
pub fn byte_of_col(row: &str, col: u16) -> (usize, usize) {
    let col = usize::from(col);
    let mut at = 0;
    for (i, c) in row.char_indices() {
        if at >= col {
            return (i, 0);
        }
        at += cell_width(c);
    }
    (row.len(), col.saturating_sub(at))
}

/// Cells a character takes: a close match of the wcwidth tables for the
/// scripts terminals meet (CJK, Hangul, full-width forms, emoji).
pub fn cell_width(c: char) -> usize {
    let u = u32::from(c);
    let combining =
        matches!(u, 0x0300..=0x036F | 0x200B..=0x200F | 0xFE00..=0xFE0F | 0x20D0..=0x20FF);
    let wide = matches!(u,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD);
    if combining {
        0
    } else if wide {
        2
    } else {
        1
    }
}

/// The file a link names: as written when absolute, else under the
/// folder the terminal started in. The core decides whether it may open.
pub fn link_path(root: Option<&std::path::Path>, path: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(path);
    match root {
        Some(root) if p.is_relative() => root.join(p),
        _ => p.to_path_buf(),
    }
}

/// The colours a terminal draws with: the 16 theme colours that programs
/// name by index 0-15 (taken from the workbench tones, so a program's red
/// is the theme's red), and the default foreground and background (the
/// editor's, as the terminal is drawn by the editor view).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ansi {
    pub colors: [Rgba; 16],
    pub fg: Rgba,
    pub bg: Rgba,
}

/// How a cell style is drawn: `None` is the default colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Drawn {
    pub fg: Option<Rgba>,
    pub bg: Option<Rgba>,
    pub underline: bool,
}

impl Ansi {
    pub fn of(palette: &Palette, fg: Rgba, bg: Rgba) -> Self {
        let t = &palette.tones;
        let base = [
            palette.border.0,
            t.red.0,
            t.green.0,
            t.yellow.0,
            t.blue.0,
            t.purple.0,
            t.teal.0,
            palette.text.0,
        ];
        let mut colors = [[0; 4]; 16];
        for (i, c) in base.iter().enumerate() {
            colors[i] = *c;
            colors[i + 8] = mix(*c, palette.text_strong.0, 0.25);
        }
        colors[8] = palette.text_muted.0;
        colors[15] = palette.text_strong.0;
        Ansi { colors, fg, bg }
    }

    /// The colour a program set: 0-15 from the theme, 16-231 the 6x6x6
    /// cube, 232-255 the grey ramp, or the exact colour.
    pub fn color(&self, color: TermColor) -> Option<Rgba> {
        match color {
            TermColor::Default => None,
            TermColor::Indexed(i) if i < 16 => Some(self.colors[usize::from(i)]),
            TermColor::Indexed(i) if i < 232 => {
                let i = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Some([level(i / 36), level(i / 6 % 6), level(i % 6), 0xff])
            }
            TermColor::Indexed(i) => {
                let v = 8 + (i - 232) * 10;
                Some([v, v, v, 0xff])
            }
            TermColor::Rgb(r, g, b) => Some([r, g, b, 0xff]),
        }
    }

    /// Colours of a style. Bold makes the eight basic colours bright (the
    /// editor view has no bold face); dim fades the text; inverse swaps
    /// the colours. Italic is not drawn.
    pub fn draw(&self, style: &CellStyle) -> Drawn {
        let mut fg = match style.fg {
            TermColor::Indexed(i) if style.bold && i < 8 => Some(self.colors[usize::from(i) + 8]),
            other => self.color(other),
        };
        let mut bg = self.color(style.bg);
        if style.inverse {
            let swapped = (bg.unwrap_or(self.bg), fg.unwrap_or(self.fg));
            fg = Some(swapped.0);
            bg = Some(swapped.1);
        }
        if style.dim {
            fg = Some(mix(fg.unwrap_or(self.fg), bg.unwrap_or(self.bg), 0.4));
        }
        Drawn {
            fg,
            bg,
            underline: style.underline,
        }
    }
}

fn mix(a: Rgba, b: Rgba, f: f32) -> Rgba {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * f).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), 0xff]
}

/// The text between two screen positions (row, byte in the row), rows
/// joined with newlines and their trailing blanks dropped, as terminals
/// copy.
pub fn text_between(screen: &ScreenSnapshot, a: (usize, usize), b: (usize, usize)) -> String {
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    let mut out = String::new();
    for line in start.0..=end.0.min(screen.rows.len().saturating_sub(1)) {
        let row = &screen.rows[line];
        let clamp = |b: usize| {
            let mut b = b.min(row.len());
            while !row.is_char_boundary(b) {
                b -= 1;
            }
            b
        };
        let from = if line == start.0 { clamp(start.1) } else { 0 };
        let to = if line == end.0 {
            clamp(end.1)
        } else {
            row.len()
        };
        if line > start.0 {
            out.push('\n');
        }
        out.push_str(row[from..to.max(from)].trim_end());
    }
    out
}

/// What a link on a terminal row opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Url(String),
    /// A file path as printed (relative to the terminal's folder or
    /// absolute), with a one-based line and column when given.
    File {
        path: String,
        line: Option<u32>,
        column: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Bytes of the row.
    pub bytes: Range<usize>,
    pub target: LinkTarget,
}

/// Links on a row: `http(s)://` addresses, and `path:line[:column]` as
/// compilers print them. At most 32 per row.
pub fn links(row: &str) -> Vec<Link> {
    const MAX: usize = 32;
    let mut out = Vec::new();
    let delimiter = |c: char| c.is_whitespace() || "\"'`<>()[]{},;".contains(c);
    let mut start = None;
    for (i, c) in row.char_indices().chain(std::iter::once((row.len(), ' '))) {
        match (start, delimiter(c)) {
            (None, false) => start = Some(i),
            (Some(s), true) => {
                if let Some(link) = link(&row[s..i], s) {
                    out.push(link);
                    if out.len() == MAX {
                        break;
                    }
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn link(word: &str, at: usize) -> Option<Link> {
    // Sentence punctuation after an address or path is not part of it.
    let word = word.trim_end_matches(['.', ':', '!', '?']);
    if word.starts_with("https://") || word.starts_with("http://") {
        return (word.len() > "https://".len()).then(|| Link {
            bytes: at..at + word.len(),
            target: LinkTarget::Url(word.to_owned()),
        });
    }
    // path:line[:column], the path with an extension.
    let mut parts = word.splitn(3, ':');
    let path = parts.next()?;
    let line: u32 = parts.next()?.parse().ok()?;
    let column = match parts.next() {
        Some(c) => Some(c.parse::<u32>().ok()?),
        None => None,
    };
    // The platform's separators: a Windows path is named on Windows.
    let name = std::path::Path::new(path).file_name()?.to_str()?;
    let has_extension = name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric())
    });
    (has_extension && line > 0).then(|| Link {
        bytes: at..at + word.len(),
        target: LinkTarget::File {
            path: path.to_owned(),
            line: Some(line),
            column,
        },
    })
}

/// A terminal tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: TerminalId,
    pub name: String,
    pub exit: Option<TerminalExit>,
}

impl Tab {
    pub fn title(&self) -> String {
        match &self.exit {
            Some(e) if e.killed => format!("{} (closed)", self.name),
            Some(e) => match e.own_code() {
                Some(code) => format!("{} (exited {code})", self.name),
                None => format!("{} (ended)", self.name),
            },
            None => self.name.clone(),
        }
    }
}

/// The tool window's state.
#[derive(Debug, Default)]
pub struct Terminals {
    pub active: Option<TerminalId>,
    pub error: Option<String>,
    /// Builds of the view (a hidden view builds none).
    pub builds: u64,
}

impl Terminals {
    /// The open terminals; keeps the active one valid (the newest when
    /// it closed).
    pub fn tabs(&mut self, ide: &Ide) -> Vec<Tab> {
        self.builds += 1;
        let tabs: Vec<Tab> = ide
            .terminals()
            .into_iter()
            .map(|(id, name)| Tab {
                id,
                exit: ide.terminal(id).and_then(|t| t.exit()),
                name,
            })
            .collect();
        if self.active.is_none_or(|a| tabs.iter().all(|t| t.id != a)) {
            self.active = tabs.last().map(|t| t.id);
        }
        tabs
    }

    /// Show the next (or previous) terminal.
    pub fn cycle(&mut self, tabs: &[Tab], delta: isize) {
        let Some(i) = self
            .active
            .and_then(|a| tabs.iter().position(|t| t.id == a))
        else {
            return;
        };
        let n = tabs.len() as isize;
        self.active = Some(tabs[(i as isize + delta).rem_euclid(n) as usize].id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: TermKey) -> KeyPress {
        KeyPress {
            key,
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            composing: false,
        }
    }

    // Ported from apps/desktop-web/tests/terminal.test.ts.
    #[test]
    fn named_keys_go_with_their_modifiers() {
        assert_eq!(route(&key(TermKey::Up)), Some(key(TermKey::Up)));
        let tab = KeyPress {
            shift: true,
            ..key(TermKey::Tab)
        };
        assert_eq!(route(&tab), Some(tab));
        assert_eq!(route(&key(TermKey::F(5))), Some(key(TermKey::F(5))));
    }

    #[test]
    fn ctrl_and_alt_chords_go_by_letter() {
        let ctrl_c = KeyPress {
            ctrl: true,
            ..key(TermKey::Char('c'))
        };
        assert_eq!(route(&ctrl_c), Some(ctrl_c));
        let upper = KeyPress {
            ctrl: true,
            ..key(TermKey::Char('C'))
        };
        assert_eq!(route(&upper).map(|k| k.key), Some(TermKey::Char('c')));
        let alt_b = KeyPress {
            alt: true,
            ..key(TermKey::Char('b'))
        };
        assert_eq!(route(&alt_b), Some(alt_b));
    }

    #[test]
    fn text_composition_and_workbench_chords_are_left_alone() {
        assert_eq!(route(&key(TermKey::Char('a'))), None);
        assert_eq!(route(&key(TermKey::Char('é'))), None);
        let composing = KeyPress {
            composing: true,
            ..key(TermKey::Enter)
        };
        assert_eq!(route(&composing), None);
        let palette = KeyPress {
            ctrl: true,
            shift: true,
            ..key(TermKey::Char('p'))
        };
        assert_eq!(route(&palette), None);
        let cmd = KeyPress {
            meta: true,
            ..key(TermKey::Char('v'))
        };
        assert_eq!(route(&cmd), None);
    }

    #[test]
    fn cells_fit_the_panel_within_bounds() {
        assert_eq!(fit_cells(800.0, 300.0, 8.0, 15.0), (20, 100));
        assert_eq!(fit_cells(10.0, 10.0, 8.0, 15.0), (2, 10));
        assert_eq!(fit_cells(1e9, 1e9, 1.0, 1.0), (500, 1000));
        assert_eq!(fit_cells(100.0, 100.0, 0.0, 0.0), (2, 10));
    }

    fn screen(rows: &[&str]) -> ScreenSnapshot {
        ScreenSnapshot {
            rows: rows.iter().map(|r| (*r).to_owned()).collect(),
            cursor: (0, 0),
            cursor_visible: true,
            size: (rows.len() as u16, 80),
            scrolled_back: 0,
            title: String::new(),
            application_cursor: false,
            bracketed_paste: false,
            styles: Vec::new(),
        }
    }

    #[test]
    fn a_selection_copies_rows_without_trailing_blanks() {
        let s = screen(&["$ ls   ", "a.rs  b.rs   ", "$ "]);
        assert_eq!(text_between(&s, (0, 2), (1, 4)), "ls\na.rs");
        assert_eq!(
            text_between(&s, (1, 4), (0, 2)),
            "ls\na.rs",
            "either direction"
        );
        assert_eq!(text_between(&s, (1, 0), (1, 99)), "a.rs  b.rs");
        let wide = screen(&["日本語 ok"]);
        assert_eq!(
            text_between(&wide, (0, 1), (0, 4)),
            "日",
            "clamped to characters"
        );
    }

    #[test]
    fn rows_link_addresses_and_compiler_locations() {
        let row = "error at src/main.rs:12:5, see https://example.com/x. or (lib/a.py:3)";
        let found = links(row);
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(
            found[0].target,
            LinkTarget::File {
                path: "src/main.rs".into(),
                line: Some(12),
                column: Some(5)
            }
        );
        assert_eq!(&row[found[0].bytes.clone()], "src/main.rs:12:5");
        assert_eq!(
            found[1].target,
            LinkTarget::Url("https://example.com/x".into())
        );
        assert_eq!(
            found[2].target,
            LinkTarget::File {
                path: "lib/a.py".into(),
                line: Some(3),
                column: None
            }
        );
        // Not links: times, bare words, a scheme alone.
        assert!(links("at 12:30 ok: https:// x:1 .rs:3").is_empty());
        assert_eq!(links(&"a.rs:1 ".repeat(100)).len(), 32);
    }

    #[test]
    fn programs_colours_map_to_the_theme_and_the_xterm_cube() {
        let palette = crate::model::tokens::for_theme(&ide_core::theme::builtin_dark()).palette;
        let ansi = Ansi::of(&palette, [1, 1, 1, 255], [2, 2, 2, 255]);
        assert_eq!(ansi.color(TermColor::Default), None);
        assert_eq!(ansi.color(TermColor::Indexed(1)), Some(palette.tones.red.0));
        assert_eq!(ansi.color(TermColor::Indexed(16)), Some([0, 0, 0, 255]));
        assert_eq!(
            ansi.color(TermColor::Indexed(231)),
            Some([255, 255, 255, 255])
        );
        assert_eq!(ansi.color(TermColor::Indexed(196)), Some([255, 0, 0, 255]));
        assert_eq!(ansi.color(TermColor::Indexed(232)), Some([8, 8, 8, 255]));
        assert_eq!(ansi.color(TermColor::Rgb(1, 2, 3)), Some([1, 2, 3, 255]));
        let bold_red = CellStyle {
            fg: TermColor::Indexed(1),
            bold: true,
            ..CellStyle::default()
        };
        assert_eq!(ansi.draw(&bold_red).fg, Some(ansi.colors[9]));
        let inverse = CellStyle {
            inverse: true,
            ..CellStyle::default()
        };
        let d = ansi.draw(&inverse);
        assert_eq!((d.fg, d.bg), (Some(ansi.bg), Some(ansi.fg)));
    }

    #[test]
    fn the_cursor_column_maps_to_bytes_past_wide_characters_and_blanks() {
        assert_eq!(byte_of_col("$", 2), (1, 1));
        assert_eq!(byte_of_col("abc", 1), (1, 0));
        assert_eq!(byte_of_col("日本 ok", 2), (3, 0));
        assert_eq!(byte_of_col("日本 ok", 5), (7, 0));
        assert_eq!(byte_of_col("", 0), (0, 0));
    }
}
