//! `sorite-workspace-host`: the core without a window, spoken to through
//! its input and output (P4-039A, experimental). Sorite starts it where a
//! folder is; it ends with the connection.

fn main() {
    if std::env::args_os().len() > 1 {
        eprintln!("sorite-workspace-host takes no arguments; Sorite starts it");
        std::process::exit(2);
    }
    // Settings of nobody: a folder of this run alone, gone at the end.
    let base = ide_core::languages::support::private_temp_dir();
    let config = base.join(format!("workspace-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&config);
    if let Err(e) = std::fs::create_dir_all(&config) {
        eprintln!("no folder for this run: {e}");
        std::process::exit(1);
    }
    workspace_host::serve(std::io::stdin(), std::io::stdout(), &config);
    let _ = std::fs::remove_dir_all(&config);
}
