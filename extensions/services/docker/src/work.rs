//! Asking the engine for one thing and saying how it went.

use std::sync::Arc;

use ide_contracts::services::{
    ConnectionContext, ExecOutput, ExecRequest, LineSink, OperationSink,
};
use ide_contracts::{ContractError, LineLevel, OperationEnd, ProgramCall};

/// The last lines Docker wrote, for the reason.
const MAX_WORDS: usize = 3;

/// How a command ended.
pub enum Ran {
    /// With everything it said.
    Well(Vec<String>),
    /// The engine refused, or did only a part.
    Badly(String),
    Unknown(OperationEnd),
}

pub fn uncertain(reason: impl Into<String>) -> OperationEnd {
    OperationEnd::Uncertain {
        reason: reason.into(),
    }
}

pub fn completed(message: impl Into<String>) -> OperationEnd {
    OperationEnd::Completed {
        message: message.into(),
    }
}

/// Run a command that changes something, once. Its words are progress;
/// `stopped` says what nobody knows when the person ends it.
pub fn run(
    to: &ConnectionContext,
    call: ProgramCall,
    progress: &OperationSink,
    stopped: &str,
) -> Result<Ran, ContractError> {
    progress.progress(None, "Waiting for the engine");
    let told = progress.clone();
    let heard = LineSink::new(
        Arc::new(|| {}),
        Box::new(move |line| {
            let line = line.trim();
            if line.is_empty() {
                return None;
            }
            told.progress(None, line);
            Some(line.to_owned())
        }),
    );
    let end = to.program.run(ExecRequest {
        output: ExecOutput::Lines(heard.clone()),
        ..ExecRequest::new(call)
    });
    let all = heard.take().lines;
    let end = match end {
        Ok(end) => end,
        Err(ContractError::Cancelled) => return Ok(Ran::Unknown(uncertain(stopped))),
        Err(other) => return Err(other),
    };
    if end.code == Some(0) {
        return Ok(Ran::Well(all.into_iter().map(|l| l.text).collect()));
    }
    let wrong: Vec<&str> = all
        .iter()
        .filter(|l| l.level == LineLevel::Error)
        .map(|l| l.text.as_str())
        .collect();
    let wrong = wrong[wrong.len().saturating_sub(MAX_WORDS)..].join(" ");
    // An engine that is gone cannot say how far it came.
    if answers(to) {
        Ok(Ran::Badly(wrong))
    } else {
        Ok(Ran::Unknown(uncertain(format!(
            "the engine did not answer afterwards. {wrong}"
        ))))
    }
}

fn answers(to: &ConnectionContext) -> bool {
    let asked = ProgramCall::new("info", ["--format={{.ID}}"]);
    let end = to.program.run(ExecRequest::new(asked));
    end.is_ok_and(|end| end.code == Some(0))
}

/// The engine's refusal, for the person.
pub fn failed(wrong: &str) -> ContractError {
    ContractError::Failed {
        reason: format!("Docker said: {wrong}"),
    }
}

/// Some were removed and some were not.
pub fn in_part(gone: usize, left: usize, wrong: &str) -> ContractError {
    ContractError::Failed {
        reason: format!("{gone} are gone, {left} stay. Docker said: {wrong}"),
    }
}
