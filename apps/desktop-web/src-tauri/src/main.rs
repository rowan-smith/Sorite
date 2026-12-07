#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::Instant;

fn main() {
    let process_start = Instant::now();
    env_logger::init();
    let args = match sorite_web::app::parse_args(std::env::args()) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    sorite_web::app::run(tauri::Builder::default(), args, process_start);
}
