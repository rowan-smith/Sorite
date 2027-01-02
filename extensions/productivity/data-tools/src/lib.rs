//! Data Tools (`sorite.data-tools`, P4E-007): what the tools do, as
//! functions over text and values that are given to them. Nothing here
//! reads a file, reaches the network, logs or keeps anything; each has
//! limits on what it takes, does and gives.

#![forbid(unsafe_code)]

pub mod convert;
pub mod diff;
pub mod encode;
pub mod generate;
pub mod hash;
pub mod jwt;
pub mod query;
pub mod table;
pub use ide_contracts::tree as value;

#[cfg(test)]
mod tests;
