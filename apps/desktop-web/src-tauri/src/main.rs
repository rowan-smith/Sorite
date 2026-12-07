#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::Instant;

fn main() {
    let process_start = Instant::now();
    env_logger::init();
    #[allow(unused_mut)]
    let mut args = match sorite_web::app::parse_args(std::env::args()) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    #[cfg(target_os = "linux")]
    if let Err(message) = linux::prepare_engine(&mut args) {
        linux::fatal(&message, !args.unattended());
        std::process::exit(78);
    }
    sorite_web::app::run_with(tauri::Builder::default(), args, process_start, setup);
}

/// Tauri 2 host setup (a `SetupHook`): watch the web process, and let the
/// renderer probe switch the running view to software compositing.
fn setup(app: &mut tauri::App<tauri::Wry>) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    linux::setup(app)?;
    #[cfg(not(target_os = "linux"))]
    let _ = app;
    Ok(())
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use sorite_web::app::{Args, EngineReport, Host};
    use sorite_web::renderer::{ProbeCache, decide, find_render_node};
    use sorite_web::sandbox::{self, SandboxState};
    use tauri::Manager;

    /// Decide the sandbox and the renderer and hand both to Wry before any
    /// WebView exists (they cannot change after the first web process).
    pub fn prepare_engine(args: &mut Args) -> Result<(), String> {
        let disabled =
            std::env::var_os(sandbox::DISABLE_ENV).is_some_and(|v| !v.is_empty() && v != "0");
        let state = sandbox::preflight(
            Path::new(sandbox::BWRAP),
            std::env::var_os("PATH").as_deref(),
            Path::new("/.flatpak-info"),
            disabled,
        )
        .map_err(|p| p.diagnostics())?;
        if state == SandboxState::OffByUser {
            eprintln!(
                "warning: WebKit's sandbox is off ({}=1); web content runs with your full permissions",
                sandbox::DISABLE_ENV
            );
        }
        let node = find_render_node(Path::new("/dev/dri"), Path::new("/sys/class/drm"));
        let config = args
            .config
            .clone()
            .unwrap_or_else(|| ide_core::config::ConfigPaths::discover().dir);
        let cache = ProbeCache::load(&config);
        let mut renderer = decide(args.renderer, node.as_ref(), cache.as_ref());
        if args.diag.iter().any(|d| d == "renderer-probe") {
            // Measurement switch: run the probe even when already decided.
            renderer.probe = true;
        }
        wry::set_engine_options(wry::EngineOptions {
            sandbox: matches!(state, SandboxState::On | SandboxState::Flatpak),
            disable_hardware_acceleration: renderer.software,
        })
        .map_err(|_| "engine options were already set".to_owned())?;
        log::info!(
            "sandbox {state:?}; renderer software={} ({})",
            renderer.software,
            renderer.reason
        );
        args.engine = EngineReport {
            sandbox: state,
            renderer,
            node,
        };
        Ok(())
    }

    /// Print `message` and show it in a dialog when a display is available,
    /// since a desktop launch has no visible stderr.
    pub fn fatal(message: &str, dialog: bool) {
        eprintln!("{message}");
        if dialog && gtk::init().is_ok() {
            let dialog = gtk::MessageDialog::new(
                None::<&gtk::Window>,
                gtk::DialogFlags::MODAL,
                gtk::MessageType::Error,
                gtk::ButtonsType::Close,
                message,
            );
            use gtk::prelude::*;
            dialog.set_title("Sorite cannot start");
            dialog.run();
            dialog.close();
        }
    }

    pub fn setup(app: &mut tauri::App<tauri::Wry>) -> Result<(), Box<dyn std::error::Error>> {
        let Some(window) = app.get_webview_window("main") else {
            return Ok(());
        };
        let handle = app.handle().clone();
        let switch_window = window.clone();
        let _ = app
            .state::<Host>()
            .switch_to_software
            .set(Box::new(move || {
                let _ = switch_window.with_webview(|platform| {
                    use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};
                    if let Some(settings) = platform.inner().settings() {
                        settings
                            .set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
                    }
                });
            }));
        window.with_webview(move |platform| {
            use webkit2gtk::WebViewExt;
            let restarts = Mutex::new(Vec::<Instant>::new());
            platform.inner().connect_web_process_terminated(move |view, reason| {
                let host = handle.state::<Host>();
                let sandbox = host.args.engine.sandbox;
                if !host.connected.load(std::sync::atomic::Ordering::Relaxed) {
                    let dialog = !host.args.unattended();
                    fatal(&format!(
                        "Sorite's editor view stopped before it could start ({reason:?}).\n\n\
                         {}",
                        if sandbox == SandboxState::On {
                            "WebKit's sandbox is on. If this repeats, check that bubblewrap and \
                             xdg-dbus-proxy work for your user (try: bwrap --unshare-all --ro-bind / / true), \
                             and look for messages from WebKit in a terminal."
                        } else {
                            "Look for messages from WebKit in a terminal."
                        }
                    ), dialog);
                    handle.exit(70);
                    return;
                }
                // The core holds the documents; a new web process reattaches
                // to the same session. Give up after 3 crashes in a minute.
                let now = Instant::now();
                let mut r = restarts.lock().unwrap_or_else(|e| e.into_inner());
                r.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
                r.push(now);
                if r.len() > 3 {
                    fatal(&format!(
                        "Sorite's editor view keeps stopping ({reason:?}), so Sorite will close. \
                         Look for messages from WebKit in a terminal."
                    ), !host.args.unattended());
                    handle.exit(70);
                } else {
                    log::warn!("web process terminated ({reason:?}); reloading");
                    view.reload();
                }
            });
        })?;
        Ok(())
    }
}
