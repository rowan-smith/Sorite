//! Request tickets: what an asynchronous result was computed for.
//!
//! A ticket is recorded when a request is dispatched and checked again when
//! its result is consumed. Any difference (another workspace or permission
//! epoch, a closed document, a newer revision, a moved caret for
//! caret-bound requests, a restarted service) means the result is stale and
//! is dropped. Document ids are never reused, so a result can never land on
//! a different document that happens to have the same path.

use ide_text::Revision;

use crate::documents::DocumentId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Definition,
}

impl RequestKind {
    /// Results that depend on where the caret is.
    pub fn is_caret_bound(self) -> bool {
        matches!(self, RequestKind::Definition)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestTicket {
    pub id: u64,
    /// Workspace and permission epoch at dispatch.
    pub epoch: u64,
    pub document: DocumentId,
    pub revision: Revision,
    /// Generation of the language-service process asked.
    pub generation: u64,
    pub kind: RequestKind,
    /// Caret offset at dispatch, for caret-bound requests.
    pub caret: Option<usize>,
}

/// The state a ticket is checked against.
#[derive(Debug, Clone, Copy)]
pub struct Current {
    pub epoch: u64,
    /// `None` if the document is closed.
    pub revision: Option<Revision>,
    pub caret: Option<usize>,
    pub generation: u64,
}

impl RequestTicket {
    /// Why a result for this ticket must be dropped, or `None` if it applies.
    pub fn stale_reason(&self, now: &Current) -> Option<&'static str> {
        if now.epoch != self.epoch {
            return Some("the workspace or its permissions changed");
        }
        let Some(revision) = now.revision else {
            return Some("the document was closed");
        };
        if revision != self.revision {
            return Some("the document changed");
        }
        if self.kind.is_caret_bound() && now.caret != self.caret {
            return Some("the caret moved");
        }
        if now.generation != self.generation {
            return Some("the language server restarted");
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_difference_makes_a_ticket_stale() {
        let ticket = RequestTicket {
            id: 1,
            epoch: 3,
            document: DocumentId(7),
            revision: Revision(10),
            generation: 2,
            kind: RequestKind::Definition,
            caret: Some(5),
        };
        let current = Current {
            epoch: 3,
            revision: Some(Revision(10)),
            caret: Some(5),
            generation: 2,
        };
        assert_eq!(ticket.stale_reason(&current), None);
        let cases = [
            Current {
                epoch: 4,
                ..current
            },
            Current {
                revision: None,
                ..current
            },
            Current {
                revision: Some(Revision(11)),
                ..current
            },
            Current {
                caret: Some(6),
                ..current
            },
            Current {
                generation: 3,
                ..current
            },
        ];
        for case in cases {
            assert!(ticket.stale_reason(&case).is_some(), "{case:?}");
        }
    }
}
