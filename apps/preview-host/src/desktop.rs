//! The preview host on Windows (WebView2) and macOS (WKWebView), through
//! the product's Wry and a Tao window (ADR 0084).
//!
//! Neither platform lets one process place its window inside another's
//! without weakening the boundary, so the host is always a window of its
//! own beside the workbench: the presentation fallback the platform
//! amendment accepts. The boundary is the same as on Linux: the engine
//! never enters the workbench, one host per preview or extension, nothing
//! kept, and the engine's own sandbox around every web process.
//!
//! The window does not take the keyboard when it appears: it accepts
//! focus only when the workbench hands it over ([`ToHost::Focus`]) and
//! stops again when the page hands it back (a click or Escape), the same
//! rule as the embedded Linux preview.

use std::sync::{Arc, Mutex};

use ide_preview_channel::{Sandbox, ToHost};
use tao::dpi::{LogicalSize, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Window, WindowBuilder};

use crate::Mode;
use crate::host::{self, Host, Served};

/// What the input thread hands the main loop.
enum Wake {
    Message(Box<ToHost>),
    Closed,
}

/// The host's own window.
pub(crate) struct Surface {
    window: Window,
    /// The first placement sizes the window like the workbench's tab;
    /// after that the user's size is kept.
    sized: bool,
}

/// WebView2 serves a custom scheme only through its `http://<scheme>.`
/// work-around; the channel and the page rules use the scheme's own
/// spelling ([`from_engine`]).
#[cfg(target_os = "windows")]
pub(crate) fn to_engine(url: &str) -> String {
    use ide_preview_channel::{page, panel};
    for scheme in [page::SCHEME, panel::SCHEME] {
        if let Some(rest) = url.strip_prefix(&format!("{scheme}://")) {
            return format!("http://{scheme}.{rest}");
        }
    }
    url.to_owned()
}

/// The engine's address in the channel's spelling: only the exact
/// work-around prefix of a scheme this host knows is turned back.
#[cfg(target_os = "windows")]
pub(crate) fn from_engine(url: &str) -> String {
    use ide_preview_channel::{page, panel};
    for scheme in [page::SCHEME, panel::SCHEME] {
        if let Some(rest) = url.strip_prefix(&format!("http://{scheme}.")) {
            return format!("{scheme}://{rest}");
        }
    }
    url.to_owned()
}

/// WKWebView loads custom schemes as they are written.
#[cfg(target_os = "macos")]
pub(crate) fn to_engine(url: &str) -> String {
    url.to_owned()
}

/// WKWebView reports custom schemes as they are written.
#[cfg(target_os = "macos")]
pub(crate) fn from_engine(url: &str) -> String {
    url.to_owned()
}

/// Variables that change which WebView2 runtime runs, with which
/// switches (`--no-sandbox` among them), where it keeps data, or attach a
/// script debugger. The host refuses to start an engine under any of
/// them rather than guess what they do.
#[cfg(target_os = "windows")]
fn engine_overrides(vars: impl Iterator<Item = String>) -> Vec<String> {
    let mut found: Vec<String> = vars
        .filter(|name| name.to_ascii_uppercase().starts_with("WEBVIEW2_"))
        .collect();
    found.sort();
    found
}

/// Why WebView2 cannot host an extension panel yet: a panel runs its own
/// script, and WebRTC sends UDP (a STUN request) that neither the content
/// policy nor the host's proxy stops. Measured on a hosted runner with
/// `--force-webrtc-ip-handling-policy=disable_non_proxied_udp`: the
/// hostile page's STUN request still reached a loopback listener.
#[cfg(target_os = "windows")]
pub(crate) const PANELS_REFUSED: &str = "Extension panels are not available on Windows yet: \
     WebView2 lets a page's script send network traffic (WebRTC) that Sorite cannot stop.";

/// macOS: the same finding with WKWebView. WebKit has no public switch
/// that turns WebRTC off, the content policy does not cover it, and on a
/// hosted runner the hostile page's STUN request reached a loopback
/// listener. The preview runs no page script, so it is unaffected.
#[cfg(target_os = "macos")]
pub(crate) const PANELS_REFUSED: &str = "Extension panels are not available on macOS yet: \
     WebKit lets a page's script send network traffic (WebRTC) that Sorite cannot stop.";

#[cfg(target_os = "windows")]
fn sandbox_state(mode: &Mode) -> Sandbox {
    if matches!(mode, Mode::Panel(_)) {
        return Sandbox::Refused {
            reason: PANELS_REFUSED.into(),
        };
    }
    let overrides = engine_overrides(std::env::vars_os().filter_map(|(k, _)| k.into_string().ok()));
    if !overrides.is_empty() {
        return Sandbox::Refused {
            reason: host::reason(format!(
                "Previews need WebView2's own renderer sandbox, and {} may change how WebView2 runs.\nUnset it to show previews.",
                overrides.join(", ")
            )),
        };
    }
    match wry::webview_version() {
        Ok(version) => Sandbox::Enforced {
            how: format!(
                "WebView2 {version}: the renderer sandbox for every web process, one browser process per host"
            ),
        },
        Err(e) => Sandbox::Refused {
            reason: host::reason(format!(
                "Previews need the Microsoft Edge WebView2 Runtime, which was not found ({e})."
            )),
        },
    }
}

#[cfg(target_os = "macos")]
fn sandbox_state(mode: &Mode) -> Sandbox {
    if matches!(mode, Mode::Panel(_)) {
        return Sandbox::Refused {
            reason: PANELS_REFUSED.into(),
        };
    }
    match wry::webview_version() {
        Ok(version) => Sandbox::Enforced {
            how: format!("WebKit {version}: the WebContent sandbox for every web process"),
        },
        Err(e) => Sandbox::Refused {
            reason: host::reason(format!("WebKit is not available ({e}).")),
        },
    }
}

/// WebView2's switches. Besides Wry's defaults: every request that
/// leaves the browser goes to a proxy that is never there (loopback
/// included), and WebRTC may use no UDP outside it. The page's own
/// scheme is answered inside the browser before any proxy. A navigation
/// the host refuses can otherwise still reach the network first (seen on
/// a hosted runner: the refused `location.href` was requested).
#[cfg(target_os = "windows")]
pub(crate) const BROWSER_ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
     --proxy-server=http://127.0.0.1:9 --proxy-bypass-list=<-loopback> \
     --force-webrtc-ip-handling-policy=disable_non_proxied_udp --no-pings";

#[cfg(target_os = "windows")]
fn engine_builder(builder: wry::WebViewBuilder<'_>) -> wry::WebViewBuilder<'_> {
    use wry::WebViewBuilderExtWindows;
    builder.with_additional_browser_args(BROWSER_ARGUMENTS)
}

#[cfg(target_os = "macos")]
fn engine_builder(builder: wry::WebViewBuilder<'_>) -> wry::WebViewBuilder<'_> {
    builder
}

/// Where this host's engine keeps the files it needs while it runs. On
/// Windows each host has its own folder, so each has its own WebView2
/// browser process and no two hosts share one; it is removed when the
/// host ends. WKWebView keeps nothing (its data store is in memory).
fn data_folder() -> Option<std::path::PathBuf> {
    if cfg!(target_os = "windows") {
        Some(
            std::env::temp_dir()
                .join("sorite-webview")
                .join(std::process::id().to_string()),
        )
    } else {
        None
    }
}

pub(crate) fn run(mode: Mode) {
    if !host::greet(sandbox_state(&mode)) {
        return;
    }
    let mut event_loop = EventLoopBuilder::<Wake>::with_user_event().build();
    let title = match &mode {
        Mode::Preview => "Markdown Preview".to_owned(),
        Mode::Panel(id) => format!("Extension panel: {id}"),
    };
    let window = match WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(640.0, 720.0))
        .with_visible(false)
        .with_focused(false)
        .with_focusable(false)
        .build(&event_loop)
    {
        Ok(window) => window,
        Err(e) => {
            eprintln!("preview host: no window: {e}");
            std::process::exit(3);
        }
    };
    let folder = data_folder();
    let mut context = wry::WebContext::new(folder.clone());
    let served: Served = Arc::new(Mutex::new(String::new()));
    let view = match host::builder(
        engine_builder(wry::WebViewBuilder::new_with_web_context(&mut context)),
        &mode,
        &served,
    )
    .build(&window)
    {
        Ok(view) => view,
        Err(e) => {
            eprintln!("preview host: {e}");
            std::process::exit(4);
        }
    };
    let surface = Surface {
        window,
        sized: false,
    };
    host::install(Host::new(mode, surface, view, served));
    let (messages, closed) = (event_loop.create_proxy(), event_loop.create_proxy());
    host::read_messages(
        move |m| {
            let _ = messages.send_event(Wake::Message(Box::new(m)));
        },
        move || {
            let _ = closed.send_event(Wake::Closed);
        },
    );
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(Wake::Message(m)) => host::handle(*m),
            Event::UserEvent(Wake::Closed) => *flow = ControlFlow::Exit,
            // Closing the window hides it; the workbench decides when the
            // host ends.
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => host::with_host(|h| h.surface.visible(false)),
            _ => {}
        }
    });
    host::uninstall();
    drop(context);
    if let Some(folder) = folder {
        remove_soon(&folder);
    }
}

/// Remove the engine's folder once its browser process lets go of it,
/// trying for a short while (the workbench ends a host that lingers).
fn remove_soon(folder: &std::path::Path) {
    for _ in 0..20 {
        if std::fs::remove_dir_all(folder).is_ok() || !folder.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

impl Surface {
    pub(crate) fn visible(&mut self, shown: bool) {
        self.window.set_visible(shown);
    }

    pub(crate) fn focus(&mut self, view: &wry::WebView) {
        self.window.set_focusable(true);
        self.window.set_focus();
        let _ = view.focus();
    }

    /// The page handed the keyboard back: the window stops taking it; the
    /// workbench raises its own window when it hears `FocusReturn`.
    pub(crate) fn return_keys(&mut self) {
        self.window.set_focusable(false);
    }

    /// A window of its own: the workbench's parent window is not used;
    /// the first placement gives the window the tab's size.
    pub(crate) fn place(
        &mut self,
        _parent: Option<u64>,
        _x: i32,
        _y: i32,
        width: u32,
        height: u32,
    ) {
        if !self.sized {
            self.sized = true;
            self.window
                .set_inner_size(PhysicalSize::new(width.max(1), height.max(1)));
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use ide_preview_channel::{page, panel};

    #[test]
    fn addresses_go_to_the_engine_and_back_unchanged() {
        for url in [page::PAGE_URL.to_owned(), panel::page_url("acme.one")] {
            let engine = to_engine(&url);
            assert!(engine.starts_with("http://"), "{engine}");
            assert_eq!(from_engine(&engine), url);
        }
        // Anything else is left as it is, so it fails the page rules.
        for other in [
            "https://example.com/",
            "http://sorite-panelx.acme/",
            "file:///c:/x",
        ] {
            assert_eq!(from_engine(other), other);
        }
    }

    #[test]
    fn any_webview2_override_is_reported() {
        let found = engine_overrides(
            [
                "PATH",
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                "webview2_user_data_folder",
            ]
            .into_iter()
            .map(String::from),
        );
        assert_eq!(
            found,
            [
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                "webview2_user_data_folder"
            ]
        );
    }
}
