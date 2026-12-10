//! Everything a host needs that is not the host: the core adapter
//! ([`doc`]), an editing session over the real core ([`session`]) and the
//! model of the Stage C comparison slice ([`slice`]). No UI toolkit is
//! used here, so every candidate host runs the same code.

pub mod doc;
pub mod keys;
pub mod lint;
pub mod model;
pub mod scopes;
pub mod session;
pub mod slice;
pub mod term;
pub mod workbench;
