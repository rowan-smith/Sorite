//! Sorite Architecture (P4E-002): what can be worked out of a graph of
//! dependencies, for every language alike. All of it is computed from the
//! graph that it is given ([`ide_contracts::graph`]): this crate reads no
//! file, starts nothing and knows no language.

pub mod compare;
pub mod export;
pub mod fold;
pub mod layout;
pub mod walk;
