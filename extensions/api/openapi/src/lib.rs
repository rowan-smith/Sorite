//! OpenAPI documents, versions 3.0, 3.1 and 3.2.
//!
//! The host reads files and gives their data ([`ide_contracts::tree`]).
//! [`OpenApi`] says what a document describes in the shared form
//! ([`ide_contracts::api`]), which [`compare`], [`request`] and
//! [`example`] work on. [`document`] is about the document itself: its
//! references, names and mistakes.

pub mod compare;
pub mod document;
pub mod example;
pub mod implemented;
pub mod read;
pub mod reference;
pub mod request;
pub mod schema;

pub use read::{MAX_OPERATIONS, OpenApi, version};
