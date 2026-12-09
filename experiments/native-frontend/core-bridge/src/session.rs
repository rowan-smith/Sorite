//! One window's editing session: the core, open tabs, one view per
//! document. A host turns its input into [`Action`]s and draws the
//! [`Scene`]; it holds no editor state of its own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use editor_view::{A11yTree, Action, Colors, Scene, Shared, Style, View};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::{Ide, IdeOptions};

use crate::doc::{self, CoreSource, DecoCache};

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
}

impl Session {
    pub fn new(config: Option<PathBuf>, font_px: f32, waker: Box<dyn Fn() + Send + Sync>) -> Self {
        let mut options = IdeOptions::new(config.map_or_else(ConfigPaths::discover, ConfigPaths::at));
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
        self.active = if self.tabs.is_empty() { None } else { Some(self.active.unwrap_or(0).min(self.tabs.len() - 1)) };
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
        let Some(cache) = self.decos.get(&id) else { return };
        let mut view = self.views.remove(&id).unwrap_or_default();
        view.set_size(self.size.0, self.size.1);
        let quiet = matches!(action, Action::Scroll { .. } | Action::Press { .. } | Action::Drag { .. });
        let intent = view.act(&mut self.shared, &CoreSource { ide: &self.ide, id, cache }, action);
        if let Some(intent) = intent {
            doc::apply(&mut self.ide, id, &mut view, intent);
        }
        if !quiet {
            view.reveal(&mut self.shared, &CoreSource { ide: &self.ide, id, cache });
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
        let Some(cache) = self.decos.get(&id) else { return false };
        let view = self.views.entry(id).or_default();
        view.set_size(width, height);
        view.paint(&mut self.shared, &CoreSource { ide: &self.ide, id, cache }, &mut self.scene);
        self.paints += 1;
        true
    }

    pub fn view(&self) -> Option<&View> {
        self.views.get(&self.doc()?)
    }

    /// Caret in view pixels: x, y, width, height.
    pub fn caret_rect(&mut self) -> Option<(f32, f32, f32, f32)> {
        let id = self.doc()?;
        let cache = self.decos.get(&id)?;
        let view = self.views.get_mut(&id)?;
        view.caret_rect(&mut self.shared, &CoreSource { ide: &self.ide, id, cache })
    }

    pub fn a11y(&mut self) -> Option<A11yTree> {
        let id = self.doc()?;
        let cache = self.decos.get(&id)?;
        let view = self.views.get_mut(&id)?;
        Some(view.a11y(&mut self.shared, &CoreSource { ide: &self.ide, id, cache }))
    }

    pub fn selected_text(&self) -> Option<String> {
        let id = self.doc()?;
        let d = self.ide.document(id)?;
        let s = self.views.get(&id)?.selections()[0];
        let text = d.text.slice_to_string(doc::pos_to_char(&d.text, s.start())..doc::pos_to_char(&d.text, s.end()));
        (!text.is_empty()).then_some(text)
    }

    /// Whether the caret is in its lit phase: it blinks for ten seconds
    /// after the last input and then stays lit.
    pub fn caret_phase(&self, now: Instant) -> (bool, bool) {
        let since = now.saturating_duration_since(self.last_input);
        let blinking = since.as_secs() < 10;
        (!blinking || (since.as_millis() / 530).is_multiple_of(2), blinking)
    }
}
