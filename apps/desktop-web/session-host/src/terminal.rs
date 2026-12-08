//! Terminals for the workbench. The emulator is the core's (`ide-terminal`:
//! a pseudo-terminal and vt100 in Rust, with its scrollback and input
//! bounds), the same one the egui app draws; the page draws its screen
//! snapshot and sends keys, text and pastes. There is no second emulator
//! in the WebView, and raw program output never crosses the bridge.
//!
//! A terminal opens only on request and needs a trusted folder; revoking
//! trust or switching folders closes every terminal (the core's rule).
//! `terminalsChanged` announces opened, closed and exited terminals;
//! `terminalChanged` (coalesced per terminal) a screen that may differ.

use std::collections::HashMap;

use ide_core::terminals::{TermKey, TerminalId, key_bytes};
use serde::{Deserialize, Serialize};

use crate::diagnostics::bounded;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Largest terminal the page may ask for (cells).
pub const MAX_ROWS: u16 = 500;
pub const MAX_COLS: u16 = 1000;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireTerminalExit {
    pub code: u32,
    pub success: bool,
    pub killed: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireTerminal {
    pub id: String,
    pub name: String,
    pub exit: Option<WireTerminalExit>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireScreen {
    /// Visible rows as text (no colours, as in the egui app).
    pub rows: Vec<String>,
    /// Row and column of the cursor.
    pub cursor: (u16, u16),
    pub cursor_visible: bool,
    /// Rows and columns.
    pub size: (u16, u16),
    /// Lines scrolled back from the bottom (0 = live).
    pub scrolled_back: usize,
    pub title: String,
    pub exit: Option<WireTerminalExit>,
}

/// Keys the terminal encodes; anything else is typed as text.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireTermKey {
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WireTermInput {
    /// Typed text (as the keyboard produced it).
    Text { text: String },
    /// A named key with modifiers.
    Key {
        key: WireTermKey,
        ctrl: bool,
        alt: bool,
        shift: bool,
    },
    /// A letter, digit or punctuation with Ctrl and/or Alt (Ctrl+C).
    Chord { ch: char, ctrl: bool, alt: bool },
    /// A function key F1–F12.
    Function { n: u8 },
    /// Pasted text (bracketed when the program asked for it).
    Paste { text: String },
}

fn parse_id(id: &str) -> Result<TerminalId, BridgeError> {
    if id.len() > 20 {
        return Err(BridgeError::invalid("terminal id"));
    }
    id.parse()
        .map(TerminalId)
        .map_err(|_| BridgeError::invalid("terminal id"))
}

fn check_size(rows: u16, cols: u16) -> Result<(), BridgeError> {
    if rows == 0 || cols == 0 || rows > MAX_ROWS || cols > MAX_COLS {
        return Err(BridgeError::invalid("terminal size"));
    }
    Ok(())
}

fn exit_of(e: ide_core::terminals::TerminalExit) -> WireTerminalExit {
    WireTerminalExit {
        code: e.code,
        success: e.success,
        killed: e.killed,
    }
}

impl Owner {
    /// Open a terminal running the user's shell in the folder.
    pub fn open_terminal(&mut self, rows: u16, cols: u16) -> Result<WireTerminal, BridgeError> {
        check_size(rows, cols)?;
        let id = self
            .ide
            .open_terminal(rows, cols)
            .map_err(|m| BridgeError::Refused(bounded(&m)))?;
        self.report_terminal_changes();
        self.terminal_list()
            .into_iter()
            .find(|t| t.id == id.0.to_string())
            .ok_or_else(|| BridgeError::NotFound("terminal".into()))
    }

    pub fn terminal_list(&self) -> Vec<WireTerminal> {
        self.ide
            .terminals()
            .into_iter()
            .map(|(id, name)| WireTerminal {
                id: id.0.to_string(),
                name,
                exit: self.ide.terminal(id).and_then(|t| t.exit()).map(exit_of),
            })
            .collect()
    }

    fn terminal_of(&self, id: &str) -> Result<&ide_core::terminals::Terminal, BridgeError> {
        self.ide
            .terminal(parse_id(id)?)
            .ok_or_else(|| BridgeError::NotFound("terminal".into()))
    }

    pub fn terminal_screen(&self, id: &str) -> Result<WireScreen, BridgeError> {
        let term = self.terminal_of(id)?;
        let s = term.snapshot();
        Ok(WireScreen {
            rows: s.rows,
            cursor: s.cursor,
            cursor_visible: s.cursor_visible,
            size: s.size,
            scrolled_back: s.scrolled_back,
            title: s.title,
            exit: term.exit().map(exit_of),
        })
    }

    /// Send input; refused when too large or when the program has not read
    /// earlier input (the core's bounds).
    pub fn terminal_input(&mut self, id: &str, input: &WireTermInput) -> Result<(), BridgeError> {
        let term = self.terminal_of(id)?;
        let application_cursor = term.snapshot().application_cursor;
        let key = |k: TermKey, ctrl: bool, alt: bool, shift: bool| {
            key_bytes(k, ctrl, alt, shift, application_cursor)
                .ok_or_else(|| BridgeError::invalid("key"))
        };
        let result = match input {
            WireTermInput::Text { text } => term.write(text.as_bytes()),
            WireTermInput::Paste { text } => term.paste(text),
            WireTermInput::Function { n } => {
                if !(1..=12).contains(n) {
                    return Err(BridgeError::invalid("function key"));
                }
                term.write(&key(TermKey::F(*n), false, false, false)?)
            }
            WireTermInput::Chord { ch, ctrl, alt } => {
                if !ch.is_ascii_graphic() && *ch != ' ' {
                    return Err(BridgeError::invalid("key"));
                }
                term.write(&key(TermKey::Char(*ch), *ctrl, *alt, false)?)
            }
            WireTermInput::Key {
                key: k,
                ctrl,
                alt,
                shift,
            } => {
                let k = match k {
                    WireTermKey::Enter => TermKey::Enter,
                    WireTermKey::Backspace => TermKey::Backspace,
                    WireTermKey::Tab => TermKey::Tab,
                    WireTermKey::Escape => TermKey::Escape,
                    WireTermKey::Up => TermKey::Up,
                    WireTermKey::Down => TermKey::Down,
                    WireTermKey::Left => TermKey::Left,
                    WireTermKey::Right => TermKey::Right,
                    WireTermKey::Home => TermKey::Home,
                    WireTermKey::End => TermKey::End,
                    WireTermKey::PageUp => TermKey::PageUp,
                    WireTermKey::PageDown => TermKey::PageDown,
                    WireTermKey::Insert => TermKey::Insert,
                    WireTermKey::Delete => TermKey::Delete,
                };
                term.write(&key(k, *ctrl, *alt, *shift)?)
            }
        };
        // Typing brings a scrolled-back view to the live screen.
        if result.is_ok() && term.snapshot().scrolled_back > 0 {
            term.scroll(isize::MIN / 2);
        }
        result.map_err(|e| BridgeError::Refused(bounded(&e.to_string())))
    }

    pub fn terminal_resize(&mut self, id: &str, rows: u16, cols: u16) -> Result<(), BridgeError> {
        check_size(rows, cols)?;
        self.terminal_of(id)?.resize(rows, cols);
        Ok(())
    }

    /// Scroll back (positive) or forward (negative) within the scrollback.
    pub fn terminal_scroll(&mut self, id: &str, lines: i32) -> Result<(), BridgeError> {
        self.terminal_of(id)?
            .scroll(lines.clamp(-10_000, 10_000) as isize);
        Ok(())
    }

    /// Close a terminal, killing its program and everything it started.
    pub fn close_terminal(&mut self, id: &str) -> Result<(), BridgeError> {
        let id = parse_id(id)?;
        if self.ide.terminal(id).is_none() {
            return Err(BridgeError::NotFound("terminal".into()));
        }
        self.ide.close_terminal(id);
        self.report_terminal_changes();
        Ok(())
    }

    /// After a poll: `terminalsChanged` when the list or an exit changed,
    /// `terminalChanged` for each screen that may differ.
    pub(crate) fn report_terminal_changes(&mut self) {
        let list = self.terminal_list();
        let mut screens = HashMap::new();
        for (id, _) in self.ide.terminals() {
            if let Some(t) = self.ide.terminal(id) {
                screens.insert(id.0, t.version());
            }
        }
        if list != self.terminals_seen.0 {
            self.terminals_seen.0 = list;
            self.emit(Event::TerminalsChanged);
        }
        let mut changed: Vec<u64> = screens
            .iter()
            .filter(|(id, v)| self.terminals_seen.1.get(id) != Some(v))
            .map(|(id, _)| *id)
            .collect();
        changed.sort_unstable();
        self.terminals_seen.1 = screens;
        for id in changed {
            self.emit(Event::TerminalChanged { id: id.to_string() });
        }
    }
}
