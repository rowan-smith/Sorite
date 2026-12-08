//! 004K startup breakdown, first stage: a bare Wry window.
//!
//! The same windowing (tao) and WebView (Wry over WebKitGTK) that Tauri uses,
//! with no Tauri, no React, no CodeMirror and no core: a static page that
//! reports through the IPC handler once two animation frames have run, the
//! same `ready` definition as the candidate's `--perf-startup`. Prints one
//! JSON line and exits.
//!
//! `cargo run --release --example bare_wry` (Linux, X11 or Wayland display).

use std::time::Instant;

use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>bare</title></head>
<body><p>bare Wry window</p><script>
window.ipc.postMessage("script");
requestAnimationFrame(() => requestAnimationFrame(() => window.ipc.postMessage("ready")));
</script></body></html>"#;

enum UserEvent {
    Mark(String),
}

fn main() {
    let start = Instant::now();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("bare Wry")
        .with_inner_size(tao::dpi::LogicalSize::new(1200.0, 800.0))
        .build(&event_loop)
        .expect("window");
    let window_ms = start.elapsed().as_secs_f64() * 1000.0;

    #[cfg(target_os = "linux")]
    let builder = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("tao window has a GTK box");
        move |b: WebViewBuilder| b.build_gtk(vbox)
    };
    #[cfg(not(target_os = "linux"))]
    let builder = |b: WebViewBuilder| b.build(&window);

    let webview = builder(
        WebViewBuilder::new()
            .with_html(PAGE)
            .with_ipc_handler(move |request| {
                let _ = proxy.send_event(UserEvent::Mark(request.body().clone()));
            }),
    )
    .expect("webview");
    let webview_ms = start.elapsed().as_secs_f64() * 1000.0;

    let mut script_ms = 0.0;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep = &webview;
        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::UserEvent(UserEvent::Mark(name)) => {
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                if name == "script" {
                    script_ms = ms;
                } else if name == "ready" {
                    let memory = ide_core::metrics::process_tree_memory(std::process::id());
                    println!(
                        "{{\"metric\":\"startup\",\"frontend\":\"bare-wry\",\"window_ms\":{window_ms:.1},\"webview_ms\":{webview_ms:.1},\"script_ms\":{script_ms:.1},\"ready_ms\":{ms:.1},\"processes\":{},\"pss_kib\":{}}}",
                        memory.as_ref().map_or(0, |m| m.processes.len()),
                        memory
                            .and_then(|m| m.total_pss_kib())
                            .map_or_else(|| "null".into(), |v| v.to_string()),
                    );
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    });
}
