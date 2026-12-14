//! The preview host on Linux: GTK and WebKitGTK through the patched Wry.

use std::borrow::Cow;
use std::cell::RefCell;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gtk::prelude::*;
use ide_preview_channel::page::{self, PageEvent, Theme};
use ide_preview_channel::panel;
use ide_preview_channel::{
    FromHost, Limits, RateLimit, Sandbox, Target, ToHost, VERSION, read_line,
};
use wry::WebViewBuilderExtUnix;

use crate::Mode;
use crate::sandbox;

/// The page being served, shared with the engine's scheme handler.
type Served = Arc<Mutex<String>>;

struct Host {
    mode: Mode,
    window: gtk::Window,
    view: wry::WebView,
    served: Served,
    /// The theme of the loaded page; a new theme reloads it.
    theme: Option<Theme>,
    /// The generation the page is loading, reported once loaded.
    loading: Option<u64>,
    /// What to bring into view once the page has loaded.
    pending: Option<Target>,
    loaded: bool,
    shown: bool,
    embedded: Option<u64>,
    /// The workbench window this preview is placed in.
    parent: Option<gtk::gdk::Window>,
    page_limit: RateLimit,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

/// Write one message to the workbench. Messages are short and checked.
fn say(message: &FromHost) {
    let mut out = std::io::stdout().lock();
    if out
        .write_all(message.encode().as_bytes())
        .and_then(|()| out.flush())
        .is_err()
    {
        // The workbench is gone.
        std::process::exit(0);
    }
}

fn sandbox_state() -> Sandbox {
    let state = sandbox::preflight_current(std::env::var_os(sandbox::DISABLE_ENV).is_some());
    match state {
        Ok(sandbox::SandboxState::On) => Sandbox::Enforced {
            how: "bubblewrap and seccomp for every web process".into(),
        },
        Ok(sandbox::SandboxState::Flatpak) => Sandbox::Enforced {
            how: "the Flatpak portal's sub-sandbox".into(),
        },
        Ok(sandbox::SandboxState::OffByUser) => Sandbox::Refused {
            reason: format!(
                "Previews need the web process sandbox, and {} turns it off.\nUnset it to show previews.",
                sandbox::DISABLE_ENV
            ),
        },
        Ok(sandbox::SandboxState::NotApplicable) => Sandbox::Refused {
            reason: "No sandbox for this engine.".into(),
        },
        Err(problem) => {
            let mut reason = problem.diagnostics();
            let mut end = reason.len().min(Limits::MAX_REASON);
            while !reason.is_char_boundary(end) {
                end -= 1;
            }
            reason.truncate(end);
            Sandbox::Refused { reason }
        }
    }
}

pub fn run(mode: Mode) {
    let sandbox = sandbox_state();
    let refused = matches!(sandbox, Sandbox::Refused { .. });
    say(&FromHost::Hello {
        version: VERSION,
        sandbox,
    });
    if refused {
        // Load nothing; wait to be ended.
        let mut stdin = std::io::stdin().lock();
        while let Ok(Some(_)) = read_line(&mut stdin, Limits::MAX_TO_HOST_LINE) {}
        return;
    }
    let _ = wry::set_engine_options(wry::EngineOptions {
        sandbox: true,
        // Previews are light; software compositing keeps them working on
        // machines and virtual displays without a GPU.
        disable_hardware_acceleration: true,
    });
    if gtk::init().is_err() {
        eprintln!("preview host: no display");
        std::process::exit(3);
    }
    if let Err(e) = build(mode) {
        eprintln!("preview host: {e}");
        std::process::exit(4);
    }
    // Messages from the workbench, read on their own thread and handed
    // to the main loop. Nothing polls.
    std::thread::spawn(|| {
        let mut stdin = std::io::stdin().lock();
        loop {
            let message = match read_line(&mut stdin, Limits::MAX_TO_HOST_LINE) {
                Ok(Some(line)) => ToHost::decode(&line),
                Ok(None) => break,
                Err(e) => Err(e),
            };
            match message {
                Ok(m) => gtk::glib::MainContext::default().invoke(move || handle(m)),
                Err(e) => {
                    eprintln!("preview host: ended for {e}");
                    std::process::exit(2);
                }
            }
        }
        gtk::glib::MainContext::default().invoke(gtk::main_quit);
    });
    gtk::main();
}

fn build(mode: Mode) -> Result<(), String> {
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    let panel = matches!(mode, Mode::Panel(_));
    match &mode {
        Mode::Preview => window.set_title("Markdown Preview"),
        Mode::Panel(id) => window.set_title(&format!("Extension panel: {id}")),
    }
    window.set_default_size(640, 720);
    window.connect_delete_event(|window, _| {
        // Closing the separate window hides it; the workbench decides
        // when the host ends.
        window.hide();
        gtk::glib::Propagation::Stop
    });
    let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
    window.add(&container);
    let served: Served = Arc::new(Mutex::new(String::new()));
    let serving = served.clone();
    // One scheme, one address, one policy: the preview's or the panel's.
    // A panel host never registers the preview's scheme.
    let (scheme, policy, script) = if panel {
        (panel::SCHEME, panel::POLICY, panel::SCRIPT)
    } else {
        (page::SCHEME, page::CONTENT_POLICY, page::SCRIPT)
    };
    // A panel's own origin: `sorite-panel://<extension id>`.
    let url = match &mode {
        Mode::Panel(id) => panel::page_url(id),
        Mode::Preview => page::PAGE_URL.to_owned(),
    };
    let (serves, loads, extension) = (url.clone(), url, mode.clone());
    let view = wry::WebViewBuilder::new()
        // Incognito: the data store lives in memory in this process only,
        // so nothing is kept and no other host's page can read it.
        .with_incognito(true)
        .with_devtools(false)
        .with_hotkeys_zoom(false)
        .with_clipboard(false)
        .with_back_forward_navigation_gestures(false)
        .with_initialization_script(script)
        .with_custom_protocol(scheme.into(), move |_, request| {
            let asked = request.uri().to_string();
            let (status, body) = if asked == serves {
                (200, serving.lock().map(|s| s.clone()).unwrap_or_default())
            } else {
                (404, String::new())
            };
            wry::http::Response::builder()
                .status(status)
                .header("Content-Type", "text/html; charset=utf-8")
                .header("Content-Security-Policy", policy)
                .header("Cache-Control", "no-store")
                .body(Cow::Owned(body.into_bytes()))
                .unwrap_or_else(|_| wry::http::Response::new(Cow::Borrowed(&[][..])))
        })
        .with_navigation_handler(move |to| match &extension {
            Mode::Panel(id) => panel::navigation_allowed(&to, id),
            Mode::Preview => page::navigation_allowed(&to),
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_ipc_handler(move |request| {
            if panel {
                panel_message(request.body());
            } else {
                page_message(request.body());
            }
        })
        .with_on_page_load_handler(move |event, at| {
            if matches!(event, wry::PageLoadEvent::Finished) && at == loads {
                with_host(loaded);
            }
        })
        .build_gtk(&container)
        .map_err(|e| e.to_string())?;
    HOST.with(|h| {
        *h.borrow_mut() = Some(Host {
            mode,
            window,
            view,
            served,
            theme: None,
            loading: None,
            pending: None,
            loaded: false,
            shown: false,
            embedded: None,
            parent: None,
            page_limit: RateLimit::new(Instant::now()),
        });
    });
    Ok(())
}

fn with_host(f: impl FnOnce(&mut Host)) {
    HOST.with(|h| {
        if let Some(host) = h.borrow_mut().as_mut() {
            f(host);
        }
    });
}

fn loaded(host: &mut Host) {
    host.loaded = true;
    if let Some(target) = host.pending.take() {
        reveal(host, &target);
    }
    if let Some(generation) = host.loading.take() {
        say(&FromHost::Ready { generation });
    }
}

fn reveal(host: &Host, target: &Target) {
    let script = match target {
        Target::Block { src } => page::reveal_block(*src),
        Target::Anchor { id } => page::reveal_anchor(id),
    };
    let _ = host.view.evaluate_script(&script);
}

/// A message from the untrusted page: read, limited, passed on.
fn page_message(body: &str) {
    let Some(event) = page::page_event(body) else {
        return;
    };
    let mut allowed = false;
    with_host(|host| {
        allowed = host.page_limit.take(Instant::now()).is_ok();
        // A click or Escape hands the keyboard back to the workbench (a
        // click moves its caret; Escape leaves the preview), as the
        // WebView workbench's preview does.
        if allowed
            && !matches!(event, PageEvent::Missing(_))
            && let Some(parent) = &host.parent
        {
            host.window.set_accept_focus(false);
            parent.focus(0);
            keys_to_workbench(host, true);
        }
    });
    if !allowed {
        // The page speaks too fast: drop it, never the channel.
        return;
    }
    say(&match event {
        PageEvent::Clicked(src) => FromHost::Clicked { src },
        PageEvent::Link(dest) => FromHost::Link { dest },
        PageEvent::Missing(id) => FromHost::NoAnchor { id },
        PageEvent::Escape => FromHost::FocusReturn,
    });
}

/// A message from an extension's panel page: bounded and rate limited,
/// then passed on as opaque text. Too fast or too long: dropped.
fn panel_message(body: &str) {
    let Some(data) = panel::from_page(body) else {
        return;
    };
    let mut allowed = false;
    with_host(|host| allowed = host.page_limit.take(Instant::now()).is_ok());
    if allowed {
        say(&FromHost::PanelMessage { data });
    }
}

fn handle(message: ToHost) {
    with_host(|host| match message {
        // Each mode takes only its own pages.
        ToHost::Show { .. } | ToHost::Reveal { .. } if host.mode != Mode::Preview => {}
        ToHost::Panel { .. } | ToHost::PanelMessage { .. } if host.mode == Mode::Preview => {}
        ToHost::Panel { generation, html } => {
            if let Ok(mut served) = host.served.lock() {
                *served = panel::document(&html);
            }
            host.loaded = false;
            host.loading = Some(generation);
            if let Mode::Panel(id) = &host.mode {
                let _ = host.view.load_url(&panel::page_url(id));
            }
        }
        ToHost::PanelMessage { data } => {
            if host.loaded {
                let _ = host.view.evaluate_script(&panel::deliver(&data));
            }
        }
        ToHost::Show {
            generation,
            html,
            theme,
            reveal: wanted,
        } => show(host, generation, &html, theme, wanted),
        ToHost::Reveal { target } => {
            if host.loaded {
                reveal(host, &target);
            } else {
                host.pending = Some(target);
            }
        }
        ToHost::Place {
            parent,
            x,
            y,
            width,
            height,
        } => place(host, parent, x, y, width, height),
        ToHost::Visible { shown } => {
            host.shown = shown;
            if shown {
                host.window.show_all();
            } else {
                host.window.hide();
            }
        }
        ToHost::Focus => {
            keys_to_workbench(host, false);
            host.window.set_accept_focus(true);
            host.window.present();
            if let Some(own) = host.window.window() {
                own.focus(0);
            }
            let _ = host.view.focus();
        }
        ToHost::Ping { n } => say(&FromHost::Pong { n }),
    });
}

fn show(host: &mut Host, generation: u64, html: &str, theme: Theme, wanted: Option<u64>) {
    let same_theme = host.theme.as_ref() == Some(&theme);
    if same_theme && host.loaded {
        // Same page, new body: replace it in place so the scroll position
        // stays. The body is inert (the core escapes every character) and
        // the content policy refuses scripts in it either way.
        let body = serde_json::to_string(html).unwrap_or_else(|_| "\"\"".into());
        let _ = host.view.evaluate_script(&format!(
            "(function(){{var m=document.querySelector('main');if(m)m.innerHTML={body};}})()"
        ));
        if let Some(src) = wanted {
            reveal(host, &Target::Block { src });
        }
        say(&FromHost::Ready { generation });
        return;
    }
    if let Ok(mut served) = host.served.lock() {
        *served = page::document(html, &theme);
    }
    let background = page_background(&theme);
    let _ = host.view.set_background_color(background);
    host.theme = Some(theme);
    host.loaded = false;
    host.loading = Some(generation);
    host.pending = wanted.map(|src| Target::Block { src });
    let _ = host.view.load_url(page::PAGE_URL);
}

fn page_background(theme: &Theme) -> wry::RGBA {
    let hex = |i: usize| {
        u8::from_str_radix(theme.background.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0)
    };
    (hex(1), hex(3), hex(5), 255)
}

fn place(host: &mut Host, parent: Option<u64>, x: i32, y: i32, width: u32, height: u32) {
    let scale = host.window.scale_factor().max(1);
    let logical = |v: i32| v / scale;
    let (w, h) = (logical(width as i32).max(1), logical(height as i32).max(1));
    match parent {
        Some(xid) if host.embedded != Some(xid) => {
            if let Some(parent) = embed(host, xid) {
                host.embedded = Some(xid);
                host.parent = Some(parent);
            }
        }
        None if host.embedded.is_some() => {
            // Leaving an embedding is not supported; the workbench starts
            // a new host for a separate window.
        }
        _ => {}
    }
    host.window.resize(w, h);
    if host.embedded.is_some()
        && let Some(gdk) = host.window.window()
    {
        gdk.move_resize(logical(x), logical(y), w, h);
    }
}

/// Put the preview's window inside the workbench's X11 window.
fn embed(host: &Host, xid: u64) -> Option<gtk::gdk::Window> {
    let display = gtk::gdk::Display::default()?;
    // Not X11 (Wayland): the preview stays a window of its own.
    let display = display.downcast::<gdkx11::X11Display>().ok()?;
    host.window.set_decorated(false);
    host.window.set_skip_taskbar_hint(true);
    host.window.set_skip_pager_hint(true);
    // The keyboard stays with the workbench until it hands it over
    // ([`ToHost::Focus`]); a click in the page does not take it.
    host.window.set_accept_focus(false);
    host.window.realize();
    let own = host.window.window()?;
    let parent = gdkx11::X11Window::foreign_new_for_display(&display, xid);
    let parent: gtk::gdk::Window = parent.upcast();
    own.reparent(&parent, 0, 0);
    keys_to_workbench(host, true);
    Some(parent)
}

/// Under X11 a key goes to the window under the pointer when it is inside
/// the focused window, so a page under a resting pointer would swallow
/// the workbench's typing. While the workbench has the keyboard, the
/// preview's window does not select key events, and they pass on to the
/// workbench window that holds it.
fn keys_to_workbench(host: &Host, workbench: bool) {
    let Some(own) = host.window.window() else {
        return;
    };
    let keys = gtk::gdk::EventMask::KEY_PRESS_MASK | gtk::gdk::EventMask::KEY_RELEASE_MASK;
    let events = own.events();
    own.set_events(if workbench {
        events - keys
    } else {
        events | keys
    });
}
