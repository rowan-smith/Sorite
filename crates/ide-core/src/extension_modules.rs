//! Extensions with code of their own in the core (EM-016B, ADR 0116): who
//! asks them, and what they get when they ask. Experimental: only with the
//! feature `extension-modules`, which no product build has.
//!
//! An extension's request becomes one of the registered capabilities, with
//! the extension as the caller. So its permissions, the folder's
//! permissions, the rules about what may leave a folder and the limits for
//! callers in the background decide, as for the views it describes. There
//! is no second way: what is not in [`capability`] does not exist for it.
//!
//! An extension is ended when it is turned off, when a permission of it or
//! of a folder changes, and when Sorite ends. What was on its way then is
//! dropped, and nobody is told that it succeeded.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::{
    AccessClass, CallContext, Caller, CancelToken, Deadline, InstallId, Sensitivity,
};
use ide_extension_channel::Ask;
pub use ide_extension_channel::{Answer, Item};
use ide_extension_worker::{
    Event, Extension, Failure, Question, Slots, Start, Ticket, Usage, plain,
};
pub use ide_extension_worker::{Limits, Line, Status};
use serde_json::{Value, json};

use super::Ide;
use crate::documents::DocumentId;
use crate::extension_diagnostics::{ExtensionCode, MAX_CODE_LINES};
use crate::shared_ids::CallTicket;
use crate::trust::Permission;

/// A call of an extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleCall(u64);

/// Answers that nobody has taken yet; older ones go.
const MAX_ANSWERS: usize = 256;
const MAX_ANSWER_BYTES: usize = 16 * 1024 * 1024;
/// How long an answer of the core may take. The extension's own deadline
/// ends it earlier.
const ASK_LIMIT: Duration = Duration::from_secs(5);
/// Lines of a file for one request.
const MAX_LINES: u32 = 2_000;

/// Results of one answer in the Output view.
const MAX_SHOWN: usize = 1_000;

/// One result as a line. A path is shown only when it names a place in a
/// folder; nothing here opens it.
fn shown_item(item: &Item) -> String {
    let text = plain(&item.text).replace('\n', " ");
    let path = item.path.as_deref().filter(|p| {
        ide_contracts::RelPath::parse(p).is_ok_and(|r| !r.is_root()) && plain(p) == **p
    });
    match (path, item.line) {
        (Some(path), Some(line)) => format!("{path}:{line}: {text}"),
        (Some(path), None) => format!("{path}: {text}"),
        (None, _) if item.path.is_some() => format!("(not a path of this folder) {text}"),
        (None, _) => text,
    }
}

/// Why an extension gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleFailure {
    /// What Sorite says.
    pub why: String,
    /// What the extension says, to be shown as its own words.
    pub words: Option<String>,
}

impl From<String> for ModuleFailure {
    fn from(why: String) -> Self {
        Self { why, words: None }
    }
}

impl From<Failure> for ModuleFailure {
    fn from(failure: Failure) -> Self {
        Self {
            why: failure.to_string(),
            words: failure.words().map(str::to_owned),
        }
    }
}

impl std::fmt::Display for ModuleFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)?;
        match &self.words {
            Some(words) => write!(f, "; in its words: “{words}”"),
            None => Ok(()),
        }
    }
}

/// What the core knows about extensions with code.
#[derive(Debug, Default)]
pub(crate) struct ModuleState {
    /// The program that runs them.
    program: Option<PathBuf>,
    limits: Limits,
    slots: Slots,
    supervisor: ide_process::Supervisor,
    running: BTreeMap<String, Running>,
    /// Turned off, and not gone yet.
    ending: Vec<(String, Extension)>,
    /// Calls whose answer goes to the Output view.
    shown: BTreeMap<ModuleCall, String>,
    /// With its size.
    answers: BTreeMap<ModuleCall, (usize, Result<Answer, ModuleFailure>)>,
    next: u64,
}

#[derive(Debug)]
struct Running {
    extension: Extension,
    install: InstallId,
    basis: Basis,
    calls: BTreeMap<Ticket, Call>,
    /// Questions the core is still answering.
    questions: Vec<(Question, CallTicket)>,
}

/// What must stay the same for as long as it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Basis {
    lease: ide_extensions::Lease,
    /// Permissions of the folders.
    epoch: u64,
    /// Its own.
    granted: [bool; 3],
}

#[derive(Debug)]
struct Call {
    id: ModuleCall,
    name: String,
    /// The document it is about, as it was when it was made.
    about: Option<(DocumentId, u64)>,
}

/// The registered capability a request stands for.
fn capability(ask: &Ask) -> Option<(&'static str, Value)> {
    Some(match ask {
        Ask::Read {
            path,
            start_line,
            end_line,
        } => {
            let start = start_line.unwrap_or(1).max(1);
            let end = end_line.unwrap_or(u32::MAX);
            let end = end.min(start.saturating_add(MAX_LINES - 1));
            (
                "sorite.read_range",
                json!({"path": path, "start_line": start, "end_line": end}),
            )
        }
        Ask::Projects => ("sorite.project_info", json!({})),
        Ask::Files { folder: None } => ("sorite.list_files", json!({})),
        Ask::Files { folder: Some(f) } => ("sorite.list_files", json!({"folder": f})),
        Ask::Outline { path } => ("sorite.outline", json!({"path": path})),
        Ask::Symbols { query } => ("sorite.workspace_symbols", json!({"query": query})),
        // Not a query: it goes where every proposal goes.
        Ask::Propose { .. } => return None,
    })
}

fn usage(pid: u32) -> Usage {
    let sample = crate::metrics::sample_tree(pid, 1)
        .and_then(|(mut all, _)| all.pop())
        .or_else(|| {
            let read = ide_sys::process_metrics::read(pid).ok()?;
            Some(crate::metrics::sample_from_usage(&read))
        });
    let Some(s) = sample else {
        return Usage::default();
    };
    let kib = s.rss_kib.or(s.working_set_kib).or(s.phys_footprint_kib);
    Usage {
        memory: kib.map(|k| (k + kernel_kib(pid)) * 1024),
        cpu: s.cpu_ns.map(Duration::from_nanos),
    }
}

/// Memory the kernel keeps for a process beside what the process sees: the
/// tables of its pages, and pages from the pool of large ones. Zero where
/// it is not told.
fn kernel_kib(pid: u32) -> u64 {
    if !cfg!(target_os = "linux") {
        return 0;
    }
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let kib = |line: &str| {
        let (name, value) = line.split_once(':')?;
        let counted = matches!(name, "VmPTE" | "HugetlbPages");
        let number = value.split_whitespace().next()?;
        counted.then(|| number.parse::<u64>().ok()).flatten()
    };
    status.lines().filter_map(kib).sum()
}

impl crate::subsystem::Subsystem for ModuleState {
    fn shutdown(&mut self) {
        self.running.clear();
        self.ending.clear();
        self.supervisor.shutdown(Duration::from_secs(2));
    }
}

impl Ide {
    /// The program that runs extensions with code. Without one there are
    /// none, and extensions that have code are incompatible.
    pub fn set_extension_program(&mut self, program: PathBuf, limits: Limits) {
        for id in self.modules.running.keys().cloned().collect::<Vec<_>>() {
            self.end_module(&id, "Sorite set up the program for extensions anew");
        }
        self.modules.program = Some(program);
        self.modules.limits = limits;
        self.extensions.set_runs_code(true);
        self.extensions_changed();
    }

    /// Ask an extension for something. Starts it if it does not run. With
    /// `about`, the answer is dropped if that document changes meanwhile.
    pub fn call_extension(
        &mut self,
        id: &str,
        name: &str,
        input: Value,
        about: Option<DocumentId>,
        cancel: &CancelToken,
    ) -> Result<ModuleCall, String> {
        self.end_outdated_modules();
        let basis = self.module_basis(id)?;
        if !self.modules.running.contains_key(id) {
            let running = self.new_module(id, basis)?;
            self.modules.running.insert(id.to_owned(), running);
        }
        let about = match about {
            None => None,
            Some(doc) => {
                let open = self.document(doc).ok_or("the document is not open")?;
                Some((doc, open.revision().0))
            }
        };
        let limit = self.modules.limits.call;
        let running = self.modules.running.get_mut(id).ok_or("it does not run")?;
        let ticket = running
            .extension
            .ask(name, input, limit, cancel)
            .map_err(|e| e.to_string())?;
        self.modules.next += 1;
        let call = ModuleCall(self.modules.next);
        let name = name.to_owned();
        running.calls.insert(
            ticket,
            Call {
                id: call,
                name,
                about,
            },
        );
        Ok(call)
    }

    /// The answer of a call, once.
    pub fn take_extension_answer(
        &mut self,
        call: ModuleCall,
    ) -> Option<Result<Answer, ModuleFailure>> {
        self.modules.answers.remove(&call).map(|(_, answer)| answer)
    }

    /// How a running extension is, and what it noted.
    pub fn extension_module_status(&self, id: &str) -> Option<(Status, Vec<Line>)> {
        let running = self.modules.running.get(id)?;
        Some((running.extension.status(), running.extension.record()))
    }

    /// The processes of extensions.
    pub fn extension_processes(&self) -> usize {
        self.modules.supervisor.live().len()
    }

    /// What `id` runs on: turned on, in a folder whose code may run.
    fn module_basis(&self, id: &str) -> Result<Basis, String> {
        let lease = self
            .extensions
            .lease(id)
            .ok_or_else(|| format!("{id} is not turned on"))?;
        let install = self
            .extensions
            .install_of(id)
            .ok_or_else(|| format!("{id} is not installed"))?;
        self.authorize(Permission::WorkspaceExecution)?;
        let classes = [
            AccessClass::Query(Sensitivity::Content),
            AccessClass::Query(Sensitivity::Structure),
            AccessClass::Proposal,
        ];
        Ok(Basis {
            lease,
            epoch: self.permission_epoch(),
            granted: classes.map(|class| self.extensions.permits(install, class)),
        })
    }

    fn new_module(&self, id: &str, basis: Basis) -> Result<Running, String> {
        let state = &self.modules;
        let program = state
            .program
            .clone()
            .ok_or("Extensions with code are not available in this Sorite")?;
        let record = self
            .extensions
            .get(id)
            .ok_or_else(|| format!("{id} is not installed"))?;
        let no_code = || format!("{id} has no code");
        let manifest = record.manifest.as_ref().ok_or_else(no_code)?;
        let code = manifest.code.as_ref().ok_or_else(no_code)?;
        // The manifest and this file are what was installed; the digest is
        // compared with what is read just before it starts.
        let ide_extensions::ExtensionSource::User(folder) = &record.source else {
            return Err(no_code());
        };
        // A manifest can only lower what Sorite gives.
        let mut limits = state.limits.clone();
        if let Some(mib) = manifest.limits.memory_mib {
            limits.memory = limits.memory.min(u64::from(mib) * 1024 * 1024);
        }
        if let Some(ms) = manifest.limits.call_timeout_ms {
            limits.call = limits.call.min(Duration::from_millis(ms.into()));
        }
        let install = self
            .extensions
            .install_of(id)
            .ok_or_else(|| format!("{id} is not installed"))?;
        let start = Start {
            id: id.to_owned(),
            supervisor: state.supervisor.clone(),
            program,
            module: folder.join(&code.file),
            digest: code.digest().ok_or_else(no_code)?,
            limits,
            // No product code of Sorite's own is an extension with code.
            unheld: false,
            meter: Arc::new(usage),
            slots: state.slots.clone(),
            wake: Arc::clone(&self.waker),
        };
        Ok(Running {
            extension: Extension::new(start),
            install: install.clone(),
            basis,
            calls: BTreeMap::new(),
            questions: Vec::new(),
        })
    }

    /// End extensions that were turned off or whose permissions changed.
    pub(crate) fn end_outdated_modules(&mut self) {
        let outdated: Vec<String> = self
            .modules
            .running
            .iter()
            .filter(|(id, r)| self.module_basis(id).as_ref() != Ok(&r.basis))
            .map(|(id, _)| id.clone())
            .collect();
        for id in outdated {
            self.end_module(&id, "it was turned off or a permission changed");
        }
    }

    /// End what runs of `id`. Its thread ends the process, and nothing it
    /// says after this is heard.
    fn end_module(&mut self, id: &str, why: &str) {
        let Some(mut running) = self.modules.running.remove(id) else {
            return;
        };
        running.extension.turn_off();
        self.modules.ending.push((id.to_owned(), running.extension));
        for (_, ticket) in running.questions {
            self.cancel_capability(ticket);
        }
        for call in running.calls.into_values() {
            self.module_answered(call.id, Err(format!("{id} was ended: {why}").into()));
        }
    }

    /// Calls of `extension` that have no answer yet, with their names.
    pub(crate) fn module_calls(&self, extension: &str) -> Vec<(u64, String)> {
        let running = self.modules.running.get(extension);
        let calls = running.into_iter().flat_map(|r| r.calls.values());
        calls.map(|c| (c.id.0, c.name.clone())).collect()
    }

    /// Whether anything of its code is still there: a thread that may
    /// start a process, or the process.
    pub(crate) fn module_live(&self, extension: &str) -> bool {
        let state = &self.modules;
        state.running.contains_key(extension)
            || state
                .ending
                .iter()
                .any(|(id, e)| id == extension && !e.is_gone())
    }

    pub(crate) fn module_supervisor(&self) -> Option<ide_process::Supervisor> {
        Some(self.modules.supervisor.clone())
    }

    pub(crate) fn module_code(&self, extension: &str) -> Option<ExtensionCode> {
        let manifest = self.extensions.get(extension)?.manifest.as_ref()?;
        if manifest.code.is_none() || self.modules.program.is_none() {
            return None;
        }
        let Some((status, record)) = self.extension_module_status(extension) else {
            return Some(ExtensionCode::default());
        };
        let from = record.len().saturating_sub(MAX_CODE_LINES);
        Some(ExtensionCode {
            running: status.process.is_some(),
            starts: status.starts,
            calls: status.calls,
            stays_off: status.off,
            record: record[from..]
                .iter()
                .map(|l| (l.from_sorite, l.text.clone()))
                .collect(),
        })
    }

    /// A command of `extension` that calls its code. It is told the place
    /// of the active file where it may know the folder's structure, and
    /// never the text: that it has to ask for.
    pub(crate) fn call_module_command(
        &mut self,
        extension: &str,
        name: &str,
        active: Option<DocumentId>,
    ) -> Result<(), String> {
        let structure = AccessClass::Query(Sensitivity::Structure);
        let install = self.extensions.install_of(extension);
        let may = install.is_some_and(|i| self.extensions.permits(i, structure));
        let place = active
            .filter(|_| may)
            .and_then(|doc| self.document(doc))
            .filter(|d| !d.untitled && self.share_path(&d.path).is_ok())
            .and_then(|d| {
                let line = d.text.char_to_line(d.selection.head) + 1;
                Some(json!({"path": self.relative_display(&d.path)?, "line": line}))
            });
        let about = active.filter(|_| place.is_some());
        let input = place.unwrap_or(Value::Null);
        let call = self.call_extension(extension, name, input, about, &CancelToken::new())?;
        self.modules.shown.insert(call, extension.to_owned());
        Ok(())
    }

    /// The answer of a command, in the Output view. What the extension
    /// says stands below a line that says so.
    fn show_module_answer(&mut self, id: &str, result: Result<Answer, ModuleFailure>) {
        let name = self
            .extensions
            .get(id)
            .and_then(|r| r.manifest.as_ref())
            .map_or_else(|| id.to_owned(), |m| m.name.clone());
        let mut more = 0;
        let (notice, words) = match result {
            Ok(Answer::Nothing) => (
                crate::Notice::Info(format!("{name} is done; it had nothing to say")),
                Vec::new(),
            ),
            Ok(Answer::Text { text }) => (
                crate::Notice::Info(format!("{name} answered; see Output")),
                vec![plain(&text)],
            ),
            Ok(Answer::Items { items, cut }) => {
                more = items.len().saturating_sub(MAX_SHOWN);
                let words = items.iter().take(MAX_SHOWN).map(shown_item).collect();
                let count = items.len();
                let most = if cut { "more than " } else { "" };
                let s = if count == 1 { "" } else { "s" };
                (
                    crate::Notice::Info(format!(
                        "{name} answered with {most}{count} result{s}; see Output"
                    )),
                    words,
                )
            }
            Err(why) => (
                crate::Notice::Error(format!("{name}: {}", why.why)),
                why.words.iter().map(|w| plain(w)).collect(),
            ),
        };
        if !words.is_empty() {
            self.log_extension(id, &name, &words, more);
        }
        self.pending_events.push(crate::IdeEvent::Notice(notice));
    }

    fn module_answered(&mut self, call: ModuleCall, result: Result<Answer, ModuleFailure>) {
        if let Some(id) = self.modules.shown.remove(&call) {
            self.show_module_answer(&id, result);
            return;
        }
        let size = match &result {
            Ok(Answer::Text { text }) => text.len(),
            Err(why) => why.why.len() + why.words.as_ref().map_or(0, String::len),
            Ok(Answer::Items { items, .. }) => items
                .iter()
                .map(|i| size_of_val(i) + i.text.len() + i.path.as_ref().map_or(0, String::len))
                .sum(),
            Ok(Answer::Nothing) => 0,
        };
        let answers = &mut self.modules.answers;
        answers.insert(call, (size, result));
        let mut bytes: usize = answers.values().map(|(size, _)| size).sum();
        while answers.len() > MAX_ANSWERS || (bytes > MAX_ANSWER_BYTES && answers.len() > 1) {
            bytes -= answers.pop_first().map_or(0, |(_, (size, _))| size);
        }
        self.pending_events.push(crate::IdeEvent::Changed);
    }

    /// Once per turn of the owner: take what extensions said and answer
    /// what they asked.
    pub(crate) fn extension_modules_tick(&mut self, now: Instant) {
        self.modules.ending.retain(|(_, e)| !e.is_gone());
        if self.modules.running.is_empty() {
            return;
        }
        self.end_outdated_modules();
        let ids: Vec<String> = self.modules.running.keys().cloned().collect();
        for id in ids {
            // Taken out, so that the core can be asked meanwhile.
            let Some(mut running) = self.modules.running.remove(&id) else {
                continue;
            };
            self.answer_module(&mut running);
            // Bounded: there is one question at a time and few calls.
            while let Some(event) = running.extension.next_event() {
                match event {
                    Event::Done { ticket, result } => {
                        if let Some(call) = running.calls.remove(&ticket) {
                            let changed = call.about.is_some_and(|(doc, revision)| {
                                self.document(doc)
                                    .is_none_or(|d| d.revision().0 != revision)
                            });
                            let result = if changed {
                                Err("the document changed meanwhile".to_owned().into())
                            } else {
                                result.map_err(|failure| {
                                    self.note_module_failure(&id, &failure);
                                    ModuleFailure::from(failure)
                                })
                            };
                            self.module_answered(call.id, result);
                        }
                    }
                    Event::Asked(question) => self.ask_for_module(&mut running, question, now),
                }
            }
            self.answer_module(&mut running);
            self.modules.running.insert(id, running);
        }
    }

    /// In the extension's history, in Sorite's words only.
    fn note_module_failure(&mut self, id: &str, failure: &Failure) {
        if !matches!(failure, Failure::Cancelled | Failure::Busy) {
            self.extensions
                .note_error(id, &format!("its code: {failure}"));
            self.mark(crate::invalidations::Invalidation::Extensions);
        }
    }

    fn ask_for_module(&mut self, running: &mut Running, question: Question, now: Instant) {
        // The caller comes from the host's own records, never from what the
        // extension says.
        let cx = CallContext::new(
            Caller::Extension(running.install.clone()),
            question.cancel.clone(),
            Deadline::after(now, ASK_LIMIT),
        );
        let result = match capability(&question.ask) {
            Some((name, arguments)) => match self.call_capability(&cx, name, arguments) {
                Ok(ticket) => {
                    running.questions.push((question, ticket));
                    return;
                }
                Err(why) => Err(why.message),
            },
            None => match &question.ask {
                Ask::Propose { plan } => self.propose_for_module(&cx, plan, now),
                _ => Err("Sorite does not know this".to_owned()),
            },
        };
        question.answer(result);
    }

    /// Hand over what the core answered.
    fn answer_module(&mut self, running: &mut Running) {
        let mut open = Vec::new();
        for (question, ticket) in std::mem::take(&mut running.questions) {
            match self.poll_capability(ticket) {
                Some(result) => question.answer(result.map(|o| o.content).map_err(|e| e.message)),
                None if self.capability_call_pending(ticket) => open.push((question, ticket)),
                None => question.answer(Err("it was ended".into())),
            }
        }
        running.questions = open;
    }

    /// Changes for the person to review, in the same form as those of an
    /// agent. What a file is compared with is what this extension read.
    fn propose_for_module(
        &mut self,
        cx: &CallContext,
        plan: &Value,
        now: Instant,
    ) -> Result<String, String> {
        // The cheap questions first: this runs where the window is drawn.
        self.check(cx, crate::access::Request::new(AccessClass::Proposal))
            .map_err(|e| crate::access::reason(&e))?;
        self.capabilities
            .admit(cx.origin(), now)
            .map_err(|e| e.message)?;
        self.room_for_proposal(&cx.origin().record())
            .map_err(|e| crate::access::reason(&e))?;
        let plan = ide_ai::edit::parse_edit_plan(&plan.to_string()).map_err(|e| e.to_string())?;
        let root = self
            .workspace()
            .map(|w| w.root().to_path_buf())
            .ok_or("no folder is open")?;
        let read = self.capabilities.files_read(cx.origin(), &root);
        let mut proposal = self
            .proposal_from_plan("Extension proposal", "", &plan, &read)
            .map_err(|problems| problems.join("; "))?;
        proposal.source = crate::transaction::ProposalSource::Caller(cx.origin().record());
        self.hold_proposal(cx, proposal, now)
            .map_err(|refusal| crate::access::reason(&refusal.error))?;
        Ok("The changes wait for the person's review.".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn what_the_kernel_keeps_for_a_process_counts() {
        let own = std::process::id();
        assert!(kernel_kib(own) > 0);
        assert_eq!(kernel_kib(u32::MAX), 0);
        let used = usage(own);
        assert!(used.memory.is_some() && used.cpu.is_some());
    }

    #[test]
    fn untaken_answers_have_a_size() {
        let options = crate::IdeOptions::new(crate::config::ConfigPaths::at(
            tempfile::tempdir().unwrap().path().to_path_buf(),
        ));
        let mut ide = Ide::new(options);
        let long = || ide_extension_channel::Item {
            text: String::new(),
            path: Some("x".repeat(1024 * 1024)),
            line: None,
        };
        for n in 0..40 {
            let answer = Answer::Items {
                items: vec![long()],
                cut: false,
            };
            ide.module_answered(ModuleCall(n), Ok(answer));
        }
        assert_eq!(ide.modules.answers.len(), 15);
        assert!(ide.take_extension_answer(ModuleCall(39)).is_some());
        assert!(ide.take_extension_answer(ModuleCall(0)).is_none());
    }
}
