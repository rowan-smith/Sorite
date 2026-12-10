//! Sorite desktop application.
//!
//! This crate is the presentation layer only: it turns input into core API
//! calls and paints core state. Editing, files, languages, extensions and
//! trust decisions live in `ide-core` and below.

mod app;
mod caret;
mod debug_ui;
mod editor_host;
mod explorer;
mod prediction_ui;
mod present;
mod renderer;
mod style;
mod tasks_ui;
mod workflows;

use std::path::PathBuf;
use std::time::Instant;

/// Parsed command line.
#[derive(Debug, Default)]
pub struct Args {
    /// Folder (or file) to open on startup.
    pub path: Option<PathBuf>,
    pub profile: Option<String>,
    /// Print startup timing as JSON after the first frame and exit.
    pub perf_startup: bool,
    /// Print process-tree memory after N idle seconds and exit.
    pub perf_idle_memory: Option<u64>,
    /// Type N characters (one per frame) into the opened file, print frame
    /// timings and exit. The file is not saved.
    pub perf_typing: Option<usize>,
    /// Run one benchmark workload (Phase 2.5 task 013) and print its report.
    pub perf_workload: Option<String>,
    /// Configuration directory; `None` uses `AXIOM_CONFIG_DIR` or the
    /// platform default (tests pass a temporary one).
    pub config: Option<PathBuf>,
    /// Renderer, presenter and caret asked for on the command line.
    pub renderer: Option<renderer::Choice>,
    pub presenter: Option<present::Kind>,
    pub caret: Option<caret::Mode>,
    /// What was chosen before the window, and why (diagnostics).
    pub renderer_note: String,
    /// Language servers to use instead of the configured ones (UI tests).
    #[cfg(test)]
    pub language_servers: Vec<(
        ide_core::languages::LanguageId,
        Option<ide_core::languages::lsp::ServerConfig>,
    )>,
}

const USAGE: &str = "\
Usage: axiom [OPTIONS] [PATH]

Open PATH (a folder, or a file whose folder becomes the workspace).

Options:
  --profile <ID>            Use an application profile (generic, rust, or a user profile)
  --perf-startup            Print startup timing as JSON after the first frame, then exit
  --perf-idle-memory <SECS> Print process-tree memory after SECS idle seconds, then exit
  --perf-typing <N>         Type N characters into the opened FILE, print frame timings, exit (no save)
  --perf-workload <NAME>    Run one benchmark workload in FOLDER (apps/desktop-web/scripts/workloads.py), exit
  --renderer <R>            Window renderer: auto (default), glow (OpenGL) or wgpu
  --presenter <P>           Editor presenter: mesh (default) or retained (software surface)
  --caret <C>               Caret: blink (10 s after input, then steady; default) or steady
  -h, --help                Show this help
  -V, --version             Show the version

Environment:
  AXIOM_CONFIG_DIR          Configuration directory (default: platform config dir/axiom)
  SORITE_RENDERER           As --renderer (the command line wins)
  SORITE_PRESENTER          As --presenter
  SORITE_CARET              As --caret
  RUST_LOG                  Log filter, e.g. info or ide_languages=debug
";

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut iter = std::env::args_os().skip(1);
    while let Some(arg) = iter.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            Some("-V" | "--version") => {
                println!("axiom {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            Some("--profile") => {
                let value = iter.next().ok_or("--profile needs a value")?;
                args.profile = Some(value.to_string_lossy().into_owned());
            }
            Some("--renderer") => {
                let value = iter.next().ok_or("--renderer needs a value")?;
                args.renderer = Some(value.to_string_lossy().parse()?);
            }
            Some("--presenter") => {
                let value = iter.next().ok_or("--presenter needs a value")?;
                args.presenter = Some(value.to_string_lossy().parse()?);
            }
            Some("--caret") => {
                let value = iter.next().ok_or("--caret needs a value")?;
                args.caret = Some(value.to_string_lossy().parse()?);
            }
            Some("--perf-startup") => args.perf_startup = true,
            Some("--perf-idle-memory") => {
                let value = iter.next().ok_or("--perf-idle-memory needs a value")?;
                let seconds = value
                    .to_str()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--perf-idle-memory expects whole seconds")?;
                args.perf_idle_memory = Some(seconds);
            }
            Some("--perf-typing") => {
                let value = iter.next().ok_or("--perf-typing needs a value")?;
                let count = value
                    .to_str()
                    .and_then(|v| v.parse().ok())
                    .filter(|n: &usize| *n > 0)
                    .ok_or("--perf-typing expects a positive number")?;
                args.perf_typing = Some(count);
            }
            Some("--perf-workload") => {
                let value = iter.next().ok_or("--perf-workload needs a value")?;
                let name = value
                    .to_str()
                    .filter(|v| {
                        !v.is_empty()
                            && v.len() <= 32
                            && v.bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                    })
                    .ok_or("--perf-workload expects a workload name")?;
                args.perf_workload = Some(name.to_owned());
            }
            Some(flag) if flag.starts_with('-') => {
                return Err(format!("unknown option {flag}\n\n{USAGE}"));
            }
            _ => {
                if args.path.is_some() {
                    return Err(format!("only one path may be given\n\n{USAGE}"));
                }
                args.path = Some(PathBuf::from(arg));
            }
        }
    }
    Ok(args)
}

/// Windowing libraries load some system libraries at runtime and panic if
/// they are missing. Add an actionable hint to those panics.
fn install_panic_hint() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let message = info.to_string();
        if message.contains("xkbcommon")
            || message.contains("libX11")
            || message.contains("EGL")
            || message.contains("libGL")
        {
            eprintln!(
                "\naxiom: a system graphics library is missing. On Debian/Ubuntu install \
                 libxkbcommon-x11-0 libx11-6 libgl1 (see the Getting started documentation)."
            );
        }
    }));
}

fn main() -> std::process::ExitCode {
    let process_start = Instant::now();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let mut args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return std::process::ExitCode::from(2);
        }
    };

    install_panic_hint();
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let asked = renderer::Asked {
        cli_renderer: args.renderer,
        env_renderer: env("SORITE_RENDERER"),
        // `[native] renderer` in settings.toml: pending in the core (NF-R2).
        settings_renderer: None,
        cli_presenter: args.presenter,
        env_presenter: env("SORITE_PRESENTER"),
    };
    let decision = renderer::decide(&asked, renderer::probe(), renderer::WGPU_BUILT);
    if args.caret.is_none() {
        args.caret = env("SORITE_CARET").and_then(|v| v.parse().ok());
    }
    log::info!("{}", decision.reason);
    args.presenter = Some(decision.presenter);
    args.renderer_note = decision.reason.clone();
    // The app is created once, by whichever renderer starts.
    let args = std::rc::Rc::new(std::cell::RefCell::new(Some(args)));
    let created = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut late_error = None;
    let result = renderer::start(&decision, |backend| {
        let options = eframe::NativeOptions {
            viewport: eframe::egui::ViewportBuilder::default()
                .with_title("Sorite")
                .with_app_id("axiom")
                .with_inner_size([1280.0, 800.0])
                .with_min_inner_size([480.0, 320.0]),
            renderer: backend.eframe(),
            ..Default::default()
        };
        let (args, made) = (args.clone(), created.clone());
        let result = eframe::run_native(
            "Sorite",
            options,
            Box::new(move |cc| {
                made.set(true);
                let mut args = args.borrow_mut().take().expect("created once");
                args.renderer_note =
                    format!("{} [running: {}]", args.renderer_note, backend.name());
                Ok(Box::new(app::AxiomApp::new(cc, args, process_start)))
            }),
        );
        match result {
            // Failed before the window: the other renderer may work.
            Err(err) if !created.get() => Err(err.to_string()),
            Err(err) => {
                late_error = Some(err.to_string());
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    });
    match (result, late_error) {
        (Ok(_), None) => std::process::ExitCode::SUCCESS,
        (Ok(_), Some(err)) | (Err(err), _) => {
            eprintln!("axiom: could not start the window: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}
