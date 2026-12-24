//! What happened to an extension, and when (EM-014): a bounded history
//! written by the registry's own transitions and by failures the host
//! reports. It is bookkeeping on work that happens anyway: nothing polls,
//! and nothing reads it until a details page asks.

use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

/// Events kept per extension; older ones are dropped and counted.
pub const MAX_EVENTS: usize = 16;

/// Characters kept of a reason.
pub const MAX_REASON: usize = 300;

/// A kind of event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    /// Its behaviour was registered.
    Activated,
    /// It can run again and waits for an activation event.
    Enabled,
    Disabled,
    /// It waits for its permissions to be approved.
    AwaitingPermissions,
    /// It could not be loaded or resolved.
    Failed,
    /// Something it provides failed while it ran (a language server).
    Error,
    /// A disable is waiting for its work to end.
    Stopping,
    /// That work ended.
    Stopped,
    /// That work did not end in time.
    StopFailed,
}

impl EventKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Activated => "Activated",
            Self::Enabled => "Enabled",
            Self::Disabled => "Disabled",
            Self::AwaitingPermissions => "Awaiting permissions",
            Self::Failed => "Failed",
            Self::Error => "Error",
            Self::Stopping => "Stopping",
            Self::Stopped => "Stopped",
            Self::StopFailed => "Stop failed",
        }
    }

    pub fn is_problem(self) -> bool {
        matches!(self, Self::Failed | Self::Error | Self::StopFailed)
    }
}

/// How long registering an activation's behaviour took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivationTime {
    pub took: Duration,
    /// Extensions registered in that one pass, this one included: the
    /// time is the pass's, never divided between them.
    pub together: usize,
}

/// One event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionEvent {
    pub kind: EventKind,
    /// When it happened (the last time, when repeated).
    pub at: SystemTime,
    /// The activation event, or why it failed. Plain text.
    pub reason: String,
    /// The same event in a row is kept once and counted.
    pub times: u32,
    /// Only for [`EventKind::Activated`], once the host registered it.
    pub activation: Option<ActivationTime>,
}

/// One extension's last [`MAX_EVENTS`] events, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    events: VecDeque<ExtensionEvent>,
    dropped: u64,
}

impl History {
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &ExtensionEvent> {
        self.events.iter()
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The last activation the host measured.
    pub fn activation_time(&self) -> Option<ActivationTime> {
        self.events.iter().rev().find_map(|e| e.activation)
    }

    /// Older events no longer kept.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub(crate) fn push(&mut self, kind: EventKind, reason: &str) {
        let reason: String = reason.chars().take(MAX_REASON).collect();
        let at = SystemTime::now();
        // Something that fails over and over does not push the rest out.
        if let Some(last) = self.events.back_mut()
            && last.kind == kind
            && last.reason == reason
        {
            last.at = at;
            last.times = last.times.saturating_add(1);
            last.activation = None;
            return;
        }
        if self.events.len() == MAX_EVENTS {
            self.events.pop_front();
            self.dropped += 1;
        }
        self.events.push_back(ExtensionEvent {
            kind,
            at,
            reason,
            times: 1,
            activation: None,
        });
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Activations that have no time yet.
    pub(crate) fn untimed(&mut self) -> impl Iterator<Item = &mut ExtensionEvent> {
        self.events
            .iter_mut()
            .filter(|e| e.kind == EventKind::Activated && e.activation.is_none())
    }
}
