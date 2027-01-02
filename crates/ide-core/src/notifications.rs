//! Notifications (NF-R8, unified UI U13): one bounded store of what the
//! person should know about, with level, source, actions, a target and the
//! progress of long operations. The core keeps the entries; frontends keep
//! unread state, grouping, transient display and the view.
//!
//! - Every core notice lands here (source `core`), so nothing is lost while
//!   frontends move from notices to notifications.
//! - Tasks, version control operations and managed toolchain installations
//!   report start, progress and outcome; cancelling the notification
//!   cancels the operation through its own cancellation.
//! - An entry with a `key` is deduplicated with a live entry of the same
//!   source and key: the count goes up instead of a new entry.
//! - At most [`MAX_NOTIFICATIONS`] entries; the oldest finished one goes
//!   first. Titles and texts are cut and redacted for display.
//!
//! Every change marks `Invalidation::Notifications`. A reader asks for
//! [`Ide::notifications_since`] its last revision: the entries changed
//! since, plus the ids still alive (so dismissals and evictions are seen).

use std::path::PathBuf;
use std::time::SystemTime;

use crate::Ide;
use crate::access::{CallContext, Caller, CancelToken, Deadline};
use crate::contracts::runtime::InstallId;
use crate::invalidations::Invalidation;

/// Entries kept.
pub const MAX_NOTIFICATIONS: usize = 500;
/// Longest title, in bytes.
pub const MAX_TITLE_BYTES: usize = 200;
/// Longest text, in bytes.
pub const MAX_TEXT_BYTES: usize = crate::output::MAX_LINE_BYTES;
/// Actions per notification.
pub const MAX_ACTIONS: usize = 4;
/// Longest deduplication key, in bytes.
pub const MAX_KEY_BYTES: usize = 256;

pub type NotificationId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotificationLevel {
    Info,
    Success,
    Warning,
    Error,
}

impl NotificationLevel {
    /// The settings name (`native.transient_notifications`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

/// Who reported it. Extension notifications are attributed to the
/// installation and never shown as first-party.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NotificationSource {
    /// A part of the core: `core`, `tasks`, `vcs`, `toolchains`, ...
    Subsystem(&'static str),
    Extension(InstallId),
    Frontend(String),
}

/// A registered command the person can run from the notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationAction {
    pub title: String,
    pub command: String,
}

/// Where activating the notification goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationTarget {
    /// One-based line and column.
    File {
        path: PathBuf,
        line: u32,
        column: u32,
    },
    /// A view of the presentation registry.
    View(String),
}

/// Progress of a long operation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotificationProgress {
    /// 0.0 to 1.0, or `None` when unknown.
    pub fraction: Option<f32>,
    /// Cancelling the notification cancels the operation.
    pub cancellable: bool,
    /// Its steps, in order, when it has a plan (ADR 0080 decision 6): at
    /// most [`MAX_PROGRESS_STEPS`], set through
    /// [`crate::Ide::notification_steps`].
    pub steps: Vec<ProgressStep>,
}

/// Steps a progress record may list.
pub const MAX_PROGRESS_STEPS: usize = 32;
/// Longest step title, in bytes (cut on a character boundary).
pub const MAX_STEP_TITLE_BYTES: usize = 160;

/// One step of an operation's plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressStep {
    pub title: String,
    pub state: StepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

impl StepState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

/// What a caller reports.
#[derive(Debug, Clone, PartialEq)]
pub struct NotificationSpec {
    pub level: NotificationLevel,
    pub source: NotificationSource,
    pub title: String,
    pub text: String,
    /// Deduplicates with a live entry of the same source and key.
    pub key: Option<String>,
    pub actions: Vec<NotificationAction>,
    pub target: Option<NotificationTarget>,
    /// `Some` for an operation still running.
    pub progress: Option<NotificationProgress>,
    /// The result of something the person started and is waiting for (a
    /// task they ran, an operation they confirmed), as opposed to routine
    /// background work.
    pub awaited: bool,
}

impl NotificationSpec {
    pub fn new(
        level: NotificationLevel,
        source: NotificationSource,
        title: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            level,
            source,
            title: title.into(),
            text: text.into(),
            key: None,
            actions: Vec::new(),
            target: None,
            progress: None,
            awaited: false,
        }
    }
}

/// One entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub id: NotificationId,
    /// Store revision of the last change to this entry.
    pub revision: u64,
    pub level: NotificationLevel,
    pub source: NotificationSource,
    pub title: String,
    pub text: String,
    /// Time of the last report.
    pub at: SystemTime,
    /// Reports folded into this entry (1 for one).
    pub count: u32,
    pub key: Option<String>,
    pub actions: Vec<NotificationAction>,
    pub target: Option<NotificationTarget>,
    /// `Some` while the operation runs.
    pub progress: Option<NotificationProgress>,
    /// An operation that has ended (or a plain message).
    pub finished: bool,
    pub awaited: bool,
}

/// What changed since a revision.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NotificationPage {
    /// The store's revision now: pass it next time.
    pub revision: u64,
    /// Entries changed after the asked revision, oldest first.
    pub changed: Vec<Notification>,
    /// Every live entry, oldest first: anything else was dismissed or
    /// evicted.
    pub live: Vec<NotificationId>,
}

/// The operation behind a progress notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    Task(crate::tasks::RunId),
    Vcs(u64),
    Install(u64),
    /// A file operation (create, move, copy, delete); not cancellable.
    Files(crate::resources::ResourceTxnId),
    /// An artifact inspection (Phase 3 021).
    Artifact(crate::artifacts::ArtifactId),
    /// A package operation (Phase 3 029).
    Package(u64),
    /// A profile being taken or read (Phase 3 031).
    Profile(crate::profiling::ProfileId),
    /// An operation on a service (DS-002).
    Service(u64),
    /// A search of a language server through the whole project (P4H-009).
    Search(ide_languages::lsp::semantic::SemanticOp),
}

#[derive(Debug)]
struct Entry {
    item: Notification,
    operation: Option<Operation>,
}

/// The session's notifications. Data only: no worker, no timer.
#[derive(Debug, Default)]
pub struct Notifications {
    entries: Vec<Entry>,
    next_id: NotificationId,
    revision: u64,
    /// Where a core notice about to be reported should lead (a language
    /// service in trouble opens the Resources view), by its text; at most
    /// [`MAX_NOTICE_TARGETS`].
    notice_targets: Vec<(String, NotificationTarget)>,
}

/// Notice targets kept until their notice is reported.
const MAX_NOTICE_TARGETS: usize = 16;

/// Cut to `max` bytes at a character boundary and redact.
fn shown(text: &str, max: usize) -> String {
    let (text, _) =
        ide_process::redaction::redact(text, ide_process::redaction::Profile::UserInterface);
    let text = text.trim_end_matches(['\r', '\n']);
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max - '…'.len_utf8();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

impl Notifications {
    /// The core notice with `text`, when reported, leads to `target`.
    pub(crate) fn target_notice(&mut self, text: &str, target: NotificationTarget) {
        if self.notice_targets.len() >= MAX_NOTICE_TARGETS {
            self.notice_targets.remove(0);
        }
        self.notice_targets.push((text.to_owned(), target));
    }

    fn take_notice_target(&mut self, text: &str) -> Option<NotificationTarget> {
        let at = self.notice_targets.iter().position(|(t, _)| t == text)?;
        Some(self.notice_targets.remove(at).1)
    }

    fn bump(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    fn find(&mut self, id: NotificationId) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.item.id == id)
    }

    fn add(&mut self, spec: NotificationSpec, operation: Option<Operation>) -> NotificationId {
        let key = spec
            .key
            .as_deref()
            .map(|k| shown(k, MAX_KEY_BYTES))
            .filter(|k| !k.is_empty());
        let title = shown(&spec.title, MAX_TITLE_BYTES);
        let text = shown(&spec.text, MAX_TEXT_BYTES);
        if let Some(key) = &key {
            let revision = self.revision + 1;
            if let Some(entry) = self
                .entries
                .iter_mut()
                .find(|e| e.item.source == spec.source && e.item.key.as_ref() == Some(key))
            {
                let item = &mut entry.item;
                item.count = item.count.saturating_add(1);
                item.at = SystemTime::now();
                item.level = spec.level;
                item.title = title;
                item.text = text;
                item.finished = spec.progress.is_none();
                item.progress = spec.progress;
                item.awaited = spec.awaited;
                item.revision = revision;
                if operation.is_some() {
                    entry.operation = operation;
                }
                let id = item.id;
                self.revision = revision;
                return id;
            }
        }
        if self.entries.len() >= MAX_NOTIFICATIONS {
            let victim = self
                .entries
                .iter()
                .position(|e| e.item.finished)
                .unwrap_or(0);
            self.entries.remove(victim);
        }
        self.next_id += 1;
        let id = self.next_id;
        let revision = self.bump();
        let mut actions = spec.actions;
        actions.truncate(MAX_ACTIONS);
        for action in &mut actions {
            action.title = shown(&action.title, MAX_TITLE_BYTES);
        }
        self.entries.push(Entry {
            item: Notification {
                id,
                revision,
                level: spec.level,
                source: spec.source,
                title,
                text,
                at: SystemTime::now(),
                count: 1,
                key,
                actions,
                target: spec.target,
                finished: spec.progress.is_none(),
                progress: spec.progress,
                awaited: spec.awaited,
            },
            operation,
        });
        id
    }

    fn update(&mut self, id: NotificationId, change: impl FnOnce(&mut Notification)) -> bool {
        let revision = self.revision + 1;
        let Some(entry) = self.find(id) else {
            return false;
        };
        change(&mut entry.item);
        entry.item.revision = revision;
        entry.item.at = SystemTime::now();
        self.revision = revision;
        true
    }

    /// Operations still running behind a notification.
    fn running(&self) -> Vec<(NotificationId, Operation)> {
        self.entries
            .iter()
            .filter(|e| !e.item.finished)
            .filter_map(|e| Some((e.item.id, e.operation?)))
            .collect()
    }

    pub fn get(&self, id: NotificationId) -> Option<&Notification> {
        self.entries
            .iter()
            .find(|e| e.item.id == id)
            .map(|e| &e.item)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn since(&self, revision: u64) -> NotificationPage {
        NotificationPage {
            revision: self.revision,
            changed: self
                .entries
                .iter()
                .filter(|e| e.item.revision > revision)
                .map(|e| e.item.clone())
                .collect(),
            live: self.entries.iter().map(|e| e.item.id).collect(),
        }
    }
}

impl Ide {
    /// Report a notification; returns its id (an existing one when it was
    /// deduplicated by key).
    pub fn notify(&mut self, spec: NotificationSpec) -> NotificationId {
        self.notify_operation(spec, None)
    }

    pub(crate) fn notify_operation(
        &mut self,
        spec: NotificationSpec,
        operation: Option<Operation>,
    ) -> NotificationId {
        let id = self.notifications.add(spec, operation);
        self.mark(Invalidation::Notifications);
        id
    }

    /// Progress of a running operation: `fraction` 0.0 to 1.0 or `None`,
    /// and optionally new text. Ignored once finished.
    pub fn notification_progress(
        &mut self,
        id: NotificationId,
        fraction: Option<f32>,
        text: Option<&str>,
    ) {
        let fraction = fraction.map(|f| f.clamp(0.0, 1.0));
        let text = text.map(|t| shown(t, MAX_TEXT_BYTES));
        let changed = self.notifications.update(id, |item| {
            if item.finished {
                return;
            }
            if let Some(progress) = &mut item.progress {
                progress.fraction = fraction;
            }
            if let Some(text) = text {
                item.text = text;
            }
        });
        if changed {
            self.mark(Invalidation::Notifications);
        }
    }

    /// Set the steps of a running operation's notification (all of them,
    /// in order). More than [`MAX_PROGRESS_STEPS`] is refused; titles are
    /// shown as plain text, cut to [`MAX_STEP_TITLE_BYTES`]. Ignored once
    /// finished or for a notification without progress.
    pub fn notification_steps(
        &mut self,
        id: NotificationId,
        steps: Vec<ProgressStep>,
    ) -> Result<(), String> {
        if steps.len() > MAX_PROGRESS_STEPS {
            return Err(format!(
                "a progress record lists at most {MAX_PROGRESS_STEPS} steps"
            ));
        }
        let steps: Vec<ProgressStep> = steps
            .into_iter()
            .map(|s| ProgressStep {
                title: shown(
                    &s.title
                        .chars()
                        .filter(|c| !c.is_control())
                        .collect::<String>(),
                    MAX_STEP_TITLE_BYTES,
                ),
                state: s.state,
            })
            .collect();
        let changed = self.notifications.update(id, |item| {
            if item.finished {
                return;
            }
            if let Some(progress) = &mut item.progress {
                progress.steps = steps;
            }
        });
        if changed {
            self.mark(Invalidation::Notifications);
        }
        Ok(())
    }

    /// End an operation's notification with its outcome.
    pub fn finish_notification(
        &mut self,
        id: NotificationId,
        level: NotificationLevel,
        text: &str,
    ) {
        let text = shown(text, MAX_TEXT_BYTES);
        if self.notifications.update(id, |item| {
            item.level = level;
            item.text = text;
            item.progress = None;
            item.finished = true;
        }) {
            self.mark(Invalidation::Notifications);
        }
    }

    /// Entries changed after `revision` (0 = all) and the live ids.
    pub fn notifications_since(&self, revision: u64) -> NotificationPage {
        self.notifications.since(revision)
    }

    pub fn notification(&self, id: NotificationId) -> Option<&Notification> {
        self.notifications.get(id)
    }

    /// Remove one entry. A running operation goes on; only its
    /// notification goes.
    pub fn dismiss_notification(&mut self, id: NotificationId) -> bool {
        let before = self.notifications.entries.len();
        self.notifications.entries.retain(|e| e.item.id != id);
        let removed = self.notifications.entries.len() != before;
        if removed {
            self.notifications.bump();
            self.mark(Invalidation::Notifications);
        }
        removed
    }

    /// Say nothing of task `run`: what started it tells how it ended.
    pub(crate) fn quiet_task(&mut self, run: crate::tasks::RunId) {
        let all = self.notifications.running();
        let of = |(id, o): (NotificationId, Operation)| {
            matches!(o, Operation::Task(r) if r == run).then_some(id)
        };
        if let Some(id) = all.into_iter().find_map(of) {
            self.dismiss_notification(id);
        }
    }

    /// Remove every finished entry; running operations stay listed.
    pub fn dismiss_all_notifications(&mut self) {
        let before = self.notifications.entries.len();
        self.notifications.entries.retain(|e| !e.item.finished);
        if self.notifications.entries.len() != before {
            self.notifications.bump();
            self.mark(Invalidation::Notifications);
        }
    }

    /// Cancel the operation behind `id` through its own cancellation (a
    /// task stops, a version control run is killed, an installation
    /// stops). The notification finishes when the operation reports it.
    pub fn cancel_notification(&mut self, id: NotificationId) -> Result<(), String> {
        let entry = self
            .notifications
            .entries
            .iter()
            .find(|e| e.item.id == id)
            .ok_or("no such notification")?;
        let cancellable = entry.item.progress.as_ref().is_some_and(|p| p.cancellable);
        let (false, true, Some(operation)) = (entry.item.finished, cancellable, entry.operation)
        else {
            return Err("nothing to cancel".into());
        };
        match operation {
            Operation::Task(run) => self.cancel_task(run),
            Operation::Vcs(run) => {
                self.vcs_cancel_operation(run);
            }
            Operation::Install(job) => self.toolchain_cancel(job),
            Operation::Files(_) => return Err("nothing to cancel".into()),
            Operation::Artifact(artifact) => {
                self.cancel_artifact(artifact);
            }
            Operation::Package(run) => self.cancel_package_operation(run),
            Operation::Profile(profile) => self.cancel_profile(profile)?,
            Operation::Service(operation) => self.service_cancel_operation(operation),
            Operation::Search(op) => self.cancel_semantic(op),
        }
        Ok(())
    }

    /// Run action `index` of `id` as the person who clicked it; an
    /// extension's action runs with that extension's grants only.
    pub fn run_notification_action(
        &mut self,
        id: NotificationId,
        index: usize,
        active: Option<crate::documents::DocumentId>,
    ) -> Result<crate::CommandOutcome, String> {
        let item = self.notifications.get(id).ok_or("no such notification")?;
        let action = item.actions.get(index).ok_or("no such action")?;
        let command = action.command.clone();
        let cx = match &item.source {
            NotificationSource::Extension(install) => CallContext::new(
                Caller::Extension(install.clone()),
                CancelToken::new(),
                Deadline::NONE,
            ),
            NotificationSource::Subsystem(_) | NotificationSource::Frontend(_) => {
                crate::access::user()
            }
        };
        self.execute_command_as(&cx, &command, active)
    }

    /// A core notice, also kept as a notification (source `core`).
    pub(crate) fn notify_notice(&mut self, notice: &crate::Notice) {
        let level = match notice {
            crate::Notice::Info(_) => NotificationLevel::Info,
            crate::Notice::Warning(_) => NotificationLevel::Warning,
            crate::Notice::Error(_) => NotificationLevel::Error,
        };
        let mut spec = NotificationSpec::new(
            level,
            NotificationSource::Subsystem("core"),
            "",
            notice.text(),
        );
        // The same notice repeated is one entry with a count.
        spec.key = Some(notice.text().to_owned());
        spec.target = self.notifications.take_notice_target(notice.text());
        self.notify(spec);
    }

    /// Bring running operations' notifications up to date: called once
    /// per turn after the subsystems polled, and only when some are
    /// running.
    pub(crate) fn sync_operation_notifications(&mut self) {
        for (id, operation) in self.notifications.running() {
            match operation {
                Operation::Task(run) => self.sync_task_notification(id, run),
                Operation::Vcs(run) => self.sync_vcs_notification(id, run),
                Operation::Install(job) => self.sync_install_notification(id, job),
                Operation::Files(txn) => self.sync_files_notification(id, txn),
                Operation::Artifact(artifact) => self.sync_artifact_notification(id, artifact),
                Operation::Package(run) => self.sync_package_notification(id, run),
                Operation::Profile(profile) => self.sync_profile_notification(id, profile),
                Operation::Service(operation) => self.sync_service_notification(id, operation),
                // Ended by the search itself.
                Operation::Search(_) => {}
            }
        }
    }

    fn sync_task_notification(&mut self, id: NotificationId, run: crate::tasks::RunId) {
        use crate::tasks::RunState;
        let Some(view) = self.task_run(run) else {
            self.finish_notification(id, NotificationLevel::Info, "No longer tracked");
            return;
        };
        let (level, text) = match &view.state {
            RunState::Exited { success: true, .. } => {
                (NotificationLevel::Success, "Finished".to_owned())
            }
            RunState::Exited { status, .. } => {
                (NotificationLevel::Error, format!("Failed ({status})"))
            }
            RunState::Cancelled => (NotificationLevel::Info, "Cancelled".to_owned()),
            RunState::Failed(reason) => (NotificationLevel::Error, reason.clone()),
            RunState::Cancelling => {
                self.notification_progress(id, None, Some("Stopping"));
                return;
            }
            RunState::Queued | RunState::Starting | RunState::Running => return,
        };
        self.finish_notification(id, level, &text);
    }

    fn sync_vcs_notification(&mut self, id: NotificationId, run: u64) {
        use crate::vcs::ops::RunState;
        let Some(view) = self.vcs_operation_run(run).cloned() else {
            self.finish_notification(id, NotificationLevel::Info, "No longer tracked");
            return;
        };
        match view.state {
            RunState::Running { progress } => {
                if let Some(line) = progress
                    && self.notification(id).is_some_and(|n| n.text != *line)
                {
                    self.notification_progress(id, None, Some(&line));
                }
            }
            RunState::Done(_) => self.finish_notification(id, NotificationLevel::Success, "Done"),
            RunState::Failed(reason) => {
                self.finish_notification(id, NotificationLevel::Error, &reason)
            }
            RunState::Cancelled => {
                self.finish_notification(id, NotificationLevel::Info, "Cancelled")
            }
        }
    }

    fn sync_service_notification(&mut self, id: NotificationId, operation: u64) {
        use crate::services::OperationState;
        let Some(view) = self.service_operation(operation) else {
            self.finish_notification(id, NotificationLevel::Info, "No longer tracked");
            return;
        };
        if view.state.is_live() {
            let text = match (&view.state, view.progress.text.is_empty()) {
                (OperationState::Running, false) => view.progress.text.clone(),
                (state, _) => state.text(),
            };
            let text = format!("{}: {text}", view.targets.join(", "));
            let fraction = view.progress.fraction;
            if self.notification(id).is_some_and(|n| {
                n.text != shown(&text, MAX_TEXT_BYTES)
                    || n.progress.as_ref().and_then(|p| p.fraction) != fraction
            }) {
                self.notification_progress(id, fraction, Some(&text));
            }
            return;
        }
        let level = match &view.state {
            OperationState::Completed(_) => NotificationLevel::Success,
            OperationState::Failed(_) => NotificationLevel::Error,
            OperationState::Uncertain(_) => NotificationLevel::Warning,
            _ => NotificationLevel::Info,
        };
        let text = format!("{}: {}", view.targets.join(", "), view.state.text());
        self.finish_notification(id, level, &text);
    }

    fn sync_install_notification(&mut self, id: NotificationId, job: u64) {
        let Some(view) = self.managed_job(job) else {
            self.finish_notification(id, NotificationLevel::Info, "No longer tracked");
            return;
        };
        match &view.result {
            None => {
                let fraction = (view.total > 0).then(|| view.bytes as f32 / view.total as f32);
                let current = self
                    .notification(id)
                    .and_then(|n| n.progress.as_ref())
                    .and_then(|p| p.fraction);
                // Only whole-percent steps count as a change.
                let step = |f: Option<f32>| f.map(|f| (f * 100.0) as u32);
                if step(fraction) != step(current) {
                    self.notification_progress(id, fraction, None);
                }
            }
            Some(Ok(summary)) => self.finish_notification(id, NotificationLevel::Success, summary),
            Some(Err(reason)) => self.finish_notification(id, NotificationLevel::Error, reason),
        }
    }

    fn sync_files_notification(
        &mut self,
        id: NotificationId,
        txn: crate::resources::ResourceTxnId,
    ) {
        let Some(record) = self.resource_transactions().iter().find(|r| r.id == txn) else {
            self.finish_notification(id, NotificationLevel::Info, "No longer tracked");
            return;
        };
        if let Some((step, reason)) = &record.failed {
            let text = match record.ops.get(*step) {
                Some(op) => format!("{}: {reason}", op.describe()),
                None => reason.clone(),
            };
            self.finish_notification(id, NotificationLevel::Error, &text);
        } else if !record.running {
            self.finish_notification(id, NotificationLevel::Success, "Done");
        } else if !record.ops.is_empty() {
            let fraction = Some(record.completed as f32 / record.ops.len() as f32);
            let current = self
                .notification(id)
                .and_then(|n| n.progress.as_ref())
                .and_then(|p| p.fraction);
            if fraction != current {
                self.notification_progress(id, fraction, None);
            }
        }
    }

    pub(crate) fn notifications_running(&self) -> bool {
        self.notifications
            .entries
            .iter()
            .any(|e| !e.item.finished && e.operation.is_some())
    }
}
