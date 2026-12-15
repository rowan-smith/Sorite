//! Java Flight Recorder execution samples as the JDK's `jfr` tool prints
//! them (`jfr print --json --events jdk.ExecutionSample <file.jfr>`,
//! Phase 3 032). Each event is one sample of a running Java thread; its
//! stack is printed innermost frame first. A stack the recorder cut at its
//! depth limit (`truncated`) is counted as incomplete.

use serde::Deserialize;

use crate::{Builder, Format, Frame, Profile, ReadError, Unit, err};

#[derive(Deserialize)]
struct File {
    recording: Recording,
}

#[derive(Deserialize)]
struct Recording {
    events: Vec<Event>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    values: Values,
}

#[derive(Deserialize)]
struct Values {
    #[serde(rename = "stackTrace", default)]
    stack: Option<Stack>,
}

#[derive(Deserialize)]
struct Stack {
    #[serde(default)]
    truncated: bool,
    frames: Vec<RawFrame>,
}

#[derive(Deserialize)]
struct RawFrame {
    method: Method,
    #[serde(rename = "lineNumber", default)]
    line: Option<i64>,
}

#[derive(Deserialize)]
struct Method {
    #[serde(rename = "type")]
    owner: Owner,
    name: String,
}

#[derive(Deserialize)]
struct Owner {
    name: String,
}

/// Whether `text` looks like `jfr print --json` output.
pub(crate) fn detect(start: &str) -> bool {
    let head = &start[..start.len().min(256)];
    head.contains("\"recording\"")
}

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    let file: File = serde_json::from_str(text)
        .map_err(|e| ReadError(format!("not `jfr print --json` output: {e}")))?;
    let mut b = Builder::new(Format::JfrJson, Unit::Samples);
    let mut samples = 0u64;
    let mut stack = Vec::new();
    for event in file.recording.events {
        if event.kind != "jdk.ExecutionSample" {
            continue;
        }
        let Some(trace) = event.values.stack else {
            b.dropped(1);
            continue;
        };
        samples += 1;
        stack.clear();
        let mut cut = trace.truncated;
        // Printed innermost first; the tree wants outermost first.
        for f in trace.frames.iter().rev() {
            // `java/lang/String` and nested `a/B$C`: shown with dots.
            let class = f.method.owner.name.replace('/', ".");
            let name = format!("{class}.{}", f.method.name);
            let line = f.line.and_then(|l| u32::try_from(l).ok());
            match b.frame(Frame::new(&name, None, line)) {
                Some(id) => stack.push(id),
                None => cut = true,
            }
        }
        if cut {
            b.dropped(1);
        }
        b.add(&stack, 1)?;
    }
    if samples == 0 {
        return err("the recording has no execution samples (was the program too short-lived?)");
    }
    Ok(b.finish(None, None))
}
