//! `sorite-dev-mcp`: the development-only MCP adapter of the P4-034A
//! dogfooding pilot (ADR 0112). Not part of any product build.
//!
//! It speaks MCP over its own standard input and output (stdio
//! transport) and starts one disposable Sorite instance, built with the
//! `dev-agent-bridge` feature, as its child on a copy of a fixture. The
//! two talk over the child's standard input and output only: no socket,
//! listener or discovery. Sorite runs the connection as one external
//! agent run, so every call goes through its tool registry, access check,
//! budgets and Agents window; this adapter only translates.
//!
//! ```text
//! sorite-dev-mcp --sorite <exe> --fixture <dir> [--share] [--trust]   # MCP server
//! sorite-dev-mcp --sorite <exe> --fixture <dir> [--share] cli list    # CLI fallback
//! sorite-dev-mcp --sorite <exe> --fixture <dir> [--share] cli call <tool> '<json>'
//! sorite-dev-mcp --sorite <exe> --fixture <dir> [--share] cli session <folder>
//! sorite-dev-mcp cli ask <folder> call <tool> '<json>'
//! ```

mod instance;
mod mcp;
mod session;
mod workspace;

use std::path::PathBuf;

use workspace::Source;

/// What the operator asked for on the command line (never the agent).
#[derive(Debug, Clone)]
pub struct Options {
    /// The Sorite executable (built with `--features dev-agent-bridge`).
    pub sorite: PathBuf,
    /// The fixture to copy, or the trial folder to work in.
    pub source: Source,
    /// Allow sharing the disposable workspace with the agent.
    pub share: bool,
    /// Trust the disposable workspace (language servers, build scripts).
    pub trust: bool,
    /// Keep the disposable folder after exit (for inspection).
    pub keep: bool,
    /// Tool calls and minutes for this development session (P4-034B);
    /// `None` keeps Sorite's limits for an agent. Sorite enforces its own
    /// ceiling on both.
    pub calls: Option<u32>,
    pub minutes: Option<u32>,
}

const USAGE: &str = "\
Usage: sorite-dev-mcp --sorite <EXE> (--fixture <DIR> | --workspace <DIR> --trial <NAME>) [--share] [--trust] [--calls <N>] [--minutes <N>] [--keep] [cli list | cli call <TOOL> <JSON> | cli script <FILE|-> | cli session <FOLDER>]
       sorite-dev-mcp cli ask <FOLDER> (list | describe <TOOL> | call <TOOL> [JSON] | status | close)

Development-only MCP adapter (P4-034A). Starts one disposable Sorite
instance on a copy of a fixture and serves MCP over standard input and output,
or runs CLI requests through the same path (a script holds one
`<TOOL> <JSON>` per line; `#` starts a comment).

`cli session` keeps one instance for many separate command lines: it runs until
`cli ask <FOLDER> close`, 15 minutes without a request, 30 minutes in all, or
until Sorite ends the run. FOLDER is new, absolute and outside the workspace;
only your user can read it. `cli ask` takes a tool's full name or its middle
part, such as `read_range`. FOLDER/calls.jsonl records every call.

  --sorite <EXE>   Sorite built with --features dev-agent-bridge
  --fixture <DIR>  Folder copied into a new temporary workspace
  --workspace <DIR> --trial <NAME>
                   Work in the disposable folder of one benchmark trial, the
                   same one its agent edits, without a copy. DIR must hold a
                   .sorite-dogfood-fixture file reading `sorite-trial/1 <NAME>`;
                   its runner owns and removes it
  --share          Let the agent read the workspace (the operator's choice)
  --trust          Trust the workspace (language servers may run its build scripts)
  --calls <N>      Tool calls for this session (Sorite's agent limit if absent; at most 120)
  --minutes <N>    Minutes for this session (likewise; at most 30)
  --keep           Keep the temporary folder after exit
";

fn main() -> std::process::ExitCode {
    let mut args = std::env::args().skip(1);
    let (mut sorite, mut fixture) = (None, None);
    let (mut workspace, mut trial) = (None, None);
    let (mut share, mut trust, mut keep) = (false, false, false);
    let (mut calls, mut minutes) = (None, None);
    let mut rest = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--sorite" => sorite = args.next().map(PathBuf::from),
            "--fixture" => fixture = args.next().map(PathBuf::from),
            "--workspace" => workspace = args.next().map(PathBuf::from),
            "--trial" => trial = args.next(),
            "--share" => share = true,
            "--trust" => trust = true,
            "--keep" => keep = true,
            "--calls" | "--minutes" => {
                let Some(number) = args.next().and_then(|n| n.parse::<u32>().ok()) else {
                    eprint!("{arg} takes a number\n\n{USAGE}");
                    return std::process::ExitCode::from(2);
                };
                if arg == "--calls" {
                    calls = Some(number);
                } else {
                    minutes = Some(number);
                }
            }
            "-h" | "--help" => {
                eprint!("{USAGE}");
                return std::process::ExitCode::SUCCESS;
            }
            _ => rest.push(arg),
        }
    }
    let source = match (fixture, workspace, trial) {
        (Some(fixture), None, None) => Some(Source::Copy(fixture)),
        (None, Some(folder), Some(name)) => Some(Source::Trial { folder, name }),
        _ => None,
    };
    if let [cli, ask, folder, asked @ ..] = rest.as_slice()
        && cli == "cli"
        && ask == "ask"
    {
        let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
        return finish(session::ask(std::path::Path::new(folder), &asked));
    }
    let (Some(sorite), Some(source)) = (sorite, source) else {
        eprint!("{USAGE}");
        return std::process::ExitCode::from(2);
    };
    let options = Options {
        sorite,
        source,
        share,
        trust,
        keep,
        calls,
        minutes,
    };
    let result = match rest.first().map(String::as_str) {
        None => mcp::serve(&options),
        Some("cli") => cli(&options, &rest[1..]),
        Some(other) => Err(format!("unknown argument `{other}`")),
    };
    finish(result)
}

fn finish(result: Result<(), String>) -> std::process::ExitCode {
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("sorite-dev-mcp: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Run a script of calls in one instance (so language services and
/// indexes stay warm): each line is `<tool> <json arguments>`; blank
/// lines and lines starting with `#` are skipped. `-` reads standard
/// input. Every call prints its outcome and time; refusals do not stop
/// the script.
fn run_script(sorite: &mut instance::Instance, file: &str) -> Result<(), String> {
    let text = if file == "-" {
        std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?
    } else {
        std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?
    };
    sorite.tools(instance::READY)?;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (tool, json) = line.split_once(' ').unwrap_or((line, "{}"));
        let args: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("{line}: arguments: {e}"))?;
        let started = std::time::Instant::now();
        let outcome = sorite.call_blocking(tool, args, instance::CALL)?;
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        match outcome {
            Ok(text) => println!("=== {tool} ok ({ms:.1} ms)\n{text}"),
            Err(why) => println!("=== {tool} refused ({ms:.1} ms): {why}"),
        }
    }
    Ok(())
}

/// The CLI fallback: one request through the same instance, bridge and
/// checks as the MCP server.
fn cli(options: &Options, args: &[String]) -> Result<(), String> {
    if let [session, folder] = args
        && session == "session"
    {
        return session::serve(options, std::path::Path::new(folder));
    }
    let mut sorite = instance::Instance::start(options)?;
    let result = (|| {
        match args {
        [list] if list == "list" => {
            let tools = sorite.tools(instance::READY)?;
            for tool in tools {
                println!(
                    "{}",
                    tool.get("name").and_then(|n| n.as_str()).unwrap_or("?")
                );
            }
            Ok(())
        }
        [call, tool, json] if call == "call" => {
            let args: serde_json::Value =
                serde_json::from_str(json).map_err(|e| format!("arguments: {e}"))?;
            sorite.tools(instance::READY)?;
            match sorite.call_blocking(tool, args, instance::CALL)? {
                Ok(text) => {
                    println!("{text}");
                    Ok(())
                }
                Err(why) => Err(format!("refused: {why}")),
            }
        }
        [script, file] if script == "script" => run_script(&mut sorite, file),
        _ => Err("cli takes `list`, `call <tool> <json>`, `script <file>`, `session <folder>` or `ask <folder> …`".into()),
    }
    })();
    sorite.stop();
    result
}
