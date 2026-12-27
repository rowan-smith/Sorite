//! Semantic readiness of a language server (contracts 3.29, 3.30, 3.49), as distinct
//! from its process readiness ([`super::ServiceState::Running`]).
//!
//! A server that answers requests has not necessarily loaded and indexed
//! its whole project: rust-analyzer answers a rename while it is still
//! indexing, from the files it has read so far. Each provider declares how
//! its server says that it is busy ([`ServerReadiness`]); this module turns
//! those signals into one state per connection, with an epoch that changes
//! whenever the server becomes busy again. Refactoring plans are made only
//! from answers that were asked for and received in the same ready epoch.
//!
//! Nothing here waits or times out: the state follows the server's own
//! signals, and a server that gives none stays [`Readiness::Unverified`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use ide_language_api::ServerReadiness;
use serde_json::Value;

/// Work-done progress tokens tracked at most per connection; more are
/// ignored (a server announcing thousands is misbehaving).
const MAX_TOKENS: usize = 64;

/// Projects remembered at most per connection; further ones are not
/// waited for, as if the server named none.
const MAX_PROJECTS: usize = 256;

/// What the server's signals say now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    /// Its answers cover the loaded project.
    Ready,
    /// It says it is loading or indexing: what, in its own words.
    Loading(String),
    /// Nothing establishes it ([`ServerReadiness::Unknown`]), or the
    /// process is not running.
    Unverified(String),
}

impl Readiness {
    pub fn is_ready(&self) -> bool {
        matches!(self, Readiness::Ready)
    }
}

/// [`Readiness`] with the epoch it belongs to: the epoch grows every time
/// the server stops being ready, so an answer asked for in one ready
/// epoch and received in another may be incomplete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticReadiness {
    pub state: Readiness,
    pub epoch: u64,
}

/// The readiness of one connection (a new process starts a new tracker).
#[derive(Debug)]
pub(crate) struct Tracker {
    declared: ServerReadiness,
    server: String,
    /// Initialised, and loaded where [`ide_language_api::ServerStartup::ready`]
    /// says so.
    running: bool,
    /// Status: the last value said ready. Progress: one matching progress
    /// has ended (only needed with `first`).
    signalled: bool,
    /// Matching work-done progress running now: token to title.
    active: HashMap<String, String>,
    /// The last thing the server said it was doing.
    doing: Option<String>,
    /// Projects of files opened on this connection
    /// ([`ide_language_api::ProjectOf`]).
    projects: HashSet<PathBuf>,
    /// Those whose loading the server has not reported to its end, with
    /// whether a load was reported since the file opened.
    awaited: Vec<(PathBuf, bool)>,
    /// The most work the running progress named ("3/47" names 47).
    total: u64,
    epoch: u64,
}

impl Tracker {
    pub(crate) fn new(declared: &ServerReadiness, server: &str) -> Self {
        Self {
            declared: declared.clone(),
            server: server.to_owned(),
            running: false,
            signalled: false,
            active: HashMap::new(),
            doing: None,
            projects: HashSet::new(),
            awaited: Vec::new(),
            total: 0,
            epoch: 0,
        }
    }

    /// What the server's signals say now.
    pub(crate) fn readiness(&self) -> SemanticReadiness {
        SemanticReadiness {
            state: self.state(),
            epoch: self.epoch,
        }
    }

    fn state(&self) -> Readiness {
        let server = &self.server;
        if !self.running {
            return Readiness::Loading(format!("{server} is starting"));
        }
        let doing = || {
            self.doing
                .clone()
                .or_else(|| self.active.values().next().cloned())
        };
        match &self.declared {
            ServerReadiness::Unknown => Readiness::Unverified(format!(
                "Sorite cannot tell when {server} has finished loading the project"
            )),
            ServerReadiness::Running => Readiness::Ready,
            ServerReadiness::Status { .. } if !self.signalled => {
                Readiness::Loading(doing().map_or_else(
                    || format!("{server} is loading the project"),
                    |d| format!("{server} is loading the project ({d})"),
                ))
            }
            ServerReadiness::Status { .. } => Readiness::Ready,
            ServerReadiness::Message { .. } if !self.signalled => Readiness::Loading(format!(
                "{server} has not yet reported that it found the project's files"
            )),
            ServerReadiness::Message { .. } => Readiness::Ready,
            ServerReadiness::Progress { first, .. } => {
                if let Some(title) = self.active.values().next() {
                    Readiness::Loading(format!("{server} is busy: {title}"))
                } else if *first && !self.signalled {
                    Readiness::Loading(format!(
                        "{server} has not yet reported that it loaded the project"
                    ))
                } else if let Some((project, _)) = self.awaited.first() {
                    Readiness::Loading(format!(
                        "{server} has not yet reported that it loaded {}",
                        project.display()
                    ))
                } else {
                    Readiness::Ready
                }
            }
        }
    }

    /// Run `change` and start a new epoch if the server stopped being
    /// ready. Returns whether the state changed.
    fn update(&mut self, change: impl FnOnce(&mut Self)) -> bool {
        let before = self.state();
        change(self);
        let after = self.state();
        if before.is_ready() && !after.is_ready() {
            self.epoch += 1;
        }
        before != after
    }

    /// The process is initialised (and loaded, where the server says so).
    pub(crate) fn running(&mut self) -> bool {
        self.update(|t| t.running = true)
    }

    /// `file` was opened on the server. The first file of a further project
    /// makes the server load it, which it says only a moment later.
    /// Returns whether the state changed.
    pub(crate) fn opened(&mut self, file: &Path) -> bool {
        let ServerReadiness::Progress {
            project: Some(project_of),
            ..
        } = &self.declared
        else {
            return false;
        };
        let Some(project) = (project_of.0)(file) else {
            return false;
        };
        if self.projects.len() >= MAX_PROJECTS || !self.projects.insert(project.clone()) {
            return false;
        }
        self.update(|t| t.awaited.push((project, false)))
    }

    /// The server began a load, or took more work into the running one.
    fn load_reported(&mut self) {
        for (_, reported) in &mut self.awaited {
            *reported = true;
        }
    }

    /// The announcement to add to the client's `experimental`
    /// capabilities, if the server needs one to send its status.
    pub(crate) fn capability(declared: &ServerReadiness) -> Option<&str> {
        match declared {
            ServerReadiness::Status { capability, .. } => capability.as_deref(),
            _ => None,
        }
    }

    /// Whether `method` with `params` from the server is a readiness
    /// signal; it is applied. Returns `Some(changed)` when it was one.
    pub(crate) fn notification(&mut self, method: &str, params: &Value) -> Option<bool> {
        match &self.declared {
            ServerReadiness::Status {
                method: status,
                pointer,
                ready,
                busy,
                ..
            } if status == method => {
                let value = params.pointer(pointer)?;
                let is_ready = ready.contains(value);
                if !is_ready && !busy.contains(value) {
                    return Some(false);
                }
                let doing = params
                    .get("message")
                    .and_then(Value::as_str)
                    .filter(|m| !m.trim().is_empty())
                    .map(|m| m.chars().take(120).collect::<String>());
                Some(self.update(|t| {
                    t.signalled = is_ready;
                    t.doing = if is_ready { None } else { doing };
                }))
            }
            ServerReadiness::Message {
                method: wanted,
                pointer,
                patterns,
            } if wanted == method => {
                let text = params.pointer(pointer).and_then(Value::as_str)?;
                if self.signalled || !patterns.iter().any(|p| glob(p, text)) {
                    return Some(false);
                }
                Some(self.update(|t| t.signalled = true))
            }
            ServerReadiness::Progress { titles, .. } if method == "$/progress" => {
                let token = match params.get("token")? {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                let value = params.get("value")?;
                match value.get("kind").and_then(Value::as_str)? {
                    "begin" => {
                        let title = value.get("title").and_then(Value::as_str)?;
                        if !titles.iter().any(|t| title.starts_with(t.as_str())) {
                            return Some(false);
                        }
                        if self.active.len() >= MAX_TOKENS && !self.active.contains_key(&token) {
                            return Some(false);
                        }
                        let title: String = title.chars().take(120).collect();
                        Some(self.update(|t| {
                            t.active.insert(token, title);
                            t.total = work_total(value).unwrap_or(0);
                            t.load_reported();
                        }))
                    }
                    "report" if self.active.contains_key(&token) => {
                        // A project found while another one loads joins the
                        // running progress.
                        if let Some(total) = work_total(value).filter(|n| *n > self.total) {
                            self.total = total;
                            self.load_reported();
                        }
                        Some(false)
                    }
                    "end" if self.active.contains_key(&token) => Some(self.update(|t| {
                        t.active.remove(&token);
                        t.signalled = true;
                        if t.active.is_empty() {
                            t.awaited.retain(|(_, reported)| !reported);
                        }
                    })),
                    _ => Some(false),
                }
            }
            _ => None,
        }
    }
}

/// The amount of work a progress message names: 47 in "3/47".
fn work_total(value: &Value) -> Option<u64> {
    let message = value.get("message")?.as_str()?;
    let (_, total) = message.split_once('/')?;
    let digits = total.trim().split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok()
}

/// Whether `text` matches `pattern`, where `*` stands for any text.
fn glob(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    for (i, part) in parts.iter().enumerate() {
        if i + 1 == parts.len() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status() -> ServerReadiness {
        ServerReadiness::Status {
            method: "experimental/serverStatus".into(),
            pointer: "/quiescent".into(),
            ready: vec![json!(true)],
            busy: vec![json!(false)],
            capability: Some("serverStatusNotification".into()),
        }
    }

    #[test]
    fn a_status_server_is_ready_only_after_it_says_so_and_each_busy_spell_is_a_new_epoch() {
        let mut t = Tracker::new(&status(), "rust-analyzer");
        assert!(matches!(t.readiness().state, Readiness::Loading(_)));
        t.running();
        // Running is not ready: the server has not said it is quiescent.
        assert!(matches!(t.readiness().state, Readiness::Loading(_)));
        let busy = json!({ "health": "ok", "quiescent": false, "message": "Indexing" });
        assert_eq!(
            t.notification("experimental/serverStatus", &busy),
            Some(true)
        );
        let Readiness::Loading(what) = t.readiness().state else {
            panic!("loading")
        };
        assert!(what.contains("Indexing"), "{what}");
        let quiet = json!({ "health": "ok", "quiescent": true });
        assert_eq!(
            t.notification("experimental/serverStatus", &quiet),
            Some(true)
        );
        let first = t.readiness();
        assert_eq!(first.state, Readiness::Ready);
        t.notification("experimental/serverStatus", &busy);
        t.notification("experimental/serverStatus", &quiet);
        let second = t.readiness();
        assert_eq!(second.state, Readiness::Ready);
        assert_ne!(first.epoch, second.epoch, "a busy spell starts a new epoch");
        // Other notifications and values are not signals.
        assert_eq!(t.notification("window/logMessage", &busy), None);
        assert_eq!(
            t.notification("experimental/serverStatus", &json!({ "quiescent": "?" })),
            Some(false)
        );
        assert_eq!(t.readiness(), second);
    }

    #[test]
    fn a_progress_server_with_first_waits_for_its_load_to_end_and_ignores_other_work() {
        let declared = ServerReadiness::Progress {
            titles: vec!["Loading workspace".into()],
            first: true,
            project: None,
        };
        let mut t = Tracker::new(&declared, "csharp-ls");
        t.running();
        assert!(!t.readiness().state.is_ready(), "no load reported yet");
        let begin = |token: &str, title: &str| json!({ "token": token, "value": { "kind": "begin", "title": title } });
        let end = |token: &str| json!({ "token": token, "value": { "kind": "end" } });
        // Unrelated work is not loading.
        t.notification("$/progress", &begin("x", "Building"));
        t.notification("$/progress", &end("x"));
        assert!(!t.readiness().state.is_ready());
        t.notification(
            "$/progress",
            &begin("a", "Loading workspace folder \"w\".."),
        );
        let Readiness::Loading(what) = t.readiness().state else {
            panic!("loading")
        };
        assert!(what.contains("Loading workspace folder"), "{what}");
        t.notification("$/progress", &end("a"));
        let ready = t.readiness();
        assert!(ready.state.is_ready());
        t.notification("$/progress", &begin("b", "Loading workspace again"));
        t.notification("$/progress", &end("b"));
        assert!(t.readiness().epoch > ready.epoch);
    }

    #[test]
    fn a_progress_server_without_first_is_ready_unless_busy_and_unknown_is_never_ready() {
        let declared = ServerReadiness::Progress {
            titles: vec!["indexing".into()],
            first: false,
            project: None,
        };
        let mut t = Tracker::new(&declared, "clangd");
        t.running();
        assert!(t.readiness().state.is_ready());
        let mut u = Tracker::new(&ServerReadiness::Unknown, "custom");
        u.running();
        assert!(matches!(u.readiness().state, Readiness::Unverified(_)));
        let mut r = Tracker::new(&ServerReadiness::Running, "pyright");
        assert!(!r.readiness().state.is_ready(), "not before it runs");
        r.running();
        assert!(r.readiness().state.is_ready());
    }

    #[test]
    fn a_message_server_is_ready_once_its_message_matches_and_stays_so() {
        let declared = ServerReadiness::Message {
            method: "window/logMessage".into(),
            pointer: "/message".into(),
            patterns: vec![
                "Found * source file*".into(),
                "No source files found*".into(),
            ],
        };
        let mut t = Tracker::new(&declared, "pyright");
        t.running();
        let Readiness::Loading(why) = t.readiness().state else {
            panic!("loading until the message")
        };
        assert!(why.contains("found the project's files"), "{why}");
        let log = |m: &str| json!({ "type": 3, "message": m });
        assert_eq!(
            t.notification("window/logMessage", &log("Assuming Python version 3.13")),
            Some(false)
        );
        assert_eq!(
            t.notification("window/showMessage", &log("Found 2 source files")),
            None
        );
        assert!(!t.readiness().state.is_ready());
        assert_eq!(
            t.notification("window/logMessage", &log("Found 1 source file")),
            Some(true)
        );
        assert!(t.readiness().state.is_ready());
        assert_eq!(
            t.notification("window/logMessage", &log("Found 602 source files")),
            Some(false)
        );
        let mut empty = Tracker::new(&declared, "pyright");
        empty.running();
        empty.notification("window/logMessage", &log("No source files found."));
        assert!(empty.readiness().state.is_ready());
    }

    #[test]
    fn glob_matches_stars_anywhere() {
        assert!(glob("Found * source file*", "Found 602 source files"));
        assert!(glob("Found * source file*", "Found 1 source file"));
        assert!(!glob("Found * source file*", "Found nothing"));
        assert!(!glob("Found * source file*", "We Found 2 source files"));
        assert!(glob("exact", "exact"));
        assert!(!glob("exact", "exactly"));
        assert!(glob("a*", "a"));
    }

    /// What defines the project of a file in these tests: its folder.
    fn folder(file: &Path) -> Option<PathBuf> {
        file.parent()
            .filter(|p| !p.ends_with("loose"))
            .map(Path::to_path_buf)
    }

    fn clangd() -> Tracker {
        let mut t = Tracker::new(
            &ServerReadiness::Progress {
                titles: vec!["indexing".into()],
                first: true,
                project: Some(ide_language_api::ProjectOf(folder)),
            },
            "clangd",
        );
        t.running();
        t
    }

    fn signal(t: &mut Tracker, value: Value) {
        t.notification("$/progress", &json!({ "token": "index", "value": value }));
    }

    #[test]
    fn a_further_project_is_awaited_until_a_load_after_its_first_file_ends() {
        let mut t = clangd();
        t.opened(Path::new("/w/one/a.cpp"));
        signal(&mut t, json!({ "kind": "begin", "title": "indexing" }));
        signal(&mut t, json!({ "kind": "end" }));
        let one = t.readiness();
        assert!(one.state.is_ready());
        // Another file of it, and a file of no project, change nothing.
        assert!(!t.opened(Path::new("/w/one/b.cpp")));
        assert!(!t.opened(Path::new("/w/loose/c.cpp")));
        assert_eq!(t.readiness(), one);
        // The first file of another project: not ready before the server
        // said anything, and answers asked for earlier no longer count.
        assert!(t.opened(Path::new("/w/two/a.cpp")));
        let Readiness::Loading(why) = t.readiness().state else {
            panic!("loading")
        };
        assert!(why.contains("two"), "{why}");
        signal(&mut t, json!({ "kind": "begin", "title": "indexing" }));
        assert!(!t.readiness().state.is_ready());
        signal(&mut t, json!({ "kind": "end" }));
        assert!(t.readiness().state.is_ready());
        assert!(t.readiness().epoch > one.epoch);
    }

    #[test]
    fn a_load_that_was_running_already_covers_a_further_project_only_when_it_grew() {
        for grew in [false, true] {
            let mut t = clangd();
            t.opened(Path::new("/w/one/a.cpp"));
            signal(&mut t, json!({ "kind": "begin", "title": "indexing" }));
            signal(&mut t, json!({ "kind": "report", "message": "0/47" }));
            t.opened(Path::new("/w/two/a.cpp"));
            let more = if grew { "3/93" } else { "3/47" };
            signal(&mut t, json!({ "kind": "report", "message": more }));
            signal(&mut t, json!({ "kind": "end" }));
            assert_eq!(t.readiness().state.is_ready(), grew, "{grew}");
            // Its own load follows.
            signal(&mut t, json!({ "kind": "begin", "title": "indexing" }));
            signal(&mut t, json!({ "kind": "end" }));
            assert!(t.readiness().state.is_ready());
        }
    }
}
