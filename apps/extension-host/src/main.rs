//! Runs one extension for Sorite (EM-016B, ADR 0116): reads it from
//! standard input, runs it with an interpreter, and is a pipe between it
//! and Sorite until it ends.
//!
//! This program opens no file and no connection, reads no setting and no
//! variable, and starts nothing. On Linux the system holds it to that
//! ([`confine`]). What an extension can reach is what
//! [`system`] gives it: its messages, the time, and a way to wait.

mod confine;
mod system;

use std::io::{BufRead, BufReader};
use std::process::ExitCode;

use ide_extension_channel::{HOST_INTERFACE, Load, Loaded, MAX_MESSAGE, MAX_MODULE, exit};

fn main() -> ExitCode {
    // Before anything of an extension is read.
    let confined = match confine::confine() {
        Ok(confined) => confined,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(code(End::NotConfined));
        }
    };
    let mut input = BufReader::with_capacity(system::PIECE, std::io::stdin());
    match begin(&mut input, confined) {
        Ok(module) => ExitCode::from(code(system::run(module, input))),
        Err(end) => ExitCode::from(code(end)),
    }
}

/// How it ends, for Sorite.
enum End {
    /// By itself, or because Sorite is gone.
    Ended,
    Fault(String),
    Memory,
    Protocol,
    NotConfined,
}

fn code(end: End) -> u8 {
    let code = match end {
        End::Ended => exit::ENDED,
        End::Memory => exit::MEMORY,
        End::Protocol => exit::PROTOCOL,
        End::NotConfined => exit::NOT_CONFINED,
        End::Fault(why) => {
            eprintln!("{why}");
            exit::FAULT
        }
    };
    u8::try_from(code).unwrap_or(1)
}

fn tell(message: &Loaded) -> Result<(), End> {
    ide_extension_channel::send(&mut std::io::stdout().lock(), message).map_err(|_| End::Ended)
}

fn begin(input: &mut impl BufRead, confined: bool) -> Result<system::Ready, End> {
    let load = match ide_extension_channel::receive(input, MAX_MESSAGE) {
        Ok(Some(body)) => body,
        Ok(None) => return Err(End::Ended),
        Err(_) => return Err(End::Protocol),
    };
    // The version first: another one may have other fields.
    let version = serde_json::from_slice::<serde_json::Value>(&load)
        .ok()
        .and_then(|v| serde_json::from_value(v.get("version")?.clone()).ok());
    if version != Some(HOST_INTERFACE) {
        tell(&Loaded::Version {
            version: HOST_INTERFACE,
        })?;
        return Err(End::Protocol);
    }
    let load: Load = serde_json::from_slice(&load).map_err(|_| End::Protocol)?;
    let bytes = match ide_extension_channel::receive(input, MAX_MODULE) {
        Ok(Some(bytes)) => bytes,
        _ => return Err(End::Protocol),
    };
    match system::prepare(&bytes, usize::try_from(load.memory).unwrap_or(usize::MAX)) {
        Ok(ready) => {
            tell(&Loaded::Yes {
                version: HOST_INTERFACE,
                confined,
            })?;
            Ok(ready)
        }
        Err(why) => {
            tell(&Loaded::Refused { why })?;
            Err(End::Protocol)
        }
    }
}
