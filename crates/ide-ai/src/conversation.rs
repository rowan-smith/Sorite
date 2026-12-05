//! Bounded conversation history.
//!
//! Earlier turns can be sent with a follow-up question. History is kept in
//! memory, bounded by turns and bytes, with secret-looking values redacted
//! before they are stored. Persisting it is the host's choice (off by
//! default; the editor core writes it to a private file in the user's
//! configuration folder and deletes it on clear). Context bundles are not
//! stored, only the question and the answer text.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::ChatMessage;
use crate::context::redact;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    turns: VecDeque<Turn>,
    max_turns: usize,
    max_bytes: usize,
}

impl Default for Conversation {
    fn default() -> Self {
        Self::new(20, 64 * 1024)
    }
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    turns: Vec<Turn>,
}

impl Conversation {
    pub fn new(max_turns: usize, max_bytes: usize) -> Self {
        Self {
            turns: VecDeque::new(),
            max_turns: max_turns.max(1),
            max_bytes,
        }
    }

    /// Record a finished turn; the oldest turns go first when a bound is
    /// exceeded.
    pub fn push(&mut self, question: &str, answer: &str) {
        self.turns.push_back(Turn {
            question: redact(question).0,
            answer: redact(answer).0,
        });
        self.trim();
    }

    fn bytes(&self) -> usize {
        self.turns
            .iter()
            .map(|t| t.question.len() + t.answer.len())
            .sum()
    }

    fn trim(&mut self) {
        while self.turns.len() > self.max_turns
            || (self.bytes() > self.max_bytes && !self.turns.is_empty())
        {
            self.turns.pop_front();
        }
    }

    pub fn turns(&self) -> impl Iterator<Item = &Turn> {
        self.turns.iter()
    }

    pub fn len(&self) -> usize {
        self.turns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    pub fn clear(&mut self) {
        self.turns.clear();
    }

    /// Earlier turns as alternating user and assistant messages.
    pub fn messages(&self) -> Vec<ChatMessage> {
        self.turns
            .iter()
            .flat_map(|t| {
                [
                    ChatMessage {
                        role: "user",
                        content: t.question.clone(),
                    },
                    ChatMessage {
                        role: "assistant",
                        content: t.answer.clone(),
                    },
                ]
            })
            .collect()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&Stored {
            version: 1,
            turns: self.turns.iter().cloned().collect(),
        })
        .unwrap_or_default()
    }

    /// Load stored history; unreadable or unknown data yields an empty
    /// conversation. Bounds and redaction apply again.
    pub fn from_json(text: &str, max_turns: usize, max_bytes: usize) -> Self {
        let mut conversation = Self::new(max_turns, max_bytes);
        if let Ok(stored) = serde_json::from_str::<Stored>(text)
            && stored.version == 1
        {
            for turn in stored.turns {
                conversation.push(&turn.question, &turn.answer);
            }
        }
        conversation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_redacted_and_round_trips() {
        let mut c = Conversation::new(2, 1024);
        c.push("q1", "a1");
        c.push("my password=hunter2hunter2", "ok");
        c.push("q3", "a3");
        assert_eq!(c.len(), 2);
        assert!(!c.to_json().contains("hunter2hunter2"));
        let restored = Conversation::from_json(&c.to_json(), 2, 1024);
        assert_eq!(restored, c);
        assert_eq!(restored.messages()[0].role, "user");
        let mut small = Conversation::new(10, 8);
        small.push("long question", "long answer");
        assert!(small.is_empty());
        assert!(Conversation::from_json("{garbage", 2, 10).is_empty());
    }
}
