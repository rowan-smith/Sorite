//! The isolated preview host (ADR 0044 section 5).
//!
//! One process, one WebView, started by the workbench when a preview is
//! first shown and ended when it closes or stays hidden. It has no access
//! to the core or the workspace: the page arrives over the preview channel
//! on standard input, and the only things it may say are the channel's
//! messages on standard output (`ide_preview_channel`).
//!
//! * The page's web processes run under WebKit's sandbox (bubblewrap and
//!   seccomp through the pinned Wry patch). It is checked before anything
//!   loads; if it cannot be established the host says why and loads
//!   nothing.
//! * The page is served from memory at one address, with a content policy
//!   that refuses every script, fetch, frame and form. Navigation anywhere
//!   else and new windows are refused. The data store is not kept.
//! * A message that breaks the channel's limits ends the host.
//! * With `--panel <extension id>` it serves one extension's web panel
//!   instead (`ide_preview_channel::panel`): the page's own inline script
//!   runs, but it can fetch, frame or open nothing, and reaches the
//!   workbench only through `window.sorite.post`. One process per
//!   extension; the preview's scheme is not registered.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
#[path = "../../desktop-web/src-tauri/src/sandbox.rs"]
#[allow(dead_code)]
mod sandbox;

/// What a host serves: a Markdown preview, or one extension's web panel
/// (`--panel <extension id>`, NF-022).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mode {
    Preview,
    Panel(String),
}

/// The mode from the command line; anything unexpected ends the host.
fn mode() -> Mode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => Mode::Preview,
        [flag, id] if flag == "--panel" && ide_preview_channel::panel::valid_extension(id) => {
            Mode::Panel(id.clone())
        }
        _ => {
            eprintln!("preview host: usage: axiom-preview-host [--panel <extension id>]");
            std::process::exit(64);
        }
    }
}

#[cfg(target_os = "linux")]
fn main() {
    linux::run(mode());
}

/// Elsewhere the preview host is not built yet: it greets with a refusal
/// so the workbench explains it, and ends when its input closes.
#[cfg(not(target_os = "linux"))]
fn main() {
    let _ = mode();
    use ide_preview_channel::{FromHost, Sandbox, VERSION};
    use std::io::Write;
    let hello = FromHost::Hello {
        version: VERSION,
        sandbox: Sandbox::Refused {
            reason: "The preview host is not available on this system yet.".into(),
        },
    };
    let mut out = std::io::stdout();
    let _ = out.write_all(hello.encode().as_bytes());
    let _ = out.flush();
    let mut sink = String::new();
    while std::io::stdin().read_line(&mut sink).is_ok_and(|n| n > 0) {
        sink.clear();
    }
}
