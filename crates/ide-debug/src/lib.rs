//! A Debug Adapter Protocol client, independent of any UI and of any
//! language: a supervised adapter process with bounded, validated framing
//! ([`connection`]), and one session's state machine and observed state
//! ([`session`]). Which adapter to start and its launch arguments come from
//! language providers; the editor core owns sessions and decides what is
//! allowed (trust, attach).

pub mod breakpoints;
pub mod connection;
pub mod protocol;
pub mod session;

pub use breakpoints::{
    BreakpointOptions, DataAccess, DataBreakpoint, FunctionBreakpoint, FunctionBreakpointStatus,
    InitialBreakpoints, SourceBreakpoint,
};
pub use connection::AdapterCommand;
pub use session::{
    Breakpoint, Capabilities, Children, ConsoleLine, ExceptionInfo, Frame, LaunchSpec, Limits,
    ObservedValue, Provenance, RequestKind, Scope, Session, SessionError, SessionEvent,
    SessionState, StopInfo, StopSnapshot, Thread, Variable, Watch, WatchResult,
};
