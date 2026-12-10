//! Interactive terminals the user opens in the workspace.
//!
//! A terminal runs the user's shell in the workspace folder. It is opened
//! only on request, needs workspace execution trust, and is closed when
//! trust is revoked, another folder opens or the IDE exits. The terminal
//! itself (pseudo-terminal, emulator, bounds) is `ide-terminal`.

use std::fmt;

pub use ide_terminal::{
    ScreenSnapshot, TermKey, Terminal, TerminalError, TerminalExit, TerminalLimits, TerminalSpec,
    key_bytes,
};

use super::Ide;
use crate::invalidations::Invalidation;
use crate::trust::Permission;

/// Terminals open at once.
pub const MAX_TERMINALS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerminalId(pub u64);

#[derive(Default)]
pub(crate) struct TerminalState {
    open: Vec<(TerminalId, String, Terminal)>,
    /// The root folder each terminal runs in.
    roots: Vec<(TerminalId, std::path::PathBuf)>,
    next: u64,
    /// Screen version and whether it had exited, as last announced.
    seen: Vec<(TerminalId, u64, bool)>,
}

impl fmt::Debug for TerminalState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalState")
            .field("open", &self.open.len())
            .finish()
    }
}

impl Ide {
    /// Open a terminal running the user's shell in the primary root.
    pub fn open_terminal(&mut self, rows: u16, cols: u16) -> Result<TerminalId, String> {
        let root = self
            .workspace()
            .map(|w| w.id())
            .ok_or("no workspace is open")?;
        self.open_terminal_in(root, rows, cols)
    }

    /// Open a terminal running the user's shell in one root folder. It
    /// needs that root's execution trust (and everything below it).
    pub fn open_terminal_in(
        &mut self,
        root: crate::workspace::RootId,
        rows: u16,
        cols: u16,
    ) -> Result<TerminalId, String> {
        let root = self
            .root(root)
            .map(|w| w.root().to_path_buf())
            .ok_or("no folder with that id is open")?;
        // A shell at the root can reach every folder below it.
        let authorization = self.authorize_scope(Permission::WorkspaceExecution, &root)?;
        if self.terminals.open.len() >= MAX_TERMINALS {
            return Err(format!("at most {MAX_TERMINALS} terminals can be open"));
        }
        let mut spec = TerminalSpec::shell(&authorization.root);
        spec.rows = rows;
        spec.cols = cols;
        let terminal =
            Terminal::spawn(spec, std::sync::Arc::clone(&self.waker)).map_err(|e| e.to_string())?;
        self.terminals.next += 1;
        let id = TerminalId(self.terminals.next);
        let name = format!(
            "{} {}",
            std::path::Path::new(terminal.program())
                .file_stem()
                .map_or_else(|| "shell".into(), |s| s.to_string_lossy().into_owned()),
            self.terminals.next
        );
        self.terminals.open.push((id, name, terminal));
        self.terminals.roots.push((id, authorization.root));
        self.mark(Invalidation::Terminals);
        Ok(id)
    }

    /// Open terminals: id and display name.
    pub fn terminals(&self) -> Vec<(TerminalId, String)> {
        self.terminals
            .open
            .iter()
            .map(|(id, name, _)| (*id, name.clone()))
            .collect()
    }

    pub fn terminal(&self, id: TerminalId) -> Option<&Terminal> {
        self.terminals
            .open
            .iter()
            .find(|(t, ..)| *t == id)
            .map(|(.., term)| term)
    }

    /// Close a terminal, killing its program.
    pub fn close_terminal(&mut self, id: TerminalId) {
        self.terminals.open.retain(|(t, ..)| *t != id);
        self.terminals.roots.retain(|(t, _)| *t != id);
        self.terminals.seen.retain(|(t, ..)| *t != id);
        self.mark(Invalidation::Terminals);
    }

    pub(crate) fn close_all_terminals(&mut self) {
        if !self.terminals.open.is_empty() {
            self.mark(Invalidation::Terminals);
        }
        self.terminals.open.clear();
        self.terminals.roots.clear();
        self.terminals.seen.clear();
    }

    /// From `poll`: a terminal's screen moves on its reader thread (and on
    /// resize or scroll through `&Terminal`); its version counter says so.
    /// At most [`MAX_TERMINALS`] atomic reads.
    pub(crate) fn terminals_tick(&mut self) {
        let mut marks = Vec::new();
        for (id, _, term) in &self.terminals.open {
            let now = (term.version(), term.exit().is_some());
            match self.terminals.seen.iter_mut().find(|(t, ..)| t == id) {
                Some((_, version, exited)) => {
                    if now.0 != *version {
                        marks.push(Invalidation::Terminal { id: id.0 });
                    }
                    if now.1 != *exited {
                        marks.push(Invalidation::Terminals);
                    }
                    (*version, *exited) = now;
                }
                None => {
                    self.terminals.seen.push((*id, now.0, now.1));
                    marks.push(Invalidation::Terminal { id: id.0 });
                }
            }
        }
        for mark in marks {
            self.mark(mark);
        }
    }

    /// The root folder of a terminal.
    pub fn terminal_root(&self, id: TerminalId) -> Option<&std::path::Path> {
        self.terminals
            .roots
            .iter()
            .find(|(t, _)| *t == id)
            .map(|(_, r)| r.as_path())
    }

    /// Root folders that have terminals.
    pub(crate) fn terminal_roots(&self) -> Vec<std::path::PathBuf> {
        let mut roots: Vec<_> = self
            .terminals
            .roots
            .iter()
            .map(|(_, r)| r.clone())
            .collect();
        roots.dedup();
        roots
    }

    /// Close the terminals running in the root folder `root`.
    pub(crate) fn close_terminals_in(&mut self, root: &std::path::Path) {
        let ids: Vec<TerminalId> = self
            .terminals
            .roots
            .iter()
            .filter(|(_, r)| r == root)
            .map(|(t, _)| *t)
            .collect();
        for id in ids {
            self.close_terminal(id);
        }
    }
}
