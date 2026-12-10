//! One window's editing session: the core, open tabs, one view per
//! document. A host turns its input into [`Action`]s and draws the
//! [`Scene`]; it holds no editor state of its own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::{Ide, IdeOptions};
use ide_editor_view::{A11yTree, Action, Colors, Scene, Shared, Style, View};

use crate::doc::{self, CoreSource, DecoCache};
use crate::workbench::{Command, Popup};

#[allow(missing_debug_implementations)] // owns the whole core
pub struct Session {
    pub ide: Ide,
    pub shared: Shared,
    pub tabs: Vec<DocumentId>,
    pub active: Option<usize>,
    views: HashMap<DocumentId, View>,
    decos: HashMap<DocumentId, RefCell<DecoCache>>,
    pub scene: Scene,
    pub last_input: Instant,
    /// Scenes built since start: a hidden editor must not add to this.
    pub paints: u64,
    size: (f32, f32),
    /// Shown in place of the active editor while set.
    pub diff: Option<DiffDoc>,
}

impl Session {
    pub fn new(config: Option<PathBuf>, font_px: f32, waker: Box<dyn Fn() + Send + Sync>) -> Self {
        let mut options =
            IdeOptions::new(config.map_or_else(ConfigPaths::discover, ConfigPaths::at));
        options.waker = waker;
        Self {
            ide: Ide::new(options),
            shared: Shared::new(Style::new(font_px), Colors::default()),
            tabs: Vec::new(),
            active: None,
            views: HashMap::new(),
            decos: HashMap::new(),
            scene: Scene::default(),
            last_input: Instant::now(),
            paints: 0,
            size: (0.0, 0.0),
            diff: None,
        }
    }

    /// Open a file in a tab, or switch to its tab.
    pub fn open(&mut self, path: &Path) -> Result<usize, String> {
        let id = self.ide.open_file(path).map_err(|e| e.to_string())?;
        let index = match self.tabs.iter().position(|t| *t == id) {
            Some(i) => i,
            None => {
                self.tabs.push(id);
                self.decos.insert(id, RefCell::default());
                self.tabs.len() - 1
            }
        };
        self.active = Some(index);
        Ok(index)
    }

    pub fn activate(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = Some(index);
        }
    }

    pub fn close(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let id = self.tabs.remove(index);
        let _ = self.ide.close_document(id, true);
        self.views.remove(&id);
        self.decos.remove(&id);
        self.active = if self.tabs.is_empty() {
            None
        } else {
            Some(self.active.unwrap_or(0).min(self.tabs.len() - 1))
        };
    }

    pub fn title(&self, index: usize) -> String {
        self.tabs
            .get(index)
            .and_then(|id| self.ide.document(*id))
            .and_then(|d| d.path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "untitled".into())
    }

    pub fn doc(&self) -> Option<DocumentId> {
        self.active.and_then(|i| self.tabs.get(i).copied())
    }

    /// Let the core do its background work. Returns whether anything a
    /// frame shows may have changed.
    pub fn poll(&mut self) -> bool {
        let events = self.ide.poll(Instant::now());
        if events.is_empty() {
            return false;
        }
        for cache in self.decos.values() {
            cache.borrow_mut().invalidate();
        }
        true
    }

    /// One user action on the active editor: the view decides what it
    /// means, the core applies it, the view takes the result back.
    pub fn act(&mut self, action: Action) {
        let Some(id) = self.doc() else { return };
        self.last_input = Instant::now();
        if let Some(diff) = &mut self.diff {
            // Read-only: the view moves and selects, edits are dropped.
            diff.view.set_size(self.size.0, self.size.1);
            let quiet = matches!(
                action,
                Action::Scroll { .. } | Action::Press { .. } | Action::Drag { .. }
            );
            let _ = diff
                .view
                .act(&mut self.shared, &DiffSource(&diff.lines), action);
            if !quiet {
                diff.view.reveal(&mut self.shared, &DiffSource(&diff.lines));
            }
            return;
        }
        let Some(cache) = self.decos.get(&id) else {
            return;
        };
        let mut view = self.views.remove(&id).unwrap_or_default();
        view.set_size(self.size.0, self.size.1);
        let quiet = matches!(
            action,
            Action::Scroll { .. } | Action::Press { .. } | Action::Drag { .. }
        );
        let intent = view.act(
            &mut self.shared,
            &CoreSource {
                ide: &self.ide,
                id,
                cache,
            },
            action,
        );
        if let Some(intent) = intent {
            doc::apply(&mut self.ide, id, &mut view, intent);
        }
        if !quiet {
            view.reveal(
                &mut self.shared,
                &CoreSource {
                    ide: &self.ide,
                    id,
                    cache,
                },
            );
        }
        self.views.insert(id, view);
    }

    /// Build the scene of the active editor at a size in physical pixels.
    pub fn paint(&mut self, width: f32, height: f32) -> bool {
        self.size = (width, height);
        let Some(id) = self.doc() else {
            self.scene.clear();
            return false;
        };
        if let Some(diff) = &mut self.diff {
            diff.view.set_size(width, height);
            diff.view
                .paint(&mut self.shared, &DiffSource(&diff.lines), &mut self.scene);
            self.paints += 1;
            return true;
        }
        let Some(cache) = self.decos.get(&id) else {
            return false;
        };
        let view = self.views.entry(id).or_default();
        view.set_size(width, height);
        view.paint(
            &mut self.shared,
            &CoreSource {
                ide: &self.ide,
                id,
                cache,
            },
            &mut self.scene,
        );
        self.paints += 1;
        true
    }

    pub fn view(&self) -> Option<&View> {
        self.views.get(&self.doc()?)
    }

    /// Caret in view pixels: x, y, width, height.
    pub fn caret_rect(&mut self) -> Option<(f32, f32, f32, f32)> {
        if let Some(diff) = &mut self.diff {
            return diff
                .view
                .caret_rect(&mut self.shared, &DiffSource(&diff.lines));
        }
        let id = self.doc()?;
        let cache = self.decos.get(&id)?;
        let view = self.views.get_mut(&id)?;
        view.caret_rect(
            &mut self.shared,
            &CoreSource {
                ide: &self.ide,
                id,
                cache,
            },
        )
    }

    pub fn a11y(&mut self) -> Option<A11yTree> {
        let id = self.doc()?;
        let cache = self.decos.get(&id)?;
        let view = self.views.get_mut(&id)?;
        Some(view.a11y(
            &mut self.shared,
            &CoreSource {
                ide: &self.ide,
                id,
                cache,
            },
        ))
    }

    pub fn selected_text(&self) -> Option<String> {
        let id = self.doc()?;
        let d = self.ide.document(id)?;
        let s = self.views.get(&id)?.selections()[0];
        let text = d.text.slice_to_string(
            doc::pos_to_char(&d.text, s.start())..doc::pos_to_char(&d.text, s.end()),
        );
        (!text.is_empty()).then_some(text)
    }

    /// Whether the caret is in its lit phase: it blinks for ten seconds
    /// after the last input and then stays lit.
    pub fn caret_phase(&self, now: Instant) -> (bool, bool) {
        let since = now.saturating_duration_since(self.last_input);
        let blinking = since.as_secs() < 10;
        (
            !blinking || (since.as_millis() / 530).is_multiple_of(2),
            blinking,
        )
    }
}

/// Largest buffer the comparison reads whole. The product diffs on a
/// worker with its own bounds; the slice shows the view, not the service.
const DIFF_MAX_BYTES: usize = 4 << 20;
const RED: [u8; 4] = [0xe0, 0x6c, 0x75, 0xff];
const GREEN: [u8; 4] = [0x7f, 0xc4, 0x6a, 0xff];
const HEAD: [u8; 4] = [0x56, 0xa8, 0xf5, 0xff];

/// A unified comparison of the buffer with the saved file, shown by an
/// editor view of its own.
#[derive(Debug)]
pub struct DiffDoc {
    lines: Vec<(u8, String)>,
    view: View,
    pub hunks: usize,
}

struct DiffSource<'a>(&'a [(u8, String)]);

impl ide_editor_view::Source for DiffSource<'_> {
    fn revision(&self) -> u64 {
        1
    }
    fn len_lines(&self) -> usize {
        self.0.len().max(1)
    }
    fn line_len(&self, line: usize) -> usize {
        self.0.get(line).map_or(0, |l| l.1.len())
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let Some((_, row)) = self.0.get(line) else {
            return 0;
        };
        let mut b = byte.min(row.len());
        while !row.is_char_boundary(b) {
            b -= 1;
        }
        b
    }
    fn read(&self, line: usize, range: std::ops::Range<usize>, out: &mut String) {
        if let Some((_, row)) = self.0.get(line) {
            out.push_str(&row[range]);
        }
    }
    fn decorate(
        &self,
        line: usize,
        range: std::ops::Range<usize>,
        out: &mut ide_editor_view::LineDeco,
    ) {
        let color = match self.0.get(line).map(|l| l.0) {
            Some(b'-') => RED,
            Some(b'+') => GREEN,
            Some(b'@') => HEAD,
            _ => return,
        };
        out.spans.push((range, color));
    }
}

impl Session {
    /// Show or hide the comparison of the active buffer with its file.
    pub fn toggle_diff(&mut self) -> Result<(), String> {
        if self.diff.take().is_some() {
            return Ok(());
        }
        let id = self.doc().ok_or("no document")?;
        let d = self.ide.document(id).ok_or("no document")?;
        if d.text.rope().len_bytes() > DIFF_MAX_BYTES {
            return Err("too large to compare in the slice".into());
        }
        let new = d.text.rope().to_string();
        let old = std::fs::read_to_string(&d.path).map_err(|e| e.to_string())?;
        let diff = ide_vcs::diff::diff_texts(
            &old,
            &new,
            ide_vcs::diff::DiffLimits::default(),
            &ide_vcs::Cancel::new(),
        )
        .map_err(|e| e.to_string())?;
        let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        let mut lines = Vec::new();
        if diff.hunks.is_empty() {
            lines.push((b'@', "No changes since the file was saved.".to_owned()));
        }
        const CONTEXT: usize = 3;
        for h in &diff.hunks {
            lines.push((
                b'@',
                format!(
                    "@@ -{},{} +{},{} @@",
                    h.old_start + 1,
                    h.old_len,
                    h.new_start + 1,
                    h.new_len
                ),
            ));
            for l in h.new_start.saturating_sub(CONTEXT)..h.new_start {
                lines.push((b' ', format!("  {}", b.get(l).copied().unwrap_or(""))));
            }
            for l in h.old_start..h.old_end() {
                lines.push((b'-', format!("- {}", a.get(l).copied().unwrap_or(""))));
            }
            for l in h.new_start..h.new_end() {
                lines.push((b'+', format!("+ {}", b.get(l).copied().unwrap_or(""))));
            }
            for line in &b[h.new_end().min(b.len())..(h.new_end() + CONTEXT).min(b.len())] {
                lines.push((b' ', format!("  {line}")));
            }
        }
        self.diff = Some(DiffDoc {
            lines,
            view: View::new(),
            hunks: diff.hunks.len(),
        });
        Ok(())
    }

    /// Words of the document near the caret that begin with what is typed
    /// before it. Reads at most 400 lines either side, 4 KiB of each.
    pub fn complete(&self) -> Option<Popup> {
        let id = self.doc()?;
        let d = self.ide.document(id)?;
        let at = self.views.get(&id)?.selections()[0].head;
        let rope = d.text.rope();
        let line_text = |l: usize| -> String {
            let len = doc::line_len(&d.text, l).min(4096);
            let start = rope.line_to_byte(l);
            rope.slice(rope.byte_to_char(start)..rope.byte_to_char(start + len))
                .to_string()
        };
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let here = line_text(at.line);
        let before = here.get(..at.byte.min(here.len()))?;
        let prefix = &before[before.rfind(|c| !word(c)).map_or(0, |i| {
            i + before[i..].chars().next().map_or(1, char::len_utf8)
        })..];
        if prefix.is_empty() {
            return None;
        }
        let mut items: Vec<String> = Vec::new();
        let first = at.line.saturating_sub(400);
        let last = (at.line + 400).min(rope.len_lines().saturating_sub(1));
        'lines: for l in first..=last {
            for w in line_text(l).split(|c| !word(c)) {
                if w.len() > prefix.len() && w.starts_with(prefix) && !items.iter().any(|i| i == w)
                {
                    items.push(w.to_owned());
                    if items.len() == 50 {
                        break 'lines;
                    }
                }
            }
        }
        items.sort();
        (!items.is_empty()).then_some(Popup {
            items,
            selected: 0,
            typed: prefix.len(),
        })
    }

    /// The commands that act on the session. Returns whether it was one.
    pub fn run(&mut self, command: Command) -> bool {
        match command {
            Command::ToggleDiff => {
                if let Err(e) = self.toggle_diff() {
                    eprintln!("compare: {e}");
                }
            }
            Command::CloseTab => {
                self.diff = None;
                if let Some(i) = self.active {
                    self.close(i);
                }
            }
            Command::NextTab => {
                self.diff = None;
                if let Some(i) = self.active {
                    self.activate((i + 1) % self.tabs.len().max(1));
                }
            }
            Command::Undo => self.act(Action::Undo),
            Command::Redo => self.act(Action::Redo),
            Command::SelectAll => self.act(Action::SelectAll),
            _ => return false,
        }
        true
    }
}
