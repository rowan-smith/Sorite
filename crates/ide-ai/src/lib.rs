//! AI integration boundary.
//!
//! Rules this crate enforces:
//! - Requests are built only from an explicit [`AiContext`] that the UI shows
//!   to the user before sending ([`AiRequest::preview`]).
//! - Providers are constructed on demand; nothing contacts a provider at
//!   startup.
//! - Responses are text delivered to the UI. This crate has no access to
//!   documents or the file system and cannot modify files.
//! - Every request is cancellable through [`CancelToken`].
//!
//! The editor core does not depend on this crate; the desktop app wires them.

mod openai;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crossbeam_channel::{Receiver, unbounded};
use serde::Serialize;

pub use openai::{OpenAiCompatibleConfig, OpenAiCompatibleProvider};

/// Selections longer than this are truncated before sending.
pub const MAX_CONTEXT_CHARS: usize = 16_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiAction {
    ExplainSelection,
}

impl AiAction {
    pub fn title(self) -> &'static str {
        match self {
            AiAction::ExplainSelection => "Explain selection",
        }
    }
}

/// Exactly the information that leaves the machine for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiContext {
    /// File name only (no directories), so workspace layout is not disclosed.
    pub file_name: Option<String>,
    pub language: String,
    pub selection: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContextError {
    #[error("select some text first")]
    EmptySelection,
}

impl AiContext {
    pub fn for_selection(
        file_name: Option<&str>,
        language: &str,
        selection: &str,
    ) -> Result<Self, ContextError> {
        if selection.trim().is_empty() {
            return Err(ContextError::EmptySelection);
        }
        let truncated = selection.chars().count() > MAX_CONTEXT_CHARS;
        let selection = if truncated {
            selection.chars().take(MAX_CONTEXT_CHARS).collect()
        } else {
            selection.to_owned()
        };
        Ok(Self {
            file_name: file_name.map(str::to_owned),
            language: language.to_owned(),
            selection,
            truncated,
        })
    }

    /// Heuristic warnings about content that looks like credentials. The UI
    /// shows them in the preview; nothing is silently redacted or blocked.
    pub fn sensitive_content_warnings(&self) -> Vec<&'static str> {
        let text = &self.selection;
        let lower = text.to_ascii_lowercase();
        let mut warnings = Vec::new();
        if text.contains("PRIVATE KEY-----") {
            warnings.push("contains what looks like a private key");
        }
        if [
            "api_key",
            "apikey",
            "secret",
            "password",
            "token",
            "authorization:",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
        {
            warnings.push("mentions secrets, passwords or tokens");
        }
        if text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word.len() == 20 && word.starts_with("AKIA"))
        {
            warnings.push("contains what looks like a cloud access key id");
        }
        warnings
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatMessage {
    pub role: &'static str,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiRequest {
    pub action: AiAction,
    pub context: AiContext,
}

impl AiRequest {
    pub fn new(action: AiAction, context: AiContext) -> Self {
        Self { action, context }
    }

    /// The messages sent to the provider.
    pub fn messages(&self) -> Vec<ChatMessage> {
        let AiAction::ExplainSelection = self.action;
        let file = self
            .context
            .file_name
            .as_deref()
            .map_or_else(String::new, |name| format!(" from `{name}`"));
        let note = if self.context.truncated {
            "\n(The selection was truncated.)"
        } else {
            ""
        };
        vec![
            ChatMessage {
                role: "system",
                content: "You explain source code to a software developer. Be concise and \
                          accurate. Do not propose file modifications unless asked."
                    .into(),
            },
            ChatMessage {
                role: "user",
                content: format!(
                    "Explain this {} code{file}:\n\n```\n{}\n```{note}",
                    self.context.language, self.context.selection
                ),
            },
        ]
    }

    /// Human-readable rendering of everything that will be sent.
    pub fn preview(&self) -> String {
        self.messages()
            .iter()
            .map(|m| format!("[{}]\n{}", m.role, m.content))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// Shared cancellation flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error("AI provider is not configured: {0}")]
    NotConfigured(String),
    #[error("request was cancelled")]
    Cancelled,
    #[error("network error: {0}")]
    Network(String),
    #[error("provider returned HTTP {status}: {message}")]
    Http { status: u16, message: String },
    #[error("unexpected provider response: {0}")]
    Protocol(String),
}

/// Where a request goes; shown in the confirmation preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDescription {
    pub name: String,
    pub endpoint: String,
    pub model: String,
}

/// A model provider. Implementations stream text chunks to `on_chunk` and
/// must check `cancel` between chunks.
pub trait AiProvider: Send + Sync {
    fn describe(&self) -> ProviderDescription;
    fn stream(
        &self,
        messages: &[ChatMessage],
        cancel: &CancelToken,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<(), AiError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiEvent {
    Chunk(String),
    Finished,
    Failed(String),
    Cancelled,
}

/// A running request. Dropping the handle cancels it.
#[derive(Debug)]
pub struct AiJob {
    pub events: Receiver<AiEvent>,
    cancel: CancelToken,
}

impl AiJob {
    /// Run `request` on a background thread. `waker` is called after each
    /// event so the UI can repaint.
    pub fn spawn(
        provider: Arc<dyn AiProvider>,
        request: &AiRequest,
        waker: impl Fn() + Send + 'static,
    ) -> Self {
        let (tx, events) = unbounded();
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let messages = request.messages();
        let spawned = thread::Builder::new()
            .name("ai-request".into())
            .spawn(move || {
                let result = provider.stream(&messages, &token, &mut |chunk| {
                    if !token.is_cancelled() {
                        let _ = tx.send(AiEvent::Chunk(chunk.to_owned()));
                        waker();
                    }
                });
                let event = match result {
                    _ if token.is_cancelled() => AiEvent::Cancelled,
                    Ok(()) => AiEvent::Finished,
                    Err(AiError::Cancelled) => AiEvent::Cancelled,
                    Err(err) => AiEvent::Failed(err.to_string()),
                };
                let _ = tx.send(event);
                waker();
            });
        if let Err(err) = spawned {
            let (tx, rx) = unbounded();
            let _ = tx.send(AiEvent::Failed(format!("could not start request: {err}")));
            return Self { events: rx, cancel };
        }
        Self { events, cancel }
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for AiJob {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Deterministic provider for tests. Not exposed in the UI.
#[derive(Debug, Clone)]
pub struct MockProvider {
    pub chunks: Vec<String>,
    pub fail_with: Option<AiError>,
    /// Records the messages of the last request.
    pub received: Arc<std::sync::Mutex<Vec<ChatMessage>>>,
    /// Block until cancelled (to test cancellation).
    pub wait_for_cancel: bool,
}

impl MockProvider {
    pub fn new(chunks: &[&str]) -> Self {
        Self {
            chunks: chunks.iter().map(|c| (*c).to_owned()).collect(),
            fail_with: None,
            received: Arc::default(),
            wait_for_cancel: false,
        }
    }
}

impl AiProvider for MockProvider {
    fn describe(&self) -> ProviderDescription {
        ProviderDescription {
            name: "mock".into(),
            endpoint: "memory".into(),
            model: "mock".into(),
        }
    }

    fn stream(
        &self,
        messages: &[ChatMessage],
        cancel: &CancelToken,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        *self.received.lock().unwrap_or_else(|p| p.into_inner()) = messages.to_vec();
        for chunk in &self.chunks {
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }
            on_chunk(chunk);
        }
        if self.wait_for_cancel {
            while !cancel.is_cancelled() {
                thread::sleep(std::time::Duration::from_millis(2));
            }
            return Err(AiError::Cancelled);
        }
        match &self.fail_with {
            Some(err) => Err(err.clone()),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn collect(job: &AiJob) -> Vec<AiEvent> {
        let mut events = Vec::new();
        while let Ok(event) = job.events.recv_timeout(Duration::from_secs(5)) {
            let terminal = !matches!(event, AiEvent::Chunk(_));
            events.push(event);
            if terminal {
                break;
            }
        }
        events
    }

    #[test]
    fn context_requires_selection_and_truncates() {
        assert_eq!(
            AiContext::for_selection(None, "rust", "  \n"),
            Err(ContextError::EmptySelection)
        );
        let long = "x".repeat(MAX_CONTEXT_CHARS + 10);
        let context = AiContext::for_selection(Some("a.rs"), "rust", &long).unwrap();
        assert!(context.truncated);
        assert_eq!(context.selection.chars().count(), MAX_CONTEXT_CHARS);
        let request = AiRequest::new(AiAction::ExplainSelection, context);
        assert!(request.preview().contains("truncated"));
    }

    #[test]
    fn preview_matches_what_the_provider_receives() {
        let context = AiContext::for_selection(Some("lib.rs"), "rust", "fn a() {}").unwrap();
        let request = AiRequest::new(AiAction::ExplainSelection, context);
        let provider = MockProvider::new(&["It ", "defines a."]);
        let received = Arc::clone(&provider.received);
        let job = AiJob::spawn(Arc::new(provider), &request, || {});
        assert_eq!(
            collect(&job),
            vec![
                AiEvent::Chunk("It ".into()),
                AiEvent::Chunk("defines a.".into()),
                AiEvent::Finished
            ]
        );
        let sent = received.lock().unwrap().clone();
        assert_eq!(sent, request.messages());
        assert!(request.preview().contains("fn a() {}"));
        assert!(sent[1].content.contains("`lib.rs`"));
    }

    #[test]
    fn cancellation_and_failure_are_reported() {
        let context = AiContext::for_selection(None, "rust", "x").unwrap();
        let request = AiRequest::new(AiAction::ExplainSelection, context);
        let mut provider = MockProvider::new(&["partial"]);
        provider.wait_for_cancel = true;
        let job = AiJob::spawn(Arc::new(provider), &request, || {});
        assert_eq!(
            job.events.recv_timeout(Duration::from_secs(5)),
            Ok(AiEvent::Chunk("partial".into()))
        );
        job.cancel();
        assert_eq!(collect(&job), vec![AiEvent::Cancelled]);

        let mut provider = MockProvider::new(&[]);
        provider.fail_with = Some(AiError::Network("offline".into()));
        let job = AiJob::spawn(Arc::new(provider), &request, || {});
        assert_eq!(
            collect(&job),
            vec![AiEvent::Failed("network error: offline".into())]
        );
    }

    #[test]
    fn warns_about_credentials_without_redacting() {
        let context =
            AiContext::for_selection(None, "text", "let api_key = \"AKIAABCDEFGHIJKLMNOP\";")
                .unwrap();
        assert_eq!(context.sensitive_content_warnings().len(), 2);
        assert!(context.selection.contains("AKIA"));
    }
}
