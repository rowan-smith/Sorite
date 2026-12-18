//! What the host does the same way on every platform: the page it
//! serves, the engine's rules, and the channel. Each platform supplies
//! its window (`platform::Surface`), its main loop, its sandbox check and
//! how the engine spells the page's address (`platform::to_engine`,
//! `platform::from_engine`).

use std::borrow::Cow;
use std::cell::RefCell;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ide_preview_channel::page::{self, PageEvent, Theme};
use ide_preview_channel::panel;
use ide_preview_channel::{
    FromHost, Limits, RateLimit, Sandbox, Target, ToHost, read_line, scheme_answer,
};

use crate::Mode;
use crate::platform::{self, Surface};

/// The page being served, shared with the engine's scheme handler.
pub(crate) type Served = Arc<Mutex<String>>;

pub(crate) struct Host {
    pub(crate) mode: Mode,
    pub(crate) surface: Surface,
    pub(crate) view: wry::WebView,
    pub(crate) served: Served,
    /// The theme of the loaded page; a new theme reloads it.
    theme: Option<Theme>,
    /// The generation the page is loading, reported once loaded.
    loading: Option<u64>,
    /// What to bring into view once the page has loaded.
    pending: Option<Target>,
    loaded: bool,
    page_limit: RateLimit,
}

impl Host {
    pub(crate) fn new(mode: Mode, surface: Surface, view: wry::WebView, served: Served) -> Self {
        Self {
            mode,
            surface,
            view,
            served,
            theme: None,
            loading: None,
            pending: None,
            loaded: false,
            page_limit: RateLimit::new(Instant::now()),
        }
    }
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

/// Write one message to the workbench. Messages are short and checked.
pub(crate) fn say(message: &FromHost) {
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

/// A refusal's reason, cut to the channel's limit on a character boundary.
pub(crate) fn reason(mut text: String) -> String {
    let mut end = text.len().min(Limits::MAX_REASON);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

/// Greet the workbench. A refused host loads nothing: it waits for its
/// input to close and the caller ends it. Returns whether it may go on.
pub(crate) fn greet(sandbox: Sandbox) -> bool {
    let refused = matches!(sandbox, Sandbox::Refused { .. });
    say(&FromHost::Hello {
        version: ide_preview_channel::VERSION,
        sandbox,
    });
    if refused {
        let mut stdin = std::io::stdin().lock();
        while let Ok(Some(_)) = read_line(&mut stdin, Limits::MAX_TO_HOST_LINE) {}
    }
    !refused
}

/// Read the workbench's messages on their own thread and hand each to
/// the main loop with `deliver`; `closed` runs once the input ends. A
/// message that breaks the channel's rules ends the host. Nothing polls.
pub(crate) fn read_messages(
    deliver: impl Fn(ToHost) + Send + 'static,
    closed: impl FnOnce() + Send + 'static,
) {
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        loop {
            let message = match read_line(&mut stdin, Limits::MAX_TO_HOST_LINE) {
                Ok(Some(line)) => ToHost::decode(&line),
                Ok(None) => break,
                Err(e) => Err(e),
            };
            match message {
                Ok(m) => deliver(m),
                Err(e) => {
                    eprintln!("preview host: ended for {e}");
                    std::process::exit(2);
                }
            }
        }
        closed();
    });
}

/// The engine's settings for `mode`, the same on every platform: one
/// scheme, one address, one policy; nothing kept, no tools, no other
/// windows, and the page's only way out is the IPC handler.
pub(crate) fn builder<'a>(
    builder: wry::WebViewBuilder<'a>,
    mode: &Mode,
    served: &Served,
) -> wry::WebViewBuilder<'a> {
    let panel = matches!(mode, Mode::Panel(_));
    let serving = served.clone();
    // A panel host never registers the preview's scheme.
    let (scheme, policy, script) = if panel {
        (panel::SCHEME, panel::POLICY, panel::SCRIPT)
    } else {
        (page::SCHEME, page::CONTENT_POLICY, page::SCRIPT)
    };
    // A panel's own origin: `sorite-panel://<extension id>`.
    let url = page_url(mode);
    let (serves, loads, extension) = (url.clone(), url, mode.clone());
    builder
        // Incognito: the data store lives in memory in this process only,
        // so nothing is kept and no other host's page can read it.
        .with_incognito(true)
        .with_devtools(false)
        .with_hotkeys_zoom(false)
        .with_clipboard(false)
        .with_back_forward_navigation_gestures(false)
        .with_initialization_script(script)
        .with_custom_protocol(scheme.into(), move |_, request| {
            let answer = scheme_answer(&request.uri().to_string(), &serves, policy);
            let body = if answer.page {
                serving.lock().map(|s| s.clone()).unwrap_or_default()
            } else {
                String::new()
            };
            let mut response = wry::http::Response::builder().status(answer.status);
            for (name, value) in answer.headers {
                response = response.header(name, value);
            }
            response
                .body(Cow::Owned(body.into_bytes()))
                .unwrap_or_else(|_| wry::http::Response::new(Cow::Borrowed(&[][..])))
        })
        .with_navigation_handler(move |to| {
            let to = platform::from_engine(&to);
            match &extension {
                Mode::Panel(id) => panel::navigation_allowed(&to, id),
                Mode::Preview => page::navigation_allowed(&to),
            }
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
            if matches!(event, wry::PageLoadEvent::Finished) && platform::from_engine(&at) == loads
            {
                with_host(loaded);
            }
        })
}

/// The one address `mode`'s page is served at, as the channel spells it.
fn page_url(mode: &Mode) -> String {
    match mode {
        Mode::Panel(id) => panel::page_url(id),
        Mode::Preview => page::PAGE_URL.to_owned(),
    }
}

/// Keep the host for the main loop's messages.
pub(crate) fn install(host: Host) {
    HOST.with(|h| *h.borrow_mut() = Some(host));
}

/// Drop the host (its WebView first), before the process ends.
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) fn uninstall() {
    HOST.with(|h| drop(h.borrow_mut().take()));
}

pub(crate) fn with_host(f: impl FnOnce(&mut Host)) {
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
        if allowed && !matches!(event, PageEvent::Missing(_)) {
            host.surface.return_keys();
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

/// Load `mode`'s page (again), however the engine spells its address.
fn load(host: &Host) {
    let _ = host
        .view
        .load_url(&platform::to_engine(&page_url(&host.mode)));
}

pub(crate) fn handle(message: ToHost) {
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
            load(host);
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
        } => host.surface.place(parent, x, y, width, height),
        ToHost::Visible { shown } => host.surface.visible(shown),
        ToHost::Focus => host.surface.focus(&host.view),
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
    load(host);
}

fn page_background(theme: &Theme) -> wry::RGBA {
    let hex = |i: usize| {
        u8::from_str_radix(theme.background.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0)
    };
    (hex(1), hex(3), hex(5), 255)
}
