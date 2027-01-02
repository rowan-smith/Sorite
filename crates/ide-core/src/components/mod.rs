//! Components of user interfaces (P4E-031, proposed ADR 0128): the host's
//! side for every framework. Each file is read by the reader of its
//! framework module on the worker that reads framework facts, and
//! [`joined`] finds out which component a name means. One window shows
//! them all; an extension switches its framework on.
//!
//! Nothing is read until somebody asks, and no code of the workspace runs:
//! what is shown is what is written, never what a program did.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_languages::frameworks::FrameworkModule;
use ide_text::Revision;

use super::frameworks::{Place, ReportState};
use super::{Ide, IdeEvent, Notice};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::DocumentId;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use ide_contracts::Origin;
use ide_languages::components::Spot;

pub(crate) mod joined;

pub use ide_languages::components as contract;
pub use joined::{Asked, By, Components, Context, Item, Shown, Used, What};

pub const REACT: &str = "sorite.react";
/// The extensions that show components, and the framework module of each.
const EXTENSIONS: [(&str, &str); 1] = [(REACT, "sorite.javascript.react")];
/// Who owns what they have in common.
const COMMAND_OWNER: &str = "sorite.components";
/// The tool window.
pub const VIEW: &str = "sorite.components.explorer";
/// Reads the project of the active file and shows the window.
pub const SHOW: &str = "sorite.components.show";
/// Shows the component whose name is at the caret, and who uses it.
pub const SHOW_THIS: &str = "sorite.components.showThis";

/// What is known of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub all: Components,
    /// The project's folder.
    pub root: PathBuf,
}

impl Known {
    /// Where something is that is written in a file of the list.
    pub fn place(&self, file: usize, at: Spot, name: &str) -> Place {
        Place {
            path: self.root.join(&self.all.files[file]),
            line: at.line,
            character: at.character,
            name: name.to_owned(),
        }
    }

    pub fn place_of(&self, item: usize) -> Place {
        let i = &self.all.items[item];
        self.place(i.file, i.at, &i.name)
    }

    /// What a component is known by in a diagram. It stays the same when the
    /// project is read again.
    pub fn key_of(&self, item: usize) -> Option<String> {
        let of = self.all.items.get(item)?;
        // The components of a file follow each other.
        let before = self.all.items[..item].iter().rev();
        let in_file = before.take_while(|i| i.file == of.file);
        let again = in_file.filter(|i| i.name == of.name).count();
        let key = format!("{}#{}", self.all.files[of.file], of.name);
        Some(match again {
            0 => key,
            n => format!("{key}~{}", n + 1),
        })
    }

    /// The components that `name` stands for at a line of a file: what is
    /// used there, or whoever has the name, in that file before others.
    fn meant(&self, name: &str, file: &Path, line: u32) -> Vec<usize> {
        let file = (self.all.files.iter()).position(|f| self.root.join(f) == file);
        let used = (self.all.uses.iter()).find(|u| {
            let last = u.written.rsplit('.').next();
            Some(u.file) == file && u.at.line == line && last == Some(name)
        });
        if let Some(Used {
            what: What::Item(i),
            ..
        }) = used
        {
            return vec![*i];
        }
        let all = self.all.items.iter().enumerate();
        let named: Vec<usize> = all
            .filter(|(_, i)| i.name == name)
            .map(|(n, _)| n)
            .collect();
        let here = named
            .iter()
            .copied()
            .filter(|n| Some(self.all.items[*n].file) == file);
        let here: Vec<usize> = here.collect();
        if here.is_empty() { named } else { here }
    }
}

#[derive(Debug)]
struct Waiting {
    name: String,
    file: PathBuf,
    line: u32,
}

/// What the window is asked to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub name: String,
    /// Indexes into [`Components::items`].
    pub items: Vec<usize>,
}

/// Empty while every extension that shows components is off.
#[derive(Debug, Default)]
pub(crate) struct Exploring {
    /// The framework modules that are on.
    on: Vec<&'static str>,
    waiting: Option<Waiting>,
    /// The open documents as they were when the project was read.
    read: HashMap<DocumentId, Revision>,
    wanted: Option<Wanted>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Components".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

impl Ide {
    pub fn components_on(&self) -> bool {
        !self.components.on.is_empty()
    }

    /// The framework modules whose components are read.
    pub(crate) fn component_modules(&self) -> Vec<&'static str> {
        self.components.on.clone()
    }

    fn says_components(&self, module: &dyn FrameworkModule) -> bool {
        self.components.on.contains(&module.spec().id) && module.components().is_some()
    }

    /// Register the window and the commands while one of the extensions is
    /// on, and forget what was found when one goes.
    pub(crate) fn components_sync(&mut self) {
        let records = self.extensions.records();
        let on = |id: &str| records.iter().any(|r| r.id == id && r.is_enabled());
        let want: Vec<&'static str> = (EXTENSIONS.iter())
            .filter(|(id, _)| on(id))
            .map(|(_, module)| *module)
            .collect();
        if want == self.components.on {
            return;
        }
        let (before, now) = (self.components_on(), !want.is_empty());
        if self.components.on.iter().any(|m| !want.contains(m)) {
            self.clear_components();
        }
        self.components = Exploring {
            on: want,
            ..Exploring::default()
        };
        const COMMANDS: [(&str, &str, &str); 2] = [
            (SHOW, "Show Components", "View"),
            (SHOW_THIS, "Show This Component", "Navigate"),
        ];
        if now && !before {
            let all = COMMANDS.map(|(id, title, group)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, group, &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "components command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "components view: {err}");
            }
        } else if before && !now {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    /// The projects whose components can be read: id and name.
    pub fn component_projects(&self) -> Vec<(String, String)> {
        self.framework_projects(&|m| self.says_components(m))
    }

    /// The one of them that `path` belongs to: also a file beside the source
    /// folders, which the project model gives to none.
    pub fn component_project_of(&self, path: &Path) -> Option<String> {
        let all = self.component_projects();
        if let Some(id) = self.framework_project_of(path) {
            return all.into_iter().find(|(p, _)| *p == id).map(|(p, _)| p);
        }
        let roots = all.into_iter().filter_map(|(id, _)| {
            let root = self.project(&id)?.root.clone();
            path.starts_with(&root).then_some((root, id))
        });
        roots
            .max_by_key(|(root, _)| root.components().count())
            .map(|(_, id)| id)
    }

    /// What was found last.
    pub fn components(&self) -> Option<&Arc<Known>> {
        self.framework_report()?.components.as_ref()
    }

    /// Whether a project is read at this moment.
    pub(crate) fn components_are_read(&self) -> bool {
        self.components_on()
            && (self.framework_report()).is_some_and(|r| r.state == ReportState::Running)
    }

    /// A scan began: remember what the documents are now.
    pub(crate) fn component_scan_begins(&mut self) {
        if self.components_on() {
            let all = self.documents.iter();
            self.components.read = all.map(|(id, d)| (*id, d.revision())).collect();
            self.components.wanted = None;
        }
    }

    /// Whether an open file of the project is not as it was read.
    pub fn components_outdated(&self) -> bool {
        let Some(known) = self.components() else {
            return false;
        };
        let modules = self.framework_modules();
        self.documents.iter().any(|(id, doc)| {
            let changed = match self.components.read.get(id) {
                Some(read) => *read != doc.revision(),
                None => doc.is_dirty(),
            };
            let ext = doc.path.extension().and_then(|e| e.to_str()).unwrap_or("");
            changed
                && doc.path.starts_with(&known.root)
                && modules.iter().any(|m| {
                    self.says_components(m.as_ref())
                        && (m.components()).is_some_and(|r| r.extensions().contains(&ext))
                })
        })
    }

    /// Show the component whose name is at the caret, after the project is
    /// read if that is needed.
    ///
    /// # Errors
    ///
    /// Why there is no answer.
    pub fn ask_component(&mut self, id: DocumentId) -> Result<Vec<IdeEvent>, String> {
        if !self.components_on() {
            return Err("No extension that shows components is on".into());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let name = crate::semantics::related::word_at(doc, doc.selection.head)
            .ok_or("No name at the caret")?;
        let file = doc.path.clone();
        let line = doc.text.char_to_utf16(doc.selection.head).line;
        let project = (self.component_project_of(&file))
            .ok_or("The current file is in no project whose components Sorite can read")?;
        let current = self.framework_report().is_some_and(|r| {
            r.project == project
                && match r.state {
                    ReportState::Running => true,
                    ReportState::Done => r.components.is_some() && !self.components_outdated(),
                    ReportState::Failed(_) => false,
                }
        });
        if !current {
            self.request_framework_facts(&project)?;
        }
        self.components.waiting = Some(Waiting { name, file, line });
        let mut events = Vec::new();
        self.components_tick(&mut events);
        Ok(events)
    }

    /// Answer the question that waited for the scan.
    pub(crate) fn components_tick(&mut self, events: &mut Vec<IdeEvent>) {
        if self.components.waiting.is_none() {
            return;
        }
        let state = self.framework_report().map(|r| r.state.clone());
        if state == Some(ReportState::Running) {
            return;
        }
        let Some(Waiting { name, file, line }) = self.components.waiting.take() else {
            return;
        };
        let say = |why: String| IdeEvent::Notice(Notice::Info(why));
        let known = match (state, self.components()) {
            // The scan was given up.
            (None, _) => return,
            (Some(ReportState::Failed(why)), _) => return events.push(say(why)),
            (_, None) => {
                return events.push(say("No components were found in this project".into()));
            }
            (_, Some(known)) => known,
        };
        let items = known.meant(&name, &file, line);
        if items.is_empty() {
            return events.push(say(format!("{name} is no component of this project")));
        }
        self.components.wanted = Some(Wanted { name, items });
        events.push(IdeEvent::Changed);
    }

    /// What the window has to show now, once.
    pub fn take_wanted_component(&mut self) -> Option<Wanted> {
        self.components.wanted.take()
    }
}
