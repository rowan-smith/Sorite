//! What every session needs and no folder, setting or person changes, read
//! ahead of the first one (P4H-004).
//!
//! The desktop application starts this on a thread before it asks for a
//! window. Opening the window waits for the system and its graphics driver
//! for longer than this takes, so the session finds it done. A session
//! that is given none does the same work itself: the result is the same.

use std::thread::JoinHandle;

use ide_extensions::{Checked, check};

/// Work for the first session, done or still running.
#[derive(Debug)]
pub struct Prepared {
    thread: JoinHandle<Vec<Checked>>,
}

impl Prepared {
    /// Start on a thread of its own. It opens no file and no store, starts
    /// no program and asks nobody. `None` if there can be no thread.
    pub fn start() -> Option<Self> {
        std::thread::Builder::new()
            .name("sorite-prepare".into())
            .spawn(|| {
                let manifests = check_all();
                // Kept by the process once read.
                crate::session::tool_discovery::all_probes();
                manifests
            })
            .ok()
            .map(|thread| Self { thread })
    }

    /// The bundled manifests, in their order. Waits for the thread.
    pub(crate) fn manifests(self) -> Vec<Checked> {
        self.thread.join().unwrap_or_else(|_| check_all())
    }
}

/// Each manifest of [`crate::session::bundled_extensions`], checked.
pub(crate) fn check_all() -> Vec<Checked> {
    crate::session::bundled_extensions().map(check).collect()
}
