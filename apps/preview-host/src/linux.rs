//! The preview host on Linux: GTK and WebKitGTK through the patched Wry.
//! On X11 the host's window is placed inside the workbench window; on
//! Wayland it is a window of its own (ADR 0084).

use std::sync::{Arc, Mutex};

use gtk::prelude::*;
use ide_preview_channel::Sandbox;
use wry::WebViewBuilderExtUnix;

use crate::Mode;
use crate::host::{self, Host, Served};
use crate::sandbox;

/// WebKitGTK loads custom schemes as they are written.
pub(crate) fn to_engine(url: &str) -> String {
    url.to_owned()
}

/// WebKitGTK reports custom schemes as they are written.
pub(crate) fn from_engine(url: &str) -> String {
    url.to_owned()
}

/// The host's window: separate, or placed inside the workbench's.
pub(crate) struct Surface {
    window: gtk::Window,
    embedded: Option<u64>,
    /// The workbench window this preview is placed in.
    parent: Option<gtk::gdk::Window>,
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
        Err(problem) => Sandbox::Refused {
            reason: host::reason(problem.diagnostics()),
        },
    }
}

pub fn run(mode: Mode) {
    if !host::greet(sandbox_state()) {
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
    host::read_messages(
        |m| gtk::glib::MainContext::default().invoke(move || host::handle(m)),
        || gtk::glib::MainContext::default().invoke(gtk::main_quit),
    );
    gtk::main();
}

fn build(mode: Mode) -> Result<(), String> {
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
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
    let view = host::builder(wry::WebViewBuilder::new(), &mode, &served)
        .build_gtk(&container)
        .map_err(|e| e.to_string())?;
    let surface = Surface {
        window,
        embedded: None,
        parent: None,
    };
    host::install(Host::new(mode, surface, view, served));
    Ok(())
}

impl Surface {
    pub(crate) fn visible(&mut self, shown: bool) {
        if shown {
            self.window.show_all();
        } else {
            self.window.hide();
        }
    }

    pub(crate) fn focus(&mut self, view: &wry::WebView) {
        keys_to_workbench(&self.window, false);
        self.window.set_accept_focus(true);
        self.window.present();
        if let Some(own) = self.window.window() {
            own.focus(0);
        }
        let _ = view.focus();
    }

    /// A click or Escape in the page: an embedded preview gives the
    /// keyboard back to the workbench window it is placed in.
    pub(crate) fn return_keys(&mut self) {
        if let Some(parent) = &self.parent {
            self.window.set_accept_focus(false);
            parent.focus(0);
            keys_to_workbench(&self.window, true);
        }
    }

    pub(crate) fn place(&mut self, parent: Option<u64>, x: i32, y: i32, width: u32, height: u32) {
        let scale = self.window.scale_factor().max(1);
        let logical = |v: i32| v / scale;
        let (w, h) = (logical(width as i32).max(1), logical(height as i32).max(1));
        match parent {
            Some(xid) if self.embedded != Some(xid) => {
                if let Some(parent) = embed(&self.window, xid) {
                    self.embedded = Some(xid);
                    self.parent = Some(parent);
                }
            }
            None if self.embedded.is_some() => {
                // Leaving an embedding is not supported; the workbench starts
                // a new host for a separate window.
            }
            _ => {}
        }
        self.window.resize(w, h);
        if self.embedded.is_some()
            && let Some(gdk) = self.window.window()
        {
            gdk.move_resize(logical(x), logical(y), w, h);
        }
    }
}

/// Put the preview's window inside the workbench's X11 window.
fn embed(window: &gtk::Window, xid: u64) -> Option<gtk::gdk::Window> {
    let display = gtk::gdk::Display::default()?;
    // Not X11 (Wayland): the preview stays a window of its own.
    let display = display.downcast::<gdkx11::X11Display>().ok()?;
    window.set_decorated(false);
    window.set_skip_taskbar_hint(true);
    window.set_skip_pager_hint(true);
    // The keyboard stays with the workbench until it hands it over
    // ([`ToHost::Focus`]); a click in the page does not take it.
    window.set_accept_focus(false);
    window.realize();
    let own = window.window()?;
    let parent = gdkx11::X11Window::foreign_new_for_display(&display, xid);
    let parent: gtk::gdk::Window = parent.upcast();
    own.reparent(&parent, 0, 0);
    keys_to_workbench(window, true);
    Some(parent)
}

/// Under X11 a key goes to the window under the pointer when it is inside
/// the focused window, so a page under a resting pointer would swallow
/// the workbench's typing. While the workbench has the keyboard, the
/// preview's window does not select key events, and they pass on to the
/// workbench window that holds it.
fn keys_to_workbench(window: &gtk::Window, workbench: bool) {
    let Some(own) = window.window() else {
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
