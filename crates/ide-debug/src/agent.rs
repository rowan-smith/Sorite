//! The closed allow-list of protocol requests a debug session sends while
//! an agent session answers for it (ADR 0077, specification section 5).
//!
//! Runtime memory modification, expression and function evaluation,
//! memory reads, attach, instruction stepping, data breakpoints, exception
//! filter changes, `goto`, `restartFrame` and custom requests are not
//! representable on the agent path: [`agent_may_send`] refuses every
//! request not listed here, in [`crate::session::Session`]'s one sending
//! function. A test enumerates every request the session can emit and
//! requires each to be classified in [`AGENT_REQUESTS`] or
//! [`PERSON_ONLY_REQUESTS`].

use serde_json::Value;

/// Requests an agent-held session may send: the launch sequence (the
/// configuration the person approved, with the person's exception
/// filters), breakpoints (the session's computed set), execution control,
/// bounded reads and read-only disassembly, and ending the session.
pub const AGENT_REQUESTS: &[&str] = &[
    "initialize",
    "launch",
    "configurationDone",
    "setBreakpoints",
    "setFunctionBreakpoints",
    "setExceptionBreakpoints",
    "threads",
    "stackTrace",
    "scopes",
    "variables",
    "loadedSources",
    "source",
    "continue",
    "next",
    "stepIn",
    "stepOut",
    "pause",
    "disassemble",
    "disconnect",
    "terminate",
];

/// Requests the session can send that are never sent for an agent, each
/// with the reason.
pub const PERSON_ONLY_REQUESTS: &[(&str, &str)] = &[
    ("attach", "agents never attach to a running process"),
    (
        "evaluate",
        "expression evaluation runs code in the program (watches, hover, console)",
    ),
    (
        "exceptionInfo",
        "adapters may run code to describe an exception",
    ),
    ("readMemory", "raw memory may hold secrets"),
    ("dataBreakpointInfo", "data breakpoints are the person's"),
    ("setDataBreakpoints", "data breakpoints are the person's"),
];

/// Step arguments that are never sent for an agent.
const REFUSED_STEP_ARGUMENTS: &[&str] = &["granularity", "targetId"];

/// Whether an agent-held session may send `command` with `arguments`.
pub fn agent_may_send(command: &str, arguments: &Value) -> Result<(), String> {
    if !AGENT_REQUESTS.contains(&command) {
        let why = PERSON_ONLY_REQUESTS
            .iter()
            .find(|(c, _)| *c == command)
            .map_or("it is not on the agent allow-list", |(_, why)| why);
        return Err(format!("`{command}` is never sent for an agent: {why}"));
    }
    if matches!(command, "next" | "stepIn" | "stepOut")
        && let Some(argument) = REFUSED_STEP_ARGUMENTS
            .iter()
            .find(|a| arguments.get(**a).is_some())
    {
        return Err(format!(
            "`{command}` with `{argument}` is never sent for an agent (no instruction stepping)"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Every request literal the session sends, read from its source.
    fn emitted() -> std::collections::BTreeSet<String> {
        let source = include_str!("session.rs");
        let mut out = std::collections::BTreeSet::new();
        for (i, _) in source.match_indices(".send(") {
            let rest = source[i + ".send(".len()..].trim_start();
            if let Some(literal) = rest.strip_prefix('"') {
                out.insert(literal[..literal.find('"').unwrap()].to_owned());
            }
        }
        // Built by name: `resume_with` and `Resume::command`, the launch
        // request and instruction steps.
        for name in ["continue", "next", "stepIn", "stepOut", "launch", "attach"] {
            assert!(source.contains(&format!("\"{name}\"")), "{name}");
            out.insert(name.to_owned());
        }
        out
    }

    #[test]
    fn every_request_the_session_sends_is_classified() {
        let all = emitted();
        assert!(all.len() > 15, "{all:?}");
        for command in &all {
            let allowed = AGENT_REQUESTS.contains(&command.as_str());
            let refused = PERSON_ONLY_REQUESTS.iter().any(|(c, _)| c == command);
            assert!(
                allowed ^ refused,
                "`{command}` must be in exactly one of the agent lists"
            );
        }
        // No request is listed that the session never sends.
        for command in AGENT_REQUESTS
            .iter()
            .chain(PERSON_ONLY_REQUESTS.iter().map(|(c, _)| c))
        {
            assert!(all.contains(*command), "`{command}` is not sent");
        }
    }

    #[test]
    fn prohibited_requests_are_not_representable() {
        for command in [
            "evaluate",
            "setVariable",
            "setExpression",
            "writeMemory",
            "readMemory",
            "goto",
            "restartFrame",
            "stepBack",
            "reverseContinue",
            "setInstructionBreakpoints",
            "completions",
            "attach",
            "custom/anything",
        ] {
            assert!(agent_may_send(command, &json!({})).is_err(), "{command}");
        }
        assert!(agent_may_send("next", &json!({"threadId": 1})).is_ok());
        assert!(
            agent_may_send(
                "next",
                &json!({"threadId": 1, "granularity": "instruction"})
            )
            .is_err()
        );
        assert!(agent_may_send("stepIn", &json!({"threadId": 1, "targetId": 3})).is_err());
    }
}
