//! The connection to a folder in another place, where a workspace host runs
//! the existing core (P4-039A, [ADR 0117]). **Experimental, in no product
//! build.**
//!
//! - [`protocol`]: what crosses the connection, with its bounds. It knows
//!   nothing of WSL, SSH or containers.
//! - [`link`]: the connection to a started host.
//! - [`wsl`]: how the host is started in a WSL distribution. The only part
//!   that knows of one.
//!
//! Both sides are above the core: the host is the program in
//! `apps/workspace-host`, and the person's side is `ide_workbench::remote`.
//!
//! [ADR 0117]: ../../../docs/docs/adr/0117-remote-development.md

pub mod link;
pub mod protocol;
pub mod wsl;
