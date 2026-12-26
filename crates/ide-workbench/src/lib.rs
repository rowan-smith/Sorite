//! Everything the native workbench decides that is not drawing: the core
//! adapter for the editor view ([`doc`]), the workbench model ([`model`]),
//! key maps ([`keys`]), the terminal model ([`term`]), the scope split
//! ([`scopes`]) and the workspace boundary check ([`lint`]). No UI toolkit
//! is used here, so the behaviour is tested without a window. The Stage C
//! comparison slice that lived here was replaced by the shell (NF-011); the
//! frozen experiment keeps its own copy in `experiments/native-frontend`.

pub mod doc;
pub mod keys;
pub mod lint;
pub mod model;
#[cfg(feature = "remote-experiment")]
pub mod remote;
pub mod scopes;
pub mod term;
