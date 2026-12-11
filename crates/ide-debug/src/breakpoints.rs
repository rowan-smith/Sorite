//! What a breakpoint asks for beyond its place: a condition, a hit count
//! and a log message (a logpoint), plus function and data breakpoints.
//!
//! The adapter says what it supports in its `initialize` answer. Options it
//! cannot take are never sent and never faked: the breakpoint stays unset,
//! with a message saying why ([`unsupported`]), because a conditional
//! breakpoint that stops every time, or a logpoint that stops instead of
//! logging, would mislead.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::session::Capabilities;

/// Longest condition, hit condition, log message or function name, in bytes.
pub const MAX_EXPRESSION_BYTES: usize = 1024;
/// Function and data breakpoints per session.
pub const MAX_FUNCTION_BREAKPOINTS: usize = 64;
pub const MAX_DATA_BREAKPOINTS: usize = 16;

/// A source breakpoint's options. All empty: an ordinary breakpoint.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BreakpointOptions {
    /// Stop only when this expression (in the debuggee's language) is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    /// Stop only when the hit count meets this (adapter syntax, usually a
    /// number: stop from the Nth hit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_condition: Option<String>,
    /// Log this instead of stopping (a logpoint); `{expression}` parts are
    /// evaluated by the adapter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_message: Option<String>,
}

impl BreakpointOptions {
    pub fn is_plain(&self) -> bool {
        self.condition.is_none() && self.hit_condition.is_none() && self.log_message.is_none()
    }

    /// Empty strings mean "not set"; every text is bounded and has no NUL
    /// or line breaks other than in a log message.
    pub fn normalized(self) -> Result<Self, String> {
        let clean = |text: Option<String>, what: &str, multiline: bool| match text {
            Some(t) if t.trim().is_empty() => Ok::<_, String>(None),
            Some(t) => {
                check_text(&t, what, multiline)?;
                Ok(Some(t))
            }
            None => Ok(None),
        };
        Ok(Self {
            condition: clean(self.condition, "a condition", false)?,
            hit_condition: clean(self.hit_condition, "a hit count", false)?,
            log_message: clean(self.log_message, "a log message", true)?,
        })
    }
}

fn check_text(text: &str, what: &str, multiline: bool) -> Result<(), String> {
    if text.len() > MAX_EXPRESSION_BYTES {
        return Err(format!("{what} is at most {MAX_EXPRESSION_BYTES} bytes"));
    }
    if text.contains('\0') || (!multiline && text.contains(['\n', '\r'])) {
        return Err(format!("{what} cannot hold that character"));
    }
    Ok(())
}

/// A breakpoint at a source line (1-based) with its options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceBreakpoint {
    pub line: u32,
    pub options: BreakpointOptions,
}

impl SourceBreakpoint {
    pub fn at(line: u32) -> Self {
        Self {
            line,
            options: BreakpointOptions::default(),
        }
    }

    /// The `SourceBreakpoint` the adapter is sent (only what it supports;
    /// see [`unsupported`]).
    pub(crate) fn to_dap(&self) -> Value {
        let mut entry = json!({ "line": self.line });
        if let Some(c) = &self.options.condition {
            entry["condition"] = json!(c);
        }
        if let Some(h) = &self.options.hit_condition {
            entry["hitCondition"] = json!(h);
        }
        if let Some(m) = &self.options.log_message {
            entry["logMessage"] = json!(m);
        }
        entry
    }
}

/// Why the adapter cannot take these options, if it cannot.
pub fn unsupported(capabilities: &Capabilities, options: &BreakpointOptions) -> Option<String> {
    let missing: Vec<&str> = [
        (options.condition.is_some() && !capabilities.conditional_breakpoints)
            .then_some("conditions"),
        (options.hit_condition.is_some() && !capabilities.hit_conditional_breakpoints)
            .then_some("hit counts"),
        (options.log_message.is_some() && !capabilities.log_points).then_some("log messages"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "this debugger does not support breakpoint {}; the breakpoint is not set",
            missing.join(" or ")
        )
    })
}

/// A breakpoint on a function, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionBreakpoint {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_condition: Option<String>,
}

impl FunctionBreakpoint {
    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a function breakpoint needs a function name".into());
        }
        check_text(&self.name, "a function name", false)?;
        for (text, what) in [
            (&self.condition, "a condition"),
            (&self.hit_condition, "a hit count"),
        ] {
            if let Some(t) = text {
                check_text(t, what, false)?;
            }
        }
        Ok(())
    }

    pub(crate) fn to_dap(&self, capabilities: &Capabilities) -> Value {
        let mut entry = json!({ "name": self.name });
        if let Some(c) = &self.condition
            && capabilities.conditional_breakpoints
        {
            entry["condition"] = json!(c);
        }
        if let Some(h) = &self.hit_condition
            && capabilities.hit_conditional_breakpoints
        {
            entry["hitCondition"] = json!(h);
        }
        entry
    }
}

/// What the adapter said about a function breakpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionBreakpointStatus {
    pub breakpoint: FunctionBreakpoint,
    pub id: Option<i64>,
    pub verified: bool,
    pub message: Option<String>,
}

/// When a data breakpoint stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DataAccess {
    Read,
    Write,
    ReadWrite,
}

impl DataAccess {
    pub fn as_dap(self) -> &'static str {
        match self {
            DataAccess::Read => "read",
            DataAccess::Write => "write",
            DataAccess::ReadWrite => "readWrite",
        }
    }
}

/// A breakpoint on a value: stops when it is read or written. Belongs to
/// one session (the value's identity does not outlive it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataBreakpoint {
    /// The variable as the person picked it.
    pub name: String,
    pub access: DataAccess,
    /// The adapter's id for the value, once it answered.
    pub data_id: Option<String>,
    pub description: String,
    pub verified: bool,
    pub message: Option<String>,
}

/// Every breakpoint a session starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InitialBreakpoints {
    pub sources: BTreeMap<PathBuf, Vec<SourceBreakpoint>>,
    pub functions: Vec<FunctionBreakpoint>,
    /// Exception filters to turn on; `None` for the adapter's defaults.
    pub exception_filters: Option<Vec<String>>,
}

impl From<&BTreeMap<PathBuf, Vec<u32>>> for InitialBreakpoints {
    fn from(lines: &BTreeMap<PathBuf, Vec<u32>>) -> Self {
        Self {
            sources: lines
                .iter()
                .map(|(path, lines)| {
                    (
                        path.clone(),
                        lines.iter().map(|&l| SourceBreakpoint::at(l)).collect(),
                    )
                })
                .collect(),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(all: bool) -> Capabilities {
        Capabilities {
            conditional_breakpoints: all,
            hit_conditional_breakpoints: all,
            log_points: all,
            function_breakpoints: all,
            data_breakpoints: all,
            ..Capabilities::default()
        }
    }

    fn options(c: Option<&str>, h: Option<&str>, l: Option<&str>) -> BreakpointOptions {
        BreakpointOptions {
            condition: c.map(Into::into),
            hit_condition: h.map(Into::into),
            log_message: l.map(Into::into),
        }
    }

    #[test]
    fn options_an_adapter_cannot_take_are_named_and_never_sent_as_plain() {
        let all = options(Some("x > 1"), Some("3"), Some("x = {x}"));
        assert_eq!(unsupported(&caps(true), &all), None);
        let why = unsupported(&caps(false), &all).unwrap();
        assert!(
            why.contains("conditions or hit counts or log messages"),
            "{why}"
        );
        assert!(why.contains("not set"), "{why}");
        assert_eq!(
            unsupported(&caps(false), &BreakpointOptions::default()),
            None
        );
        let dap = SourceBreakpoint {
            line: 4,
            options: all,
        }
        .to_dap();
        assert_eq!(
            dap,
            json!({ "line": 4, "condition": "x > 1", "hitCondition": "3", "logMessage": "x = {x}" })
        );
        assert_eq!(SourceBreakpoint::at(2).to_dap(), json!({ "line": 2 }));
    }

    #[test]
    fn options_are_bounded_and_blank_means_unset() {
        let blank = options(Some("  "), Some(""), None).normalized().unwrap();
        assert!(blank.is_plain());
        assert!(
            options(Some(&"x".repeat(MAX_EXPRESSION_BYTES + 1)), None, None)
                .normalized()
                .is_err()
        );
        assert!(options(Some("a\nb"), None, None).normalized().is_err());
        assert!(options(None, None, Some("a\0")).normalized().is_err());
        assert!(options(None, None, Some("two\nlines")).normalized().is_ok());
    }

    #[test]
    fn function_breakpoints_need_a_name_and_send_only_supported_options() {
        let f = FunctionBreakpoint {
            name: "main".into(),
            condition: Some("n > 1".into()),
            hit_condition: None,
        };
        assert!(f.check().is_ok());
        assert_eq!(
            f.to_dap(&caps(true)),
            json!({ "name": "main", "condition": "n > 1" })
        );
        assert_eq!(f.to_dap(&caps(false)), json!({ "name": "main" }));
        let empty = FunctionBreakpoint {
            name: " ".into(),
            condition: None,
            hit_condition: None,
        };
        assert!(empty.check().is_err());
    }

    #[test]
    fn data_access_uses_the_protocol_names() {
        assert_eq!(DataAccess::ReadWrite.as_dap(), "readWrite");
        assert_eq!(
            serde_json::to_string(&DataAccess::ReadWrite).unwrap(),
            "\"readWrite\""
        );
    }
}
