//! Identifiers that more than one subsystem names (P4-040, SI-1 to SI-7).
//!
//! A subsystem never reaches another one's state (ADR 0054); it may name
//! what belongs to another, by an id the composition root handed to it.
//! Those ids live here, so that naming a run does not mean depending on
//! the subsystem that runs it. Each is still made by its owner alone.

/// One run of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(pub u64);

/// An open terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerminalId(pub u64);

/// An opened build artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ArtifactId(pub u64);

/// One listing, run or debug of tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TestRunId(pub u64);

/// A started query call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CallTicket(pub u64);

/// Which program, by its owner's own id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProgramId {
    Task(RunId),
    /// A debug session.
    Debug(u64),
}
