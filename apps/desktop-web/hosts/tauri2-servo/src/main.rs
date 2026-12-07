//! Phase 2.5 extended feasibility (004D): the Tauri 2 candidate's shell,
//! session host and frontend, unchanged, on Tauri 2 with the community
//! Servo runtime (`tauri-runtime-servo`, in-process libservo).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// `contract_types` is set only by src-tauri's build script (contract test).
#![allow(unexpected_cfgs)]

use std::time::Instant;

pub use sorite_session_host::{documents, owner, protocol};

/// The Tauri 2 candidate's shell, compiled against the Servo runtime (no fork).
#[path = "../../../src-tauri/src/app.rs"]
pub mod app;

/// The shell's command argument types.
#[path = "../../../src-tauri/src/contract.rs"]
pub mod contract;

/// Renderer choice used by the shell's arguments (004K).
#[path = "../../../src-tauri/src/renderer.rs"]
pub mod renderer;

/// Sandbox state type used by the shell's arguments.
#[path = "../../../src-tauri/src/sandbox.rs"]
pub mod sandbox;

type ServoRuntime = tauri_runtime_servo::Servo<tauri::EventLoopMessage>;

fn main() {
    let process_start = Instant::now();
    // No env_logger here: libservo installs its own global logger and
    // panics ("Failed to set logger") if the app already set one.
    let args = match app::parse_args(std::env::args()) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    // Servo cannot read custom-protocol request bodies, so `invoke` goes
    // through `window.ipc.postMessage` (the runtime's own script).
    let builder = tauri::Builder::<ServoRuntime>::new()
        .invoke_system(tauri_runtime_servo::INVOKE_SYSTEM_SCRIPT);
    app::run(builder, args, process_start);
}
