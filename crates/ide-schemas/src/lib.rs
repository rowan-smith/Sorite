//! The shared schema registry.
//!
//! - [`bundled`]: verified upstream schemas shipped with Sorite (offline),
//!   each with its source, licence and upstream digest, plus Sorite's own
//!   settings and extension-manifest schemas.
//! - [`associate`]: which schema a document uses, and why (provenance):
//!   a reference in the document itself, the user's `[schemas]`
//!   associations, then the bundled file patterns, then (for Kubernetes)
//!   the document's `apiVersion` and `kind`.
//! - [`fetch`]: explicit, bounded download of a remote schema (and the
//!   schemas it references) into a local cache, under the same destination
//!   policy as AI endpoints. Nothing is ever fetched without the user's
//!   explicit request, and no document content is ever sent.

pub mod bundled;
pub mod fetch;

mod associate;

pub use associate::{
    Association, Associations, ContributedSchema, FilePatterns, MAX_PROJECT_FILE_BYTES,
    PROJECT_FILE, ProjectAssociations, Provenance, SchemaRef, document_reference, resolve,
};

/// Characters of a document read for in-document references and content
/// detection.
pub fn associate_head_chars() -> usize {
    associate::HEAD_CHARS
}
