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
    if args.version {
        // Before any window, engine check or session (038).
        println!("{}", sorite_web::app::version_line());
        return;
    }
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
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    system_dialogs::setup(app);
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let _ = app;
    Ok(())
}

/// Native dialogs on macOS (NSAlert, NSOpenPanel) and Windows (task
/// dialog, folder picker) through `rfd`, on the main thread and modal to
/// the main window. As on Linux, the button that grants is never the
/// default: Cancel comes first, so Return or Enter and Escape cancel, and
/// only a click on the named button (or its access key) accepts.
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod system_dialogs {
    use std::sync::Mutex;

    use sorite_web::app::{DialogAnswer, DialogRequest, Host};
    use tauri::Manager;

    pub fn setup(app: &mut tauri::App<tauri::Wry>) {
        let handle = app.handle().clone();
        let _ = app
            .state::<Host>()
            .dialogs
            .set(Box::new(move |request, done| show(&handle, request, done)));
    }

    fn show(
        app: &tauri::AppHandle<tauri::Wry>,
        request: DialogRequest,
        done: Box<dyn FnOnce(DialogAnswer) + Send>,
    ) {
        let window = app.get_webview_window("main");
        let slot = std::sync::Arc::new(Mutex::new(Some(done)));
        let on_main = slot.clone();
        let posted = app.run_on_main_thread(move || {
            let Some(done) = on_main.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                return;
            };
            done(answer(window.as_ref(), request));
        });
        if posted.is_err()
            && let Some(done) = slot.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            done(DialogAnswer::Unavailable("the window is gone".into()));
        }
    }

    fn answer(
        window: Option<&tauri::WebviewWindow<tauri::Wry>>,
        request: DialogRequest,
    ) -> DialogAnswer {
        match request {
            DialogRequest::PickFolder { title, start } => {
                let mut dialog = rfd::FileDialog::new().set_title(title);
                if let Some(start) = start {
                    dialog = dialog.set_directory(start);
                }
                if let Some(window) = window {
                    dialog = dialog.set_parent(window);
                }
                DialogAnswer::Folder(dialog.pick_folder())
            }
            DialogRequest::Confirm {
                title,
                message,
                accept,
            } => {
                // rfd's first button is the default (Return/Enter) one and
                // a button titled "Cancel" takes Escape: Cancel goes first.
                // Escape on Windows answers `Cancel`, never the label.
                let mut dialog = rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Warning)
                    .set_title(title)
                    .set_description(message)
                    .set_buttons(rfd::MessageButtons::OkCancelCustom(
                        "Cancel".into(),
                        accept.clone(),
                    ));
                if let Some(window) = window {
                    dialog = dialog.set_parent(window);
                }
                let result = dialog.show();
                DialogAnswer::Confirmed(
                    accept != "Cancel" && result == rfd::MessageDialogResult::Custom(accept),
                )
            }
            DialogRequest::PickFile {
                title,
                start,
                extension,
            } => {
                let mut dialog = rfd::FileDialog::new().set_title(title);
                // No extension: any file (an executable has none on Unix).
                if !extension.is_empty() {
                    dialog = dialog.add_filter("Sorite workspace", &[extension.as_str()]);
                }
                if let Some(start) = start {
                    dialog = dialog.set_directory(start);
                }
                if let Some(window) = window {
                    dialog = dialog.set_parent(window);
                }
                DialogAnswer::File(dialog.pick_file())
            }
            DialogRequest::SaveFile {
                title,
                start,
                name,
                extension,
            } => {
                let mut dialog = rfd::FileDialog::new()
                    .set_title(title)
                    .set_file_name(name)
                    .add_filter("Sorite workspace", &[extension.as_str()]);
                if let Some(start) = start {
                    dialog = dialog.set_directory(start);
                }
                if let Some(window) = window {
                    dialog = dialog.set_parent(window);
                }
                DialogAnswer::File(dialog.save_file())
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use sorite_web::app::{Args, DialogAnswer, DialogRequest, EngineReport, Host};
    use sorite_web::renderer::{ProbeCache, decide, find_gpu, inaccessible_render_nodes};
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
        let node = find_gpu(
            Path::new("/dev/dri"),
            Path::new("/sys/class/drm"),
            Path::new("/dev/dxg"),
        );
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
        let locked = inaccessible_render_nodes(Path::new("/dev/dri"));
        if !locked.is_empty() {
            renderer.reason.push_str(&format!(
                "; {} exist but this user cannot open them (membership of the `render` group is the usual fix; Mesa's DRM and EGL permission warnings come from these)",
                locked.join(", ")
            ));
        }
        // One line a user can act on, next to Mesa's and GTK's own
        // warnings (which name no cause or fix).
        eprintln!(
            "sorite: renderer {} ({}); GPU device {}; display {}",
            if renderer.software {
                "software compositing"
            } else {
                "GPU compositing"
            },
            renderer.reason,
            node.as_ref().map_or_else(
                || "none".to_owned(),
                |n| format!(
                    "{} ({})",
                    n.name,
                    n.driver.as_deref().unwrap_or("driver unknown")
                )
            ),
            display_kind()
        );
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

    /// Wayland or X11 (and WSLg), for the renderer line.
    fn display_kind() -> String {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let x11 = std::env::var_os("DISPLAY").is_some();
        let backend = std::env::var("GDK_BACKEND").ok();
        let wsl = std::env::var_os("WSL_DISTRO_NAME").is_some()
            || std::fs::read_to_string("/proc/sys/kernel/osrelease")
                .is_ok_and(|r| r.to_ascii_lowercase().contains("microsoft"));
        let mut kind = match (wayland, x11) {
            (true, true) => "Wayland (X11 also available)".to_owned(),
            (true, false) => "Wayland".to_owned(),
            (false, true) => "X11".to_owned(),
            (false, false) => "none".to_owned(),
        };
        if let Some(b) = backend {
            kind.push_str(&format!(", GDK_BACKEND={b}"));
        }
        if wsl {
            kind.push_str(", WSL");
        }
        kind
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
        let dialog_app = app.handle().clone();
        let _ = app
            .state::<Host>()
            .dialogs
            .set(Box::new(move |request, done| {
                show_dialog(&dialog_app, request, done)
            }));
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

    /// Native GTK dialogs, modal to the main window, on the GTK thread.
    fn show_dialog(
        app: &tauri::AppHandle<tauri::Wry>,
        request: DialogRequest,
        done: Box<dyn FnOnce(DialogAnswer) + Send>,
    ) {
        let window = app.get_webview_window("main");
        // `done` moves to the GTK thread; if that fails it comes back here.
        let slot = std::sync::Arc::new(Mutex::new(Some(done)));
        let on_gtk = slot.clone();
        let posted = app.run_on_main_thread(move || {
            use gtk::prelude::*;
            let Some(done) = on_gtk.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                return;
            };
            let parent = window.and_then(|w| w.gtk_window().ok());
            let done = std::cell::RefCell::new(Some(done));
            let answer = move |a: DialogAnswer| {
                if let Some(done) = done.borrow_mut().take() {
                    done(a);
                }
            };
            match request {
                DialogRequest::PickFolder { title, start } => {
                    let chooser = gtk::FileChooserDialog::with_buttons(
                        Some(title.as_str()),
                        parent.as_ref(),
                        gtk::FileChooserAction::SelectFolder,
                        &[
                            ("Cancel", gtk::ResponseType::Cancel),
                            ("Open", gtk::ResponseType::Accept),
                        ],
                    );
                    chooser.set_modal(true);
                    if let Some(start) = &start {
                        chooser.set_current_folder(start);
                    }
                    chooser.set_default_response(gtk::ResponseType::Accept);
                    chooser.connect_response(move |chooser, response| {
                        let folder = (response == gtk::ResponseType::Accept)
                            .then(|| chooser.filename())
                            .flatten();
                        answer(DialogAnswer::Folder(folder));
                        chooser.close();
                    });
                    chooser.show_all();
                }
                DialogRequest::Confirm {
                    title,
                    message,
                    accept,
                } => {
                    let dialog = gtk::MessageDialog::new(
                        parent.as_ref(),
                        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
                        gtk::MessageType::Warning,
                        gtk::ButtonsType::None,
                        &message,
                    );
                    dialog.set_title(&title);
                    // Mnemonics: Alt+C cancels, Alt+<first letter> accepts.
                    dialog.add_button("_Cancel", gtk::ResponseType::Cancel);
                    dialog.add_button(&format!("_{accept}"), gtk::ResponseType::Accept);
                    // Enter or Escape alone never accepts.
                    dialog.set_default_response(gtk::ResponseType::Cancel);
                    dialog.connect_response(move |dialog, response| {
                        answer(DialogAnswer::Confirmed(
                            response == gtk::ResponseType::Accept,
                        ));
                        dialog.close();
                    });
                    dialog.show_all();
                }
                DialogRequest::PickFile {
                    title,
                    start,
                    extension,
                } => {
                    let chooser = file_chooser(
                        &title,
                        parent.as_ref(),
                        gtk::FileChooserAction::Open,
                        "Open",
                        start.as_deref(),
                        &extension,
                    );
                    chooser.connect_response(move |chooser, response| {
                        let file = (response == gtk::ResponseType::Accept)
                            .then(|| chooser.filename())
                            .flatten();
                        answer(DialogAnswer::File(file));
                        chooser.close();
                    });
                    chooser.show_all();
                }
                DialogRequest::SaveFile {
                    title,
                    start,
                    name,
                    extension,
                } => {
                    let chooser = file_chooser(
                        &title,
                        parent.as_ref(),
                        gtk::FileChooserAction::Save,
                        "Save",
                        start.as_deref(),
                        &extension,
                    );
                    chooser.set_current_name(&name);
                    chooser.set_do_overwrite_confirmation(true);
                    chooser.connect_response(move |chooser, response| {
                        let file = (response == gtk::ResponseType::Accept)
                            .then(|| chooser.filename())
                            .flatten();
                        answer(DialogAnswer::File(file));
                        chooser.close();
                    });
                    chooser.show_all();
                }
            }
        });
        if posted.is_err()
            && let Some(done) = slot.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            done(DialogAnswer::Unavailable("the window is gone".into()));
        }
    }

    /// A modal file chooser showing only `*.extension` files.
    fn file_chooser(
        title: &str,
        parent: Option<&gtk::ApplicationWindow>,
        action: gtk::FileChooserAction,
        accept: &str,
        start: Option<&Path>,
        extension: &str,
    ) -> gtk::FileChooserDialog {
        use gtk::prelude::*;
        let chooser = gtk::FileChooserDialog::with_buttons(
            Some(title),
            parent,
            action,
            &[
                ("Cancel", gtk::ResponseType::Cancel),
                (accept, gtk::ResponseType::Accept),
            ],
        );
        chooser.set_modal(true);
        if let Some(start) = start {
            chooser.set_current_folder(start);
        }
        let filter = gtk::FileFilter::new();
        filter.add_pattern(&format!("*.{extension}"));
        filter.set_name(Some(&format!("Sorite workspaces (*.{extension})")));
        chooser.add_filter(filter);
        chooser.set_default_response(gtk::ResponseType::Accept);
        chooser
    }
}
