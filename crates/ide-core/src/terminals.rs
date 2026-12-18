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
use crate::subsystem::{Cx, Subsystem};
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

impl TerminalState {
    /// Start a shell in an authorised root folder.
    pub(crate) fn open(
        &mut self,
        cx: &mut Cx<'_>,
        root: std::path::PathBuf,
        cwd: &std::path::Path,
        rows: u16,
        cols: u16,
    ) -> Result<TerminalId, String> {
        if self.open.len() >= MAX_TERMINALS {
            return Err(format!("at most {MAX_TERMINALS} terminals can be open"));
        }
        let mut spec = TerminalSpec::shell(cwd);
        spec.rows = rows;
        spec.cols = cols;
        let terminal =
            Terminal::spawn(spec, std::sync::Arc::clone(cx.waker)).map_err(|e| e.to_string())?;
        self.next += 1;
        let id = TerminalId(self.next);
        let name = format!(
            "{} {}",
            std::path::Path::new(terminal.program())
                .file_stem()
                .map_or_else(|| "shell".into(), |s| s.to_string_lossy().into_owned()),
            self.next
        );
        self.open.push((id, name, terminal));
        self.roots.push((id, root));
        cx.mark(Invalidation::Terminals);
        Ok(id)
    }

    /// Open terminals: id and display name.
    pub(crate) fn list(&self) -> Vec<(TerminalId, String)> {
        self.open
            .iter()
            .map(|(id, name, _)| (*id, name.clone()))
            .collect()
    }

    pub(crate) fn get(&self, id: TerminalId) -> Option<&Terminal> {
        self.open
            .iter()
            .find(|(t, ..)| *t == id)
            .map(|(.., term)| term)
    }

    /// Close a terminal, killing its program.
    pub(crate) fn close(&mut self, cx: &mut Cx<'_>, id: TerminalId) {
        self.open.retain(|(t, ..)| *t != id);
        self.roots.retain(|(t, _)| *t != id);
        self.seen.retain(|(t, ..)| *t != id);
        cx.mark(Invalidation::Terminals);
    }

    fn close_all(&mut self, cx: Option<&mut Cx<'_>>) {
        if let Some(cx) = cx
            && !self.open.is_empty()
        {
            cx.mark(Invalidation::Terminals);
        }
        self.open.clear();
        self.roots.clear();
        self.seen.clear();
    }

    /// The root folder of a terminal.
    pub(crate) fn root(&self, id: TerminalId) -> Option<&std::path::Path> {
        self.roots
            .iter()
            .find(|(t, _)| *t == id)
            .map(|(_, r)| r.as_path())
    }

    /// Close the terminals whose folder fails `keep`.
    fn close_where(&mut self, cx: &mut Cx<'_>, keep: impl Fn(&std::path::Path) -> bool) {
        let ids: Vec<TerminalId> = self
            .roots
            .iter()
            .filter(|(_, r)| !keep(r))
            .map(|(t, _)| *t)
            .collect();
        for id in ids {
            self.close(cx, id);
        }
    }
}

impl Subsystem for TerminalState {
    /// A terminal's screen moves on its reader thread (and on resize or
    /// scroll through `&Terminal`); its version counter says so. At most
    /// [`MAX_TERMINALS`] atomic reads.
    fn poll(&mut self, cx: &mut Cx<'_>) {
        for (id, _, term) in &self.open {
            let now = (term.version(), term.exit().is_some());
            match self.seen.iter_mut().find(|(t, ..)| t == id) {
                Some((_, version, exited)) => {
                    if now.0 != *version {
                        cx.mark(Invalidation::Terminal { id: id.0 });
                    }
                    if now.1 != *exited {
                        cx.mark(Invalidation::Terminals);
                    }
                    (*version, *exited) = now;
                }
                None => {
                    self.seen.push((*id, now.0, now.1));
                    cx.mark(Invalidation::Terminal { id: id.0 });
                }
            }
        }
    }

    /// A shell at a root can reach every folder below it: close terminals
    /// whose folder may no longer run code.
    fn permission_changed(&mut self, cx: &mut Cx<'_>) {
        let allowed: Vec<std::path::PathBuf> = self
            .roots
            .iter()
            .map(|(_, r)| r.clone())
            .filter(|r| cx.may_execute(r))
            .collect();
        self.close_where(cx, |r| allowed.iter().any(|a| a == r));
    }

    /// Close terminals of folders that left the workspace.
    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let roots = cx.root_paths();
        if roots.is_empty() {
            self.close_all(Some(cx));
        } else {
            self.close_where(cx, |r| roots.iter().any(|root| root == r));
        }
    }

    fn shutdown(&mut self) {
        self.close_all(None);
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
        self.target_ready(&root).map_err(|e| e.to_string())?;
        // A shell at the root can reach every folder below it.
        let authorization = self.authorize_scope(Permission::WorkspaceExecution, &root)?;
        let parts = self.parts(std::time::Instant::now());
        let (mut cx, terminals) = (parts.cx, parts.terminals);
        let cwd = authorization.root.clone();
        terminals.open(&mut cx, authorization.root, &cwd, rows, cols)
    }

    /// Open a terminal whose working folder is `folder`, inside an open
    /// root. A shell can reach every folder of its root, so it needs that
    /// root's execution trust exactly as [`Ide::open_terminal_in`] does;
    /// the terminal belongs to the root.
    pub fn open_terminal_at(
        &mut self,
        folder: &std::path::Path,
        rows: u16,
        cols: u16,
    ) -> Result<TerminalId, String> {
        let folder = crate::workspace::canonicalize(folder)
            .map_err(|e| format!("{}: {e}", folder.display()))?;
        if !folder.is_dir() {
            return Err(format!("{} is not a folder", folder.display()));
        }
        let root = self
            .roots()
            .iter()
            .filter(|r| folder.starts_with(r.root()))
            .max_by_key(|r| r.root().as_os_str().len())
            .map(|r| r.root().to_path_buf())
            .ok_or("the folder is not inside an open folder")?;
        self.target_ready(&root).map_err(|e| e.to_string())?;
        let authorization = self.authorize_scope(Permission::WorkspaceExecution, &root)?;
        let parts = self.parts(std::time::Instant::now());
        let (mut cx, terminals) = (parts.cx, parts.terminals);
        terminals.open(&mut cx, authorization.root, &folder, rows, cols)
    }

    /// Open terminals: id and display name.
    pub fn terminals(&self) -> Vec<(TerminalId, String)> {
        self.terminals.list()
    }

    pub fn terminal(&self, id: TerminalId) -> Option<&Terminal> {
        self.terminals.get(id)
    }

    /// Close a terminal, killing its program.
    pub fn close_terminal(&mut self, id: TerminalId) {
        let parts = self.parts(std::time::Instant::now());
        let (mut cx, terminals) = (parts.cx, parts.terminals);
        terminals.close(&mut cx, id);
    }

    /// The root folder of a terminal.
    pub fn terminal_root(&self, id: TerminalId) -> Option<&std::path::Path> {
        self.terminals.root(id)
    }
}
