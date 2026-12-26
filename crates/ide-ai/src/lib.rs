//! AI integration boundary.
//!
//! Rules this crate enforces:
//! - Requests are built only from context the user asked to share, through
//!   the [`context`] engine, and the exact body is shown before sending
//!   ([`service::Prepared::preview`]).
//! - Providers are constructed on demand; nothing contacts a provider at
//!   startup.
//! - Responses are text delivered to the UI. This crate has no access to
//!   documents or the file system and cannot modify files.
//! - Every request is cancellable through [`CancelToken`].
//!
//! The editor core does not depend on this crate; the desktop app wires them.

pub mod agent;
pub mod agents;
mod anthropic;
pub mod catalog;
pub mod commands;
pub mod context;
pub mod conversation;
pub mod edit;
mod endpoint;
mod framing;
pub mod host;
mod http;
pub mod inline;
pub mod interop;
pub mod isolation;
pub mod model;
mod openai;
pub mod permission;
pub mod providers;
pub mod registry;
pub mod run;
pub mod run_guidance;
pub mod service;
pub mod tools;
pub mod wire;
pub mod workflows;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, SendTimeoutError, bounded};
use serde::Serialize;

pub use anthropic::{AnthropicProvider, DEFAULT_API_VERSION};
pub use endpoint::{CREDENTIAL_PREFIX, Endpoint, Secret, SecretSource, process_env};
pub use http::{MAX_EVENT_LINE_BYTES, MAX_STREAM_BYTES};
pub use model::{
    Count, Exchange, ModelCapabilities, ModelRequest, Pricing, StopReason, StreamEvent, ToolCall,
    ToolResult, ToolSpec, Usage,
};
pub use openai::{OpenAiCompatibleConfig, OpenAiCompatibleProvider, Timeouts};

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

/// Shared cancellation flag. Transports register hooks that abort blocked
/// I/O, so cancelling stops the network read itself, not just the next
/// loop iteration. The platform's shared token
/// ([`ide_contracts::CancelToken`]); converting either way shares the flag.
#[derive(Clone, Default, Debug)]
pub struct CancelToken(ide_contracts::CancelToken);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancel and run every registered hook once.
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }

    /// Run `hook` when cancelled (at once if already cancelled).
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        self.0.on_cancel(hook);
    }
}

impl From<ide_contracts::CancelToken> for CancelToken {
    fn from(token: ide_contracts::CancelToken) -> Self {
        Self(token)
    }
}

impl From<CancelToken> for ide_contracts::CancelToken {
    fn from(token: CancelToken) -> Self {
        token.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error("AI provider is not configured: {0}")]
    NotConfigured(String),
    #[error("AI is turned off")]
    Disabled,
    /// The request has nothing to send (no shareable context, or too
    /// much); the provider itself may be fine.
    #[error("{0}")]
    NoContext(String),
    #[error("not allowed: {0}")]
    Denied(String),
    #[error("{0}")]
    Stale(String),
    #[error("too many AI requests are waiting; try again shortly")]
    Busy,
    #[error("request was cancelled")]
    Cancelled,
    #[error("network error: {0}")]
    Network(String),
    #[error("the provider rejected the credentials: {0}")]
    Auth(String),
    #[error("the provider is rate limiting requests: {0}")]
    RateLimited(String),
    #[error("the model is not available: {0}")]
    ModelUnavailable(String),
    #[error("the provider did not answer in time: {0}")]
    Timeout(String),
    #[error("the provider is unavailable or overloaded: {0}")]
    Unavailable(String),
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

impl AiError {
    /// Failures worth one more bounded attempt, but only before any
    /// output reached the user.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            AiError::Network(_)
                | AiError::Timeout(_)
                | AiError::RateLimited(_)
                | AiError::Unavailable(_)
                | AiError::Http {
                    status: 429 | 500..=599,
                    ..
                }
        )
    }
}

/// A model provider. Implementations must check `cancel` between events
/// and abort blocked I/O when it fires.
pub trait AiProvider: Send + Sync {
    fn describe(&self) -> ProviderDescription;

    /// Text-only streaming of a chat message list.
    fn stream(
        &self,
        messages: &[ChatMessage],
        cancel: &CancelToken,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<(), AiError>;

    /// Typed streaming of a full request. Providers that only stream text
    /// keep this default, which reports no usage event; consumers treat
    /// that as unknown usage, never as zero.
    fn stream_events(
        &self,
        request: &ModelRequest,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), AiError> {
        if !request.tools.is_empty() {
            return Err(AiError::NotConfigured(
                "this provider does not support tool calls".into(),
            ));
        }
        self.stream(&request.chat_messages(), cancel, &mut |chunk| {
            on_event(StreamEvent::Text(chunk.to_owned()))
        })
    }

    /// The exact body [`stream_events`](Self::stream_events) would send.
    /// The default is the rendered message list.
    fn request_body(&self, request: &ModelRequest) -> Result<String, AiError> {
        Ok(request
            .chat_messages()
            .iter()
            .map(|m| format!("[{}]\n{}", m.role, m.content))
            .collect::<Vec<_>>()
            .join("\n\n"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AiEvent {
    Chunk(String),
    /// A complete, validated tool call. Nothing runs it in this phase.
    ToolCall(ToolCall),
    /// Token usage: actual when the provider reported it, otherwise unknown.
    Usage(Usage),
    /// Why generation stopped (before the terminal event).
    Stopped(StopReason),
    Finished,
    Failed(String),
    Cancelled,
    /// Cancelled by the host, not by the person, with the reason (its
    /// provider was turned off, the workspace changed).
    Withdrawn(String),
}

impl AiEvent {
    /// Finished, failed or cancelled: nothing follows.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            AiEvent::Finished | AiEvent::Failed(_) | AiEvent::Cancelled | AiEvent::Withdrawn(_)
        )
    }
}

/// Resource limits for AI requests. Functional bounds, not performance
/// targets; tests use tiny values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiLimits {
    /// Chunks waiting for the UI. When full, the request waits
    /// (back-pressure) while still reacting to cancellation.
    pub max_queued_events: usize,
    /// Total response text per request; more fails the request.
    pub max_output_bytes: usize,
    /// Requests running at the same time across the application (a hard
    /// cap under the scheduler's per-kind limits).
    pub max_concurrent_jobs: usize,
    /// Retries of a network or server failure that happened before any
    /// output. A request that produced output is never retried
    /// automatically.
    pub max_retries: u32,
    pub retry_backoff: Duration,
}

impl Default for AiLimits {
    fn default() -> Self {
        Self {
            max_queued_events: 64,
            max_output_bytes: 1024 * 1024,
            max_concurrent_jobs: 4,
            max_retries: 0,
            retry_backoff: Duration::from_millis(500),
        }
    }
}

static RUNNING_JOBS: AtomicUsize = AtomicUsize::new(0);

/// Decrements the running-job count when the request thread ends.
struct RunningGuard;

impl Drop for RunningGuard {
    fn drop(&mut self) {
        RUNNING_JOBS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A running request. Dropping the handle cancels it.
///
/// Chunks arrive through a bounded queue; the terminal event (finished,
/// failed or cancelled) is kept in a separate slot, so it is always
/// delivered, after every chunk, even when the queue was full.
#[derive(Debug)]
pub struct AiJob {
    events: Receiver<AiEvent>,
    outcome: Arc<Mutex<Outcome>>,
    cancel: CancelToken,
}

impl AiJob {
    /// Run `request` on a background thread with default limits. `waker` is
    /// called after each event so the UI can repaint.
    pub fn spawn(
        provider: Arc<dyn AiProvider>,
        request: &AiRequest,
        waker: impl Fn() + Send + 'static,
    ) -> Self {
        Self::spawn_with_limits(provider, request, AiLimits::default(), waker)
    }

    pub fn spawn_with_limits(
        provider: Arc<dyn AiProvider>,
        request: &AiRequest,
        limits: AiLimits,
        waker: impl Fn() + Send + 'static,
    ) -> Self {
        Self::spawn_model(
            provider,
            ModelRequest::from_messages(request.messages()),
            limits,
            waker,
        )
    }

    /// Whether a request could start now. One that was cancelled keeps its
    /// slot until its thread has ended, which wakes the host again.
    pub fn slot_free(limits: &AiLimits) -> bool {
        RUNNING_JOBS.load(Ordering::SeqCst) < limits.max_concurrent_jobs
    }

    /// Run a full model request on a background thread.
    pub fn spawn_model(
        provider: Arc<dyn AiProvider>,
        request: ModelRequest,
        limits: AiLimits,
        waker: impl Fn() + Send + 'static,
    ) -> Self {
        let (tx, events) = bounded(limits.max_queued_events.max(1));
        let cancel = CancelToken::new();
        let outcome = Arc::new(Mutex::new(Outcome::default()));
        let job = Self {
            events,
            outcome: Arc::clone(&outcome),
            cancel: cancel.clone(),
        };
        let finish = move |event: AiEvent| {
            outcome.lock().unwrap_or_else(|p| p.into_inner()).set(event);
        };
        if RUNNING_JOBS.fetch_add(1, Ordering::SeqCst) >= limits.max_concurrent_jobs {
            RUNNING_JOBS.fetch_sub(1, Ordering::SeqCst);
            finish(AiEvent::Failed(format!(
                "{} AI requests are already running; wait for one to finish",
                limits.max_concurrent_jobs
            )));
            return job;
        }
        let guard = RunningGuard;
        let token = cancel;
        // Shared with the spawn-failure path below.
        let finish = Arc::new(finish);
        let finish_thread = Arc::clone(&finish);
        let spawned = thread::Builder::new()
            .name("ai-request".into())
            .spawn(move || {
                let guard = guard;
                let mut produced = 0usize;
                let mut overflow = false;
                let mut attempt = 0;
                let result = loop {
                    let result = provider.stream_events(&request, &token, &mut |event| {
                        if token.is_cancelled() {
                            return;
                        }
                        let (size, mut event) = match event {
                            StreamEvent::Text(chunk) => (chunk.len(), AiEvent::Chunk(chunk)),
                            StreamEvent::ToolCall(call) => (
                                call.arguments.to_string().len() + call.name.len(),
                                AiEvent::ToolCall(call),
                            ),
                            StreamEvent::Usage(usage) => (0, AiEvent::Usage(usage)),
                            StreamEvent::Stop(reason) => (0, AiEvent::Stopped(reason)),
                        };
                        produced = produced.saturating_add(size.max(1));
                        if produced > limits.max_output_bytes {
                            overflow = true;
                            token.cancel(); // stops the provider
                            return;
                        }
                        loop {
                            match tx.send_timeout(event, Duration::from_millis(20)) {
                                Ok(()) => break,
                                Err(SendTimeoutError::Timeout(back)) => {
                                    if token.is_cancelled() {
                                        return;
                                    }
                                    event = back;
                                }
                                Err(SendTimeoutError::Disconnected(_)) => {
                                    token.cancel();
                                    return;
                                }
                            }
                        }
                        waker();
                    });
                    // Retry only a failure before any output, never after the
                    // user has seen part of an answer.
                    let retryable = result.as_ref().is_err_and(AiError::is_retryable);
                    if retryable
                        && produced == 0
                        && attempt < limits.max_retries
                        && !token.is_cancelled()
                    {
                        attempt += 1;
                        let until = std::time::Instant::now() + limits.retry_backoff;
                        while std::time::Instant::now() < until && !token.is_cancelled() {
                            thread::sleep(Duration::from_millis(10));
                        }
                        if !token.is_cancelled() {
                            continue;
                        }
                    }
                    break result;
                };
                let event = match result {
                    _ if overflow => AiEvent::Failed(format!(
                        "the response exceeded {} bytes and was stopped",
                        limits.max_output_bytes
                    )),
                    _ if token.is_cancelled() => AiEvent::Cancelled,
                    Ok(()) => AiEvent::Finished,
                    Err(AiError::Cancelled) => AiEvent::Cancelled,
                    Err(err) => AiEvent::Failed(err.to_string()),
                };
                finish_thread(event);
                // The slot first: whoever is woken may start the next one.
                drop(guard);
                waker();
            });
        if let Err(err) = spawned {
            finish(AiEvent::Failed(format!("could not start request: {err}")));
        }
        job
    }

    /// The next event, if one is ready. After the terminal event, returns
    /// `None`.
    pub fn try_next(&self) -> Option<AiEvent> {
        if let Ok(event) = self.events.try_recv() {
            return Some(event);
        }
        let mut outcome = self.outcome.lock().unwrap_or_else(|p| p.into_inner());
        if outcome.event.is_some() {
            // Every chunk was queued before the outcome was set.
            if let Ok(event) = self.events.try_recv() {
                return Some(event);
            }
            return outcome.event.take();
        }
        None
    }

    /// Wait up to `timeout` for the next event (tests and tools; the UI
    /// uses [`try_next`](Self::try_next)).
    pub fn next_timeout(&self, timeout: Duration) -> Option<AiEvent> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if let Some(event) = self.try_next() {
                return Some(event);
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return None;
            }
            match self
                .events
                .recv_timeout(left.min(Duration::from_millis(10)))
            {
                Ok(event) => return Some(event),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            }
        }
    }

    /// Cancel: the outcome is `Cancelled` at once, whether or not the
    /// transport has noticed yet. The request thread still ends promptly
    /// (its connection is shut down) and keeps its concurrency slot until
    /// then.
    pub fn cancel(&self) {
        self.cancel.cancel();
        self.outcome
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .set(AiEvent::Cancelled);
    }
}

/// The terminal event slot: set once, taken once.
#[derive(Debug, Default)]
struct Outcome {
    event: Option<AiEvent>,
    set: bool,
}

impl Outcome {
    fn set(&mut self, event: AiEvent) {
        if !self.set {
            self.set = true;
            self.event = Some(event);
        }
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

    #[test]
    fn cancel_tokens_share_one_flag_and_hooks_with_the_platform_token() {
        let shared = ide_contracts::CancelToken::new();
        let token = CancelToken::from(shared.clone());
        let ran = Arc::new(AtomicUsize::new(0));
        let r = Arc::clone(&ran);
        token.on_cancel(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        shared.cancel();
        assert!(token.is_cancelled());
        assert_eq!(ran.load(Ordering::SeqCst), 1);
        let back: ide_contracts::CancelToken = token.into();
        assert!(back.same_as(&shared));
    }

    /// Tests that count running jobs must not overlap.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn collect(job: &AiJob) -> Vec<AiEvent> {
        let mut events = Vec::new();
        while let Some(event) = job.next_timeout(Duration::from_secs(5)) {
            let terminal = event.is_terminal();
            events.push(event);
            if terminal {
                break;
            }
        }
        events
    }

    #[test]
    fn context_requires_selection_and_truncates() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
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
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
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
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let context = AiContext::for_selection(None, "rust", "x").unwrap();
        let request = AiRequest::new(AiAction::ExplainSelection, context);
        let mut provider = MockProvider::new(&["partial"]);
        provider.wait_for_cancel = true;
        let job = AiJob::spawn(Arc::new(provider), &request, || {});
        assert_eq!(
            job.next_timeout(Duration::from_secs(5)),
            Some(AiEvent::Chunk("partial".into()))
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

    fn request() -> AiRequest {
        AiRequest::new(
            AiAction::ExplainSelection,
            AiContext::for_selection(None, "rust", "x").unwrap(),
        )
    }

    #[test]
    fn slow_consumers_apply_back_pressure_and_still_get_everything() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let chunks: Vec<String> = (0..200).map(|i| format!("{i};")).collect();
        let refs: Vec<&str> = chunks.iter().map(String::as_str).collect();
        let limits = AiLimits {
            max_queued_events: 4,
            ..AiLimits::default()
        };
        let job = AiJob::spawn_with_limits(
            Arc::new(MockProvider::new(&refs)),
            &request(),
            limits,
            || {},
        );
        std::thread::sleep(Duration::from_millis(100));
        assert!(job.events.len() <= 4, "queue stayed bounded");
        let events = collect(&job);
        assert_eq!(events.last(), Some(&AiEvent::Finished));
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                AiEvent::Chunk(c) => Some(c.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, chunks.concat(), "all chunks, in order");
    }

    #[test]
    fn cancelling_a_blocked_producer_still_reports_the_outcome() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let many: Vec<&str> = vec!["chunk"; 1000];
        let limits = AiLimits {
            max_queued_events: 2,
            ..AiLimits::default()
        };
        let job = AiJob::spawn_with_limits(
            Arc::new(MockProvider::new(&many)),
            &request(),
            limits,
            || {},
        );
        std::thread::sleep(Duration::from_millis(50)); // producer blocked on a full queue
        job.cancel();
        let events = collect(&job);
        assert_eq!(events.last(), Some(&AiEvent::Cancelled), "{events:?}");
        // At most the two queued chunks, one chunk already being handed over
        // when the cancel landed, and the terminal event.
        assert!(
            events.len() <= 4,
            "nothing produced after cancel: {}",
            events.len()
        );
    }

    #[test]
    fn output_and_concurrency_are_bounded() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let limits = AiLimits {
            max_output_bytes: 10,
            ..AiLimits::default()
        };
        let job = AiJob::spawn_with_limits(
            Arc::new(MockProvider::new(&["12345", "67890", "abcde"])),
            &request(),
            limits,
            || {},
        );
        let events = collect(&job);
        assert!(
            matches!(events.last(), Some(AiEvent::Failed(m)) if m.contains("exceeded 10 bytes")),
            "{events:?}"
        );

        let mut waiting = MockProvider::new(&[]);
        waiting.wait_for_cancel = true;
        let waiting = Arc::new(waiting);
        let limits = AiLimits {
            max_concurrent_jobs: 1,
            ..AiLimits::default()
        };
        // Other tests in this binary (and this test's first job, whose
        // thread releases its slot just after its last event) share the
        // process-wide count: start only when a slot is free.
        let first = spawn_when_free(waiting.clone(), limits);
        let second = AiJob::spawn_with_limits(waiting.clone(), &request(), limits, || {});
        assert!(matches!(
            second.next_timeout(Duration::from_secs(5)),
            Some(AiEvent::Failed(m)) if m.contains("already running")
        ));
        first.cancel();
        assert_eq!(collect(&first), vec![AiEvent::Cancelled]);
        // The slot is released once the thread ends.
        let third = spawn_when_free(Arc::new(MockProvider::new(&["ok"])), limits);
        assert_eq!(collect(&third).last(), Some(&AiEvent::Finished));
    }

    /// Start a job once the process-wide count leaves a slot free, retrying
    /// while a concurrently running test takes it first.
    fn spawn_when_free(provider: Arc<MockProvider>, limits: AiLimits) -> AiJob {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            while RUNNING_JOBS.load(Ordering::SeqCst) >= limits.max_concurrent_jobs
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            let job = AiJob::spawn_with_limits(provider.clone(), &request(), limits, || {});
            // A refusal is set synchronously by `spawn`; look without
            // consuming any event.
            let refused = matches!(
                &job.outcome.lock().unwrap_or_else(|p| p.into_inner()).event,
                Some(AiEvent::Failed(m)) if m.contains("already running")
            );
            if !refused || std::time::Instant::now() >= deadline {
                return job;
            }
        }
    }

    /// A transport that does not notice cancellation (a read the platform
    /// does not interrupt) must not keep the UI waiting.
    struct Deaf;

    impl AiProvider for Deaf {
        fn describe(&self) -> ProviderDescription {
            ProviderDescription {
                name: "deaf".into(),
                endpoint: "memory".into(),
                model: "m".into(),
            }
        }
        fn stream(
            &self,
            _: &[ChatMessage],
            _: &CancelToken,
            on_chunk: &mut dyn FnMut(&str),
        ) -> Result<(), AiError> {
            on_chunk("partial");
            thread::sleep(Duration::from_millis(1500));
            Ok(())
        }
    }

    #[test]
    fn cancel_is_reported_at_once_even_if_the_transport_does_not_notice() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let job = AiJob::spawn(Arc::new(Deaf), &request(), || {});
        assert_eq!(
            job.next_timeout(Duration::from_secs(5)),
            Some(AiEvent::Chunk("partial".into()))
        );
        job.cancel();
        assert_eq!(
            job.next_timeout(Duration::from_millis(200)),
            Some(AiEvent::Cancelled)
        );
        // The thread's own outcome later does not add a second terminal event.
        std::thread::sleep(Duration::from_millis(1600));
        assert_eq!(job.next_timeout(Duration::from_millis(50)), None);
    }

    #[test]
    fn warns_about_credentials_without_redacting() {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let context =
            AiContext::for_selection(None, "text", "let api_key = \"AKIAABCDEFGHIJKLMNOP\";")
                .unwrap();
        assert_eq!(context.sensitive_content_warnings().len(), 2);
        assert!(context.selection.contains("AKIA"));
    }
}
