//! UI test kit for native views (NF-009): open a workspace fixture in the
//! real application, drive keys and the pointer, read the accessibility
//! tree as a screen reader would, and compare editor scenes.
//!
//! Views built on `ide-workbench` are tested through this kit rather than
//! through private state: what a test asserts is what a user or assistive
//! technology can observe. Every wait is bounded (15 s) and fails with what
//! it waited for.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{AccessKitNode, NodeT, Queryable};

use super::super::SoriteApp;
use crate::Args;

/// How long any wait of the kit lasts before it fails.
pub const WAIT: Duration = Duration::from_secs(15);

/// A workspace on disk: a project folder and a configuration folder,
/// removed when dropped.
pub struct Workspace {
    _dir: tempfile::TempDir,
    pub root: PathBuf,
    pub config: PathBuf,
}

impl Workspace {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("project");
        let config = base.join("config");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&config).unwrap();
        Self {
            _dir: dir,
            root,
            config,
        }
    }

    /// Add a file (slash-separated path under the project).
    pub fn file(self, rel: &str, text: &str) -> Self {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self
    }

    /// Write the user settings.
    pub fn settings(self, toml: &str) -> Self {
        fs::write(self.config.join("settings.toml"), toml).unwrap();
        self
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.root.clone(), |p, c| p.join(c))
    }

    /// The application with the project folder open.
    pub fn open(&self) -> Harness<'static, SoriteApp> {
        self.launch(self.root.clone())
    }

    /// The application with `rel` open in the editor and focused.
    pub fn open_file(&self, rel: &str) -> Harness<'static, SoriteApp> {
        let file = self.path(rel);
        let mut h = self.launch(file.clone());
        wait_until(&mut h, "the file to open", |app| {
            active_file(app).as_deref() == Some(file.as_path())
        });
        let name = Path::new(rel).file_name().unwrap().to_string_lossy();
        h.get_by_label(&format!("Editor: {name}")).click();
        frames(&mut h, 2);
        h
    }

    /// The application with no folder open (the welcome page), on this
    /// workspace's configuration.
    pub fn open_empty(&self) -> Harness<'static, SoriteApp> {
        let args = Args {
            path: None,
            config: Some(self.config.clone()),
            key_labels: Some(ide_workbench::keys::Platform::Other),
            ..Args::default()
        };
        Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(move |cc| SoriteApp::new(cc, args, Instant::now()))
    }

    /// The application on this folder in a window of `size`.
    pub fn open_sized(&self, size: egui::Vec2) -> Harness<'static, SoriteApp> {
        self.launch_sized(self.root.clone(), size)
    }

    /// Open the sub-folder `rel` of the workspace in a `size` window.
    pub fn open_folder_sized(&self, rel: &str, size: egui::Vec2) -> Harness<'static, SoriteApp> {
        self.launch_sized(self.path(rel), size)
    }

    /// The application on this folder with version control `providers`
    /// besides Git.
    pub fn open_with_vcs(
        &self,
        providers: Vec<std::sync::Arc<dyn ide_vcs::VcsProvider>>,
    ) -> Harness<'static, SoriteApp> {
        self.launch_args(self.root.clone(), egui::vec2(1280.0, 800.0), providers)
    }

    fn launch(&self, path: PathBuf) -> Harness<'static, SoriteApp> {
        self.launch_sized(path, egui::vec2(1280.0, 800.0))
    }

    fn launch_sized(&self, path: PathBuf, size: egui::Vec2) -> Harness<'static, SoriteApp> {
        self.launch_args(path, size, Vec::new())
    }

    fn launch_args(
        &self,
        path: PathBuf,
        size: egui::Vec2,
        vcs_providers: Vec<std::sync::Arc<dyn ide_vcs::VcsProvider>>,
    ) -> Harness<'static, SoriteApp> {
        let args = Args {
            path: Some(path),
            config: Some(self.config.clone()),
            vcs_providers,
            // Recorded scenes name shortcuts the same way on every OS.
            key_labels: Some(ide_workbench::keys::Platform::Other),
            ..Args::default()
        };
        Harness::builder()
            .with_size(size)
            .build_eframe(move |cc| SoriteApp::new(cc, args, Instant::now()))
    }
}

/// Run frames until `done` holds; background work runs on real threads.
pub fn wait_until(
    h: &mut Harness<'static, SoriteApp>,
    what: &str,
    done: impl Fn(&SoriteApp) -> bool,
) {
    let deadline = Instant::now() + WAIT;
    loop {
        h.step();
        if done(h.state()) {
            h.step();
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}{}",
            notices(h.state())
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The notifications, for a timed-out wait: what the core reported often
/// says why (a failed Git command, a server that did not start).
pub fn notices(app: &SoriteApp) -> String {
    let page = app.ide.notifications_since(0);
    let mut out = String::new();
    for n in page.changed.iter().rev().take(8) {
        out.push_str(&format!(
            "\n  notice: {:?} {}: {}",
            n.level, n.title, n.text
        ));
    }
    out
}

/// Run frames until a node labelled `label` is in the tree.
pub fn wait_for_label(h: &mut Harness<'static, SoriteApp>, label: &str) {
    let deadline = Instant::now() + WAIT;
    while h.query_by_label(label).is_none() {
        assert!(Instant::now() < deadline, "no node labelled {label:?}");
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn frames(h: &mut Harness<'static, SoriteApp>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

pub fn active_file(app: &SoriteApp) -> Option<PathBuf> {
    app.active()
        .and_then(|d| app.ide.document(d))
        .map(|d| d.path.clone())
}

pub fn active_text(app: &SoriteApp) -> String {
    app.active()
        .and_then(|d| app.ide.document(d))
        .map(|d| d.text.text())
        .unwrap_or_default()
}

// Keys and pointer.

/// Press a key with modifiers and run a frame.
pub fn press(h: &mut Harness<'static, SoriteApp>, modifiers: Modifiers, key: Key) {
    h.key_press_modifiers(modifiers, key);
    h.step();
}

/// Type text as the platform delivers it (one text event).
pub fn type_text(h: &mut Harness<'static, SoriteApp>, text: &str) {
    h.event(egui::Event::Text(text.into()));
    h.step();
}

/// Click the node labelled `label` and run a frame.
pub fn click(h: &mut Harness<'static, SoriteApp>, label: &str) {
    h.get_by_label(label).click();
    h.step();
}

/// Press at `from`, move in `steps` and release at `to`.
pub fn drag(
    h: &mut Harness<'static, SoriteApp>,
    from: egui::Pos2,
    to: egui::Pos2,
    steps: usize,
    modifiers: Modifiers,
) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    };
    h.event(egui::Event::PointerMoved(from));
    h.event(button(from, true));
    h.step();
    for i in 1..=steps.max(1) {
        let p = from + (to - from) * (i as f32 / steps.max(1) as f32);
        h.event(egui::Event::PointerMoved(p));
        h.step();
    }
    h.event(button(to, false));
    h.step();
}

/// The window point of character `ch` of the editor's `line`-th line in
/// the accessibility tree.
pub fn char_point(h: &Harness<'static, SoriteApp>, line: usize, ch: usize) -> egui::Pos2 {
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    let run = editor
        .children()
        .nth(line)
        .expect("no such line in the tree");
    let b = run.bounding_box().unwrap();
    let x = run.data().character_positions().unwrap()[ch];
    egui::pos2(b.x0 as f32 + x + 1.0, ((b.y0 + b.y1) / 2.0) as f32)
}

// Accessibility.

/// Roles a user operates; each must have a name a screen reader can say.
const CONTROLS: &[Role] = &[
    Role::Button,
    Role::CheckBox,
    Role::ComboBox,
    Role::Link,
    Role::MenuItem,
    Role::MultilineTextInput,
    Role::RadioButton,
    Role::Slider,
    Role::Tab,
    Role::TextInput,
    Role::TreeItem,
];

/// The tree as a screen reader walks it: one line per named node,
/// indented by depth, `Role "name"`.
pub fn outline(root: AccessKitNode<'_>) -> Vec<String> {
    fn walk(node: AccessKitNode<'_>, depth: usize, out: &mut Vec<String>) {
        let name = node.label().or_else(|| node.value());
        let depth = if let Some(name) = name.filter(|n| !n.is_empty()) {
            out.push(format!("{}{:?} {name:?}", "  ".repeat(depth), node.role()));
            depth + 1
        } else {
            depth
        };
        for child in node.children() {
            walk(child, depth, out);
        }
    }
    let mut out = Vec::new();
    walk(root, 0, &mut out);
    out
}

/// Controls without a name: each entry is the role and the bounds.
pub fn unnamed_controls(root: AccessKitNode<'_>) -> Vec<String> {
    fn walk(node: AccessKitNode<'_>, out: &mut Vec<String>) {
        if CONTROLS.contains(&node.role()) {
            let named = node.label().is_some_and(|l| !l.trim().is_empty())
                || !node.data().labelled_by().is_empty();
            if !named {
                out.push(format!("{:?} at {:?}", node.role(), node.bounding_box()));
            }
        }
        for child in node.children() {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

/// Fails with every unnamed control of the window.
pub fn assert_every_control_named(root: AccessKitNode<'_>) {
    let bad = unnamed_controls(root);
    assert!(bad.is_empty(), "controls without a name: {bad:#?}");
}

// Scenes.

/// The editor's last scene in a font-independent text form (positions in
/// quarter cells), for comparing two states of the application.
pub fn editor_scene(h: &Harness<'static, SoriteApp>) -> String {
    let editor = &h.state().editor;
    let (char_w, row_h) = editor.metrics().expect("the editor has not painted");
    ide_editor_view::testing::scene_summary(editor.scene(), char_w, row_h)
}

/// `Err` with the first differing lines when two scenes differ.
pub fn compare_scenes(expected: &str, actual: &str) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    let mut diff = String::new();
    let (a, b): (Vec<_>, Vec<_>) = (expected.lines().collect(), actual.lines().collect());
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied(), b.get(i).copied());
        if x != y {
            diff.push_str(&format!(
                "line {i}: expected {x:?}\n          actual   {y:?}\n"
            ));
            if diff.lines().count() >= 20 {
                break;
            }
        }
    }
    Err(diff)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kit end to end: open a fixture, type, read the tree, and check
    /// that an undo returns the editor to the scene it started from.
    #[test]
    fn the_kit_drives_the_application_and_compares_scenes() {
        let ws = Workspace::new().file("src/lib.rs", "fn one() {}\n");
        let mut h = ws.open_file("src/lib.rs");
        frames(&mut h, 3);
        press(&mut h, Modifiers::COMMAND, Key::Home);
        frames(&mut h, 2);
        let before = editor_scene(&h);
        type_text(&mut h, "x");
        assert_eq!(active_text(h.state()), "xfn one() {}\n");
        frames(&mut h, 2);
        let typed = editor_scene(&h);
        assert!(
            compare_scenes(&before, &typed).is_err(),
            "typing changed nothing"
        );
        press(&mut h, Modifiers::COMMAND, Key::Z);
        frames(&mut h, 3);
        assert_eq!(active_text(h.state()), "fn one() {}\n");
        compare_scenes(&before, &editor_scene(&h)).unwrap();

        let tree = outline(h.kittest_state().root());
        assert!(
            tree.iter().any(|l| l.contains("MultilineTextInput")),
            "{tree:#?}"
        );
        assert_every_control_named(h.kittest_state().root());
    }

    /// A folder fixture: the explorer opens a file by pointer, and a drag
    /// over the first word selects it in the core.
    #[test]
    fn the_kit_opens_from_the_explorer_and_drags_a_selection() {
        let ws = Workspace::new().settings("").file("notes.md", "one two\n");
        let mut h = ws.open();
        wait_for_label(&mut h, "notes.md");
        h.get_by_role_and_label(Role::TreeItem, "notes.md").click();
        frames(&mut h, 1);
        let file = ws.path("notes.md");
        wait_until(&mut h, "the file to open", |app| {
            active_file(app).as_deref() == Some(file.as_path())
        });
        click(&mut h, "Editor: notes.md");
        frames(&mut h, 2);
        let (from, to) = (char_point(&h, 0, 0), char_point(&h, 0, 3));
        drag(&mut h, from, to, 4, Modifiers::NONE);
        frames(&mut h, 2);
        let app = h.state();
        let sel = app.ide.document(app.active().unwrap()).unwrap().selection;
        assert_eq!((sel.anchor.min(sel.head), sel.anchor.max(sel.head)), (0, 3));
    }

    /// A view that forgets the names of its controls: the check that every
    /// application view passes must fail on it. A toolbar is drawn twice:
    /// correctly, and broken (icon-only buttons with no name).
    #[test]
    fn a_broken_view_fails_the_accessibility_check() {
        let names = ["Save", "Close Editor", "Toggle Panel"];
        let view = |broken: bool| {
            move |ui: &mut egui::Ui| {
                for name in names {
                    let text = if broken { "" } else { name };
                    ui.add(egui::Button::new(text));
                }
            }
        };
        let good = Harness::new_ui(view(false));
        assert!(unnamed_controls(good.kittest_state().root()).is_empty());

        // egui_kittest's own check refuses the broken view on its first
        // frame; the kit's check is run on it with that check off.
        let refused = std::panic::catch_unwind(|| drop(Harness::new_ui(view(true))));
        assert!(refused.is_err(), "egui_kittest accepted the broken view");
        let broken = Harness::builder()
            .with_accessibility_check(false)
            .build_ui(view(true));
        let bad = unnamed_controls(broken.kittest_state().root());
        assert_eq!(bad.len(), names.len(), "{bad:#?}");
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_every_control_named(broken.kittest_state().root())
        }));
        assert!(failed.is_err(), "the broken view passed");
    }

    /// A changed scene is reported with the line that differs.
    #[test]
    fn a_changed_scene_fails_the_comparison() {
        let a = "below 0,0 1x1 ff0000ff\ncaret 2,0 0.25x1 ffffffff\n";
        let b = "below 0,0 1x1 ff0000ff\ncaret 3,0 0.25x1 ffffffff\n";
        compare_scenes(a, a).unwrap();
        let err = compare_scenes(a, b).unwrap_err();
        assert!(err.contains("line 1"), "{err}");
    }
}
