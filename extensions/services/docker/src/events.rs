//! What an engine says about changes: one `docker events` for each
//! connection somebody looks at.

use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ide_contracts::services::{ChangeSink, ConnectionContext, ExecOutput, ExecRequest, LineSink};
use ide_contracts::{CallContext, ContractError, ProgramCall, ServiceChange};
use serde::Deserialize;

use crate::tree::{Group, Reading, rows_of_container};

/// Only what decides what to read again. The action of a command run in a
/// container holds the whole command; it is dropped at once.
const FORMAT: &str = concat!(
    r#"{"type":{{json .Type}},"action":{{json .Action}},"id":{{json .Actor.ID}},"#,
    r#""project":{{json (index .Actor.Attributes "com.docker.compose.project")}},"#,
    r#""service":{{json (index .Actor.Attributes "com.docker.compose.service")}}}"#,
);
/// Tried again after these times when the engine stops answering: 15 s in
/// all, enough for a restart. After that the person is told.
const WAITS: [Duration; 5] = [
    Duration::from_millis(500),
    Duration::from_millis(1000),
    Duration::from_millis(2000),
    Duration::from_millis(4000),
    Duration::from_millis(7500),
];
/// An engine that answered for this long starts at the first wait again.
const STEADY: Duration = Duration::from_secs(60);
/// How far back to look when it starts, so that nothing is missed between
/// reading a list and following. What is told twice does no harm.
const BEFORE: u64 = 2;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Event {
    r#type: String,
    action: String,
    id: String,
    project: Option<String>,
    service: Option<String>,
}

/// What to read again after one line.
fn changes(line: &str) -> Vec<ServiceChange> {
    let below = |group: Group| ServiceChange::Subtree {
        root: Some(group.node_id()),
    };
    if !line.starts_with('{') {
        // Its error output: why it ends, which the caller finds out.
        return Vec::new();
    }
    let Ok(event) = serde_json::from_str::<Event>(line) else {
        // Something changed, and nobody can say what.
        return vec![ServiceChange::All];
    };
    // `health_status: healthy`, `exec_start: <the command>`
    let action = event.action.split(':').next().unwrap_or_default();
    match event.r#type.as_str() {
        "container" => {
            let project = event.project.unwrap_or_default();
            match action {
                "create" | "destroy" | "rename" | "prune" => {
                    let mut out = vec![
                        below(Group::Containers),
                        // Whether something uses them changes too.
                        below(Group::Images),
                        below(Group::Volumes),
                        below(Group::Networks),
                    ];
                    if !project.is_empty() || action == "prune" {
                        out.push(below(Group::Projects));
                    }
                    out
                }
                "start" | "die" | "stop" | "restart" | "pause" | "unpause" | "oom" | "update"
                | "health_status" => {
                    let service = event.service.unwrap_or_default();
                    vec![ServiceChange::Nodes {
                        ids: rows_of_container(&event.id, &project, &service),
                    }]
                }
                _ => Vec::new(),
            }
        }
        "image" if !matches!(action, "push" | "save") => vec![below(Group::Images)],
        "volume" if matches!(action, "create" | "destroy" | "prune") => {
            vec![below(Group::Volumes)]
        }
        "network" => vec![below(Group::Networks)],
        _ => Vec::new(),
    }
}

fn since() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
        .saturating_sub(BEFORE)
}

/// Report changes until cancelled, or until the engine has not answered
/// for a while. `answers` says whether it does.
pub fn watch(
    cx: &CallContext,
    to: &ConnectionContext,
    sink: &ChangeSink,
    reading: &Arc<Reading>,
    answers: impl Fn() -> Result<(), ContractError>,
) -> Result<(), ContractError> {
    let (ended, cancelled) = channel();
    cx.cancel().on_cancel(move || {
        let _ = ended.send(());
    });
    let mut from = since();
    let mut tries = 0;
    loop {
        let (reports, lists, connection) = (sink.clone(), Arc::clone(reading), to.connection);
        // A line is read here and never kept.
        let lines = LineSink::new(
            Arc::new(|| {}),
            Box::new(move |line| {
                let changes = changes(line.trim());
                if !changes.is_empty() {
                    // Before it is told, so that nobody reads the old list
                    // because of it.
                    lists.changed(connection);
                }
                for change in changes {
                    reports.report(change);
                }
                None
            }),
        );
        let started = Instant::now();
        let args = [
            "--format".to_owned(),
            FORMAT.to_owned(),
            format!("--since={from}"),
        ]
        .into_iter()
        .chain(["container", "image", "volume", "network"].map(|t| format!("--filter=type={t}")));
        to.program.run(ExecRequest {
            output: ExecOutput::Lines(lines),
            ..ExecRequest::new(ProgramCall::new("events", args))
        })?;
        if started.elapsed() >= STEADY {
            tries = 0;
        }
        loop {
            let Some(wait) = WAITS.get(tries) else {
                return Err(ContractError::Unavailable {
                    reason: "the engine stopped answering".into(),
                });
            };
            tries += 1;
            match cancelled.recv_timeout(*wait) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => return Err(ContractError::Cancelled),
            }
            from = since();
            match answers() {
                Ok(()) => break,
                Err(ContractError::Cancelled) => return Err(ContractError::Cancelled),
                Err(_) => {}
            }
        }
        // What happened meanwhile was not told to anybody.
        reading.changed(to.connection);
        sink.report(ServiceChange::All);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(kind: &str, action: &str, project: &str) -> String {
        let event = format!(
            r#"{{"type":"{kind}","action":"{action}","id":"ab12","project":"{project}","service":""}}"#
        );
        format!("{:?}", changes(&event))
    }

    #[test]
    fn only_what_an_event_touches_is_read_again() {
        let started = told("container", "start", "shop");
        assert!(started.contains("c:ab12") && started.contains("p:shop"));
        assert!(!started.contains("Subtree"), "{started}");
        assert!(told("container", "health_status: healthy", "").contains("c:ab12"));
        let made = told("container", "create", "");
        assert!(made.contains("containers") && !made.contains("projects"));
        assert!(told("container", "destroy", "shop").contains("projects"));
        // A check of its health runs a command every few seconds.
        for quiet in ["exec_create: sh -c x", "exec_die", "attach", "top", "kill"] {
            assert_eq!(told("container", quiet, "shop"), "[]", "{quiet}");
        }
        assert!(told("image", "untag", "").contains("images"));
        assert!(told("volume", "destroy", "").contains("volumes"));
        assert_eq!(told("volume", "mount", ""), "[]");
        assert!(told("network", "disconnect", "").contains("networks"));
        assert_eq!(told("plugin", "enable", ""), "[]");
        assert_eq!(changes("{\"type\": 1"), [ServiceChange::All]);
        assert_eq!(changes("Cannot connect to the engine"), []);
        // An engine without a label answers null.
        let none = r#"{"type":"container","action":"die","id":"ab12","project":null}"#;
        assert_eq!(changes(none).len(), 1);
    }
}
