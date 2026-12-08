//! Phase 2.5 extended feasibility (004B): the Tauri 2 candidate's shell,
//! session host and frontend, unchanged, on Tauri 3 (alpha) with Wry.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// `contract_types` is set only by src-tauri's build script (contract test).
#![allow(unexpected_cfgs)]

use std::time::Instant;

pub use sorite_session_host::{documents, owner, protocol, roots};

/// The Tauri 2 candidate's shell, compiled against Tauri 3 (no fork).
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

fn main() {
    let process_start = Instant::now();
    env_logger::init();
    let args = match app::parse_args(std::env::args()) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    let builder = tauri::Builder::<tauri_runtime_wry::WryRuntime>::new()
        .runtime(tauri_runtime_wry::Wry::default());
    app::run(builder, args, process_start);
}
