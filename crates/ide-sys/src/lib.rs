//! Safe wrappers over operating-system calls that have no safe API in the
//! standard library or the dependencies Sorite already uses.
//!
//! Every `unsafe` block here is in a module registered as an unsafe
//! exception ([ADR 0064], `docs/docs/development/unsafe-exceptions.md`),
//! limited to that entry's foreign functions. Nothing raw (pointers,
//! handles) crosses this crate's API. The rest of the crate keeps
//! `unsafe_code` denied, and every other crate keeps it forbidden.
//!
//! - [`process_metrics`]: E-06, read-only CPU and memory of a process on
//!   macOS and Windows (Linux reads `/proc` safely in `ide-core`).
//!
//! [ADR 0064]: https://sorite.dev/docs/adr/0064-unsafe-rust-exception-policy

pub mod process_metrics;
