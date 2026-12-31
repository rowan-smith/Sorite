//! Sorite desktop application.
//!
//! This crate is the presentation layer only: it turns input into core API
//! calls and paints core state. Editing, files, languages, extensions and
//! trust decisions live in `ide-core` and below.

mod app;
mod caret;
mod clipboard;
mod components;
mod crash;
mod debug_ui;
mod editor_host;
mod explorer;
mod focus_ids;
mod frameworks_ui;
mod gallery;
mod hierarchy_ui;
mod icons;
mod labels;
mod macos_menu;
mod minimap;
mod pack_icons;
mod panel_hosts;
mod present;
mod preview_host;
mod problems_ui;
mod queries_ui;
mod references_ui;
mod renderer;
mod search_ui;
mod structure_ui;
mod style;
mod tasks_ui;
mod terminal_ui;
mod text_view;
mod workflows;

use std::path::PathBuf;
use std::time::Instant;

/// Gives back what a session no longer uses (ADR 0119).
#[cfg(all(target_os = "linux", feature = "jemalloc"))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// Parsed command line.
#[derive(Debug, Default)]
pub struct Args {
    /// Folder (or file) to open on startup.
    pub path: Option<PathBuf>,
    pub profile: Option<String>,
    /// Read ahead of the window for the first session.
    pub prepared: Option<ide_core::prepare::Prepared>,
    /// Print startup timing as JSON after the first frame and exit.
    pub perf_startup: bool,
    /// `--splash` / `--no-splash`: wins over `startup.splash` (038).
    pub splash: Option<bool>,
    /// UI tests: offer first launch (other tests start as if it was done).
    #[cfg(test)]
    pub first_launch: bool,
    /// Print process-tree memory after N idle seconds and exit.
    pub perf_idle_memory: Option<u64>,
    /// Type N characters (one per frame) into the opened file, print frame
    /// timings and exit. The file is not saved.
    pub perf_typing: Option<usize>,
    /// Run one benchmark workload (Phase 2.5 task 013) and print its report.
    pub perf_workload: Option<String>,
    /// Configuration directory; `None` uses `SORITE_CONFIG_DIR` or the
    /// platform default (tests pass a temporary one).
    pub config: Option<PathBuf>,
    /// Renderer, presenter and caret asked for on the command line.
    pub renderer: Option<renderer::Choice>,
    pub presenter: Option<present::Kind>,
    pub caret: Option<caret::Mode>,
    /// Show the component gallery instead of the workbench (debug builds).
    pub gallery: bool,
    /// Initial inner window size in points.
    pub window_size: Option<[f32; 2]>,
    /// Drive an external agent through standard input and output
    /// (P4-034A development bridge; only in builds with the feature).
    #[cfg(feature = "dev-agent-bridge")]
    pub agent_bridge: Option<app::agent_bridge::Options>,
    /// Offer a folder in WSL (P4-039A experiment; only in builds with the
    /// feature).
    #[cfg(feature = "remote-experiment")]
    pub remote: bool,
    /// What was chosen before the window, and why (diagnostics).
    pub renderer_note: String,
    /// Language servers to use instead of the configured ones (UI tests).
    #[cfg(test)]
    pub language_servers: Vec<(
        ide_core::languages::LanguageId,
        Option<ide_core::languages::lsp::ServerConfig>,
    )>,
    /// Version control providers besides Git (UI tests: the synthetic
    /// slow and disconnecting provider).
    #[cfg(test)]
    pub vcs_providers: Vec<std::sync::Arc<dyn ide_vcs::VcsProvider>>,
    /// Shortcut names in hints outside menus (UI tests fix them so a
    /// recorded scene is the same on macOS); `None` is this platform's.
    #[cfg(test)]
    pub key_labels: Option<ide_workbench::keys::Platform>,
}

impl Args {
    /// Whether this window may offer first launch. Unattended runs refuse
    /// it like any dialog; UI tests ask for it explicitly.
    pub fn first_launch(&self) -> bool {
        #[cfg(test)]
        return self.first_launch;
        #[cfg(not(test))]
        true
    }
}

const USAGE: &str = "\
Usage: sorite [OPTIONS] [PATH]

Open PATH (a folder, or a file whose folder becomes the workspace).

Options:
  --profile <ID>            Use an application profile (generic, rust, or a user profile)
  --check-crash-trace       Fail on purpose, to check that a trace can be read
  --perf-startup            Print startup timing as JSON once usable, then exit
  --splash, --no-splash     Show or hide the splash for this start (wins over startup.splash)
  --perf-idle-memory <SECS> Print process-tree memory after SECS idle seconds, then exit
  --perf-typing <N>         Type N characters into the opened FILE, print frame timings, exit (no save)
  --perf-workload <NAME>    Run one benchmark workload in FOLDER (apps/desktop-web/scripts/workloads.py), exit
  --renderer <R>            Window renderer: auto (default; glow on Linux, wgpu elsewhere), glow or wgpu
  --presenter <P>           Editor presenter: mesh (default) or retained (software surface)
  --caret <C>               Caret: blink (10 s after input, then steady) or steady; by default
                            steady with software rendering, blink otherwise
  --window-size <W>x<H>     Initial window size in points (default 1280x800)
  --gallery                 Show the component gallery (debug builds only)
  --check-extension <PATH>  Check an extension's folder or package, print what it holds, exit
  --pack-extension <FOLDER> Check an extension's folder and pack it into the current folder, exit
  -h, --help                Show this help
  -V, --version             Show the version

Environment:
  SORITE_CONFIG_DIR         Configuration directory (default: platform config dir/sorite;
                            SORITE_CONFIG_DIR is still accepted)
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
                // What a tester unpacked, without a window or a session.
                println!("Sorite {}", ide_core::startup::build_info().summary());
                std::process::exit(0);
            }
            // Whether this build's stack traces can be read (P4H-012).
            Some("--check-crash-trace") => {
                crash::install();
                crash::fail_on_purpose();
            }
            // What extension authors run (P4-035): no window, no session,
            // and nothing from the extension runs.
            Some(flag @ ("--check-extension" | "--pack-extension")) => {
                let path = PathBuf::from(iter.next().ok_or(format!("{flag} needs a path"))?);
                let checks = |m: &ide_core::extensions::Manifest| {
                    let mut notes = ide_workbench::model::tokens::theme_notes(m);
                    notes.extend(ide_workbench::model::commands::unknown_commands(m));
                    notes
                };
                let (report, passed) = if flag == "--check-extension" {
                    ide_core::extension_packages::check_report_with(&path, &checks)
                } else {
                    let here = std::env::current_dir().map_err(|e| e.to_string())?;
                    ide_core::extension_packages::pack_report_with(&path, &here, &checks)
                };
                print!("{report}");
                std::process::exit(i32::from(!passed));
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
            Some("--window-size") => {
                let value = iter.next().ok_or("--window-size needs a value")?;
                let size = value
                    .to_str()
                    .and_then(|v| v.split_once('x'))
                    .and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?]))
                    .filter(|[w, h]| (320.0..=16384.0).contains(w) && (240.0..=16384.0).contains(h))
                    .ok_or("--window-size expects WIDTHxHEIGHT, such as 1920x1080")?;
                args.window_size = Some(size);
            }
            Some("--caret") => {
                let value = iter.next().ok_or("--caret needs a value")?;
                args.caret = Some(value.to_string_lossy().parse()?);
            }
            #[cfg(debug_assertions)]
            Some("--gallery") => args.gallery = true,
            #[cfg(feature = "dev-agent-bridge")]
            Some("--agent-bridge") => {
                args.agent_bridge.get_or_insert_default();
            }
            #[cfg(feature = "dev-agent-bridge")]
            Some("--bridge-share") => args.agent_bridge.get_or_insert_default().share = true,
            #[cfg(feature = "dev-agent-bridge")]
            Some("--bridge-trust") => args.agent_bridge.get_or_insert_default().trust = true,
            #[cfg(feature = "dev-agent-bridge")]
            Some(flag @ ("--bridge-calls" | "--bridge-minutes")) => {
                let number = iter
                    .next()
                    .and_then(|v| v.to_str().and_then(|v| v.parse::<u32>().ok()))
                    .ok_or_else(|| format!("{flag} takes a number"))?;
                let bridge = args.agent_bridge.get_or_insert_default();
                if flag == "--bridge-calls" {
                    bridge.calls = Some(number);
                } else {
                    bridge.minutes = Some(number);
                }
            }
            #[cfg(feature = "remote-experiment")]
            Some("--remote") => args.remote = true,
            Some("--perf-startup") => args.perf_startup = true,
            Some("--splash") => args.splash = Some(true),
            Some("--no-splash") => args.splash = Some(false),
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

/// Options that start the window the same way again (Restart Sorite);
/// the rest (a path, perf runs, the gallery) are left out.
const KEPT_OPTIONS: &[&str] = &[
    "--profile",
    "--renderer",
    "--presenter",
    "--window-size",
    "--caret",
];

/// The arguments of the next start: the kept options, then `workspace`.
fn restart_args(
    original: impl IntoIterator<Item = std::ffi::OsString>,
    workspace: Option<&std::path::Path>,
) -> Vec<std::ffi::OsString> {
    let mut out = Vec::new();
    let mut args = original.into_iter();
    while let Some(arg) = args.next() {
        if arg.to_str().is_some_and(|a| KEPT_OPTIONS.contains(&a)) {
            if let Some(value) = args.next() {
                out.push(arg);
                out.push(value);
            }
        } else if arg
            .to_str()
            .is_some_and(|a| a.starts_with("--perf-") && a != "--perf-startup")
        {
            // Perf options with a value: skip the value too.
            args.next();
        }
    }
    if let Some(w) = workspace {
        out.push(w.as_os_str().to_owned());
    }
    out
}

/// System fonts that draw the key symbols macOS key titles use; egui's
/// bundled interface font lacks them. No font is bundled for this.
const SYMBOL_FONTS: &[&str] = if cfg!(target_os = "macos") {
    &[
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/System/Library/Fonts/Supplemental/Apple Symbols.ttf",
    ]
} else {
    &[]
};

/// The platform's symbol font, read once at start-up: its path and bytes.
pub(crate) fn symbol_font() -> Option<(&'static str, Vec<u8>)> {
    SYMBOL_FONTS
        .iter()
        .find_map(|p| std::fs::read(p).ok().map(|b| (*p, b)))
}

/// Start this program again, on `workspace` (Restart Sorite). The new
/// process is independent of this one, which is exiting.
pub(crate) fn start_again(workspace: Option<&std::path::Path>) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    std::process::Command::new(exe)
        .args(restart_args(std::env::args_os().skip(1), workspace))
        .spawn()
        .map(|_| ())
}

/// The fixed-width font egui brings into the program (Hack), for editor text
/// on a machine without fonts.
fn bundled_font() -> Option<ide_editor_view::fonts::FontFile> {
    let fonts = eframe::egui::FontDefinitions::default();
    let family = fonts.families.get(&eframe::egui::FontFamily::Monospace)?;
    Some(fonts.font_data.get(family.first()?)?.font.clone())
}

fn main() -> std::process::ExitCode {
    let process_start = Instant::now();
    // The agent process supervisor (ADR 0102) is this executable started
    // with one argument: nothing else of the application runs in it.
    #[cfg(unix)]
    {
        let mut argv = std::env::args_os().skip(1);
        if argv.next().as_deref() == Some(std::ffi::OsStr::new("--process-supervisor"))
            && argv.next().is_none()
        {
            let code = ide_core::containment::supervisor_main();
            return std::process::ExitCode::from(u8::try_from(code).unwrap_or(1));
        }
        if let Ok(program) = std::env::current_exe() {
            ide_core::containment::set_supervisor_program(Some(
                ide_core::containment::SupervisorProgram {
                    program,
                    args: vec!["--process-supervisor".into()],
                },
            ));
        }
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let mut args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return std::process::ExitCode::from(2);
        }
    };

    crash::install();
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    // `[native]` in settings.toml, read before the window. A file that does
    // not parse is reported by the app later; here it means defaults.
    let paths = args.config.clone().map_or_else(
        ide_core::config::ConfigPaths::discover,
        ide_core::config::ConfigPaths::at,
    );
    let native = ide_core::config::Settings::load(&paths.settings())
        .ok()
        .map(|s| s.native);
    let asked = renderer::Asked {
        cli_renderer: args.renderer,
        env_renderer: env("SORITE_RENDERER"),
        settings_renderer: native.as_ref().map(|n| n.renderer.clone()),
        cli_presenter: args.presenter,
        env_presenter: env("SORITE_PRESENTER"),
    };
    let window_size = args.window_size.unwrap_or([1280.0, 800.0]);
    let gpu = renderer::probe();
    let decision = renderer::decide(
        &asked,
        renderer::Platform::current(),
        gpu,
        renderer::WGPU_BUILT,
    );
    if args.caret.is_none() {
        let asked = env("SORITE_CARET")
            .and_then(|v| caret::parse_setting(&v))
            .or_else(|| native.as_ref().and_then(|n| caret::parse_setting(&n.caret)));
        args.caret = Some(asked.unwrap_or_else(|| caret::auto(gpu == renderer::Gpu::Absent)));
    }
    args.presenter = Some(decision.presenter);
    args.renderer_note = format!(
        "{}, caret {:?}",
        decision.reason,
        args.caret.unwrap_or_default()
    );
    log::info!("{}", args.renderer_note);
    // The window takes longer to open than either of these to finish.
    args.prepared = ide_core::prepare::Prepared::start();
    if let Some(font) = bundled_font() {
        ide_editor_view::fonts::bundle(font);
    }
    let fonts = std::thread::Builder::new().name("sorite-fonts".into());
    if let Err(err) = fonts.spawn(ide_editor_view::fonts::prepare) {
        log::warn!("fonts are read by the first view: {err}");
    }
    // The app is created once, by whichever renderer starts.
    let args = std::rc::Rc::new(std::cell::RefCell::new(Some(args)));
    let created = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut late_error = None;
    let result = renderer::start(&decision, |backend| {
        let options = eframe::NativeOptions {
            viewport: eframe::egui::ViewportBuilder::default()
                .with_title("Sorite")
                .with_app_id("sorite")
                // Empty: the system's own picture for a program. Without
                // it eframe shows egui's logo and keeps 1 MiB for it.
                .with_icon(eframe::egui::IconData::default())
                .with_inner_size(window_size)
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
                Ok(Box::new(app::SoriteApp::new(cc, args, process_start)))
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
            eprintln!("sorite: could not start the window: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod restart_tests {
    use super::restart_args;
    use std::ffi::OsString;
    use std::path::Path;

    #[test]
    fn restart_keeps_the_window_options_and_opens_the_workspace() {
        let given: Vec<OsString> = [
            "--renderer",
            "glow",
            "--perf-typing",
            "50",
            "--gallery",
            "/old/folder",
            "--window-size",
            "800x600",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        let args = restart_args(given, Some(Path::new("/now/here")));
        let args: Vec<_> = args.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(
            args,
            [
                "--renderer",
                "glow",
                "--window-size",
                "800x600",
                "/now/here"
            ]
        );
        assert!(restart_args(Vec::<OsString>::new(), None).is_empty());
    }
}
