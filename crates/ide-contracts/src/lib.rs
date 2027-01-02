//! The vocabulary shared by Sorite's platform contracts (ADR 0050).
//!
//! One leaf crate holds the types every contract needs, so that identifiers,
//! versions, cancellation, caller identity, proposals and errors are defined
//! once instead of per subsystem. It holds **types and pure functions only**:
//! no threads, no I/O, no registries, no global state, and no dependency on
//! any other Sorite crate. A type is added only when two crates need it.
//!
//! # Two kinds of type
//!
//! - [`wire`]: serialisable contract data. Owned, `Clone`, `Debug`, serde.
//!   Validated on construction and on deserialisation.
//! - [`runtime`]: objects valid inside one process only: [`CancelToken`],
//!   the monotonic [`Deadline`], [`Caller`] and [`CallContext`]. They never
//!   implement `Serialize` or `Deserialize`, so nothing in [`wire`] can
//!   contain one, and a caller's identity can never be read from request
//!   data. Across a process boundary a host sends [`CancelRequest`] and
//!   [`TimeBudget`] instead and converts at each end.
//!
//! [`appearance`] is a third, small kind: fixed-size, process-local values
//! (keys interned per process) that are neither serialised nor tied to a
//! thread.
//!
//! # Internal, not public
//!
//! Being in this crate does not make a type a public extension contract. A
//! type is part of a public contract only when it is listed in the contract
//! table of `ide-extensions`, versioned, covered by the contract digest, and
//! only once an extension SDK has been approved.
//!
//! # Version policy
//!
//! The crate follows semantic versioning inside the workspace: adding a
//! type, a field with a serde default, or a variant to a
//! `#[non_exhaustive]` enum is a minor change; removing anything, renaming a
//! serialised name or changing what a value means is a major change. The
//! contract digest covers the serialised shapes, so a change to a wire type
//! that is part of a listed contract shows up there.
//!
//! ```compile_fail
//! // Runtime objects cannot be serialised.
//! fn wire<T: serde::Serialize>() {}
//! wire::<ide_contracts::CancelToken>();
//! ```
//!
//! ```compile_fail
//! // A caller cannot come from request data.
//! fn from_data<T: serde::de::DeserializeOwned>() {}
//! from_data::<ide_contracts::Caller>();
//! ```
//!
//! ```compile_fail
//! fn from_data<T: serde::de::DeserializeOwned>() {}
//! from_data::<ide_contracts::CallContext>();
//! ```
//!
//! ```compile_fail
//! fn wire<T: serde::Serialize>() {}
//! wire::<ide_contracts::Deadline>();
//! ```

pub mod api;
pub mod appearance;
pub mod characters;
pub mod colour;
pub mod colour_roles;
pub mod decorations;
pub mod graph;
pub mod quantity;
pub mod runtime;
pub mod services;
pub mod tree;
pub mod wire;

pub use characters::{invisible, reorders_text};
pub use runtime::{AgentBinding, CallContext, Caller, CancelToken, Deadline, InstallId};
pub use wire::*;
