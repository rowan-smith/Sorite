//! What a person can do with containers. Each action is one command for
//! all of them; what it achieved is read from the engine afterwards, not
//! guessed from how the command ended.

use ide_contracts::services::{ConnectionContext, ExecRequest, OperationSink};
use ide_contracts::{
    ActionNeeds, CallContext, ContractError, NodeId, OperationEnd, ProgramCall, ServiceClass,
    TerminalPlan,
};

use crate::tree::{Now, Target, now};
use crate::{compose, inspect, reach};

/// An action of the manifest: its command, the options before the ids, and
/// what is true of each container when it worked.
struct Action {
    command: &'static str,
    options: &'static [&'static str],
    done: &'static str,
    worked: fn(Option<&Now>) -> bool,
}

/// Running, or ended by itself since: a container that has work to do and
/// has done it was started all the same.
fn started(now: Option<&Now>) -> bool {
    // One made to be removed when it ends may be gone already.
    now.is_none_or(|n| {
        matches!(
            n.state.as_str(),
            "running" | "restarting" | "exited" | "removing"
        )
    })
}

fn stopped(now: Option<&Now>) -> bool {
    now.is_none_or(|n| matches!(n.state.as_str(), "exited" | "created" | "dead" | "removing"))
}

impl Action {
    fn of(id: &str) -> Option<Self> {
        let is = |command, done, worked| Self {
            command,
            options: &[],
            done,
            worked,
        };
        Some(match id {
            "start" => is("start", "Started", started),
            "stop" => is("stop", "Stopped", stopped),
            "restart" => is("restart", "Restarted", started),
            "pause" => is("pause", "Paused", |n| {
                n.is_some_and(|n| n.state == "paused")
            }),
            "resume" => is("resume", "Resumed", |n| {
                n.is_none_or(|n| n.state != "paused")
            }),
            "kill" => is("kill", "Ended", stopped),
            "remove" => is("remove", "Removed", |n| n.is_none()),
            "remove-running" => Self {
                options: &["--force"],
                ..is("remove", "Removed", |n| n.is_none())
            },
            _ => return None,
        })
    }

    /// The same for a whole project, in the order its services need.
    fn in_compose(&self) -> Option<&'static str> {
        match self.command {
            "start" => Some("compose-start"),
            "stop" => Some("compose-stop"),
            "restart" => Some("compose-restart"),
            _ => None,
        }
    }

    fn starts(&self) -> bool {
        matches!(self.command, "start" | "restart")
    }
}

/// What an action is about.
struct Which<'a> {
    ids: Vec<String>,
    /// A Compose project and one of its services, whose containers these
    /// are.
    project: Option<(&'a str, Option<&'a str>)>,
}

impl<'a> Which<'a> {
    fn of(to: &ConnectionContext, nodes: &'a [NodeId]) -> Result<Self, ContractError> {
        if let [one] = nodes
            && let Some(project) = compose_target(one)
        {
            return Ok(Self {
                ids: compose::ids(to, project.0, project.1)?,
                project: Some(project),
            });
        }
        let mut ids = Vec::new();
        for node in nodes {
            match (Target::of(node), compose_target(node)) {
                (Some(Target::Container(id)), _) => ids.push(id.to_owned()),
                // Several at once: their containers, like any others.
                (_, Some((project, service))) => ids.extend(compose::ids(to, project, service)?),
                _ => return Err(ContractError::Unsupported),
            }
        }
        // A container has a second row below its project.
        ids.sort_unstable();
        ids.dedup();
        Ok(Self { ids, project: None })
    }

    fn ids(&self) -> Vec<&str> {
        self.ids.iter().map(String::as_str).collect()
    }
}

/// A Compose project, or one of its services.
pub fn compose_target(node: &NodeId) -> Option<(&str, Option<&str>)> {
    match Target::of(node)? {
        Target::Project(project) => Some((project, None)),
        Target::Service(project, service) => Some((project, Some(service))),
        _ => None,
    }
}

/// Starting a container that reaches outside itself runs a program with
/// those rights, so that is told and needs more than starting does.
pub fn needs(
    to: &ConnectionContext,
    action: &str,
    nodes: &[NodeId],
) -> Result<ActionNeeds, ContractError> {
    if !Action::of(action).is_some_and(|a| a.starts()) {
        return Err(ContractError::Unsupported);
    }
    let which = Which::of(to, nodes)?;
    let ids = which.ids();
    let found = inspect::read(to, &ids)?;
    if found.len() != ids.len() {
        return Err(crate::gone());
    }
    let mut able: Vec<(String, String)> = found
        .iter()
        .map(|c| (c.name().to_owned(), c.reach().join(", ")))
        .filter(|(_, reach)| !reach.is_empty())
        .collect();
    able.sort_unstable();
    let Some(why) = reach::told(&able) else {
        return Ok(ActionNeeds::default());
    };
    Ok(ActionNeeds {
        classes: vec![ServiceClass::Execute],
        elevated: Some(why),
        ..ActionNeeds::default()
    })
}

pub fn invoke(
    cx: &CallContext,
    to: &ConnectionContext,
    action: &str,
    nodes: &[NodeId],
    progress: &OperationSink,
) -> Result<OperationEnd, ContractError> {
    let action = Action::of(action).ok_or(ContractError::Unsupported)?;
    let which = Which::of(to, nodes)?;
    let ids = which.ids();
    if cx.cancel().is_cancelled() {
        return Ok(OperationEnd::CancelledLocally);
    }
    progress.progress(None, "Waiting for the engine");
    let ran = match (which.project, action.in_compose()) {
        (Some((project, service)), Some(command)) => {
            compose::run_there(to, command, project, service)
        }
        (Some(_), None) => return Err(ContractError::Unsupported),
        (None, _) => {
            let args = action.options.iter().chain(&ids).copied();
            to.program
                .run(ExecRequest::new(ProgramCall::new(action.command, args)))
        }
    };
    let end = match ran {
        Ok(end) => end,
        // The engine goes on with what it was asked, whoever still listens.
        Err(ContractError::Cancelled) => {
            return Ok(uncertain("the engine had been asked already"));
        }
        Err(other) => return Err(other),
    };
    let words = end.errors.join(" ");
    let Ok(mut all) = now(to, &ids) else {
        return Ok(uncertain(&format!(
            "the engine did not answer afterwards. {words}"
        )));
    };
    // After a complaint, one that is not running may never have started.
    let clean = end.code == Some(0) || !action.starts();
    let worked = |all: &[Now], id: &str| {
        let now = all.iter().find(|n| n.id == id);
        (action.worked)(now) && (clean || now.is_some_and(|n| n.state != "exited"))
    };
    let behind: Vec<&str> = ids.iter().copied().filter(|id| !worked(&all, id)).collect();
    // The engine's list follows a few milliseconds after the end of a
    // command; what it says of one container does not wait for the list.
    if !behind.is_empty()
        && let Ok(seen) = inspect::now(to, &behind)
    {
        all.retain(|n| !behind.contains(&n.id.as_str()));
        all.extend(seen);
    }
    let worked = ids.iter().filter(|id| worked(&all, id)).count();
    if worked == ids.len() && end.code == Some(0) {
        return Ok(OperationEnd::Completed {
            message: told(&action, &ids, &all),
        });
    }
    // `start` of one that runs already is no error to the engine; anything
    // it complains about is.
    let words = if words.trim().is_empty() {
        "nothing, but it is not done".to_owned()
    } else {
        words
    };
    let reason = match (ids.len(), worked) {
        (1, 0) => format!("Docker said: {words}"),
        (1, _) => format!("Docker reported a problem: {words}"),
        (n, w) => format!("{} {w} of {n}. Docker said: {words}", action.done),
    };
    Err(ContractError::Failed { reason })
}

fn uncertain(why: &str) -> OperationEnd {
    OperationEnd::Uncertain {
        reason: why.trim_end().to_owned(),
    }
}

/// What happened, with what a person may not expect.
fn told(action: &Action, ids: &[&str], all: &[Now]) -> String {
    let ended: Vec<&str> = all
        .iter()
        .filter(|n| n.state == "exited")
        .map(|n| n.code.as_str())
        .collect();
    let by_force = ended.iter().filter(|c| **c == "137").count();
    let done = action.done;
    match action.command {
        "start" | "restart" if !ended.is_empty() => {
            if let ([_], [code]) = (ids, ended.as_slice()) {
                format!("{done}, and ended at once with exit code {code}")
            } else {
                format!("{done} {}. {} ended at once", ids.len(), ended.len())
            }
        }
        // 128 and the number of the signal nobody can ignore.
        "stop" if by_force > 0 => {
            if ids.len() == 1 {
                format!("{done} by force: it did not end in the time it had")
            } else {
                format!("{done} {}, {by_force} of them by force", ids.len())
            }
        }
        _ if ids.len() == 1 => done.to_owned(),
        _ => format!("{done} {}", ids.len()),
    }
}

/// Shells to look for, the most comfortable first. The last two are what a
/// Windows container has.
const SHELLS: [&str; 6] = [
    "bash",
    "sh",
    "ash",
    "/busybox/sh",
    "powershell.exe",
    "cmd.exe",
];

/// A terminal with the first shell the container has. Each is started once
/// without input, where it ends at once.
pub fn terminal(
    cx: &CallContext,
    to: &ConnectionContext,
    action: &str,
    node: &NodeId,
) -> Result<TerminalPlan, ContractError> {
    let (Some(Target::Container(id)), "terminal") = (Target::of(node), action) else {
        return Err(ContractError::Unsupported);
    };
    for shell in SHELLS {
        if cx.cancel().is_cancelled() {
            return Err(ContractError::Cancelled);
        }
        let end = to
            .program
            .run(ExecRequest::new(ProgramCall::new("exec", [id, shell])))?;
        match end.code {
            Some(0) => {
                return Ok(TerminalPlan {
                    call: ProgramCall::new(
                        "exec",
                        [
                            "--interactive",
                            "--tty",
                            "--env",
                            "TERM=xterm-256color",
                            id,
                            shell,
                        ],
                    ),
                });
            }
            // Not there, or not a program.
            Some(126 | 127) => {}
            _ => {
                return Err(inspect::said(
                    "Docker could not start a shell in it",
                    &end.errors,
                ));
            }
        }
    }
    Err(ContractError::Unavailable {
        reason: "it has no shell that Sorite knows (bash, sh, ash or the one of BusyBox)".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(state: &str, code: &str) -> Now {
        Now {
            id: "ab".into(),
            state: state.into(),
            code: code.into(),
        }
    }

    #[test]
    fn what_happened_is_told_as_it_was() {
        let tell =
            |action: &str, ids: &[&str], all: &[Now]| told(&Action::of(action).unwrap(), ids, all);
        assert_eq!(tell("start", &["ab"], &[at("running", "")]), "Started");
        assert_eq!(
            tell("start", &["ab"], &[at("exited", "3")]),
            "Started, and ended at once with exit code 3"
        );
        assert_eq!(
            tell(
                "restart",
                &["ab", "cd"],
                &[at("exited", "0"), at("running", "")]
            ),
            "Restarted 2. 1 ended at once"
        );
        assert_eq!(tell("stop", &["ab"], &[at("exited", "0")]), "Stopped");
        assert!(tell("stop", &["ab"], &[at("exited", "137")]).contains("by force"));
        assert_eq!(tell("kill", &["ab"], &[at("exited", "137")]), "Ended");
        assert_eq!(tell("remove", &["ab", "cd"], &[]), "Removed 2");
    }

    #[test]
    fn an_action_worked_only_when_the_engine_shows_it() {
        for (action, state, worked) in [
            ("start", "running", true),
            ("start", "exited", true),
            ("start", "created", false),
            ("start", "dead", false),
            ("stop", "exited", true),
            ("stop", "running", false),
            ("stop", "paused", false),
            ("kill", "running", false),
            ("pause", "paused", true),
            ("pause", "running", false),
            ("resume", "running", true),
            ("resume", "paused", false),
            ("remove", "exited", false),
            ("remove-running", "removing", false),
        ] {
            let action_of = Action::of(action).unwrap();
            assert_eq!(
                (action_of.worked)(Some(&at(state, ""))),
                worked,
                "{action} {state}"
            );
        }
        assert!((Action::of("remove").unwrap().worked)(None));
        assert!(!(Action::of("pause").unwrap().worked)(None));
        assert!(Action::of("prune").is_none());
    }
}
