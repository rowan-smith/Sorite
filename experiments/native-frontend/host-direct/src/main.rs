//! The editor view in a bare winit window, presented through softbuffer.
//!
//! Stage C7: what do retained rendering, damage tracking and a separately
//! composed caret cost and save? The same binary can run each technique:
//!
//! * default: only changed bands are redrawn and presented; a caret blink
//!   touches the caret rectangle only.
//! * `--full-redraw`: every frame redraws and presents the whole window,
//!   as an immediate-mode host does. A blink is then a whole frame.
//!
//! There is no toolkit here: no widgets, no clipboard, no accessibility.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use core_bridge::session::Session;
use editor_view::raster::{Damage, Order, Retained};
use editor_view::{Action, Motion};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

struct Args {
    files: Vec<PathBuf>,
    config: Option<PathBuf>,
    full_redraw: bool,
    blink_forever: bool,
    no_blink: bool,
    perf_typing: Option<usize>,
    perf_startup: bool,
    /// Show a terminal of the core in this folder in place of an editor.
    terminal: Option<PathBuf>,
    perf_flood: bool,
}

fn args() -> Args {
    let mut a = Args { files: Vec::new(), config: None, full_redraw: false, blink_forever: false, no_blink: false, perf_typing: None, perf_startup: false, terminal: None, perf_flood: false };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--config" => a.config = it.next().map(PathBuf::from),
            "--full-redraw" => a.full_redraw = true,
            "--blink-forever" => a.blink_forever = true,
            "--no-blink" => a.no_blink = true,
            "--perf-typing" => a.perf_typing = it.next().and_then(|n| n.parse().ok()),
            "--perf-startup" => a.perf_startup = true,
            "--terminal" => a.terminal = it.next().map(PathBuf::from),
            "--perf-terminal-flood" => a.perf_flood = true,
            other => a.files.push(PathBuf::from(other)),
        }
    }
    a
}

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
}

/// A terminal of the core, drawn by an editor view over its screen.
struct Term {
    id: core_bridge::term::TerminalId,
    view: editor_view::View,
    scene: editor_view::Scene,
    screen: Option<core_bridge::term::ScreenSnapshot>,
    version: u64,
    /// Flood test: when the command was sent, frames drawn since.
    flood: Option<(Instant, u64)>,
}

struct Host {
    args: Args,
    term: Option<Term>,
    start: Instant,
    proxy: EventLoopProxy<()>,
    session: Option<Session>,
    gfx: Option<Gfx>,
    retained: Retained,
    mods: ModifiersState,
    focused: bool,
    pointer: PhysicalPosition<f64>,
    pressed: bool,
    last_press: Option<(Instant, u8)>,
    dirty: bool,
    caret_on: bool,
    frames: u64,
    // measurements
    samples: Vec<[f64; 4]>,
    pixels: Vec<u64>,
}

fn stats(v: &mut [f64]) -> String {
    if v.is_empty() {
        return "null".into();
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| v[((v.len() as f64 - 1.0) * p).round() as usize];
    format!("{{\"median_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},\"max_ms\":{:.3}}}", q(0.5), q(0.95), q(0.99), v[v.len() - 1])
}

impl Host {
    fn size(&self) -> PhysicalSize<u32> {
        self.gfx.as_ref().map_or(PhysicalSize::new(1, 1), |g| g.window.inner_size())
    }

    fn act(&mut self, action: Action) {
        if let Some(s) = &mut self.session {
            s.act(action);
            self.dirty = true;
        }
    }

    /// Draw what changed and present it. Returns milliseconds spent on the
    /// scene, on the surface and on presenting, and the pixels redrawn.
    fn frame(&mut self) -> ([f64; 3], u64) {
        let size = self.size();
        let (Some(session), Some(gfx)) = (&mut self.session, &mut self.gfx) else { return ([0.0; 3], 0) };
        let (w, h) = (size.width.max(1), size.height.max(1));
        let t0 = Instant::now();
        if let Some(term) = &mut self.term {
            // The terminal's screen is read only when it changed.
            if let Some(t) = session.ide.terminal(term.id) {
                let version = t.version();
                if term.screen.is_none() || version != term.version {
                    term.screen = Some(t.snapshot());
                    term.version = version;
                }
            }
            if let Some(screen) = &term.screen {
                let src = core_bridge::term::TermSource { screen, version: term.version };
                term.view.set_size(w as f32, h as f32);
                let (row, column) = (screen.cursor.0 as usize, screen.cursor.1 as usize);
                let byte = screen.rows.get(row).map_or(0, |r| r.char_indices().nth(column).map_or(r.len(), |c| c.0));
                term.view.set_selections(vec![editor_view::Sel::caret(editor_view::Pos::new(row, byte))]);
                term.view.paint(&mut session.shared, &src, &mut term.scene);
            }
            let t1 = Instant::now();
            let caret_on = self.focused && self.caret_on;
            let damage = self.retained.update(&term.scene, &session.shared.atlas, w, h, caret_on);
            let pixels = self.retained.last_pixels;
            let t2 = Instant::now();
            present(gfx, &self.retained, &damage, false);
            self.dirty = false;
            self.frames += 1;
            if let Some((_, frames)) = &mut term.flood {
                *frames += 1;
            }
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
            return ([ms(t0, t1), ms(t1, t2), ms(t2, Instant::now())], pixels);
        }
        session.paint(w as f32, h as f32);
        let t1 = Instant::now();
        if self.args.full_redraw {
            // Forget what is on the surface: everything is drawn again.
            self.retained = Retained::new(Order::Bgrx, session.shared.style.row_h as u32);
        }
        let caret_on = self.focused && self.caret_on;
        let damage = self.retained.update(&session.scene, &session.shared.atlas, w, h, caret_on);
        let pixels = self.retained.last_pixels;
        let t2 = Instant::now();
        present(gfx, &self.retained, &damage, self.args.full_redraw);
        let t3 = Instant::now();
        self.dirty = false;
        self.frames += 1;
        if let Some((x, y, cw, ch)) = session.caret_rect() {
            gfx.window.set_ime_cursor_area(PhysicalPosition::new(x as f64, y as f64), PhysicalSize::new(cw.max(1.0) as f64, ch as f64));
        }
        let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
        ([ms(t0, t1), ms(t1, t2), ms(t2, t3)], pixels)
    }

    /// The caret phase changed: with a retained surface this touches the
    /// caret only; without one it is a whole frame.
    fn blink(&mut self, on: bool) {
        self.caret_on = on;
        if self.args.full_redraw {
            self.dirty = true;
            return;
        }
        if let Some(gfx) = &mut self.gfx {
            let damage = self.retained.set_caret(on && self.focused);
            if !damage.is_empty() {
                present(gfx, &self.retained, &damage, false);
            }
        }
    }

    fn perf_typing(&mut self, event_loop: &ActiveEventLoop, n: usize) {
        // Settle first: syntax highlighting arrives from the core's worker.
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until {
            if let Some(s) = &mut self.session {
                s.poll();
            }
            self.frame();
            std::thread::sleep(Duration::from_millis(20));
        }
        for i in 0..n {
            let t = Instant::now();
            self.act(Action::Text(((b'a' + (i % 26) as u8) as char).to_string()));
            if let Some(s) = &mut self.session {
                s.poll();
            }
            let act_ms = t.elapsed().as_secs_f64() * 1000.0;
            let (ms, pixels) = self.frame();
            self.samples.push([act_ms + ms[0], ms[1], ms[2], t.elapsed().as_secs_f64() * 1000.0]);
            self.pixels.push(pixels);
        }
        let col = |k: usize| stats(&mut self.samples.iter().map(|s| s[k]).collect::<Vec<_>>());
        let size = self.size();
        let mut px = self.pixels.clone();
        px.sort_unstable();
        let (pss, anon, file) = core_bridge::slice::memory();
        println!(
            "{{\"metric\":\"typing\",\"technique\":\"{}\",\"window_pixels\":{},\"editor\":{},\"surface\":{},\"present\":{},\"frame_total\":{},\"pixels_redrawn_median\":{},\"pixels_redrawn_max\":{},\"own_pss_kib\":{pss},\"own_pss_anon_kib\":{anon},\"own_pss_file_kib\":{file},\"surface_bytes\":{}}}",
            if self.args.full_redraw { "full redraw" } else { "band damage" },
            u64::from(size.width) * u64::from(size.height),
            col(0),
            col(1),
            col(2),
            col(3),
            px[px.len() / 2],
            px[px.len() - 1],
            self.retained.bytes(),
        );
        event_loop.exit();
    }
}

fn present(gfx: &mut Gfx, retained: &Retained, damage: &[Damage], everything: bool) {
    let Ok(mut buffer) = gfx.surface.buffer_mut() else { return };
    let front = retained.front();
    let width = retained.width as usize;
    // A buffer that is not last frame's picture has to be filled whole.
    let whole = everything || buffer.age() != 1;
    let full = [Damage { x: 0, y: 0, w: retained.width, h: retained.height }];
    let rects: &[Damage] = if whole { &full } else { damage };
    for d in rects {
        for y in d.y as usize..(d.y + d.h) as usize {
            let row = y * width + d.x as usize;
            let src = &front[row * 4..(row + d.w as usize) * 4];
            for (o, p) in buffer[row..row + d.w as usize].iter_mut().zip(src.chunks_exact(4)) {
                *o = u32::from_le_bytes([p[0], p[1], p[2], 0]);
            }
        }
    }
    let rects: Vec<softbuffer::Rect> = rects
        .iter()
        .filter_map(|d| Some(softbuffer::Rect { x: d.x, y: d.y, width: NonZeroU32::new(d.w)?, height: NonZeroU32::new(d.h)? }))
        .collect();
    let _ = buffer.present_with_damage(&rects);
}

impl ApplicationHandler for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Sorite direct host (experiment)").with_inner_size(LogicalSize::new(1200.0, 800.0));
        let window = Rc::new(event_loop.create_window(attrs).expect("window"));
        window.set_ime_allowed(true);
        let context = softbuffer::Context::new(window.clone()).expect("context");
        let mut surface = softbuffer::Surface::new(&context, window.clone()).expect("surface");
        let size = window.inner_size();
        let _ = surface.resize(NonZeroU32::new(size.width.max(1)).unwrap(), NonZeroU32::new(size.height.max(1)).unwrap());
        let scale = window.scale_factor() as f32;
        let proxy = self.proxy.clone();
        let mut session = Session::new(self.args.config.clone(), (14.0 * scale).round(), Box::new(move || {
            let _ = proxy.send_event(());
        }));
        for f in &self.args.files {
            if let Err(e) = session.open(f) {
                eprintln!("{}: {e}", f.display());
            }
        }
        session.activate(0);
        self.retained = Retained::new(Order::Bgrx, session.shared.style.row_h as u32);
        if let Some(folder) = &self.args.terminal {
            let rows = (size.height as f32 / session.shared.style.row_h).floor().max(2.0) as u16;
            let cols = ((size.width as f32 - 80.0) / session.shared.char_w).floor().max(20.0) as u16;
            let opened = session.ide.open_workspace(folder).map_err(|e| e.to_string()).and_then(|()| session.ide.open_terminal(rows, cols));
            match opened {
                Ok(id) => self.term = Some(Term { id, view: editor_view::View::new(), scene: editor_view::Scene::default(), screen: None, version: 0, flood: None }),
                Err(e) => eprintln!("terminal: {e}"),
            }
        }
        self.session = Some(session);
        self.gfx = Some(Gfx { window, surface });
        self.dirty = true;
    }

    fn user_event(&mut self, _: &ActiveEventLoop, (): ()) {
        if self.session.as_mut().is_some_and(Session::poll) {
            self.dirty = true;
        }
        if let (Some(term), Some(session)) = (&self.term, &self.session)
            && session.ide.terminal(term.id).is_some_and(|t| t.version() != term.version)
        {
            self.dirty = true;
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(g) = &mut self.gfx {
                    let _ = g.surface.resize(NonZeroU32::new(size.width.max(1)).unwrap(), NonZeroU32::new(size.height.max(1)).unwrap());
                }
                self.dirty = true;
            }
            WindowEvent::RedrawRequested => {
                // The window system asks for the picture again.
                self.retained = Retained::new(Order::Bgrx, self.retained_band());
                self.dirty = true;
            }
            WindowEvent::Focused(f) => {
                self.focused = f;
                if let Some(s) = &mut self.session {
                    s.last_input = Instant::now();
                }
                self.caret_on = f;
                self.dirty = true;
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::Ime(Ime::Preedit(text, _)) => self.act(Action::Preedit(text)),
            WindowEvent::Ime(Ime::Commit(text)) => self.act(Action::Commit(text)),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && self.term.is_some() => {
                use core_bridge::term::{key_bytes, TermKey};
                let (ctrl, shift, alt) = (self.mods.control_key(), self.mods.shift_key(), self.mods.alt_key());
                let key = match &event.logical_key {
                    Key::Named(NamedKey::Enter) => Some(TermKey::Enter),
                    Key::Named(NamedKey::Backspace) => Some(TermKey::Backspace),
                    Key::Named(NamedKey::Tab) => Some(TermKey::Tab),
                    Key::Named(NamedKey::Escape) => Some(TermKey::Escape),
                    Key::Named(NamedKey::ArrowUp) => Some(TermKey::Up),
                    Key::Named(NamedKey::ArrowDown) => Some(TermKey::Down),
                    Key::Named(NamedKey::ArrowLeft) => Some(TermKey::Left),
                    Key::Named(NamedKey::ArrowRight) => Some(TermKey::Right),
                    Key::Character(c) if ctrl => c.chars().next().map(TermKey::Char),
                    _ => None,
                };
                if let (Some(term), Some(session)) = (&self.term, &self.session)
                    && let Some(t) = session.ide.terminal(term.id)
                {
                    let app = term.screen.as_ref().is_some_and(|s| s.application_cursor);
                    let bytes = key.and_then(|k| key_bytes(k, ctrl, alt, shift, app)).or_else(|| event.text.as_ref().map(|t| t.as_bytes().to_vec()));
                    if let Some(bytes) = bytes {
                        let _ = t.write(&bytes);
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let (ctrl, shift, alt) = (self.mods.control_key(), self.mods.shift_key(), self.mods.alt_key());
                let word = ctrl;
                let action = match &event.logical_key {
                    Key::Named(NamedKey::ArrowUp) if ctrl && alt => Some(Action::AddCaret(false)),
                    Key::Named(NamedKey::ArrowDown) if ctrl && alt => Some(Action::AddCaret(true)),
                    Key::Named(NamedKey::ArrowLeft) => Some(Action::Move(if word { Motion::WordLeft } else { Motion::Left }, shift)),
                    Key::Named(NamedKey::ArrowRight) => Some(Action::Move(if word { Motion::WordRight } else { Motion::Right }, shift)),
                    Key::Named(NamedKey::ArrowUp) => Some(Action::Move(Motion::Up, shift)),
                    Key::Named(NamedKey::ArrowDown) => Some(Action::Move(Motion::Down, shift)),
                    Key::Named(NamedKey::Home) => Some(Action::Move(if ctrl { Motion::DocStart } else { Motion::LineStart }, shift)),
                    Key::Named(NamedKey::End) => Some(Action::Move(if ctrl { Motion::DocEnd } else { Motion::LineEnd }, shift)),
                    Key::Named(NamedKey::PageUp) => Some(Action::Move(Motion::PageUp, shift)),
                    Key::Named(NamedKey::PageDown) => Some(Action::Move(Motion::PageDown, shift)),
                    Key::Named(NamedKey::Enter) => Some(Action::Newline),
                    Key::Named(NamedKey::Backspace) if ctrl => Some(Action::DeleteWordBack),
                    Key::Named(NamedKey::Backspace) => Some(Action::Backspace),
                    Key::Named(NamedKey::Delete) => Some(Action::Delete),
                    Key::Named(NamedKey::Tab) => Some(Action::Tab),
                    Key::Named(NamedKey::Escape) => Some(Action::Collapse),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("a") => Some(Action::SelectAll),
                    Key::Character(c) if ctrl && shift && c.eq_ignore_ascii_case("z") => Some(Action::Redo),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("z") => Some(Action::Undo),
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("y") => Some(Action::Redo),
                    _ if !ctrl && !alt => event.text.as_ref().filter(|t| !t.chars().any(char::is_control)).map(|t| Action::Text(t.to_string())),
                    _ => None,
                };
                if let Some(a) = action {
                    self.caret_on = true;
                    self.act(a);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = position;
                if self.pressed {
                    self.act(Action::Drag { x: position.x as f32, y: position.y as f32 });
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.pressed = state == ElementState::Pressed;
                if self.pressed {
                    let now = Instant::now();
                    let clicks = match self.last_press {
                        Some((t, n)) if now - t < Duration::from_millis(400) => n % 3 + 1,
                        _ => 1,
                    };
                    self.last_press = Some((now, clicks));
                    self.act(Action::Press { x: self.pointer.x as f32, y: self.pointer.y as f32, extend: self.mods.shift_key(), add: self.mods.alt_key(), clicks });
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 60.0, y * 60.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
                };
                self.act(Action::Scroll { dx: -dx, dy: -dy });
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(n) = self.args.perf_typing.take() {
            self.perf_typing(event_loop, n);
            return;
        }
        if self.dirty {
            self.frame();
            if self.args.perf_startup && self.frames == 1 {
                let (pss, anon, file) = core_bridge::slice::memory();
                println!(
                    "{{\"metric\":\"startup\",\"first_frame_presented_ms\":{:.1},\"own_pss_kib\":{pss},\"own_pss_anon_kib\":{anon},\"own_pss_file_kib\":{file}}}",
                    self.start.elapsed().as_secs_f64() * 1000.0
                );
                event_loop.exit();
            }
        }
        if self.args.perf_flood
            && let (Some(term), Some(session)) = (&mut self.term, &self.session)
            && let Some(t) = session.ide.terminal(term.id)
        {
            match term.flood {
                // The shell has drawn its prompt and has been quiet.
                None if self.start.elapsed() > Duration::from_secs(3) => {
                    let _ = t.write(b"seq 1 200000; echo flood-$((40+2))\r");
                    term.flood = Some((Instant::now(), 0));
                }
                Some((since, frames)) if term.screen.as_ref().is_some_and(|s| s.rows.iter().any(|r| r.contains("flood-42"))) && !self.dirty => {
                    let (pss, anon, file) = core_bridge::slice::memory();
                    println!(
                        "{{\"metric\":\"terminal_flood\",\"lines\":200000,\"until_shown_ms\":{:.1},\"frames\":{frames},\"own_pss_kib\":{pss},\"own_pss_anon_kib\":{anon},\"own_pss_file_kib\":{file}}}",
                        since.elapsed().as_secs_f64() * 1000.0
                    );
                    event_loop.exit();
                    return;
                }
                _ => {}
            }
        }
        // One timer: the next change of the caret phase, only while the
        // window has focus and the caret still blinks.
        let now = Instant::now();
        let wait = self.session.as_ref().and_then(|s| {
            if !self.focused || self.args.no_blink {
                return None;
            }
            let since = now.saturating_duration_since(s.last_input);
            if !self.args.blink_forever && since >= Duration::from_secs(10) {
                return None;
            }
            let phase = Duration::from_millis(530);
            let into = Duration::from_millis((since.as_millis() % phase.as_millis()) as u64);
            Some((since.as_millis() / phase.as_millis()).is_multiple_of(2)).map(|on| (on, phase - into))
        });
        match wait {
            Some((on, next)) => {
                if on != self.caret_on {
                    self.blink(on);
                    if self.dirty {
                        self.frame();
                    }
                }
                event_loop.set_control_flow(ControlFlow::WaitUntil(now + next + Duration::from_millis(1)));
            }
            None => {
                if self.focused && !self.caret_on {
                    self.blink(true);
                    if self.dirty {
                        self.frame();
                    }
                }
                if self.args.perf_flood {
                    // The test polls its own end condition.
                    event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(5)));
                } else {
                    event_loop.set_control_flow(ControlFlow::Wait);
                }
            }
        }
    }
}

impl Host {
    fn retained_band(&self) -> u32 {
        self.session.as_ref().map_or(20, |s| s.shared.style.row_h as u32)
    }
}

fn main() {
    let start = Instant::now();
    let event_loop = EventLoop::<()>::with_user_event().build().expect("event loop");
    let mut host = Host {
        term: None,
        args: args(),
        start,
        proxy: event_loop.create_proxy(),
        session: None,
        gfx: None,
        retained: Retained::new(Order::Bgrx, 20),
        mods: ModifiersState::empty(),
        focused: false,
        pointer: PhysicalPosition::new(0.0, 0.0),
        pressed: false,
        last_press: None,
        dirty: false,
        caret_on: false,
        frames: 0,
        samples: Vec::new(),
        pixels: Vec::new(),
    };
    event_loop.run_app(&mut host).expect("run");
}
