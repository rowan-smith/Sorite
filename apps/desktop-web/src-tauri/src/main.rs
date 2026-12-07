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
    sorite_web::app::run_with(
        tauri::Builder::default(),
        args,
        process_start,
        apply_renderer,
    );
}

/// Apply the choice to the main window's WebView (Tauri 2 host, a
/// `SetupHook`). Other platforms keep their WebView's default.
fn apply_renderer(app: &mut tauri::App<tauri::Wry>) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    {
        use tauri::Manager;
        let host = app.state::<sorite_web::app::Host>();
        let software = sorite_web::renderer::use_software(
            host.args.renderer,
            sorite_web::renderer::has_render_node(std::path::Path::new("/dev/dri")),
        );
        let label = if software { "software" } else { "default" };
        host.mark(&format!("renderer_{label}"));
        if software && let Some(window) = app.get_webview_window("main") {
            window.with_webview(|platform| {
                use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};
                if let Some(settings) = platform.inner().settings() {
                    settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
                }
            })?;
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
    Ok(())
}
