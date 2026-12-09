//! Stage C1: the comparison slice in Iced 0.14. A file tree, tabs, a
//! docked bottom panel, theme tokens and the editor view, on the shared
//! session. The same slice exists for egui and Slint.
//!
//! How the editor is embedded: Iced's renderer can fill rectangles and
//! draw whole images, but it cannot draw from a caller's glyph atlas
//! without a custom GPU primitive (its `shader` widget, wgpu only). The
//! editor is therefore a custom widget that shows the retained software
//! surface as one image, replaced whenever the surface changes.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use core_bridge::session::Session;
use core_bridge::slice::{Panel, Tokens, Tree, DARK};
use editor_view::raster::{Order, Retained};
use editor_view::{Action, Motion};
use iced::advanced::image::Renderer as ImageRenderer;
use iced::advanced::widget::{tree, Tree as WidgetTree, Widget};
use iced::advanced::{layout, mouse, renderer, Clipboard, Layout, Shell};
use iced::futures::channel::mpsc;
use iced::widget::{button, column, container, image, row, scrollable, space, text};
use iced::{keyboard, window, Background, Color, Element, Event, Length, Rectangle, Size, Subscription, Task};

#[derive(Debug, Clone)]
enum Message {
    Editor(Action),
    EditorSize(f32, f32),
    EditorFocus(bool),
    WindowFocus(bool),
    Blink,
    Wake,
    TreeScrolled(f32, f32),
    TreeRow(usize),
    PanelScrolled(f32, f32),
    Tab(usize),
    ToggleTree,
    TogglePanel,
}

struct State {
    session: RefCell<Session>,
    retained: Retained,
    frame: Option<image::Handle>,
    size: (f32, f32),
    tree: RefCell<Tree>,
    panel: Panel,
    tokens: Tokens,
    show_tree: bool,
    show_panel: bool,
    tree_scroll: (f32, f32),
    panel_scroll: (f32, f32),
    editor_focus: bool,
    window_focus: bool,
    caret_on: bool,
}

static WAKE: OnceLock<(mpsc::UnboundedSender<()>, Mutex<Option<mpsc::UnboundedReceiver<()>>>)> = OnceLock::new();
static ARGS: OnceLock<(Option<PathBuf>, Vec<PathBuf>)> = OnceLock::new();

fn col(rgb: [u8; 3]) -> Color {
    Color::from_rgb8(rgb[0], rgb[1], rgb[2])
}

impl State {
    fn boot() -> (Self, Task<Message>) {
        let (config, files) = ARGS.get().cloned().unwrap_or_default();
        let wake = WAKE.get_or_init(|| {
            let (tx, rx) = mpsc::unbounded();
            (tx, Mutex::new(Some(rx)))
        });
        let tx = wake.0.clone();
        let mut session = Session::new(config, 14.0, Box::new(move || drop(tx.unbounded_send(()))));
        for f in &files {
            let _ = session.open(f);
        }
        session.activate(0);
        let root = files.first().and_then(|f| f.parent()).map_or_else(|| PathBuf::from("."), PathBuf::from);
        let band = session.shared.style.row_h as u32;
        let state = Self {
            session: RefCell::new(session),
            retained: Retained::new(Order::Rgba, band),
            frame: None,
            size: (0.0, 0.0),
            tree: RefCell::new(Tree::new(&root)),
            panel: Panel::new(10_000),
            tokens: DARK,
            show_tree: true,
            show_panel: true,
            tree_scroll: (0.0, 600.0),
            panel_scroll: (0.0, 200.0),
            editor_focus: true,
            window_focus: true,
            caret_on: true,
        };
        (state, Task::none())
    }

    /// Bring the image up to the session. A new image is made only when
    /// the surface changed.
    fn refresh(&mut self) {
        let (w, h) = (self.size.0.floor().max(1.0) as u32, self.size.1.floor().max(1.0) as u32);
        let mut session = self.session.borrow_mut();
        if !session.paint(w as f32, h as f32) {
            self.frame = None;
            return;
        }
        let on = self.editor_focus && self.window_focus && self.caret_on;
        let damage = self.retained.update(&session.scene, &session.shared.atlas, w, h, on);
        if !damage.is_empty() || self.frame.is_none() {
            self.frame = Some(image::Handle::from_rgba(w, h, self.retained.front().to_vec()));
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Editor(action) => {
                self.caret_on = true;
                self.session.borrow_mut().act(action);
            }
            Message::EditorSize(w, h) => self.size = (w, h),
            Message::EditorFocus(f) => self.editor_focus = f,
            Message::WindowFocus(f) => {
                self.window_focus = f;
                self.session.borrow_mut().last_input = Instant::now();
            }
            Message::Blink => {
                let (on, _) = self.session.borrow().caret_phase(Instant::now());
                self.caret_on = on;
            }
            Message::Wake => {
                self.session.borrow_mut().poll();
            }
            Message::TreeScrolled(y, h) => self.tree_scroll = (y, h),
            Message::PanelScrolled(y, h) => self.panel_scroll = (y, h),
            Message::TreeRow(i) => {
                let file = self.tree.borrow_mut().activate(i);
                if let Some(file) = file {
                    let _ = self.session.borrow_mut().open(&file);
                }
            }
            Message::Tab(i) => self.session.borrow_mut().activate(i),
            Message::ToggleTree => self.show_tree = !self.show_tree,
            Message::TogglePanel => self.show_panel = !self.show_panel,
        }
        self.refresh();
        Task::none()
    }

    /// A virtualised list: only the rows in view exist as widgets; space
    /// stands in for the rest.
    fn virtual_rows<'a>(
        &self,
        count: usize,
        scroll: (f32, f32),
        on_scroll: fn(f32, f32) -> Message,
        row_at: impl Fn(usize) -> Element<'a, Message>,
    ) -> Element<'a, Message> {
        let h = self.tokens.row_height;
        let first = ((scroll.0 / h).floor() as usize).min(count);
        let last = (first + (scroll.1 / h).ceil() as usize + 2).min(count);
        let mut rows = column![space().height(first as f32 * h)];
        for i in first..last {
            rows = rows.push(row_at(i));
        }
        rows = rows.push(space().height((count - last) as f32 * h));
        scrollable(rows.width(Length::Fill))
            .on_scroll(move |v| on_scroll(v.absolute_offset().y, v.bounds().height))
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    }

    fn view(&self) -> Element<'_, Message> {
        let t = self.tokens;
        let fill = |rgb: [u8; 3]| move |_: &iced::Theme| container::Style { background: Some(Background::Color(col(rgb))), ..Default::default() };
        let flat = move |active: bool| {
            move |_: &iced::Theme, status: button::Status| button::Style {
                background: Some(Background::Color(col(if active {
                    t.editor
                } else if matches!(status, button::Status::Hovered) {
                    t.hover
                } else {
                    t.panel
                }))),
                text_color: col(if active { t.text } else { t.muted }),
                ..Default::default()
            }
        };

        let session = self.session.borrow();
        let mut tabs = row![].height(t.tab_height);
        for i in 0..session.tabs.len() {
            tabs = tabs.push(button(text(session.title(i)).size(t.font_size)).style(flat(session.active == Some(i))).on_press(Message::Tab(i)));
        }
        drop(session);

        let editor: Element<'_, Message> = Element::new(Editor { frame: self.frame.clone(), focused: self.editor_focus, caret: self.session.borrow_mut().caret_rect() });
        let mut main = column![container(tabs).width(Length::Fill).style(fill(t.panel)), editor];
        if self.show_panel {
            let lines = &self.panel;
            let list = self.virtual_rows(lines.lines.len(), self.panel_scroll, Message::PanelScrolled, |i| {
                container(text(lines.line(i).to_owned()).size(t.font_size).color(col(t.muted))).height(t.row_height).padding([0, 8]).into()
            });
            main = main.push(
                container(column![container(text("Problems").size(t.font_size).color(col(t.text))).padding([2, 8]), list])
                    .height(t.panel_height)
                    .width(Length::Fill)
                    .style(fill(t.panel)),
            );
        }
        let mut root = row![];
        if self.show_tree {
            let rows: Vec<_> = self.tree.borrow_mut().rows().to_vec();
            let count = rows.len();
            let list = self.virtual_rows(count, self.tree_scroll, Message::TreeScrolled, move |i| {
                let r = &rows[i];
                let mark = if r.dir { if r.expanded { "v " } else { "> " } } else { "  " };
                button(text(format!("{mark}{}", r.name)).size(t.font_size))
                    .style(flat(false))
                    .padding([0.0, 8.0 + r.depth as f32 * t.indent])
                    .height(t.row_height)
                    .width(Length::Fill)
                    .on_press(Message::TreeRow(i))
                    .into()
            });
            root = root.push(container(list).width(t.tree_width).height(Length::Fill).style(fill(t.panel)));
        }
        container(root.push(main)).style(fill(t.window)).width(Length::Fill).height(Length::Fill).into()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run(|| {
                let rx = WAKE.get().and_then(|w| w.1.lock().ok()?.take());
                iced::futures::StreamExt::map(rx.unwrap_or_else(|| mpsc::unbounded().1), |()| Message::Wake)
            }),
            iced::event::listen_with(|event, _, _| match event {
                Event::Window(window::Event::Focused) => Some(Message::WindowFocus(true)),
                Event::Window(window::Event::Unfocused) => Some(Message::WindowFocus(false)),
                Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Character(c), modifiers, .. }) if modifiers.command() && c.as_str() == "b" => {
                    Some(Message::ToggleTree)
                }
                Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Character(c), modifiers, .. }) if modifiers.command() && c.as_str() == "j" => {
                    Some(Message::TogglePanel)
                }
                _ => None,
            }),
        ];
        // One timer, only while the caret blinks.
        let (_, blinking) = self.session.borrow().caret_phase(Instant::now());
        if self.editor_focus && self.window_focus && (blinking || !self.caret_on) {
            subs.push(iced::time::every(Duration::from_millis(265)).map(|_| Message::Blink));
        }
        Subscription::batch(subs)
    }
}

/// The editor as an Iced widget: shows the current image and turns Iced's
/// events into editor actions.
struct Editor {
    frame: Option<image::Handle>,
    focused: bool,
    caret: Option<(f32, f32, f32, f32)>,
}

#[derive(Default)]
struct EditorState {
    size: Size,
    pressed: bool,
    last_press: Option<(Instant, u8)>,
}

impl<Theme, Renderer> Widget<Message, Theme, Renderer> for Editor
where
    Renderer: ImageRenderer<Handle = image::Handle>,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<EditorState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(EditorState::default())
    }

    fn layout(&mut self, _: &mut WidgetTree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(&self, _: &WidgetTree, renderer: &mut Renderer, _: &Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, _: &Rectangle) {
        let bounds = layout.bounds();
        if let Some(handle) = &self.frame {
            // Loaded here so that the frame is drawn now and not one
            // frame late.
            let _ = renderer.load_image(handle);
            let size = renderer.measure_image(handle).map_or(bounds.size(), |s| Size::new(s.width as f32, s.height as f32));
            let mut img = iced::advanced::image::Image::new(handle.clone());
            img.filter_method = image::FilterMethod::Nearest;
            renderer.draw_image(img, Rectangle::new(bounds.position(), size), bounds);
        }
    }

    fn update(
        &mut self,
        tree: &mut WidgetTree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<EditorState>();
        let bounds = layout.bounds();
        if state.size != bounds.size() {
            state.size = bounds.size();
            shell.publish(Message::EditorSize(bounds.width, bounds.height));
        }
        let at = cursor.position_in(bounds);
        match event {
            Event::Window(window::Event::RedrawRequested(_)) => {
                if self.focused
                    && let Some((x, y, w, h)) = self.caret
                {
                    let cursor = Rectangle::new(iced::Point::new(bounds.x + x, bounds.y + y), Size::new(w.max(1.0), h));
                    shell.request_input_method(&iced::advanced::input_method::InputMethod::Enabled {
                        cursor,
                        purpose: iced::advanced::input_method::Purpose::Normal,
                        preedit: None::<iced::advanced::input_method::Preedit<&str>>,
                    });
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = at {
                    if !self.focused {
                        shell.publish(Message::EditorFocus(true));
                    }
                    let now = Instant::now();
                    let clicks = match state.last_press {
                        Some((t, n)) if now - t < Duration::from_millis(400) => n % 3 + 1,
                        _ => 1,
                    };
                    state.last_press = Some((now, clicks));
                    state.pressed = true;
                    shell.publish(Message::Editor(Action::Press { x: p.x, y: p.y, extend: false, add: false, clicks }));
                    shell.capture_event();
                } else if self.focused {
                    shell.publish(Message::EditorFocus(false));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => state.pressed = false,
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.pressed => {
                shell.publish(Message::Editor(Action::Drag { x: position.x - bounds.x, y: position.y - bounds.y }));
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if at.is_some() => {
                let (dx, dy) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 60.0, y * 60.0),
                    mouse::ScrollDelta::Pixels { x, y } => (*x, *y),
                };
                shell.publish(Message::Editor(Action::Scroll { dx: -dx, dy: -dy }));
                shell.capture_event();
            }
            Event::InputMethod(iced::advanced::input_method::Event::Preedit(text, _)) if self.focused => {
                shell.publish(Message::Editor(Action::Preedit(text.clone())));
            }
            Event::InputMethod(iced::advanced::input_method::Event::Commit(text)) if self.focused => {
                shell.publish(Message::Editor(Action::Commit(text.clone())));
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, text, .. }) if self.focused => {
                use keyboard::key::Named;
                use keyboard::Key;
                let (cmd, shift) = (modifiers.command(), modifiers.shift());
                let action = match key {
                    Key::Named(Named::ArrowLeft) => Some(Action::Move(if cmd { Motion::WordLeft } else { Motion::Left }, shift)),
                    Key::Named(Named::ArrowRight) => Some(Action::Move(if cmd { Motion::WordRight } else { Motion::Right }, shift)),
                    Key::Named(Named::ArrowUp) => Some(Action::Move(Motion::Up, shift)),
                    Key::Named(Named::ArrowDown) => Some(Action::Move(Motion::Down, shift)),
                    Key::Named(Named::Home) => Some(Action::Move(if cmd { Motion::DocStart } else { Motion::LineStart }, shift)),
                    Key::Named(Named::End) => Some(Action::Move(if cmd { Motion::DocEnd } else { Motion::LineEnd }, shift)),
                    Key::Named(Named::PageUp) => Some(Action::Move(Motion::PageUp, shift)),
                    Key::Named(Named::PageDown) => Some(Action::Move(Motion::PageDown, shift)),
                    Key::Named(Named::Enter) => Some(Action::Newline),
                    Key::Named(Named::Backspace) => Some(Action::Backspace),
                    Key::Named(Named::Delete) => Some(Action::Delete),
                    Key::Named(Named::Tab) => Some(Action::Tab),
                    Key::Character(c) if cmd && shift && c.as_str().eq_ignore_ascii_case("z") => Some(Action::Redo),
                    Key::Character(c) if cmd && c.as_str() == "z" => Some(Action::Undo),
                    Key::Character(c) if cmd && c.as_str() == "a" => Some(Action::SelectAll),
                    _ if !cmd && !modifiers.alt() => text.as_ref().filter(|t| !t.chars().any(char::is_control)).map(|t| Action::Text(t.to_string())),
                    _ => None,
                };
                if let Some(a) = action {
                    shell.publish(Message::Editor(a));
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }
}

fn main() -> iced::Result {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut config = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if a == "--config" {
            config = it.next().map(PathBuf::from);
        } else {
            files.push(a.into());
        }
    }
    let _ = ARGS.set((config, files));
    iced::application(State::boot, State::update, State::view)
        .title("Sorite slice (Iced)")
        .subscription(State::subscription)
        .window_size(Size::new(1280.0, 800.0))
        .theme(iced::Theme::Dark)
        .run()
}
