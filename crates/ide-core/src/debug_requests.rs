//! What several subsystems say about debugging (P4-040, ADR 0054): how a
//! session is launched, which one an operation means, and what a source
//! file was when its program started. Plain values; the sessions
//! themselves are owned by [`crate::debug`].

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

/// How a debug session is launched beyond the provider's defaults: the
/// same arguments, variables and working folder Run uses (ADR 0063).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Values among `env` to mask in the debug console (secrets).
    pub secret_values: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// The debug adapter to use, when the provider offers several.
    pub adapter: Option<String>,
    /// Names among `env` that are the project's variables.
    pub project_env: Vec<String>,
    /// The program an agent's build made of the one named, in a folder of
    /// Sorite's: only the core names one.
    pub(crate) built: Option<PathBuf>,
}

/// What a session's console hides and its launch record shows.
#[derive(Debug, Default)]
pub(crate) struct Launched {
    pub secret_values: Vec<String>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) project_env: Vec<String>,
}

impl From<&LaunchOptions> for Launched {
    fn from(options: &LaunchOptions) -> Self {
        Self {
            secret_values: options.secret_values.clone(),
            env: options.env.clone(),
            project_env: options.project_env.clone(),
        }
    }
}

/// One debug session named for an operation that must not depend on the
/// person's focus (AG-002): the session, and optionally the thread and the
/// stop the caller saw ([`DebugSession::suspend_generation`], bumped on
/// every stop and every resume).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebugTarget {
    pub session: u64,
    pub thread: Option<i64>,
    pub stop: Option<u64>,
}

impl DebugTarget {
    pub fn session(session: u64) -> Self {
        Self {
            session,
            thread: None,
            stop: None,
        }
    }

    pub fn thread(self, thread: i64) -> Self {
        Self {
            thread: Some(thread),
            ..self
        }
    }

    /// Refuse the operation unless the program is still at this stop.
    pub fn at_stop(self, stop: u64) -> Self {
        Self {
            stop: Some(stop),
            ..self
        }
    }
}

/// Whether an operation may move the person's view (focus, editor, caret).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewEffects {
    /// The person's own command: the editor follows the session.
    Follow,
    /// Nothing in the person's view changes.
    None,
}

#[derive(Debug, Default)]
pub(crate) struct Evidence {
    /// Content hashes at launch, filled by a background thread.
    pub(crate) hashes: HashMap<PathBuf, u64>,
    pub(crate) done: bool,
}

pub(crate) fn content_hash(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}
