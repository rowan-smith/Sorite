//! The editor in the egui application: the host-independent editor view
//! (`ide-editor-view`) over the core, through `ide-workbench`'s adapter.
//!
//! The view owns no text. Each frame this host turns egui input into view
//! actions, applies the view's intents to the core as one transaction
//! each, keeps the core's selections of record and the view's in step,
//! builds the view's scene and hands it to the presenter
//! ([`crate::present`]). The caret blinks for ten seconds after input and
//! then stays on ([`crate::caret`]), so an idle editor costs no CPU.

use ide_workbench::model::debug::{BreakpointKind, Marks as DebugMarks};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::fonts_ui::TextLook;
use eframe::egui::{
    self, Align2, Event, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, TextFormat, Vec2,
    text::LayoutJob,
};
use ide_core::contracts::characters::{Concern, label};
use ide_core::contracts::decorations::{
    About, ComputedKind, GuideStyle, LineDecoration, LineForm, RoleRef, SwatchPlace, Tone,
};
use ide_core::decorations::{Decoration, DecorationKind};
use ide_core::documents::DocumentId;
use ide_core::icon_images::Raster;
use ide_core::pictures::Picture;
use ide_core::theme::EditorTheme;
use ide_core::{Ide, Notice};
use ide_editor_view::{
    A11yLimits, A11yTree, Action, Colors, Guides, Inlay, LineDeco, LineMarks, LineNote, Mark,
    MarkShape, Motion, PlacedGuide, Rgba, Scene, Sel, Shared, Source, View,
};
use ide_workbench::doc::{self, CoreSource, DecoCache};
use ide_workbench::model::changes::{ChangeKind, ChangeMark, Changes};
use ide_workbench::model::folding::{self, FoldCommand, Folding};
use ide_workbench::model::semantics::{self, Semantic};
use ide_workbench::model::snippets::{self, Snippet};

use crate::present::{self, Presenter, Target};
use crate::style::color;

/// Pointer rest before hover information is requested.
const HOVER_DELAY: f32 = 0.5;
/// Completion rows visible before the list scrolls.
const COMPLETION_ROWS: f32 = 10.0; // not a size: a row count
/// How far the pointer may move between the clicks of a double click.
const CLICK_SLOP: f32 = 4.0; // not a size: a pointer tolerance

/// Opacity of indentation guides over the text colour.
const GUIDE_ALPHA: f32 = 0.16; // not a size: an opacity

/// Opacity of a provider's guide line (Rainbow Indents) outside the active
/// scope; the active scope's line is opaque and wider.
const PLACED_GUIDE_ALPHA: f32 = 0.7; // not a size: an opacity

/// How much stronger the active scope's band is than the others.
const ACTIVE_BAND_GAIN: f32 = 1.5; // not a size: a factor
/// Lines per block of core decorations fetched at once (per frame).
const DECO_BLOCK: usize = 64;

/// Folds recorded at a revision: their edges as UTF-16 offsets, and the
/// hidden line ranges they were.
type FoldMarks = (u64, Vec<(usize, usize)>, Vec<Range<usize>>);

/// The gutter mark column of fold markers (after breakpoints and the
/// debugger's marks).
const FOLD_COLUMN: u8 = 2;

/// Brackets to mark (chars, sorted) and whether each has a partner.
type BracketMarks = Rc<Vec<(usize, bool)>>;

/// Carets whose brackets are matched (the first ones; more carets are
/// edited as usual, without the marks).
const MAX_BRACKET_CARETS: usize = 64;
/// The AccessKit id of a text run: its line and the byte it starts at,
/// so that positions stay valid while the tree changes around them.
fn run_id(editor: egui::Id, run: &ide_editor_view::A11yLine) -> egui::Id {
    editor.with(("run", run.line, run.start))
}

/// What every editor of the window shares: fonts, layout cache, glyph
/// atlas and its texture, the scene being built. Created on first use.
pub struct Host {
    pub(crate) shared: Option<Shared>,
    /// How text is set, besides its size.
    pub(crate) look: TextLook,
    /// Sticky scroll in every editor (View > Toggle Sticky Scroll; on, as
    /// in the WebView editor).
    pub sticky: bool,
    presenter: Box<dyn Presenter>,
    /// Caret phase (blink after input).
    pub caret: crate::caret::Caret,
    scene: Scene,
    /// Scenes built since start: a hidden editor adds nothing.
    pub paints: u64,
    /// The widget of the pane that last had keyboard focus: the key map's
    /// editor context is this widget being focused.
    pub focused_widget: Option<egui::Id>,
    /// Linux primary selection, and the selection last offered to it.
    primary: crate::clipboard::Primary,
    primary_offered: Option<(DocumentId, usize, usize, ide_core::text::Revision)>,
    /// Bumped by the app when the core's coverage results change: editors
    /// read their coverage marks again (not every frame).
    pub coverage_generation: u64,
    /// Bumped by the app when the core's test tree or results change:
    /// editors read their run marks again.
    pub tests_generation: u64,
    /// The pictures drawn beside the text (P4E-032).
    pub(crate) pictures: crate::app::picture_ui::Textures,
}

impl Default for Host {
    fn default() -> Self {
        Self::new(present::Kind::default())
    }
}

impl Host {
    pub fn new(kind: present::Kind) -> Self {
        Self::with(kind, crate::caret::Mode::default())
    }

    pub fn with(kind: present::Kind, caret: crate::caret::Mode) -> Self {
        Self {
            shared: None,
            sticky: true,
            look: TextLook::default(),
            presenter: present::new(kind),
            caret: crate::caret::Caret::new(caret),
            scene: Scene::default(),
            paints: 0,
            focused_widget: None,
            primary: crate::clipboard::Primary::default(),
            primary_offered: None,
            coverage_generation: 0,
            tests_generation: 0,
            pictures: Default::default(),
        }
    }

    pub fn presenter(&self) -> present::Kind {
        self.presenter.kind()
    }

    /// Bytes of CPU surfaces held by the presenter.
    pub fn presenter_bytes(&self) -> usize {
        self.presenter.bytes()
    }

    /// The scene last built.
    #[cfg(test)]
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Character width and row height of the shared layout, once built.
    #[cfg(test)]
    pub fn metrics(&self) -> Option<(f32, f32)> {
        self.shared.as_ref().map(|s| (s.char_w, s.style.row_h))
    }
}

impl Host {
    /// The shared layout at this zoom, font size and editor theme, made on
    /// first use (a terminal shown before any editor).
    pub(crate) fn prepare(&mut self, ppp: f32, font_size: f32, theme: &EditorTheme) -> &mut Shared {
        let style = self.look.style((font_size * ppp).round());
        let shared = self
            .shared
            .get_or_insert_with(|| Shared::new(style.clone(), Colors::default()));
        shared.set_style(style);
        shared.set_colors(colors_of(theme));
        shared
    }

    /// Build the scene of a view that is not an editor (a terminal) and
    /// present it in presenter slot `slot` at `origin` (physical pixels).
    pub(crate) fn draw(
        &mut self,
        painter: &egui::Painter,
        view: &mut View,
        src: &dyn ide_editor_view::Source,
        target: Target,
        caret_on: bool,
    ) {
        let Some(shared) = self.shared.as_mut() else {
            return;
        };
        view.paint(shared, src, &mut self.scene);
        self.paints += 1;
        self.presenter
            .present(painter, shared, &self.scene, target, caret_on);
    }
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host")
            .field("shared", &self.shared)
            .field("presenter", &self.presenter.kind())
            .field("paints", &self.paints)
            .finish()
    }
}

/// A number given to each [`ViewState`] when it is created: the evidence
/// that shell operations keep an editor's view instead of building a new
/// one (UI-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Serial(pub u64);

impl Default for Serial {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

/// Per-document view state kept by the app (UI state, not document state).
#[derive(Debug, Default)]
pub struct ViewState {
    /// Which view this is (a new number means the view was built again).
    /// Read by the shell tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub serial: Serial,
    pub scroll_to_caret: bool,
    /// Take keyboard focus on the next frame (Focus Editor).
    pub request_focus: bool,
    /// The word (start, in characters) a resting pointer last asked hover
    /// for; cleared when the pointer moves or leaves.
    pub pointer_hover: Option<usize>,
    /// One view per pane showing the document: scroll position and
    /// selections survive a tab switch.
    panes: Vec<PaneView>,
    cache: RefCell<DecoCache>,
    /// The selections of record when this host last agreed with the core.
    agreed: Option<(u64, Vec<(usize, usize)>)>,
    /// Screen position under the completed word (completion, hover at the
    /// caret) and above the caret line (signature help).
    popup_below: Option<Pos2>,
    popup_above: Option<Pos2>,
    /// The pane that last had keyboard focus: it takes focus requests,
    /// follows the caret and shows the popups.
    focused_pane: usize,
    /// Benchmark workloads (`--perf-workload`): carets to place (character
    /// offsets) and view actions to apply in the focused pane on the next
    /// frame, through the same path as input.
    pub scripted_carets: Option<Vec<usize>>,
    /// A clipboard command from the context menu, for the next frame.
    pub clipboard: Option<Clip>,
    pub scripted: Vec<Action>,
    /// Folding commands for the focused pane, on the next frame.
    pub fold_commands: Vec<FoldCommand>,
    folding: Folding,
    /// The tab-stop session of a snippet or template, and the core
    /// revision of the last expansion it was started for (Escape ends a
    /// session; it is not started again for the same expansion).
    snippet: Option<Snippet>,
    snippet_seen: Option<u64>,
    /// Version control change marks of the document.
    changes: Changes,
    /// Coverage marks (Phase 3 027): the coverage generation and document
    /// revision they were read for, and each covered line's state.
    coverage: Option<(u64, u64, CoverageLines)>,
    /// Run marks of the tests declared here: the tests generation and
    /// document revision they were read at.
    tests: Option<(u64, u64, TestLines)>,
    /// Language results drawn in the text: semantic colours, inlay hints,
    /// occurrences, code lenses; and the outline.
    semantic: Semantic,
    /// Caret affinity the core does not keep.
    affinity: doc::Affinity,
    /// Bracket matches at the carets, for the revision and carets they
    /// were found at.
    brackets: Option<(u64, Vec<usize>, BracketMarks)>,
    /// The find bar's matches (char ranges, sorted) and the revision they
    /// were found at; set by the app while the bar is open.
    pub find_matches: Option<(u64, Rc<Vec<Range<usize>>>)>,
    /// Surround template to wrap the focused pane's selection with, on the
    /// next frame (Surround With).
    pub surround: Option<usize>,
    /// Folds of the last session to put back (header line, last folded
    /// line) once the syntax tree's folds are known, or at the deadline
    /// (P4-023). Only headers that still fold are folded again.
    pub restore_folds: Option<(Instant, Vec<(u32, u32)>)>,
}

#[derive(Debug, Default)]
struct PaneView {
    view: View,
    last_press: Option<(Instant, Pos2, u8)>,
    /// What assistive technology was last given, to resolve its requests.
    a11y: Option<A11yTree>,
    thumb_drag: Option<f32>,
    /// The folds as last recorded: revision, edges as offsets, lines.
    fold_marks: Option<FoldMarks>,
}

impl ViewState {
    /// The change marks shown.
    #[cfg(test)]
    pub fn change_marks(&self) -> &[ChangeMark] {
        self.changes.marks()
    }

    /// The test run marks this view shows, by line (empty before read).
    #[cfg(test)]
    pub fn run_marks(&self) -> Vec<(usize, RunMark)> {
        self.tests
            .as_ref()
            .map(|(_, _, marks)| marks.to_vec())
            .unwrap_or_default()
    }

    /// The change on `line` with the base's lines (the inline preview).
    pub fn change_preview(
        &self,
        line: usize,
    ) -> Option<ide_workbench::model::changes::ChangePreview> {
        self.changes.preview(line)
    }

    /// The first line of the next (or previous) change mark.
    pub fn step_change(&self, line: usize, forward: bool) -> Option<usize> {
        self.changes.step(line, forward)
    }

    /// The core has new change marks for the document.
    pub fn changes_changed(&mut self) {
        self.changes.invalidate();
    }

    /// The core's language results for the document changed.
    pub fn semantics_changed(&mut self) {
        self.semantic.invalidate();
    }

    /// The language results held for the document.
    pub fn semantic(&self) -> &Semantic {
        &self.semantic
    }

    /// What the editor draws on `line` (all of it), as the view asks for
    /// it: for tests of what reaches the text.
    #[cfg(test)]
    pub fn line_deco(&self, ide: &Ide, id: DocumentId, line: usize) -> LineDeco {
        let extras = Extras::read(ide, id);
        let src = AppSource {
            core: CoreSource {
                ide,
                id,
                cache: &self.cache,
            },
            extras: &extras,
            folding: &self.folding,
            semantic: &self.semantic,
            tab: 4,
        };
        let mut out = LineDeco::default();
        src.decorate(line, 0..src.line_len(line), &mut out);
        out
    }

    /// Read syntax colours again: the core published new highlights.
    pub fn forget_colours(&self) {
        self.cache.borrow_mut().invalidate();
    }

    /// The view of a pane, if it was shown.
    pub fn view(&self, pane: usize) -> Option<&View> {
        self.panes.get(pane).map(|p| &p.view)
    }

    /// The view of a pane, to change it directly.
    pub fn view_mut(&mut self, pane: usize) -> Option<&mut View> {
        self.panes.get_mut(pane).map(|p| &mut p.view)
    }

    /// Give the keyboard to the editor of `pane` (an editor group) on
    /// the next frame.
    pub fn focus_pane(&mut self, pane: usize) {
        self.focused_pane = pane;
        self.request_focus = true;
    }
}

/// A clipboard command chosen from a menu rather than typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clip {
    Cut,
    Copy,
    /// The system clipboard's text, read by the shell.
    Paste(String),
}

#[derive(Debug, Default)]
pub struct EditorOutput {
    pub goto_definition: bool,
    /// The code lenses at the end of this line were clicked.
    pub lens_line: Option<usize>,
    /// The note of a problem was clicked: where the problem is.
    pub fix_at: Option<usize>,
    /// The sample of a colour was clicked: where the text writes it.
    pub colour_at: Option<(usize, Pos2)>,
    /// The hint of a number was clicked: where the number starts.
    pub number_at: Option<(usize, Pos2)>,
    /// The mark of a character was clicked: where the character is.
    pub character_at: Option<(usize, Pos2)>,
    /// The note of the caret line's last change was pressed, here.
    pub change_at: Option<Pos2>,
    /// The note of a dependency was pressed: where it is written.
    pub requirement_at: Option<(usize, Pos2)>,
    /// The note about what the tests ran of the caret's line was pressed,
    /// or that of another: its line.
    pub coverage_at: Option<(usize, Pos2)>,
    /// The picture at this char was clicked there.
    pub picture_at: Option<(usize, Pos2)>,
    pub notice: Option<Notice>,
    /// The user typed text this frame (starts the inline debounce).
    pub typed: bool,
    /// The inline suggestion's accept or dismiss key was pressed.
    pub ghost_accept: bool,
    pub ghost_dismiss: bool,
    /// The editor's response: its context menu (NF-014) opens on it.
    pub response: Option<egui::Response>,
    /// The caret on screen, when shown: the keyboard opens the context
    /// menu below it.
    pub caret_rect: Option<Rect>,
    /// A change mark was clicked: its line and where (its preview opens
    /// there, NF-019).
    pub change_click: Option<(usize, Pos2)>,
    /// A test's run mark was clicked: its line and where (its Run and
    /// Debug menu opens there).
    pub test_click: Option<(usize, Pos2)>,
}

/// An inline AI suggestion to draw at `offset` (the caret). It is not part
/// of the document: drawn in a weak colour, its further lines in a box
/// with a bar, and only while it matches the document state it was asked
/// for.
#[derive(Debug, Clone)]
pub struct GhostText {
    pub offset: usize,
    pub text: String,
    pub accept: egui::KeyboardShortcut,
    pub dismiss: egui::KeyboardShortcut,
}

fn rgba(c: ide_core::theme::Rgba) -> Rgba {
    c.0
}

/// Inactive code's text: halfway between the text and the background,
/// so it reads as faded in every theme.
fn inactive_colour(theme: &EditorTheme) -> Rgba {
    let (f, b) = (rgba(theme.foreground), rgba(theme.background));
    let mix = |i: usize| ((u16::from(f[i]) + u16::from(b[i])) / 2) as u8;
    [mix(0), mix(1), mix(2), 255]
}

fn tint(c: Rgba, f: f32) -> Rgba {
    [c[0], c[1], c[2], (f32::from(c[3]) * f).round() as u8]
}

fn colors_of(theme: &EditorTheme) -> Colors {
    Colors {
        bg: rgba(theme.background),
        fg: rgba(theme.foreground),
        gutter_bg: rgba(theme.gutter_background),
        gutter_fg: rgba(theme.gutter_foreground),
        selection: rgba(theme.selection),
        caret: rgba(theme.caret),
        current_line: rgba(theme.line_highlight),
        hint: rgba(theme.gutter_foreground),
    }
}

/// What the app shows besides text and syntax, read once per frame.
struct Extras {
    theme: EditorTheme,
    /// The debugger's marks of this file: the one debugger state the
    /// toolbar and the Debugger read too (NF-017).
    debug: DebugMarks,
    /// The bookmarks of this file with their numbers, by line (P4E-036).
    bookmarks: Vec<(usize, Option<u8>)>,
    /// Indentation guides when the setting is on: the indent unit in
    /// columns and the guide colour.
    guides: Option<(u8, Rgba)>,
    /// Snippet tab stops (chars) to mark.
    snippet: Vec<Range<usize>>,
    /// Find matches (chars, sorted) to mark.
    found: Option<Rc<Vec<Range<usize>>>>,
    /// Brackets at the carets and their partners (chars, sorted), with
    /// whether each is matched.
    brackets: BracketMarks,
    /// Version control change marks, sorted by line, and the colours of
    /// added, modified and deleted lines.
    changes: Vec<ChangeMark>,
    change_colors: [Rgba; 3],
    /// Coverage marks by line (sorted) and the colours of covered,
    /// partly covered and uncovered lines.
    coverage: CoverageLines,
    coverage_colors: [Rgba; 3],
    /// Run marks of tests by line (sorted), their column and colours of
    /// not run, passed and failed.
    tests: TestLines,
    test_colors: [Rgba; 3],
    /// Core decorations by block of lines, for this frame only.
    blocks: RefCell<HashMap<usize, Rc<Vec<Decoration>>>>,
    /// What extensions put on whole lines, by block of lines, for this
    /// frame only.
    on_lines: RefCell<HashMap<usize, Rc<Vec<LineDecoration>>>>,
    /// The decorations of a line in its byte offsets, sorted by start, for
    /// this frame only: a long line is decorated piece by piece.
    lines: RefCell<HashMap<usize, Rc<LineDecos>>>,
    /// Colours of the roles computed decorations name, for this frame
    /// only (`Ide::colour_role`: the user's override, the theme, the
    /// role's fallback).
    roles: RefCell<HashMap<RoleRef, Rgba>>,
    /// Side of a picture in the text and beside the line number, in pixels,
    /// and those of this frame by line, first byte and whether it stands
    /// beside the number.
    picture_sides: [u32; 2],
    pictures: RefCell<Pictures>,
}

type Pictures = BTreeMap<(usize, usize, bool), Arc<Raster>>;

/// Coverage marks of a document: line and state, sorted by line.
type CoverageLines = Rc<Vec<(usize, ide_core::coverage::LineState)>>;

/// Run marks of a document: line and the mark's state, sorted by line.
type TestLines = Rc<Vec<(usize, RunMark)>>;

/// What a test's run mark shows (a shape each, not only a colour).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMark {
    /// Not run, stale or skipped: run it.
    Run,
    Passed,
    Failed,
    Running,
}

/// The gutter column of test run marks, after the fold markers; reserved
/// only while the document declares tests.
const TEST_COLUMN: u8 = FOLD_COLUMN + 1;

/// Byte range in a line, the decoration's kind.
type LineDecos = Vec<(Range<usize>, DecorationKind)>;

impl Extras {
    /// The coverage column: after the run marks when there are any.
    fn coverage_column(&self) -> u8 {
        TEST_COLUMN + u8::from(!self.tests.is_empty())
    }

    fn read(ide: &Ide, id: DocumentId) -> Self {
        let theme = ide_workbench::model::tokens::editor_theme(ide.theme());
        let mut out = Self {
            theme,
            debug: DebugMarks::default(),
            bookmarks: Vec::new(),
            guides: None,
            snippet: Vec::new(),
            found: None,
            brackets: Rc::default(),
            changes: Vec::new(),
            change_colors: [[0; 4]; 3],
            coverage: Rc::default(),
            coverage_colors: [[0; 4]; 3],
            tests: Rc::default(),
            test_colors: [[0; 4]; 3],
            blocks: RefCell::default(),
            on_lines: RefCell::default(),
            lines: RefCell::default(),
            roles: RefCell::default(),
            picture_sides: [0; 2],
            pictures: RefCell::default(),
        };
        let Some(doc) = ide.document(id) else {
            return out;
        };
        if ide.settings().editor.indent_guides {
            let unit = match ide.indent_unit_of(id) {
                ide_core::text::IndentUnit::Spaces(n) => n.max(1),
                ide_core::text::IndentUnit::Tab => 0,
            };
            out.guides = Some((unit, guide_color(&out.theme)));
        }
        out.debug = ide_workbench::model::debug::marks(ide, &doc.path);
        out.bookmarks = ide.bookmark_lines(&doc.path);
        out
    }
}

/// The core document with everything the application decorates it with.
struct AppSource<'a> {
    core: CoreSource<'a>,
    extras: &'a Extras,
    folding: &'a Folding,
    semantic: &'a Semantic,
    tab: usize,
}

impl AppSource<'_> {
    fn decorations(&self, line: usize) -> Rc<Vec<Decoration>> {
        let block = line / DECO_BLOCK;
        if let Some(b) = self.extras.blocks.borrow().get(&block) {
            return b.clone();
        }
        let lines = block * DECO_BLOCK..(block + 1) * DECO_BLOCK;
        let decos = Rc::new(self.core.ide.decorations(self.core.id, lines));
        self.extras.blocks.borrow_mut().insert(block, decos.clone());
        decos
    }

    /// What extensions put on whole `line` (Error Lens).
    fn on_line(&self, line: usize) -> Vec<LineForm> {
        let block = line / DECO_BLOCK;
        let mut blocks = self.extras.on_lines.borrow_mut();
        let found = blocks.entry(block).or_insert_with(|| {
            let lines = block * DECO_BLOCK..(block + 1) * DECO_BLOCK;
            Rc::new(self.core.ide.line_decorations(self.core.id, lines))
        });
        let here = found.iter().filter(|d| d.line == line);
        here.map(|d| d.form.clone()).collect()
    }

    /// The notes of `line` in full and where the first of them points.
    fn note(&self, line: usize) -> Option<(String, Tone, Option<About>)> {
        let mut whole: Option<(String, Tone, Option<About>)> = None;
        let mut forms = self.on_line(line);
        // A problem comes before what ran, and that before who wrote it.
        forms.sort_by_key(|f| match f {
            LineForm::Note { about, .. } => match about {
                Some(About::Change) => 2,
                Some(About::Coverage) => 1,
                _ => 0,
            },
            _ => 0,
        });
        for form in forms {
            if let LineForm::Note { text, tone, about } = form {
                match &mut whole {
                    Some((all, ..)) => {
                        all.push_str("    ");
                        all.push_str(&text);
                    }
                    None => whole = Some((text, tone, about)),
                }
            }
        }
        whole
    }

    /// The first colour that `line` writes whose sample stands where
    /// `place` says: its first byte in the line, and the colour.
    fn swatch(&self, line: usize, place: impl Fn(SwatchPlace) -> bool) -> Option<(usize, Rgba)> {
        self.line_decorations(line)
            .iter()
            .find_map(|(bytes, kind)| match kind {
                DecorationKind::Computed(ComputedKind::Swatch {
                    colour, place: at, ..
                }) if place(*at) => Some((bytes.start, *colour)),
                _ => None,
            })
    }

    /// Take the picture that begins at `byte` of `line` into this frame;
    /// whether it is there.
    fn picture(&self, line: usize, byte: usize, gutter: bool) -> bool {
        let key = (line, byte, gutter);
        if self.extras.pictures.borrow().contains_key(&key) {
            return true;
        }
        let ide = self.core.ide;
        let Some(document) = ide.document(self.core.id) else {
            return false;
        };
        let rope = document.text.rope();
        let start = rope.byte_to_char(rope.line_to_byte(line) + byte);
        let side = self.extras.picture_sides[usize::from(gutter)];
        let found = self.decorations(line).iter().find_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Picture { source, .. })
                if d.range.start == start =>
            {
                Some(ide.picture(self.core.id, d.range.clone(), source, side))
            }
            _ => None,
        });
        let Some(Picture::Ready(raster)) = found else {
            return false;
        };
        self.extras.pictures.borrow_mut().insert(key, raster);
        true
    }

    /// Where the first picture of `line` begins that stands beside its
    /// number.
    fn gutter_picture(&self, line: usize) -> Option<usize> {
        let of = self.line_decorations(line);
        of.iter().find_map(|(bytes, kind)| match kind {
            DecorationKind::Computed(ComputedKind::Picture { place, .. })
                if *place != SwatchPlace::Text =>
            {
                Some(bytes.start)
            }
            _ => None,
        })
    }

    /// The decorations of `line` in byte offsets of the line.
    fn line_decorations(&self, line: usize) -> Rc<LineDecos> {
        if let Some(l) = self.extras.lines.borrow().get(&line) {
            return l.clone();
        }
        let mut out = Vec::new();
        if let Some(doc) = self.core.ide.document(self.core.id) {
            let rope = doc.text.rope();
            let start = rope.line_to_char(line);
            let len = doc::line_len(&doc.text, line);
            let lb = rope.line_to_byte(line);
            let end_char = rope.byte_to_char(lb + len);
            for d in self.decorations(line).iter() {
                if d.range.end < start || d.range.start > end_char {
                    continue;
                }
                let a = rope.char_to_byte(d.range.start.max(start)) - lb;
                let b = rope.char_to_byte(d.range.end.min(end_char)) - lb;
                out.push((a..b, d.kind));
            }
        }
        out.sort_by_key(|(r, _)| r.start);
        let out = Rc::new(out);
        self.extras.lines.borrow_mut().insert(line, out.clone());
        out
    }
}

impl AppSource<'_> {
    /// The colour of a nesting role, resolved once a frame.
    fn role_colour(&self, role: RoleRef) -> Rgba {
        *self
            .extras
            .roles
            .borrow_mut()
            .entry(role)
            .or_insert_with(|| {
                self.core
                    .ide
                    .colour_role(&role.name())
                    .map_or_else(|| guide_color(&self.extras.theme), rgba)
            })
    }

    /// The guides a decoration provider computed for `line`, in their
    /// roles' colours: a band fills up to the next guide (the last one to
    /// the line's indentation, or one indent unit), and the active
    /// scope's guide is stronger.
    fn placed_guides(&self, line: usize, out: &mut LineMarks) {
        let decos = self.line_decorations(line);
        let mut found: Vec<_> = decos
            .iter()
            .filter_map(|(_, kind)| match *kind {
                DecorationKind::Computed(ComputedKind::Guide {
                    column,
                    role,
                    active,
                    style,
                    opacity,
                    ..
                }) => Some((column, role, active, style, opacity)),
                _ => None,
            })
            .collect();
        if found.is_empty() {
            return;
        }
        found.sort_by_key(|g| g.0);
        found.dedup_by_key(|g| g.0);
        let indent = self
            .folding
            .guide_columns(&self.core, line, self.tab, GUIDE_REACH) as u32;
        let unit = match self.extras.guides {
            Some((n, _)) if n > 0 => u32::from(n),
            _ => self.tab.max(1) as u32,
        };
        for (i, &(column, role, active, style, opacity)) in found.iter().enumerate() {
            let colour = self.role_colour(role);
            let (band, share) = match style {
                GuideStyle::Band => {
                    let end = found
                        .get(i + 1)
                        .map(|g| g.0)
                        .or_else(|| (indent > column).then_some(indent))
                        .unwrap_or(column + unit);
                    let share = f32::from(opacity.clamp(10, 100)) / 100.0; // not a size: a share
                    let share = if active {
                        (share * ACTIVE_BAND_GAIN).min(1.0)
                    } else {
                        share
                    };
                    (end.saturating_sub(column).max(1), share)
                }
                GuideStyle::Line => (0, if active { 1.0 } else { PLACED_GUIDE_ALPHA }), // not a size: a share
            };
            out.placed_guides.push(PlacedGuide {
                column,
                band,
                color: tint(colour, share),
                active,
            });
        }
    }

    /// The language server's results on `line`: semantic colours over
    /// the syntax colours, occurrences, inlay hints in pills and the code
    /// lenses at the end of the line (as the code vision of IDEs that put
    /// it right of the declaration).
    fn semantic_decorations(&self, line: usize, range: &Range<usize>, out: &mut LineDeco) {
        let Some(doc) = self.core.ide.document(self.core.id) else {
            return;
        };
        let sem = self.semantic.line(&doc.text, line);
        if sem.is_empty() {
            return;
        }
        let theme = &self.extras.theme;
        let overlaps = |r: &Range<usize>| r.start < range.end && r.end > range.start;
        if !sem.tokens.is_empty() {
            let cache = self.core.cache.borrow();
            for (r, style) in sem.tokens.iter().filter(|(r, _)| overlaps(r)) {
                if let Some(class) = style.class {
                    let color = cache
                        .palette
                        .as_ref()
                        .and_then(|p| p.get(&class).copied())
                        .unwrap_or_else(|| doc::color_of(class));
                    out.spans.push((r.clone(), color));
                }
                if style.deprecated {
                    out.strikes.push((r.clone(), rgba(theme.gutter_foreground)));
                }
            }
        }
        for (r, write) in sem.occurrences.iter().filter(|(r, _)| overlaps(r)) {
            // Writes stronger than reads, as the WebView's marks.
            let share = if *write { 0.45 } else { 0.25 }; // not a size: a tint
            out.backgrounds
                .push((r.clone(), tint(rgba(theme.highlight), share)));
        }
        let weak = rgba(theme.gutter_foreground);
        let pill = tint(rgba(theme.gutter_foreground), 0.18); // not a size: a tint
        for (at, hint) in sem
            .hints
            .iter()
            .filter(|(at, _)| *at >= range.start && *at <= range.end)
        {
            let mut text = String::new();
            if hint.pad_left {
                text.push(' ');
            }
            text.push_str(&hint.label);
            if hint.pad_right {
                text.push(' ');
            }
            out.inlays.push(Inlay {
                at: *at,
                text,
                color: weak,
                caret_before: false,
                underline: false,
                background: Some(pill),
                swatch: None,
            });
        }
        let len = self.core.line_len(line);
        if !sem.lenses.is_empty() && range.end == len {
            let titles: Vec<&str> = sem.lenses.iter().map(|l| l.title.as_str()).collect();
            let runnable = sem.lenses.iter().any(|l| l.runnable);
            out.inlays.push(Inlay {
                at: len,
                text: format!("    {}", titles.join(" | ")),
                color: if runnable { rgba(theme.info) } else { weak },
                caret_before: true,
                underline: false,
                background: None,
                swatch: None,
            });
        }
    }
}

impl Source for AppSource<'_> {
    fn revision(&self) -> u64 {
        self.core.revision()
    }
    fn text_id(&self) -> u64 {
        self.core.text_id()
    }
    fn first_change_since(&self, revision: u64) -> Option<ide_editor_view::Pos> {
        self.core.first_change_since(revision)
    }
    fn len_lines(&self) -> usize {
        self.core.len_lines()
    }
    fn line_len(&self, line: usize) -> usize {
        self.core.line_len(line)
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        self.core.floor_boundary(line, byte)
    }
    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        self.core.read(line, range, out);
    }
    fn scan(&self, line: usize, range: Range<usize>, f: &mut dyn FnMut(usize, &str) -> bool) {
        self.core.scan(line, range, f);
    }

    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco) {
        self.core.decorate(line, range.clone(), out);
        let theme = &self.extras.theme;
        self.semantic_decorations(line, &range, out);
        let decos = self.line_decorations(line);
        let until = decos.partition_point(|(r, _)| r.start < range.end.max(range.start + 1));
        let mut faded = Vec::new();
        for (bytes, kind) in &decos[..until] {
            if bytes.end < range.start {
                continue;
            }
            match *kind {
                DecorationKind::Background(style) => {
                    let mut fill = rgba(theme.decoration_color(style));
                    if fill[3] == 255 {
                        fill = tint(fill, 0.25); // not a size: a tint
                    }
                    if bytes.start < bytes.end {
                        out.backgrounds.push((bytes.clone(), fill));
                    }
                }
                DecorationKind::Underline(style) => {
                    let end = bytes.end.max(bytes.start + 1);
                    out.squiggles
                        .push((bytes.start..end, rgba(theme.decoration_color(style))));
                }
                // Text in a role's colour (Rainbow Brackets) or in the
                // error colour (an unmatched bracket); over syntax and
                // semantic colours. Guides are line marks.
                DecorationKind::Computed(ComputedKind::Foreground(role)) => {
                    if bytes.start < bytes.end {
                        out.spans.push((bytes.clone(), self.role_colour(role)));
                    }
                }
                // Lexical highlighting (SQL).
                DecorationKind::Computed(ComputedKind::Syntax(class)) => {
                    if bytes.start < bytes.end {
                        let colour = theme.syntax_color(class.into());
                        out.spans.push((bytes.clone(), rgba(colour)));
                    }
                }
                DecorationKind::Computed(ComputedKind::Error) => {
                    if bytes.start < bytes.end {
                        out.spans.push((bytes.clone(), rgba(theme.error)));
                        // Beside other colours the error colour alone is
                        // easily taken for one of them.
                        let fill = tint(rgba(theme.error), 0.2); // not a size: a tint
                        out.backgrounds.push((bytes.clone(), fill));
                    }
                }
                DecorationKind::Computed(ComputedKind::Guide { .. }) => {}
                DecorationKind::Computed(ComputedKind::MixedIndentation) => {
                    if bytes.start < bytes.end {
                        let fill = tint(rgba(theme.warning), 0.25); // not a size: a tint
                        out.backgrounds.push((bytes.clone(), fill));
                    }
                }
                // A word left for later in a comment: by how much it asks.
                DecorationKind::Computed(ComputedKind::Marker { urgency, sure, .. }) => {
                    if bytes.start < bytes.end {
                        let mut fill = rgba(theme.decoration_color(urgency.into()));
                        if !sure {
                            fill = tint(fill, 0.12); // not a size: a tint
                        } else if fill[3] == 255 {
                            fill = tint(fill, 0.25); // not a size: a tint
                        }
                        out.backgrounds.push((bytes.clone(), fill));
                    }
                }
                // What a number means: after it, as an inlay hint is drawn.
                DecorationKind::Computed(ComputedKind::Explained { meaning, value }) => {
                    if bytes.end <= range.end
                        && let Some(text) = meaning.explain(i128::from(value))
                    {
                        let weak = rgba(theme.gutter_foreground);
                        out.inlays.push(Inlay {
                            at: bytes.end,
                            text: format!(" {text} "),
                            color: weak,
                            caret_before: true,
                            underline: false,
                            background: Some(tint(weak, 0.18)), // not a size: a tint
                            swatch: None,
                        });
                    }
                }
                // A character that is not what it seems: what it is, before
                // it, or after a letter which letter it is not.
                DecorationKind::Computed(ComputedKind::Suspect { character, concern }) => {
                    if bytes.start >= range.start && bytes.end <= range.end {
                        let (text, after) = suspect_mark(character, concern);
                        let colour = rgba(match concern {
                            Concern::Space => theme.gutter_foreground,
                            _ => theme.warning,
                        });
                        out.inlays.push(Inlay {
                            at: if after { bytes.end } else { bytes.start },
                            text,
                            color: colour,
                            caret_before: after,
                            underline: false,
                            background: Some(tint(colour, 0.18)), // not a size: a tint
                            swatch: None,
                        });
                    }
                }
                // A colour the text writes: a sample of it before the text.
                DecorationKind::Computed(ComputedKind::Swatch { colour, place, .. }) => {
                    if place != SwatchPlace::Gutter && bytes.start >= range.start {
                        out.inlays.push(Inlay {
                            at: bytes.start,
                            text: " ".repeat(SWATCH_COLUMNS),
                            color: rgba(theme.gutter_foreground),
                            caret_before: false,
                            underline: false,
                            background: None,
                            swatch: Some(colour),
                        });
                    }
                }
                // An SVG the text names or writes: room for it, once it is
                // there. It is drawn there when the text is.
                DecorationKind::Computed(ComputedKind::Picture { place, .. }) => {
                    if place != SwatchPlace::Gutter
                        && bytes.start >= range.start
                        && self.picture(line, bytes.start, false)
                    {
                        out.inlays.push(Inlay {
                            at: bytes.start,
                            text: " ".repeat(PICTURE_COLUMNS),
                            color: rgba(theme.gutter_foreground),
                            caret_before: false,
                            underline: false,
                            background: None,
                            swatch: None,
                        });
                    }
                }
                // Code the build does not compile: faded, over every other
                // colour (pushed last).
                DecorationKind::Inactive => {
                    if bytes.start < bytes.end {
                        faded.push(bytes.clone());
                    }
                }
            }
        }
        if !faded.is_empty() {
            let colour = inactive_colour(theme);
            out.spans
                .extend(faded.into_iter().map(|bytes| (bytes, colour)));
        }
        if !self.extras.brackets.is_empty()
            && let Some(doc) = self.core.ide.document(self.core.id)
        {
            // Matching brackets (and unmatched ones in the error colour).
            let rope = doc.text.rope();
            let start = rope.line_to_char(line);
            let lb = rope.line_to_byte(line);
            let end_char = rope.byte_to_char(lb + self.core.line_len(line));
            let b = &self.extras.brackets;
            let first = b.partition_point(|(c, _)| *c < start);
            for &(c, matched) in b[first..].iter().take_while(|(c, _)| *c < end_char) {
                let a = rope.char_to_byte(c) - lb;
                if a < range.start || a >= range.end {
                    continue;
                }
                let color = if matched {
                    theme.highlight
                } else {
                    theme.error
                };
                let fill = tint(rgba(color), 0.4); // not a size: a tint
                out.backgrounds.push((a..a + 1, fill));
            }
        }
        if let Some(found) = &self.extras.found
            && let Some(doc) = self.core.ide.document(self.core.id)
        {
            // Every find match, tinted like highlights (the selected one is
            // the selection).
            let rope = doc.text.rope();
            let start = rope.line_to_char(line);
            let lb = rope.line_to_byte(line);
            let end_char = rope.byte_to_char(lb + self.core.line_len(line));
            let mut fill = rgba(theme.highlight);
            if fill[3] == 255 {
                fill = tint(fill, 0.25); // not a size: a tint
            }
            let first = found.partition_point(|r| r.end <= start);
            for r in found[first..]
                .iter()
                .take_while(|r| r.start < end_char.max(start + 1))
            {
                let a = rope.char_to_byte(r.start.max(start)) - lb;
                let b = rope.char_to_byte(r.end.min(end_char)) - lb;
                if a < b && b > range.start && a < range.end {
                    out.backgrounds.push((a..b, fill));
                }
            }
        }
        if !self.extras.snippet.is_empty()
            && let Some(doc) = self.core.ide.document(self.core.id)
        {
            // Snippet stops, tinted like highlights (the WebView marks them
            // with the accent).
            let rope = doc.text.rope();
            let start = rope.line_to_char(line);
            let lb = rope.line_to_byte(line);
            let end_char = rope.byte_to_char(lb + self.core.line_len(line));
            let mut fill = rgba(theme.highlight);
            if fill[3] == 255 {
                fill = tint(fill, 0.25); // not a size: a tint
            }
            for r in &self.extras.snippet {
                if r.end <= start || r.start >= end_char {
                    continue;
                }
                let a = rope.char_to_byte(r.start.max(start)) - lb;
                let b = rope.char_to_byte(r.end.min(end_char)) - lb;
                if a < b && b > range.start && a < range.end {
                    out.backgrounds.push((a..b, fill));
                }
            }
        }
        let number = line as u32 + 1;
        let len = self.core.line_len(line);
        if self
            .extras
            .debug
            .unreachable
            .iter()
            .any(|r| r.contains(&number))
            && len > 0
        {
            out.backgrounds
                .push((0..len, tint(rgba(theme.background), 0.6))); // not a size: a tint
            out.strikes.push((0..len, rgba(theme.gutter_foreground)));
        }
        if range.end == len
            && let Some((text, failure)) = self.extras.debug.notes.get(&number)
        {
            let color = if *failure {
                theme.error
            } else {
                theme.gutter_foreground
            };
            out.inlays.push(Inlay {
                at: len,
                text: format!("    {text}"),
                color: rgba(color),
                caret_before: true,
                underline: false,
                background: None,
                swatch: None,
            });
        }
        // Hints, lenses and notes in the order of their places.
        out.inlays.sort_by_key(|i| i.at);
    }

    fn marks(&self, line: usize, out: &mut LineMarks) {
        let n = line as u32 + 1;
        let e = &self.extras;
        let theme = &e.theme;
        let d = &e.debug;
        if d.paused == Some(n) {
            out.background = Some(tint(rgba(theme.warning), 0.25)); // not a size: a tint
        }
        if let Some(b) = d.breakpoints.get(&n) {
            // Kind by shape, state by fill: a ring is off or not set.
            let color = if b.enabled {
                rgba(theme.error)
            } else {
                rgba(theme.gutter_foreground)
            };
            let shape = match b.kind {
                BreakpointKind::Conditional => MarkShape::Glyph('?'),
                BreakpointKind::Log => MarkShape::Glyph('»'),
                BreakpointKind::Line if b.enabled && !b.unverified => MarkShape::Dot,
                BreakpointKind::Line => MarkShape::Ring,
            };
            out.gutter.push(Mark {
                shape,
                color,
                column: 0,
            });
        }
        // An agent session's breakpoint: a diamond, not a disc (AG-010).
        if let Some(a) = d.agent_breakpoints.get(&n) {
            out.gutter.push(Mark {
                shape: MarkShape::Diamond(a.enabled && !a.kept),
                color: if a.enabled {
                    rgba(theme.info)
                } else {
                    rgba(theme.gutter_foreground)
                },
                column: if d.breakpoints.contains_key(&n) { 1 } else { 0 },
            });
        }
        // Where the debugger stands, the predicted next statement and the
        // predicted failure: shapes, not only colour.
        if d.paused == Some(n) {
            out.gutter.push(Mark {
                shape: MarkShape::Arrow,
                color: rgba(theme.warning),
                column: 1,
            });
        } else if d.next_line == Some(n) {
            out.gutter.push(Mark {
                shape: MarkShape::Glyph('›'),
                color: rgba(theme.warning),
                column: 1,
            });
        }
        if d.failure_line == Some(n) {
            out.gutter.push(Mark {
                shape: MarkShape::Glyph('×'),
                color: rgba(theme.error),
                column: 1,
            });
        }
        // A bookmark takes what breakpoints and the debugger leave free.
        if let Ok(at) = e.bookmarks.binary_search_by_key(&line, |b| b.0) {
            let free = |column: &u8| out.gutter.iter().all(|m| m.column != *column);
            if let Some(column) = [0, 1].into_iter().find(free) {
                let digit = e.bookmarks[at]
                    .1
                    .and_then(|n| char::from_digit(n.into(), 10));
                out.gutter.push(Mark {
                    shape: digit.map_or(MarkShape::Ribbon, MarkShape::Glyph),
                    color: rgba(theme.info),
                    column,
                });
            }
        }
        self.placed_guides(line, out);
        if let Some((unit, color)) = e.guides.filter(|_| out.placed_guides.is_empty()) {
            let unit = if unit == 0 {
                self.tab
            } else {
                usize::from(unit)
            };
            let levels = self
                .folding
                .guide_columns(&self.core, line, self.tab, GUIDE_REACH)
                / unit.max(1);
            if levels > 0 {
                out.guides = Some(Guides {
                    levels: levels.min(MAX_GUIDE_LEVELS) as u8,
                    unit: unit.min(usize::from(u8::MAX)) as u8,
                    color,
                });
            }
        }
        // Change marks: a bar beside added and modified lines, a wedge
        // where lines were deleted (shape, not only colour).
        let i = e.changes.partition_point(|m| m.lines.end <= line);
        if let Some(m) = e.changes.get(i).filter(|m| m.lines.start <= line) {
            let (shape, color) = match m.kind {
                ChangeKind::Added => (MarkShape::Bar, e.change_colors[0]),
                ChangeKind::Modified => (MarkShape::Bar, e.change_colors[1]),
                ChangeKind::Deleted => (MarkShape::Wedge(m.above), e.change_colors[2]),
            };
            out.gutter.push(Mark {
                shape,
                color,
                column: ide_editor_view::EDGE_COLUMN,
            });
        }
        // Coverage: a glyph per line that ran or did not (shape, not only
        // colour: `+` covered, `~` partly, `-` not run).
        if let Ok(i) = e.coverage.binary_search_by_key(&line, |(l, _)| *l) {
            use ide_core::coverage::LineState;
            let (glyph, color) = match e.coverage[i].1 {
                LineState::Covered => ('+', e.coverage_colors[0]),
                LineState::Partial => ('~', e.coverage_colors[1]),
                LineState::Uncovered => ('-', e.coverage_colors[2]),
            };
            out.gutter.push(Mark {
                shape: MarkShape::Glyph(glyph),
                color,
                column: e.coverage_column(),
            });
        }
        // Tests declared on this line: a run mark, its result by shape
        // (`▶` run, `✓` passed, `✗` failed, `●` running).
        if let Ok(i) = e.tests.binary_search_by_key(&line, |(l, _)| *l) {
            let (glyph, color) = match e.tests[i].1 {
                RunMark::Run => ('▶', e.test_colors[0]),
                RunMark::Passed => ('✓', e.test_colors[1]),
                RunMark::Failed => ('✗', e.test_colors[2]),
                RunMark::Running => ('●', e.test_colors[0]),
            };
            out.gutter.push(Mark {
                shape: MarkShape::Glyph(glyph),
                color,
                column: TEST_COLUMN,
            });
        }
        // Tints and marks of extensions give way to the editor's own.
        for form in self.on_line(line) {
            match form {
                LineForm::Tint(tone) if out.background.is_none() => {
                    out.background =
                        Some(tint(tone_colour(theme, e.coverage_colors[0], tone), 0.1)); // not a size: a tint
                }
                LineForm::Mark(tone) if out.gutter.iter().all(|m| m.column != 1) => {
                    // A shape each, not only a colour.
                    let glyph = match tone {
                        Tone::Error => '×',
                        Tone::Warning => '!',
                        Tone::Information | Tone::Hint => 'i',
                        Tone::Success => '✓',
                    };
                    out.gutter.push(Mark {
                        shape: MarkShape::Glyph(glyph),
                        color: tone_colour(theme, e.coverage_colors[0], tone),
                        column: 1,
                    });
                }
                _ => {}
            }
        }
        // The line's first colour, where nothing else stands.
        if out.gutter.iter().all(|m| m.column != 1)
            && let Some((_, colour)) = self.swatch(line, |place| place != SwatchPlace::Text)
        {
            out.gutter.push(Mark {
                shape: MarkShape::Swatch(rgba(theme.gutter_foreground)),
                color: colour,
                column: 1,
            });
        }
        if out.gutter.iter().all(|m| m.column != 1)
            && let Some(byte) = self.gutter_picture(line)
        {
            self.picture(line, byte, true);
        }
        out.note = self.note(line).map(|(text, tone, _)| LineNote {
            text,
            color: tone_colour(theme, e.coverage_colors[0], tone),
        });
        // Fold markers: open blocks that can fold, and folded ones.
        let folded = self.folding.is_folded(line);
        if folded || self.folding.can_fold(&self.core, line, self.tab) {
            out.gutter.push(Mark {
                shape: MarkShape::Chevron(!folded),
                color: rgba(theme.gutter_foreground),
                column: FOLD_COLUMN,
            });
        }
    }
}

/// The run marks of `id`, read again only when the core's tests
/// (`generation`) or the document changed. Several tests on one line show
/// the worst result.
fn test_lines(ide: &Ide, id: DocumentId, state: &mut ViewState, generation: u64) -> TestLines {
    let revision = ide.document(id).map_or(0, |d| d.revision().0);
    if let Some((g, r, lines)) = &state.tests
        && *g == generation
        && *r == revision
    {
        return lines.clone();
    }
    let lines: TestLines = Rc::new(run_marks(&ide.test_marks(id)));
    state.tests = Some((generation, revision, lines.clone()));
    lines
}

/// One mark per line from the core's test marks (sorted by line).
pub fn run_marks(marks: &[ide_core::test_explorer::TestMark]) -> Vec<(usize, RunMark)> {
    use ide_core::test_explorer::TestStatus;
    let rank = |m: RunMark| match m {
        RunMark::Run => 0,
        RunMark::Passed => 1,
        RunMark::Running => 2,
        RunMark::Failed => 3,
    };
    let mut out: Vec<(usize, RunMark)> = Vec::new();
    for m in marks {
        let mark = if m.running {
            RunMark::Running
        } else if m.stale {
            RunMark::Run
        } else {
            match m.status {
                TestStatus::Passed => RunMark::Passed,
                TestStatus::Failed | TestStatus::Errored => RunMark::Failed,
                TestStatus::Unknown | TestStatus::Skipped => RunMark::Run,
            }
        };
        let line = m.line as usize;
        match out.iter_mut().find(|(l, _)| *l == line) {
            Some((_, have)) if rank(mark) > rank(*have) => *have = mark,
            Some(_) => {}
            None => out.push((line, mark)),
        }
    }
    out.sort_by_key(|(l, _)| *l);
    out
}

/// The coverage marks of `id`, read again only when the core's coverage
/// results (`generation`) or the document changed.
fn coverage_lines(
    ide: &Ide,
    id: DocumentId,
    state: &mut ViewState,
    generation: u64,
) -> CoverageLines {
    let revision = ide.document(id).map_or(0, |d| d.revision().0);
    if let Some((g, r, lines)) = &state.coverage
        && *g == generation
        && *r == revision
    {
        return lines.clone();
    }
    let lines: CoverageLines = Rc::new(
        ide.coverage_marks(id)
            .map(|m| {
                let mut v: Vec<_> = m.lines.iter().map(|l| (l.line as usize, l.state)).collect();
                v.sort_by_key(|(l, _)| *l);
                v
            })
            .unwrap_or_default(),
    );
    state.coverage = Some((generation, revision, lines.clone()));
    lines
}

/// Show the editor of document `id` in `ui`, in `pane` (0, or 1 for the
/// second pane of a split). `others` are the views of the same document in
/// other panes, which follow its edits.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    ide: &mut Ide,
    id: DocumentId,
    host: &mut Host,
    state: &mut ViewState,
    pane: usize,
    font_size: f32,
    ghost: Option<&GhostText>,
) -> EditorOutput {
    let mut output = EditorOutput::default();
    let Some(doc) = ide.document(id) else {
        return output;
    };
    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let accessible_name = format!("Editor: {}", doc.file_name());

    // Shared state follows the zoom, the font size and the theme.
    let style = host.look.style((font_size * ppp).round());
    let shared = host
        .shared
        .get_or_insert_with(|| Shared::new(style.clone(), Colors::default()));
    shared.set_style(style);
    let mut extras = Extras::read(ide, id);
    extras.picture_sides = shared.picture_sides();
    shared.set_colors(colors_of(&extras.theme));
    state.changes.update(ide, id);
    let revision = ide.document(id).map(|d| d.revision().0);
    extras.found = state
        .find_matches
        .as_ref()
        .filter(|(r, _)| Some(*r) == revision)
        .map(|(_, m)| m.clone());
    extras.changes = state.changes.marks().to_vec();
    extras.coverage = coverage_lines(ide, id, state, host.coverage_generation);
    extras.tests = test_lines(ide, id, state, host.tests_generation);
    extras.change_colors = [
        crate::style::tokens(&ctx)
            .palette
            .tone(ide_core::languages::IconTone::Green)
            .0,
        rgba(extras.theme.info),
        rgba(extras.theme.error),
    ];
    extras.coverage_colors = [
        extras.change_colors[0],
        rgba(extras.theme.warning),
        rgba(extras.theme.error),
    ];
    extras.test_colors = [
        rgba(extras.theme.gutter_foreground),
        extras.change_colors[0],
        rgba(extras.theme.error),
    ];
    {
        let mut cache = state.cache.borrow_mut();
        cache.skip_diagnostics = true;
        // Every class, not only those the theme names: a class without its
        // own colour (plain variables) takes the theme's text colour.
        let palette: HashMap<_, _> = ide_core::languages::HighlightClass::ALL
            .iter()
            .map(|class| (*class, rgba(extras.theme.syntax_color(*class))))
            .collect();
        if cache.palette.as_ref() != Some(&palette) {
            cache.palette = Some(palette);
            cache.invalidate();
        }
    }

    let full = ui.available_rect_before_wrap();
    let tokens = crate::style::tokens(ui.ctx());
    let scrollbar = tokens.sizes.scrollbar;
    // The minimap strip, between the text and the scroll bar, only while
    // its setting is on and the editor is wide enough.
    let minimap_w = if ide.settings().editor.minimap
        && full.width() > crate::minimap::MIN_EDITOR_STRIPS * crate::minimap::WIDTH
    {
        crate::minimap::WIDTH
    } else {
        0.0
    };
    let rect = Rect::from_min_max(
        full.min,
        Pos2::new(full.max.x - scrollbar - minimap_w, full.max.y),
    );
    // The editor is a `Ui` of its own that senses input, so that its id is
    // at once the focused widget, the text input node of the accessibility
    // tree and the parent of the text run nodes. Its id does not depend on
    // where it sits in the window: a panel opening or closing around it
    // must not change the focused widget (or the editor loses the keyboard).
    let mut ed = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .scope_id(egui::Id::unique(("sorite-editor", id, pane)))
            .sense(Sense::click_and_drag()),
    );
    ed.expand_to_include_rect(rect);
    let widget_id = ed.unique_id();
    let response = ed.response();
    ui.advance_cursor_after_rect(full);

    if state.request_focus && pane == state.focused_pane {
        // Kept until it holds: a request made while a dialog is closing is
        // refused for that frame (the modal layer is still on top).
        if ctx.memory(|m| m.has_focus(widget_id)) {
            state.request_focus = false;
        } else {
            ctx.memory_mut(|m| m.request_focus(widget_id));
        }
    }
    let has_focus = ctx.memory(|m| m.has_focus(widget_id));
    // A request for another pane (a new editor group) wins over the pane
    // that still has the keyboard until the request holds.
    if has_focus && !(state.request_focus && state.focused_pane != pane) {
        state.focused_pane = pane;
        host.focused_widget = Some(widget_id);
    }
    let main = pane == state.focused_pane;

    while state.panes.len() <= pane {
        state.panes.push(PaneView::default());
    }
    // The view works in physical pixels, on the pixel grid.
    let origin = Pos2::new((rect.min.x * ppp).round(), (rect.min.y * ppp).round());
    let size = Vec2::new((rect.width() * ppp).floor(), (rect.height() * ppp).floor());
    let to_view = |p: Pos2| (p.x * ppp - origin.x, p.y * ppp - origin.y);
    let to_screen = |x: f32, y: f32| Pos2::new((origin.x + x) / ppp, (origin.y + y) / ppp);

    let mut view = std::mem::take(&mut state.panes[pane].view);
    view.set_size(size.x, size.y);
    let test_column = u8::from(!extras.tests.is_empty());
    let coverage_column = u8::from(!extras.coverage.is_empty());
    view.set_mark_columns(FOLD_COLUMN + 1 + test_column + coverage_column);
    view.set_sticky(host.sticky);
    if main {
        let now = Instant::now();
        state.folding.update(ide, id, now);
        ide.request_caret_block(id);
        if response.has_focus() {
            ide.follow_last_change(id);
            ide.follow_requirements(id);
        }
        ide.follow_coverage(id);
        // Ask the server for folding ranges at the end of a typing pause.
        if let Some(at) = state.folding.next_update() {
            ctx.request_repaint_after(at.saturating_duration_since(now));
        }
        // Colours, hints, lenses, occurrences and the outline for what this
        // pane shows, after a pause (the WebView's delays).
        let frame = semantic_frame(ide, id, &view);
        if let Some(at) = state
            .semantic
            .update(ide, id, now, semantics::Wants::ALL, &frame)
        {
            ctx.request_repaint_after(at.saturating_duration_since(now));
        }
    }
    // Folds follow the text: carried from the revision they were recorded
    // at, then recorded again.
    if let Some(rev) = ide.document(id).map(|d| d.revision().0) {
        let pv = &mut state.panes[pane];
        if let Some((at, offsets, lines)) = pv.fold_marks.take()
            && at != rev
            && view.folds() == lines.as_slice()
        {
            view.set_folds(folding::map_folds(ide, id, at, offsets));
        }
        pv.fold_marks = (!view.folds().is_empty()).then(|| {
            (
                rev,
                folding::fold_offsets(ide, id, view.folds()),
                view.folds().to_vec(),
            )
        });
    }
    let tab = host.shared.as_ref().map_or(4, |sh| sh.style.tab_width);
    let cache = &state.cache;
    macro_rules! src {
        () => {
            AppSource {
                core: CoreSource { ide, id, cache },
                extras: &extras,
                folding: &state.folding,
                semantic: &state.semantic,
                tab,
            }
        };
    }

    // Folds kept from the last session, once the blocks are known.
    if main
        && let Some((deadline, _)) = &state.restore_folds
        && (state.folding.syntax_current() || Instant::now() >= *deadline)
        && let Some((_, saved)) = state.restore_folds.take()
    {
        let source = src!();
        let mut all = view.folds().to_vec();
        for (header, _) in saved {
            let header = header as usize;
            if let Some(end) = state.folding.end(&source, header, tab)
                && !all
                    .iter()
                    .any(|r| r.contains(&header) || r.start == header + 1)
            {
                all.push(header + 1..end + 1);
            }
        }
        view.set_folds(all);
    }

    // Something other than this view moved the selections of record (find,
    // a command, undo, another pane): the view takes them.
    let record = doc::selection_state(ide, id);
    if record != state.agreed {
        // The pane the user works in takes them; another pane keeps its own.
        // Caret affinity survives: a set seen before gets its own back;
        // carets the core carried through an edit keep theirs.
        let carried = record.as_ref().map(|r| r.0) != state.agreed.as_ref().map(|a| a.0);
        let target = if main {
            Some(&mut view)
        } else {
            state.panes.get_mut(state.focused_pane).map(|p| &mut p.view)
        };
        if let Some(target) = target {
            let before = doc::affinity_of(target);
            doc::pull_selections(ide, id, target);
            state.affinity.restore(ide, id, target, &before, carried);
        }
        state.scroll_to_caret = true;
        state.agreed = record;
    }
    let shared = host.shared.as_mut().expect("created above");

    // Input. Keyboard only while focused.
    let mut actions: Vec<Action> = Vec::new();
    // Tab and Escape, after how many of `actions`.
    let mut keys_at: Vec<(usize, Key, Modifiers)> = Vec::new();
    let mut copy = None;
    // The context menu's Cut, Copy and Paste (NF-014): applied by the
    // pane that has the keyboard, as the keys would be.
    if pane == state.focused_pane
        && let Some(clip) = state.clipboard.take()
    {
        match clip {
            Clip::Cut => copy = Some(true),
            Clip::Copy => copy = Some(false),
            Clip::Paste(t) => {
                let t = crate::clipboard::from_system(&t);
                let size = ide.document(id).map_or(0, |d| d.text.len_bytes());
                if size + t.len() > ide_core::text::MAX_DOCUMENT_BYTES {
                    output.notice = Some(Notice::Warning(format!(
                        "Paste refused: the document would exceed {} MiB",
                        ide_core::text::MAX_DOCUMENT_BYTES >> 20
                    )));
                } else {
                    actions.push(Action::Paste(t));
                }
            }
        }
    }
    if has_focus {
        // While a popup is open, Escape closes it instead of leaving the
        // editor (egui applies this filter to the next frame's keys).
        // So does a selection or a second caret, which Escape collapses
        // first; a second Escape leaves the editor.
        let popup_open = ide.completion().is_some_and(|c| c.doc == id)
            || ide.signature_help().is_some_and(|s| s.doc == id)
            || ide.hover().is_some_and(|h| h.doc == id)
            || ghost.is_some()
            || state.snippet.as_ref().is_some_and(|s| s.doc == id)
            || view.selections().len() > 1
            || !view.selections()[0].is_empty();
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                widget_id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: popup_open,
                },
            );
        });
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::Text(t) => {
                    output.typed = true;
                    actions.push(Action::Text(t));
                }
                Event::Paste(t) => {
                    // Line breaks as the document holds them; nothing over
                    // the document size limit (the core's bound).
                    let t = crate::clipboard::from_system(&t);
                    let size = ide.document(id).map_or(0, |d| d.text.len_bytes());
                    if size + t.len() > ide_core::text::MAX_DOCUMENT_BYTES {
                        output.notice = Some(Notice::Warning(format!(
                            "Paste refused: the document would exceed {} MiB",
                            ide_core::text::MAX_DOCUMENT_BYTES >> 20
                        )));
                    } else {
                        actions.push(Action::Paste(t));
                    }
                }
                Event::Copy => copy = Some(false),
                Event::Cut => copy = Some(true),
                Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
                    actions.push(Action::Preedit(text))
                }
                Event::Ime(egui::ImeEvent::Commit(t)) => actions.push(Action::Commit(t)),
                Event::Ime(_) => actions.push(Action::Preedit(String::new())),
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if let Some(command) = fold_key(physical_key.unwrap_or(key), modifiers) {
                        state.fold_commands.push(command);
                        continue;
                    }
                    // The semantic popups own keys first; then the inline
                    // suggestion; then the editor.
                    let before = doc::selection_state(ide, id);
                    if popup_key(ide, id, key, modifiers, &mut output).is_some() {
                        // An accepted completion edits in the core and puts
                        // the caret after the inserted text: the view takes
                        // that caret now, before the next key of this frame.
                        if doc::selection_state(ide, id) != before {
                            doc::pull_selections(ide, id, &mut view);
                        }
                        state.scroll_to_caret = true;
                        continue;
                    }
                    if let Some(ghost) = ghost {
                        if ghost.accept.logical_key == key
                            && modifiers.matches_exact(ghost.accept.modifiers)
                        {
                            output.ghost_accept = true;
                            continue;
                        }
                        if ghost.dismiss.logical_key == key
                            && modifiers.matches_exact(ghost.dismiss.modifiers)
                        {
                            output.ghost_dismiss = true;
                            continue;
                        }
                    }
                    if matches!(key, Key::Tab | Key::Escape) {
                        // Snippet stops and live templates decide in order
                        // with the other input.
                        keys_at.push((actions.len(), key, modifiers));
                        continue;
                    }
                    actions.extend(key_action(key, modifiers));
                }
                _ => {}
            }
        }
    }

    // Scroll bar.
    let bar = Rect::from_min_max(Pos2::new(rect.max.x + minimap_w, rect.min.y), full.max);
    let bar_response = ui.interact(bar, widget_id.with("scrollbar"), Sense::click_and_drag());
    let (top_frac, shown_frac) = view.scroll_fraction(&src!());
    let lines = ide.document(id).map_or(1, |d| d.text.len_lines()).max(1);
    // Minimap: a click or drag centres the editor on that line.
    let minimap = (minimap_w > 0.0).then(|| {
        Rect::from_min_max(
            Pos2::new(rect.max.x, rect.min.y),
            Pos2::new(rect.max.x + minimap_w, full.max.y),
        )
    });
    if let Some(strip) = minimap {
        let response = ui.interact(strip, widget_id.with("minimap"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, "Minimap"));
        if let Some(p) = response.interact_pointer_pos() {
            let line = crate::minimap::line_at(strip, lines, p.y);
            let shown = view.visible_lines().len();
            view.scroll_to_line(line.saturating_sub(shown / 2));
        }
    }
    if let Some(p) = bar_response.interact_pointer_pos() {
        let thumb_h = (bar.height() * shown_frac).max(tokens.sizes.thumb_min);
        let pv = &mut state.panes[pane];
        if bar_response.drag_started() || bar_response.clicked() {
            let thumb_top = bar.min.y + (bar.height() - thumb_h) * top_frac.min(1.0);
            pv.thumb_drag = Some(if (thumb_top..thumb_top + thumb_h).contains(&p.y) {
                p.y - thumb_top
            } else {
                thumb_h * 0.5
            });
        }
        if let Some(grab) = pv.thumb_drag {
            let frac =
                ((p.y - grab - bar.min.y) / (bar.height() - thumb_h).max(1.0)).clamp(0.0, 1.0);
            view.scroll_to_line(((lines as f32) * frac * (1.0 - shown_frac)).round() as usize);
        }
    }
    if bar_response.drag_stopped() {
        state.panes[pane].thumb_drag = None;
    }

    // Pointer.
    let (pressed, pointer, mods, scroll) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.interact_pos(),
            i.modifiers,
            i.smooth_scroll_delta,
        )
    });
    let mut gutter_click = None;
    if let Some(p) = pointer {
        let (x, y) = to_view(p);
        if pressed && response.contains_pointer() {
            response.request_focus();
            let lens_line = (x >= view.gutter_width())
                .then(|| lens_line_at(ide, id, &state.semantic, &mut view, shared, &src!(), x, y))
                .flatten();
            let note = view.note_at(shared, x, y);
            let sample = (x >= view.gutter_width())
                .then(|| swatch_at(&mut view, shared, &src!(), x, y))
                .flatten();
            if x < view.gutter_width() {
                gutter_click = view.line_at(y).map(|line| (line, x));
            } else if let Some(line) = lens_line {
                // A code lens at the end of the line: run it (or choose).
                output.lens_line = Some(line);
            } else if let Some(at) = (x >= view.gutter_width())
                .then(|| hint_at(&mut view, shared, &src!(), x, y))
                .flatten()
                .and_then(|pos| at_char(ide, id, pos))
            {
                output.number_at = Some((at, p));
            } else if let Some(at) = (x >= view.gutter_width())
                .then(|| suspect_at(&mut view, shared, &src!(), x, y))
                .flatten()
                .and_then(|pos| at_char(ide, id, pos))
            {
                output.character_at = Some((at, p));
            } else if let Some(at) = (x >= view.gutter_width())
                .then(|| picture_at(&mut view, shared, &src!(), x, y))
                .flatten()
                .and_then(|pos| at_char(ide, id, pos))
            {
                output.picture_at = Some((at, p));
            } else if let Some(at) = sample.and_then(|pos| at_char(ide, id, pos)) {
                output.colour_at = Some((at, p));
            } else if let Some((line, about)) =
                note.and_then(|line| Some((line, src!().note(line)?.2?)))
            {
                match about {
                    // The caret goes there and its fixes open.
                    About::Problem(at) => output.fix_at = Some(at),
                    About::Change => output.change_at = Some(p),
                    About::Requirement(at) => output.requirement_at = Some((at, p)),
                    About::Coverage => output.coverage_at = Some((line, p)),
                }
            } else {
                let pv = &mut state.panes[pane];
                let clicks = match pv.last_press {
                    Some((t, at, n))
                        if t.elapsed() < Duration::from_millis(400)
                            && at.distance(p) < CLICK_SLOP =>
                    {
                        n % 3 + 1
                    }
                    _ => 1,
                };
                pv.last_press = Some((Instant::now(), p, clicks));
                actions.push(Action::Press {
                    x,
                    y,
                    extend: mods.shift,
                    add: mods.alt,
                    clicks,
                });
                if mods.command && clicks == 1 {
                    output.goto_definition = true;
                }
            }
        } else if response.dragged() && state.panes[pane].thumb_drag.is_none() {
            actions.push(Action::Drag { x, y });
        }
    }
    // A secondary click outside every selection moves the caret there
    // first, so the context menu acts where it was opened (as in the
    // WebView editor).
    if let Some(p) = pointer
        && response.contains_pointer()
        && ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary))
    {
        let (x, y) = to_view(p);
        response.request_focus();
        if x >= view.gutter_width()
            && let Some(pos) = view.pos_at(shared, &src!(), x, y)
            && let Some(d) = ide.document(id)
        {
            let at = doc::pos_to_char(&d.text, pos);
            let inside = std::iter::once(&d.selection)
                .chain(&d.secondary_selections)
                .any(|s| s.start() <= at && at <= s.end() && s.start() != s.end());
            if !inside {
                actions.push(Action::Press {
                    x,
                    y,
                    extend: false,
                    add: false,
                    clicks: 1,
                });
            }
        }
    }
    // Middle click pastes the primary selection where clicked (Linux).
    if cfg!(target_os = "linux")
        && let Some(p) = pointer
        && response.contains_pointer()
        && ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Middle))
        && let Some(text) = host.primary.get()
    {
        let (x, y) = to_view(p);
        response.request_focus();
        actions.push(Action::Press {
            x,
            y,
            extend: false,
            add: false,
            clicks: 1,
        });
        actions.push(Action::Paste(text));
    }
    if view.text_drag_pending() && ui.input(|i| i.pointer.primary_released()) {
        // Ends a drag of selected text: Ctrl (Option on macOS) copies it
        // instead of moving it, as in the WebView editor.
        let copy = if cfg!(target_os = "macos") {
            mods.alt
        } else {
            mods.ctrl || mods.command
        };
        actions.push(Action::Release { copy });
    }
    if main {
        if let Some(at) = state.scripted_carets.take()
            && let Some(d) = ide.document(id)
        {
            let sels = at
                .iter()
                .map(|&c| {
                    let p = doc::char_to_pos(&d.text, c);
                    ide_editor_view::Sel::new(p, p)
                })
                .collect();
            view.set_selections(sels);
            doc::push_selections(ide, id, &view);
            state.agreed = doc::selection_state(ide, id);
        }
        actions.append(&mut state.scripted);
    }
    if response.contains_pointer() && scroll != Vec2::ZERO {
        actions.push(Action::Scroll {
            dx: -scroll.x * ppp,
            dy: -scroll.y * ppp,
        });
    }
    if let Some((line, x)) = gutter_click {
        let column = view.mark_column_at(shared, x);
        if column == Some(ide_editor_view::EDGE_COLUMN) && state.changes.at(line).is_some() {
            // A change mark: its preview (NF-019); never a breakpoint.
            output.change_click = pointer.map(|p| (line, p));
        } else if column == Some(TEST_COLUMN)
            && state
                .tests
                .as_ref()
                .is_some_and(|(_, _, marks)| marks.binary_search_by_key(&line, |(l, _)| *l).is_ok())
        {
            // A run mark: its Run and Debug menu, through the core's
            // at-cursor commands (the caret moves to the test's line).
            output.test_click = pointer.map(|p| (line, p));
        } else if column == Some(FOLD_COLUMN) {
            // The fold column folds or unfolds the block.
            state.folding.toggle(&mut view, &src!(), tab, line);
            doc::push_selections(ide, id, &view);
            state.agreed = doc::selection_state(ide, id);
        } else if let Some(at) = (column == Some(1))
            .then(|| {
                let src = src!();
                let byte = src.gutter_picture(line)?;
                src.picture(line, byte, true).then_some(byte)
            })
            .flatten()
            .and_then(|byte| at_char(ide, id, ide_editor_view::Pos::new(line, byte)))
        {
            output.picture_at = pointer.map(|p| (at, p));
        } else if let Some(at) = (column == Some(1))
            .then(|| gutter_swatch(&src!(), line))
            .flatten()
            .and_then(|pos| at_char(ide, id, pos))
        {
            output.colour_at = pointer.map(|p| (at, p));
        } else if let Some(path) = ide.document(id).map(|d| d.path.clone())
            && let Err(err) = ide.toggle_breakpoint(&path, line as u32 + 1)
        {
            output.notice = Some(Notice::Warning(err));
        }
    }

    // An assistive client moves the caret or the selection, possibly to a
    // line that is not on screen.
    let requests: Vec<egui::accesskit::TextSelection> = ui.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::SetTextSelection,
                    target_node,
                    data: Some(egui::accesskit::ActionData::SetTextSelection(sel)),
                    ..
                }) if *target_node == widget_id.accesskit_id() => Some(*sel),
                _ => None,
            })
            .collect()
    });
    if let (Some(sel), Some(tree)) = (requests.last(), &state.panes[pane].a11y) {
        let resolve = |p: &egui::accesskit::TextPosition| {
            tree.runs
                .iter()
                .find(|r| run_id(widget_id, r).accesskit_id() == p.node)
                .map(|r| View::a11y_position(r, p.character_index))
        };
        if let (Some(anchor), Some(head)) = (resolve(&sel.anchor), resolve(&sel.focus)) {
            view.set_selections(vec![Sel::new(anchor, head)]);
            view.reveal(shared, &src!());
            doc::push_selections(ide, id, &view);
        }
    }
    // A client asks for a run off screen to be shown (to get its
    // character rectangles, or to show the user where it reads).
    let shown: Vec<egui::accesskit::NodeId> = ui.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::ScrollIntoView,
                    target_node,
                    ..
                }) => Some(*target_node),
                _ => None,
            })
            .collect()
    });
    if let (Some(node), Some(tree)) = (shown.last(), &state.panes[pane].a11y)
        && let Some(run) = tree
            .runs
            .iter()
            .find(|r| run_id(widget_id, r).accesskit_id() == *node && !r.visible)
    {
        view.scroll_to_line(run.line.saturating_sub(3));
    }

    // Input or a focus change restarts the blink (as the WebView's editor).
    if has_focus && (!actions.is_empty() || response.gained_focus()) {
        host.caret.input(Instant::now());
    }

    // Folding commands (keys, menu, palette): presentation only.
    if main {
        let commands = std::mem::take(&mut state.fold_commands);
        for command in &commands {
            state.folding.run(&mut view, &src!(), tab, *command);
        }
        if !commands.is_empty() {
            // Carets inside a new fold moved to its header.
            doc::push_selections(ide, id, &view);
            state.agreed = doc::selection_state(ide, id);
        }
    }

    // Surround With: the focused pane's selection.
    if main && let Some(index) = state.surround.take() {
        let range = ide.document(id).map(|d| {
            let s = &view.selections()[0];
            let (a, b) = (
                doc::pos_to_char(&d.text, s.anchor),
                doc::pos_to_char(&d.text, s.head),
            );
            a.min(b)..a.max(b)
        });
        if let Some(range) = range.filter(|r| !r.is_empty()) {
            match snippets::expand(ide, id, &mut view, index, range) {
                Ok(s) => {
                    state.snippet_seen = s.as_ref().map(|s| s.started);
                    state.snippet = s;
                }
                Err(err) => output.notice = Some(Notice::Warning(err)),
            }
            view.reveal(shared, &src!());
        }
    }

    // Apply: each action is one view step; each intent one core
    // transaction; selections of record come back. Tab and Escape go to
    // the snippet stops and live templates first.
    let mut steps: Vec<Step> = Vec::with_capacity(actions.len() + keys_at.len());
    let mut keys = keys_at.into_iter().peekable();
    for (i, action) in actions.into_iter().enumerate() {
        while let Some((_, key, m)) = keys.next_if(|k| k.0 <= i) {
            steps.push(Step::Key(key, m));
        }
        steps.push(Step::Act(action));
    }
    steps.extend(keys.map(|(_, key, m)| Step::Key(key, m)));
    for step in steps {
        let action = match step {
            Step::Act(action) => action,
            Step::Key(key, m) => {
                let snippet = SnippetState {
                    session: &mut state.snippet,
                    seen: &mut state.snippet_seen,
                };
                match snippet_key(ide, id, &mut view, snippet, key, m, &mut output) {
                    Some(action) => action,
                    None => {
                        view.reveal(shared, &src!());
                        continue;
                    }
                }
            }
        };
        let quiet = matches!(
            action,
            Action::Scroll { .. } | Action::Press { .. } | Action::Drag { .. }
        );
        let intent = view.act(shared, &src!(), action);
        match intent {
            Some(intent) => {
                let mut others: Vec<&mut View> = state
                    .panes
                    .iter_mut()
                    .enumerate()
                    .filter(|(i, _)| *i != pane)
                    .map(|(_, p)| &mut p.view)
                    .collect();
                let before = doc::affinity_of(&view);
                doc::apply_shared(ide, id, &mut view, intent, &mut others);
                // Undo and redo bring back a selection set seen before.
                state.affinity.restore(ide, id, &mut view, &before, false);
            }
            None => doc::push_selections(ide, id, &view),
        }
        if !quiet {
            view.reveal(shared, &src!());
        }
    }
    // A snippet the core just expanded (a completion) starts a session;
    // a session ends when the carets leave its current stop.
    if main {
        if let Some(s) = Snippet::from_core(ide, id)
            && state.snippet_seen != Some(s.started)
        {
            state.snippet_seen = Some(s.started);
            state.snippet = Some(s);
        }
        if let Some(s) = state.snippet.as_mut().filter(|s| s.doc == id) {
            let carets: Vec<usize> = ide.document(id).map_or_else(Vec::new, |d| {
                std::iter::once(&d.selection)
                    .chain(&d.secondary_selections)
                    .map(|s| s.head)
                    .collect()
            });
            if !s.follow(ide) || !s.holds(ide, &carets) {
                state.snippet = None;
            }
        }
    }
    if let Some(cut) = copy {
        doc::push_selections(ide, id, &view);
        // Every selection, or the carets' lines when all are empty.
        let (clip, _) = view.copy(&src!());
        shared.linewise_clip = clip.linewise.then(|| clip.text.clone());
        ctx.copy_text(crate::clipboard::to_system(&clip.text));
        ide.copied(id, &clip.text);
        if cut && let Some(intent) = view.cut(shared, &src!()) {
            doc::apply(ide, id, &mut view, intent);
            view.reveal(shared, &src!());
        }
    }

    // A new selection is offered as the primary selection (Linux), once.
    if cfg!(target_os = "linux")
        && has_focus
        && let Some(d) = ide.document(id)
    {
        let (a, b) = (d.selection.anchor, d.selection.head);
        let key = (id, a, b, d.revision());
        if a != b
            && a.abs_diff(b) <= crate::clipboard::MAX_PRIMARY_BYTES
            && host.primary_offered != Some(key)
        {
            host.primary_offered = Some(key);
            if let Some(text) = ide.selected_text(id) {
                host.primary.set(&text);
            }
        }
    }

    // Inline suggestion: its first line after the caret, in the view.
    let head_char = ide.document(id).map_or(0, |d| d.selection.head);
    let ghost_here = ghost.filter(|g| {
        g.offset == head_char
            && view.selections().len() == 1
            && ide.completion().is_none_or(|c| c.doc != id)
    });
    view.set_ghost(ghost_here.map(|g| g.text.lines().next().unwrap_or("").to_owned()));

    if state.scroll_to_caret && main {
        state.scroll_to_caret = false;
        view.reveal(shared, &src!());
    }

    // Paint.
    let (caret_on, next_phase) = host.caret.phase(Instant::now());
    if has_focus && let Some(next) = next_phase {
        ctx.request_repaint_after(next);
    }
    state.affinity.note(ide, id, &view);
    // Brackets at the carets (at most MAX_BRACKET_CARETS), found again
    // when the text or the carets change.
    if let Some(d) = ide.document(id) {
        let rev = d.revision().0;
        let heads: Vec<usize> = std::iter::once(&d.selection)
            .chain(&d.secondary_selections)
            .take(MAX_BRACKET_CARETS)
            .map(|s| s.head)
            .collect();
        let fresh = state
            .brackets
            .as_ref()
            .is_some_and(|(r, h, _)| *r == rev && *h == heads);
        if !fresh {
            let mut marks = Vec::new();
            for &h in &heads {
                if let Some(m) = ide_workbench::model::brackets::at_caret(ide, id, h) {
                    marks.push((m.at, m.other.is_some()));
                    marks.extend(m.other.map(|o| (o, true)));
                }
            }
            marks.sort_unstable();
            marks.dedup();
            state.brackets = Some((rev, heads, Rc::new(marks)));
        }
        extras.brackets = state
            .brackets
            .as_ref()
            .map(|b| b.2.clone())
            .unwrap_or_default();
    }
    extras.snippet = state
        .snippet
        .as_ref()
        .filter(|s| s.doc == id)
        .map_or_else(Vec::new, |s| s.fields(ide));
    state.folding.show_folded(view.folds());
    view.paint(shared, &src!(), &mut host.scene);
    host.paints += 1;
    let caret = view.caret_rect(shared, &src!());
    let tree = ctx
        .accesskit_node_builder(widget_id, |_| ())
        .map(|()| view.a11y_tree(shared, &src!(), &A11yLimits::default()));
    host.presenter.present(
        &ui.painter_at(rect),
        shared,
        &host.scene,
        Target {
            origin,
            size: [size.x as u32, size.y as u32],
            ppp,
            slot: pane,
        },
        has_focus && caret_on,
    );
    // The pictures of the lines drawn just now, in the room left for them.
    let drawn = extras.pictures.borrow().clone();
    if !drawn.is_empty() {
        let text = color(extras.theme.foreground);
        let beside = ui.painter_at(rect);
        let left = to_screen(view.gutter_width(), 0.0).x;
        let inside = ui.painter_at(rect.with_min_x(left.min(rect.max.x)));
        let sticky = view.sticky_lines().len() as f32;
        for ((line, byte, gutter), raster) in drawn {
            let pos = ide_editor_view::Pos::new(line, if gutter { 0 } else { byte });
            let Some((end, top, h)) = view.point_of(shared, &src!(), pos) else {
                continue;
            };
            let side = raster.side as f32;
            if !gutter && top < sticky * h {
                continue;
            }
            let (painter, x) = if gutter {
                (&beside, view.mark_centre(shared, 1) - side / 2.0)
            } else {
                (&inside, end - PICTURE_COLUMNS as f32 * shared.char_w)
            };
            let corner = to_screen(x, top + (h - side) / 2.0);
            let at = Rect::from_min_size(corner, Vec2::splat(side / ppp));
            host.pictures.paint(painter, at, &raster, text);
        }
    }
    if let Some((x, y, w, h)) = caret {
        output.caret_rect = Some(Rect::from_min_size(
            to_screen(x, y),
            Vec2::new(w / ppp, h / ppp),
        ))
        .filter(|r| rect.contains_rect(*r));
    }
    if has_focus && let Some((x, y, w, h)) = caret {
        let cursor_rect = Rect::from_min_size(to_screen(x, y), Vec2::new(w / ppp, h / ppp));
        ctx.output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect,
                cursor_rect,
                should_interrupt_composition: false,
            });
        });
    }
    // Scroll bar thumb.
    let (top_frac, shown_frac) = view.scroll_fraction(&src!());
    if shown_frac < 1.0 {
        let thumb_h = (bar.height() * shown_frac).max(tokens.sizes.thumb_min);
        let top = bar.min.y + (bar.height() - thumb_h) * top_frac.min(1.0);
        let thumb = Rect::from_min_size(
            Pos2::new(bar.min.x + tokens.spacing.xs, top),
            Vec2::new(scrollbar - 2.0 * tokens.spacing.xs, thumb_h),
        );
        ui.painter()
            .rect_filled(bar, 0.0, color(extras.theme.gutter_background));
        ui.painter().rect_filled(
            thumb,
            crate::style::radius(tokens.shape.radius),
            color(extras.theme.gutter_foreground).gamma_multiply(0.5),
        );
    }

    if let (Some(strip), Some(d)) = (minimap, ide.document(id)) {
        let line_of = |c: usize| d.text.char_to_position(c.min(d.text.len_chars())).line;
        let marks = crate::minimap::Marks {
            problems: d
                .diagnostics
                .iter()
                .filter_map(|p| match p.severity {
                    ide_core::documents::Severity::Error => Some((line_of(p.range.start), true)),
                    ide_core::documents::Severity::Warning => Some((line_of(p.range.start), false)),
                    _ => None,
                })
                .take(crate::minimap::MAX_MARKERS)
                .collect(),
            changes: extras.changes.iter().map(|m| m.lines.clone()).collect(),
            found: extras
                .found
                .iter()
                .flat_map(|f| f.iter())
                .take(crate::minimap::MAX_MARKERS)
                .map(|r| line_of(r.start))
                .collect(),
            carets: view.selections().iter().map(|s| s.head.line).collect(),
        };
        let colors = crate::minimap::Colors {
            background: color(extras.theme.gutter_background),
            text: color(extras.theme.foreground).gamma_multiply(crate::minimap::TEXT_ALPHA),
            viewport: color(extras.theme.selection).gamma_multiply(0.5),
            error: color(extras.theme.error),
            warning: color(extras.theme.warning),
            change: color(extras.theme.info),
            found: color(extras.theme.highlight),
            caret: color(extras.theme.caret).gamma_multiply(crate::minimap::CARET_ALPHA),
        };
        crate::minimap::paint(
            &ui.painter_at(strip),
            strip,
            &d.text,
            view.visible_lines(),
            &marks,
            &colors,
        );
    }

    // Popup anchors: the start of the completed word on the caret line.
    let (below, above) = {
        let anchor = ide
            .completion()
            .filter(|c| c.doc == id)
            .map_or(head_char, |c| c.anchor);
        let pos = ide.document(id).map(|d| doc::char_to_pos(&d.text, anchor));
        match pos.and_then(|p| view.point_of(shared, &src!(), p)) {
            Some((x, y, h)) => {
                let x = x.clamp(0.0, size.x);
                let below = to_screen(x, y + h);
                let above = to_screen(x, y);
                (
                    Some(below).filter(|p| rect.y_range().contains(p.y)),
                    Some(above).filter(|p| rect.y_range().contains(p.y)),
                )
            }
            None => (None, None),
        }
    };
    if main {
        state.popup_below = below;
        state.popup_above = above;
    }

    // Further lines of the inline suggestion, below the caret line.
    if let (Some(g), Some((x, y, _, h))) = (ghost_here, caret)
        && g.text.contains('\n')
    {
        paint_ghost_rest(
            &ui.painter_at(rect),
            g,
            to_screen(view.gutter_width(), y + h),
            to_screen(x, y),
            font_size,
            &extras.theme,
        );
    }

    // Hover: decoration tooltips, prediction explanations and language
    // server hover after the pointer rests on a word.
    if let Some(p) = response.hover_pos() {
        let (x, y) = to_view(p);
        if let Some(line) = view.note_at(shared, x, y) {
            // A note says all of itself: in the editor it may be cut.
            state.pointer_hover = None;
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            if let Some((text, ..)) = src!().note(line) {
                response.clone().on_hover_text_at_pointer(text);
            }
        } else if x >= view.gutter_width()
            && let Some(pos) = view.pos_at(shared, &src!(), x, y)
        {
            let d = ide.document(id).expect("open");
            let offset = doc::pos_to_char(&d.text, pos);
            let src = src!();
            let decoration = src
                .decorations(pos.line)
                .iter()
                .rev()
                .find(|d| d.tooltip.is_some() && d.range.contains(&offset))
                .and_then(|d| d.tooltip.clone());
            let prediction = extras
                .debug
                .notes
                .contains_key(&(pos.line as u32 + 1))
                .then(|| ide.prediction().for_path(&d.path))
                .flatten()
                .map(ide_workbench::model::debug::explanation);
            let word = d.text.word_range_at(offset);
            let semantic = ide
                .hover()
                .filter(|h| h.doc == id && !word.is_empty() && word.contains(&h.offset))
                .map(|h| h.text.clone());
            let rest = ui.input(|i| i.pointer.time_since_last_movement());
            if rest < HOVER_DELAY {
                // The pointer moved: a new rest may ask again.
                state.pointer_hover = None;
            }
            // One request per rest of the pointer on a word, as the WebView
            // editor asks on pointer movement only: asking every frame
            // replaced a hover asked from the keyboard (Show Hover) with
            // the word under a resting pointer.
            if semantic.is_none()
                && !word.is_empty()
                && !response.dragged()
                && state.pointer_hover != Some(word.start)
            {
                if rest >= HOVER_DELAY {
                    state.pointer_hover = Some(word.start);
                    // Unsupported servers simply have no hover.
                    let _ = ide.request_hover(id, word.start);
                } else {
                    ctx.request_repaint_after(Duration::from_secs_f32(HOVER_DELAY - rest));
                }
            }
            let text = [decoration, semantic, prediction]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n\n");
            if !text.is_empty() {
                response.clone().on_hover_text_at_pointer(text);
            }
        }
    } else {
        state.pointer_hover = None;
        if ide
            .hover()
            .is_some_and(|h| h.doc == id && h.offset != head_char)
        {
            ide.clear_hover();
        }
    }

    // Accessibility: the editor node and its text runs.
    if let Some(tree) = &tree {
        publish_text(&ed, widget_id, rect, origin, ppp, tree, &accessible_name);
    } else {
        // Without an accessibility consumer (and in UI tests) the editor
        // still has its name and role.
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, &accessible_name)
        });
    }
    state.panes[pane].a11y = tree;
    state.panes[pane].view = view;
    state.agreed = doc::selection_state(ide, id);

    if main {
        let font_id = FontId::monospace(font_size); // not a size: the editor font setting
        popups(ui, ide, id, state, &font_id, &mut output);
    }
    output.response = Some(response);
    output
}

/// The theme's colour for how serious something is.
fn tone_colour(theme: &EditorTheme, green: Rgba, tone: Tone) -> Rgba {
    rgba(match tone {
        Tone::Error => theme.error,
        Tone::Warning => theme.warning,
        Tone::Information => theme.info,
        Tone::Hint => theme.gutter_foreground,
        Tone::Success => return green,
    })
}

/// Guides drawn at most (the WebView editor's `MAX_GUIDE_LEVELS`).
const MAX_GUIDE_LEVELS: usize = 32;

/// Lines looked at above and below a blank line for its guides.
const GUIDE_REACH: usize = 64;

/// The indentation whose guides `line` shows: its own, or for a blank
/// line the smaller of the nearest non-blank lines around it, so guides
/// run through gaps (the WebView editor's `guideLevels`).
/// Publish a text view's accessibility tree: the widget node (a multi-line
/// text input named `label`) and a text run node per run, with character
/// positions, so screen readers read and follow the text. `origin` is the
/// view's top left in physical pixels. Shared by the editor and the
/// terminal.
pub(crate) fn publish_text(
    ed: &egui::Ui,
    widget_id: egui::Id,
    rect: Rect,
    origin: Pos2,
    ppp: f32,
    tree: &ide_editor_view::A11yTree,
    label: &str,
) {
    let ctx = ed.ctx();
    let accessible_name = label.to_owned();
    let to_screen = |x: f32, y: f32| Pos2::new((origin.x + x) / ppp, (origin.y + y) / ppp);
    let position = |end: Option<(usize, usize)>| {
        end.map(|(i, ch)| egui::accesskit::TextPosition {
            node: run_id(widget_id, &tree.runs[i]).accesskit_id(),
            character_index: ch,
        })
    };
    let selection = match (position(tree.anchor), position(tree.focus)) {
        (Some(anchor), Some(focus)) => Some(egui::accesskit::TextSelection { anchor, focus }),
        (None, Some(focus)) => Some(egui::accesskit::TextSelection {
            anchor: focus,
            focus,
        }),
        _ => None,
    };
    ctx.accesskit_node_builder(widget_id, |node| {
        node.set_role(egui::accesskit::Role::MultilineTextInput);
        node.set_label(accessible_name.clone());
        // The child `Ui` gets its rectangle only when it ends.
        node.set_bounds(egui::accesskit::Rect {
            x0: f64::from(rect.min.x),
            y0: f64::from(rect.min.y),
            x1: f64::from(rect.max.x),
            y1: f64::from(rect.max.y),
        });
        if let Some(s) = selection {
            node.set_text_selection(s);
        }
    });
    let width = rect.max.x - to_screen(tree.x, 0.0).x;
    for run in &tree.runs {
        let id = run_id(widget_id, run);
        let min = to_screen(tree.x, run.y);
        let run_rect = Rect::from_min_size(
            Pos2::new(rect.min.x, min.y),
            Vec2::new(rect.width(), run.height / ppp),
        );
        ed.interact(run_rect, id, Sense::hover());
        ctx.accesskit_node_builder(id, |node| {
            use egui::accesskit as ak;
            node.set_role(ak::Role::TextRun);
            node.set_text_direction(if run.rtl {
                ak::TextDirection::RightToLeft
            } else {
                ak::TextDirection::LeftToRight
            });
            let mut lengths = run.char_lengths.clone();
            let mut value = run.text.clone();
            let placed = !run.char_positions.is_empty();
            // Positions run in the text's direction, from the node's
            // left edge (left to right) or right edge (right to left).
            let mut positions: Vec<f32> = run
                .char_positions
                .iter()
                .zip(&run.char_widths)
                .map(|(x, w)| {
                    if run.rtl {
                        width - (x + w) / ppp
                    } else {
                        x / ppp
                    }
                })
                .collect();
            let mut widths: Vec<f32> = run.char_widths.iter().map(|w| w / ppp).collect();
            // The last run of a line ends in its line break, as
            // AccessKit expects of a multi-line text input.
            if run.ends_line {
                value.push('\n');
                lengths.push(1);
                let end = if run.rtl {
                    positions.last().copied().unwrap_or(width)
                } else {
                    positions.last().copied().unwrap_or(0.0) + widths.last().copied().unwrap_or(0.0)
                };
                positions.push(end);
                widths.push(0.0);
            }
            node.set_value(value);
            node.set_character_lengths(lengths);
            if placed {
                node.set_character_positions(positions);
                node.set_character_widths(widths);
            }
            node.set_word_starts(run.word_starts.clone());
            node.set_bounds(ak::Rect {
                x0: f64::from(min.x),
                y0: f64::from(min.y),
                x1: f64::from(rect.max.x),
                y1: f64::from(min.y + run.height / ppp),
            });
        });
    }
}

/// The guide colour: the text colour at a sixth, as the WebView's 16%.
pub(crate) fn guide_color(theme: &EditorTheme) -> Rgba {
    tint(rgba(theme.foreground), GUIDE_ALPHA)
}

/// CodeMirror's fold keys, as in the WebView editor: Ctrl+Shift+[ and ]
/// fold and unfold at the carets, Ctrl+Alt+[ and ] everything.
fn fold_key(key: Key, m: Modifiers) -> Option<FoldCommand> {
    if !m.command {
        return None;
    }
    let open = match key {
        Key::OpenBracket | Key::OpenCurlyBracket => true,
        Key::CloseBracket | Key::CloseCurlyBracket => false,
        _ => return None,
    };
    Some(match (m.shift, m.alt, open) {
        (true, false, true) => FoldCommand::Fold,
        (true, false, false) => FoldCommand::Unfold,
        (false, true, true) => FoldCommand::FoldAll,
        (false, true, false) => FoldCommand::UnfoldAll,
        _ => return None,
    })
}

/// One input step of a frame, in order: a view action, or Tab or Escape
/// (which snippet stops and live templates see first).
enum Step {
    Act(Action),
    Key(Key, Modifiers),
}

/// A view's snippet session, lent to [`snippet_key`].
struct SnippetState<'a> {
    session: &'a mut Option<Snippet>,
    seen: &'a mut Option<u64>,
}

/// Longest stretch before the caret searched for a live template prefix,
/// in chars (prefixes are at most 64, see the core's `MAX_PREFIX`).
const TEMPLATE_LOOKBACK: usize = 128;

/// Tab and Escape for snippets, as the WebView editor: Tab and Shift+Tab
/// select the next or previous stop of the session; without one, Tab after
/// a live template prefix expands it; Escape ends the session. `None` when
/// the key was used, otherwise the editor's own action for it.
fn snippet_key(
    ide: &mut Ide,
    id: DocumentId,
    view: &mut View,
    snippet: SnippetState<'_>,
    key: Key,
    m: Modifiers,
    output: &mut EditorOutput,
) -> Option<Action> {
    let plain = !m.command && !m.ctrl && !m.alt;
    if plain && key == Key::Tab {
        if let Some(s) = snippet.session.as_mut() {
            if s.doc == id && s.follow(ide) {
                let (sels, exit) = s.step(ide, if m.shift { -1 } else { 1 });
                doc::select_chars(ide, id, view, &sels);
                if exit {
                    *snippet.session = None;
                }
                return None;
            }
            *snippet.session = None;
        }
        if !m.shift
            && let [sel] = view.selections()
            && sel.is_empty()
            && let Some(d) = ide.document(id)
        {
            let head = doc::pos_to_char(&d.text, sel.head);
            let line_start = d.text.line_to_char(sel.head.line);
            let from = line_start.max(head.saturating_sub(TEMPLATE_LOOKBACK));
            let before = d.text.slice_to_string(from..head);
            let list = ide.templates_for(id);
            if let Some(t) = snippets::live_template_at(&before, &list) {
                let range = head - t.prefix.chars().count()..head;
                match snippets::expand(ide, id, view, t.index, range) {
                    Ok(s) => {
                        *snippet.seen = s.as_ref().map(|s| s.started);
                        *snippet.session = s;
                    }
                    Err(err) => output.notice = Some(Notice::Warning(err)),
                }
                return None;
            }
        }
    }
    if key == Key::Escape && snippet.session.take().is_some() {
        return None;
    }
    key_action(key, m)
}

fn key_action(key: Key, m: Modifiers) -> Option<Action> {
    let word = m.command || m.alt;
    Some(match key {
        Key::ArrowUp if m.command && m.alt => Action::AddCaret(false),
        Key::ArrowDown if m.command && m.alt => Action::AddCaret(true),
        Key::ArrowLeft => Action::Move(if word { Motion::WordLeft } else { Motion::Left }, m.shift),
        Key::ArrowRight => Action::Move(
            if word {
                Motion::WordRight
            } else {
                Motion::Right
            },
            m.shift,
        ),
        Key::ArrowUp => Action::Move(Motion::Up, m.shift),
        Key::ArrowDown => Action::Move(Motion::Down, m.shift),
        Key::Home if m.command => Action::Move(Motion::DocStart, m.shift),
        Key::End if m.command => Action::Move(Motion::DocEnd, m.shift),
        Key::Home => Action::Move(Motion::LineStart, m.shift),
        Key::End => Action::Move(Motion::LineEnd, m.shift),
        Key::PageUp => Action::Move(Motion::PageUp, m.shift),
        Key::PageDown => Action::Move(Motion::PageDown, m.shift),
        Key::Enter => Action::Newline,
        Key::Backspace if word => Action::DeleteWordBack,
        Key::Backspace => Action::Backspace,
        Key::Delete => Action::Delete,
        Key::Tab if !m.shift => Action::Tab,
        Key::Escape => Action::Collapse,
        _ => return None,
    })
}

/// Keys for the open completion list (and Escape for signature help and
/// hover). `Some` means the popup used the key and the editor must not.
fn popup_key(
    ide: &mut Ide,
    id: DocumentId,
    key: Key,
    modifiers: Modifiers,
    output: &mut EditorOutput,
) -> Option<()> {
    let completion = ide.completion().filter(|c| c.doc == id);
    if let Some(completion) = completion
        && !modifiers.command
        && !modifiers.alt
    {
        let page = COMPLETION_ROWS as isize - 1;
        match key {
            Key::ArrowDown => ide.completion_select(1),
            Key::ArrowUp => ide.completion_select(-1),
            Key::PageDown => ide.completion_select(page),
            Key::PageUp => ide.completion_select(-page),
            Key::Enter | Key::Tab if !completion.entries.is_empty() && !modifiers.shift => {
                if let Err(err) = ide.completion_accept() {
                    output.notice = Some(Notice::Warning(err));
                }
            }
            Key::Escape => ide.completion_close(),
            _ => return None,
        }
        return Some(());
    }
    if key == Key::Escape && ide.signature_help().is_some_and(|s| s.doc == id) {
        ide.close_signature_help();
        return Some(());
    }
    if key == Key::Escape && ide.hover().is_some_and(|h| h.doc == id) {
        ide.clear_hover();
        return Some(());
    }
    None
}

/// The further lines of an inline suggestion in a box below the caret
/// line, weak and italic, with a bar on the left so they cannot be taken
/// for document text.
fn paint_ghost_rest(
    painter: &egui::Painter,
    ghost: &GhostText,
    left_top: Pos2,
    _caret: Pos2,
    font_size: f32,
    theme: &EditorTheme,
) {
    let space = crate::style::spacing(painter.ctx());
    let weak = color(theme.gutter_foreground).gamma_multiply(0.9); // not a size: a tint
    let format = TextFormat {
        font_id: FontId::monospace(font_size), // not a size: the editor font setting
        color: weak,
        italics: true,
        ..Default::default()
    };
    let rest: Vec<&str> = ghost.text.split('\n').skip(1).collect();
    if rest.is_empty() {
        return;
    }
    let mut job = LayoutJob::default();
    job.append(&rest.join("\n"), 0.0, format);
    let galley = painter.layout_job(job);
    let block = Rect::from_min_size(
        left_top + Vec2::new(space.m, 0.0),
        Vec2::new(galley.size().x + space.m, galley.size().y),
    );
    painter.rect_filled(block, 2.0, color(theme.background));
    painter.rect_filled(
        Rect::from_min_size(
            block.min - Vec2::new(space.s, 0.0),
            Vec2::new(2.0, block.height()),
        ),
        0.0,
        weak,
    );
    painter.galley(block.min, galley, weak);
}

/// Completion list, signature help and keyboard hover, placed at the
/// caret's word.
fn popups(
    ui: &mut egui::Ui,
    ide: &mut Ide,
    id: DocumentId,
    state: &ViewState,
    font_id: &FontId,
    output: &mut EditorOutput,
) {
    let ctx = ui.ctx().clone();
    if let Some(above) = state.popup_above
        && let Some(signature) = ide.signature_help().filter(|s| s.doc == id).cloned()
    {
        egui::Area::new(egui::Id::unique("sorite-signature-help"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(above)
            .interactable(false)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(crate::style::sizes(ui.ctx()).popup_wide);
                    let mut job = LayoutJob::default();
                    let normal = TextFormat {
                        font_id: font_id.clone(),
                        color: ui.visuals().text_color(),
                        ..Default::default()
                    };
                    let strong = TextFormat {
                        font_id: font_id.clone(),
                        color: ui.visuals().strong_text_color(),
                        underline: Stroke::new(1.0, ui.visuals().strong_text_color()),
                        ..Default::default()
                    };
                    let chars: Vec<char> = signature.label.chars().collect();
                    let active = signature.active.clone().unwrap_or(0..0);
                    let part = |r: Range<usize>| chars[r].iter().collect::<String>();
                    job.append(&part(0..active.start), 0.0, normal.clone());
                    job.append(&part(active.clone()), 0.0, strong);
                    job.append(&part(active.end..chars.len()), 0.0, normal);
                    ui.horizontal(|ui| {
                        if let Some(overloads) = &signature.overloads {
                            ui.weak(overloads);
                        }
                        ui.label(job);
                    });
                    if let Some(doc) = &signature.documentation {
                        ui.separator();
                        ui.label(doc);
                    }
                });
            });
    }
    // Hover requested from the keyboard, at the caret.
    if let Some(below) = state.popup_below
        && let Some(hover) = ide.hover().filter(|h| {
            h.doc == id
                && ide
                    .document(id)
                    .is_some_and(|d| d.selection.head == h.offset)
        })
    {
        let text = hover.text.clone();
        egui::Area::new(egui::Id::unique("sorite-hover"))
            .order(egui::Order::Foreground)
            .fixed_pos(below)
            .interactable(false)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(crate::style::sizes(ui.ctx()).popup_wide);
                    ui.label(text);
                });
            });
    }
    let Some(below) = state.popup_below else {
        return;
    };
    let Some(completion) = ide.completion().filter(|c| c.doc == id) else {
        return;
    };
    let mut clicked = None;
    egui::Area::new(egui::Id::unique("sorite-completion"))
        .order(egui::Order::Foreground)
        .fixed_pos(below)
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(crate::style::sizes(ui.ctx()).popup_min);
                if completion.entries.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Loading suggestions…");
                    });
                    return;
                }
                let row = ui.text_style_height(&egui::TextStyle::Body)
                    + crate::style::spacing(ui.ctx()).s;
                egui::ScrollArea::vertical()
                    .max_height(row * COMPLETION_ROWS)
                    .show(ui, |ui| {
                        for (index, entry) in completion.entries.iter().enumerate() {
                            let selected = index == completion.selected;
                            let mut text = egui::RichText::new(&entry.label).font(font_id.clone());
                            if entry.deprecated {
                                text = text.strikethrough();
                            }
                            let response = ui
                                .horizontal(|ui| {
                                    let r = ui.selectable_label(selected, text);
                                    if let Some(kind) = entry.kind {
                                        ui.weak(kind);
                                    }
                                    if let Some(detail) = &entry.detail {
                                        ui.weak(detail);
                                    }
                                    r
                                })
                                .inner;
                            if selected {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() {
                                clicked = Some(index);
                            }
                        }
                    });
                if let Some(doc) = completion
                    .entries
                    .get(completion.selected)
                    .and_then(|e| e.documentation.as_ref())
                {
                    ui.separator();
                    ui.set_max_width(crate::style::sizes(ui.ctx()).popup);
                    ui.label(doc);
                }
                if completion.loading {
                    ui.weak("Updating…");
                }
            });
        });
    if let Some(index) = clicked {
        ide.completion_select(index as isize - completion.selected as isize);
        if let Err(err) = ide.completion_accept() {
            output.notice = Some(Notice::Warning(err));
        }
    }
}

/// What a pane shows, for the language results: its lines, and the main
/// caret when nothing is selected.
fn semantic_frame(ide: &Ide, id: DocumentId, view: &View) -> semantics::Frame {
    let caret = view
        .selections()
        .first()
        .filter(|s| s.is_empty() && view.selections().len() == 1)
        .and_then(|s| ide.document(id).map(|d| doc::pos_to_char(&d.text, s.head)));
    semantics::Frame {
        visible: view.visible_lines(),
        caret,
    }
}

/// The character of the document at `pos`.
fn at_char(ide: &Ide, id: DocumentId, pos: ide_editor_view::Pos) -> Option<usize> {
    ide.document(id).map(|d| doc::pos_to_char(&d.text, pos))
}

/// Columns that the sample of a colour takes before its text.
const SWATCH_COLUMNS: usize = 2;

/// Columns that a picture takes before its text.
const PICTURE_COLUMNS: usize = 3;

/// The start of the text whose picture is under the pointer.
fn picture_at(
    view: &mut View,
    shared: &mut Shared,
    src: &AppSource<'_>,
    x: f32,
    y: f32,
) -> Option<ide_editor_view::Pos> {
    let line = view.line_at(y)?;
    for (bytes, kind) in src.line_decorations(line).iter() {
        let DecorationKind::Computed(ComputedKind::Picture { place, .. }) = kind else {
            continue;
        };
        let pos = ide_editor_view::Pos::new(line, bytes.start);
        if *place != SwatchPlace::Gutter
            && src.picture(line, bytes.start, false)
            && let Some((end, top, h)) = view.point_of(shared, src, pos)
            && (end - PICTURE_COLUMNS as f32 * shared.char_w..end).contains(&x)
            && (top..top + h).contains(&y)
        {
            return Some(pos);
        }
    }
    None
}

/// Where the text starts whose colour sample is under the pointer.
fn swatch_at(
    view: &mut View,
    shared: &mut Shared,
    src: &AppSource<'_>,
    x: f32,
    y: f32,
) -> Option<ide_editor_view::Pos> {
    let line = view.line_at(y)?;
    for (bytes, kind) in src.line_decorations(line).iter() {
        let DecorationKind::Computed(ComputedKind::Swatch { place, .. }) = kind else {
            continue;
        };
        let pos = ide_editor_view::Pos::new(line, bytes.start);
        if *place != SwatchPlace::Gutter
            && let Some((end, top, h)) = view.point_of(shared, src, pos)
            && (end - SWATCH_COLUMNS as f32 * shared.char_w..end).contains(&x)
            && (top..top + h).contains(&y)
        {
            return Some(pos);
        }
    }
    None
}

/// Begin and end text whose direction is its own; nothing is drawn for them.
const APART: char = '\u{2066}';
const TOGETHER: char = '\u{2069}';

/// The mark of a character that is not what it seems, and whether it stands
/// after the character. Before it is the only place that the character
/// itself cannot reorder.
fn suspect_mark(character: char, concern: Concern) -> (String, bool) {
    match concern {
        Concern::LookAlike(ascii) => (format!(" \u{2260} {ascii} "), true),
        // Apart from the direction of the text around it, which would turn
        // `LRI` into `IRL`.
        _ => (format!("{APART} {} {TOGETHER}", label(character)), false),
    }
}

/// The character whose mark is under the pointer.
fn suspect_at(
    view: &mut View,
    shared: &mut Shared,
    src: &AppSource<'_>,
    x: f32,
    y: f32,
) -> Option<ide_editor_view::Pos> {
    let line = view.line_at(y)?;
    for (bytes, kind) in src.line_decorations(line).iter() {
        let DecorationKind::Computed(ComputedKind::Suspect { character, concern }) = kind else {
            continue;
        };
        let (text, after) = suspect_mark(*character, *concern);
        let beside = if after { bytes.end } else { bytes.start };
        let beside = ide_editor_view::Pos::new(line, beside);
        if let Some((at, top, h)) = view.point_of(shared, src, beside) {
            let drawn = text.chars().filter(|c| !matches!(*c, APART | TOGETHER));
            let wide = drawn.count() as f32 * shared.char_w;
            let start = if after { at } else { at - wide };
            if (start..start + wide).contains(&x) && (top..top + h).contains(&y) {
                return Some(ide_editor_view::Pos::new(line, bytes.start));
            }
        }
    }
    None
}

/// Where the number starts whose hint is under the pointer.
fn hint_at(
    view: &mut View,
    shared: &mut Shared,
    src: &AppSource<'_>,
    x: f32,
    y: f32,
) -> Option<ide_editor_view::Pos> {
    let line = view.line_at(y)?;
    for (bytes, kind) in src.line_decorations(line).iter() {
        let DecorationKind::Computed(ComputedKind::Explained { meaning, value }) = kind else {
            continue;
        };
        let end = ide_editor_view::Pos::new(line, bytes.end);
        // The caret after the number stands before its hint.
        if let Some(text) = meaning.explain(i128::from(*value))
            && let Some((start, top, h)) = view.point_of(shared, src, end)
            && (start..start + (text.chars().count() + 2) as f32 * shared.char_w).contains(&x)
            && (top..top + h).contains(&y)
        {
            return Some(ide_editor_view::Pos::new(line, bytes.start));
        }
    }
    None
}

/// Where the text starts whose colour sample stands beside the number of
/// `line`.
fn gutter_swatch(src: &AppSource<'_>, line: usize) -> Option<ide_editor_view::Pos> {
    let mut marks = LineMarks::default();
    src.marks(line, &mut marks);
    let shown = |m: &Mark| m.column == 1 && matches!(m.shape, MarkShape::Swatch(_));
    if !marks.gutter.iter().any(shown) {
        return None;
    }
    let (byte, _) = src.swatch(line, |place| place != SwatchPlace::Text)?;
    Some(ide_editor_view::Pos::new(line, byte))
}

/// The line whose code lenses are under the pointer (view pixels): the
/// lenses are drawn after the end of their line's text.
#[allow(clippy::too_many_arguments)]
fn lens_line_at(
    ide: &Ide,
    id: DocumentId,
    semantic: &Semantic,
    view: &mut View,
    shared: &mut Shared,
    src: &dyn Source,
    x: f32,
    y: f32,
) -> Option<usize> {
    let line = view.line_at(y)?;
    let text = &ide.document(id)?.text;
    if semantic.line(text, line).lenses.is_empty() {
        return None;
    }
    let end = ide_editor_view::Pos::new(line, src.line_len(line));
    let (ex, _, _) = view.point_of(shared, src, end)?;
    // The lenses start four columns after the text.
    (x >= ex + 3.0 * shared.char_w).then_some(line) // not a size: a column count
}
