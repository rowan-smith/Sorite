//! A Debug Adapter Protocol client, independent of any UI and of any
//! language: a supervised adapter process with bounded, validated framing
//! ([`connection`]), and one session's state machine and observed state
//! ([`session`]). Which adapter to start and its launch arguments come from
//! language providers; the editor core owns sessions and decides what is
//! allowed (trust, attach).

pub mod agent;
pub mod breakpoints;
pub mod connection;
pub mod native;
pub mod protocol;
pub mod session;

pub use breakpoints::{
    BreakpointOptions, DataAccess, DataBreakpoint, FunctionBreakpoint, FunctionBreakpointStatus,
    InitialBreakpoints, SourceBreakpoint,
};
pub use connection::{AdapterCommand, Endpoint, Transport};
pub use native::{
    DisassemblyState, DisassemblyView, Instruction, InstructionStep, MAX_INSTRUCTIONS,
    MAX_MEMORY_READ, MemoryState, MemoryView,
};
pub use session::{
    Breakpoint, Capabilities, ChildRequest, Children, ConsoleLine, ExceptionInfo, Frame, FrameHint,
    LaunchSpec, Limits, LoadedSource, ObservedValue, ProcessInfo, Provenance, RequestKind, Resume,
    Scope, Session, SessionError, SessionEvent, SessionState, SourceText, StackState, StopInfo,
    StopSnapshot, Thread, Variable, Watch, WatchResult, check_child_configuration,
};
