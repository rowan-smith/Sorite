//! Dependency injection (`sorite.injection`, P4E-061): the host's side.
//! The facts are those of the framework modules (P4-020), read from the
//! source on the worker that reads them for a person; `ide-injection`
//! brings them together there by the rules of each framework. What is
//! known is part of the framework report and goes with it.
//!
//! Nothing is read until somebody asks, no container is built, and no code
//! of the workspace runs. A question at the caret reads the project again
//! when one of its open files is not as it was read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_injection::{Answer, Found, Injection, add_cycles, bring_together, made_together};
use ide_languages::frameworks::FrameworkModule;
use ide_languages::injection::{InjectionRules, Wiring};
use ide_text::{Revision, Utf16Position};

use super::frameworks::{Place, ReportState};
use super::{Ide, IdeEvent, Notice};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::{DocumentId, Severity};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::semantics::Problem;
use ide_contracts::Origin;

/// What the workbench shows.
pub use ide_injection as tools;
pub use ide_languages::injection as contract;

pub const EXTENSION: &str = "sorite.injection";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.injection.explorer";
/// The source of its problems.
pub const SOURCE: &str = "injection";
/// Reads the project of the active file and shows the window.
pub const SHOW: &str = "sorite.injection.show";
/// Goes to where the name at the caret is registered.
pub const GO_TO_REGISTRATION: &str = "sorite.injection.goToRegistration";
/// Shows who asks for the name at the caret.
pub const SHOW_CONSUMERS: &str = "sorite.injection.showConsumers";

/// Where a name is declared. Two places with the same `home` are parts of
/// one thing.
pub(crate) struct Declared {
    pub home: String,
    pub place: Place,
}

/// A framework fact that says something about injection.
pub(crate) struct Wire<'a> {
    pub rules: &'static InjectionRules,
    pub wiring: &'a Wiring,
    pub unit: Option<usize>,
    pub place: Place,
}

/// What is known of a project, and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wired {
    pub all: Injection,
    /// For each item where it is declared, if it is in the project.
    pub declared: Vec<Option<Place>>,
    /// For each registration where it is.
    pub registered: Vec<Place>,
    /// For each question where it is asked.
    pub asked: Vec<Place>,
}

impl Wired {
    /// Bring the facts together. `None` when none of them is about
    /// injection. `cut` says why not all files were read.
    pub(crate) fn new(
        facts: &[Wire<'_>],
        declared: &dyn Fn(&str, &Path) -> Option<Declared>,
        cut: Option<String>,
    ) -> Option<Self> {
        if facts.is_empty() {
            return None;
        }
        let mut files: HashMap<&Path, usize> = HashMap::new();
        // Who answers or asks, and what is asked for.
        let known: Vec<(Option<Declared>, Option<Declared>)> = (facts.iter())
            .map(|f| {
                let next = files.len();
                files.entry(&f.place.path).or_insert(next);
                let find = |name: &str| declared(name, &f.place.path);
                match f.wiring {
                    Wiring::Provides(p) => {
                        let name = p.implementation.as_ref().or(p.services.first());
                        (name.and_then(|n| find(n)), None)
                    }
                    Wiring::Asks(a) => {
                        // An endpoint has no declaration, and its file is
                        // what tells it from others.
                        let who = find(&a.consumer).unwrap_or_else(|| Declared {
                            home: f.place.path.display().to_string(),
                            place: f.place.clone(),
                        });
                        (Some(who), find(&a.service))
                    }
                    Wiring::Unread(_) => (None, None),
                }
            })
            .collect();
        let found: Vec<Found<'_>> = (facts.iter().zip(&known).enumerate())
            .map(|(n, (f, (who, what)))| Found {
                fact: n,
                unit: f.unit,
                rules: f.rules,
                wiring: f.wiring,
                home: who.as_ref().map(|d| d.home.as_str()),
                declared_in: what.as_ref().map(|d| d.home.as_str()),
                at: (files[f.place.path.as_path()], f.place.line),
            })
            .collect();
        let mut all = bring_together(&found);
        let cycles = ide_architecture::walk::Neighbours::new(&made_together(&all)).cycles();
        add_cycles(&mut all, &cycles);
        if let Some(why) = cut {
            all.is_not_all(why);
        }
        let mut places: Vec<Option<Place>> = vec![None; all.items.len()];
        let mut set = |item: usize, d: &Option<Declared>| {
            if let (None, Some(d)) = (&places[item], d) {
                places[item] = Some(d.place.clone());
            }
        };
        for r in &all.registrations {
            set(r.item, &known[r.fact].0);
        }
        for ask in &all.asks {
            set(ask.item, &known[ask.fact].0);
            if let Answer::Itself(item) = ask.answer {
                set(item, &known[ask.fact].1);
            }
        }
        let place = |fact: usize| facts[fact].place.clone();
        Some(Self {
            declared: places,
            registered: all.registrations.iter().map(|r| place(r.fact)).collect(),
            asked: all.asks.iter().map(|a| place(a.fact)).collect(),
            all,
        })
    }

    /// Where an item is declared, else where it is registered.
    pub fn place_of(&self, item: usize) -> Option<&Place> {
        let registered = self.all.items[item].registered.first();
        (self.declared[item].as_ref()).or_else(|| registered.map(|r| &self.registered[*r]))
    }

    /// The items that `name` stands for at a line of a file: who answers
    /// the question there, or whoever has the name or answers to it.
    fn meant(&self, name: &str, file: &Path, line: u32) -> Vec<usize> {
        let simple = |s: &str| s.split('<').next() == Some(name);
        let here = (self.all.asks.iter().enumerate()).find(|(n, ask)| {
            let at = &self.asked[*n];
            at.line == line
                && at.path == file
                && (ask.asked.name == name || simple(&ask.asked.service))
        });
        if let Some((n, _)) = here {
            let items = self.all.answered_by(n);
            if !items.is_empty() {
                return items;
            }
        }
        let services = self.all.of_service(name);
        let mut items: Vec<usize> = services.map(|r| self.all.registrations[r].item).collect();
        items.extend(self.all.named(name));
        items.sort_unstable();
        items.dedup();
        items
    }
}

pub(crate) fn position_of(place: &Place) -> Utf16Position {
    Utf16Position {
        line: place.line,
        character: place.character,
    }
}

/// What to do with the name at the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Registration,
    Consumers,
}

#[derive(Debug)]
struct Waiting {
    want: Want,
    name: String,
    file: PathBuf,
    line: u32,
}

/// What the window is asked to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The name that was asked about.
    pub name: String,
    /// Indexes into [`Injection::items`].
    pub items: Vec<usize>,
}

/// Empty while the extension is off.
#[derive(Debug, Default)]
pub(crate) struct Injecting {
    on: bool,
    waiting: Option<Waiting>,
    /// The open documents as they were when the project was read.
    read: HashMap<DocumentId, Revision>,
    shown: Option<Shown>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Dependency Injection".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

fn says_injection(module: &dyn FrameworkModule) -> bool {
    module.injection().is_some()
}

impl Ide {
    pub fn injection_on(&self) -> bool {
        self.injection.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was found when it goes.
    pub(crate) fn injection_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.injection.on {
            return;
        }
        self.injection = Injecting {
            on: want,
            ..Injecting::default()
        };
        const COMMANDS: [(&str, &str); 3] = [
            (SHOW, "Show Dependency Injection"),
            (GO_TO_REGISTRATION, "Go to Registration"),
            (SHOW_CONSUMERS, "Show Who Asks for This"),
        ];
        if want {
            let all = COMMANDS.map(|(id, title)| {
                let group = if id == SHOW { "View" } else { "Navigate" };
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, group, &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Dependency Injection command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Dependency Injection view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, _) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
            self.clear_injection();
        }
    }

    /// The projects that injection can be read of: id and name.
    pub fn injection_projects(&self) -> Vec<(String, String)> {
        self.framework_projects(&says_injection)
    }

    /// What was found last.
    pub fn injection(&self) -> Option<&Arc<Wired>> {
        self.framework_report()?.injection.as_ref()
    }

    /// Whether a project is read at this moment.
    pub(crate) fn injection_is_read(&self) -> bool {
        self.injection.on
            && (self.framework_report()).is_some_and(|r| r.state == ReportState::Running)
    }

    /// A scan began: remember what the documents are now.
    pub(crate) fn injection_scan_begins(&mut self) {
        if self.injection.on {
            let all = self.documents.iter();
            self.injection.read = all.map(|(id, d)| (*id, d.revision())).collect();
            self.injection.shown = None;
        }
    }

    /// Whether an open file of the project is not as it was read.
    pub fn injection_outdated(&self) -> bool {
        let Some(project) = self
            .framework_report()
            .and_then(|r| self.project(&r.project))
        else {
            return false;
        };
        let modules = self.framework_modules();
        self.documents.iter().any(|(id, doc)| {
            let changed = match self.injection.read.get(id) {
                Some(read) => *read != doc.revision(),
                None => doc.is_dirty(),
            };
            changed
                && doc.path.strip_prefix(&project.root).is_ok_and(|rel| {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    let reads = |m: &Arc<dyn FrameworkModule>| m.spec().reads(&rel);
                    modules
                        .iter()
                        .any(|m| says_injection(m.as_ref()) && reads(m))
                })
        })
    }

    /// Answer a question about the name at the caret, after the project is
    /// read if that is needed. What was found comes as events, or for the
    /// window through [`Ide::take_injection_shown`].
    ///
    /// # Errors
    ///
    /// Why there is no answer.
    pub fn ask_injection(&mut self, id: DocumentId, want: Want) -> Result<Vec<IdeEvent>, String> {
        if !self.injection.on {
            return Err("Dependency Injection is off".into());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let name = crate::semantics::related::word_at(doc, doc.selection.head)
            .ok_or("No name at the caret")?;
        let file = doc.path.clone();
        let line = doc.text.char_to_utf16(doc.selection.head).line;
        let project =
            (self.framework_project_of(&file)).ok_or("The current file belongs to no project")?;
        if !self.injection_projects().iter().any(|(p, _)| *p == project) {
            return Err(
                "Sorite cannot read dependency injection of this project's language".into(),
            );
        }
        self.injection.waiting = Some(Waiting {
            want,
            name,
            file,
            line,
        });
        let current = self.framework_report().is_some_and(|r| {
            r.project == project
                && match r.state {
                    ReportState::Running => true,
                    ReportState::Done => r.injection.is_some() && !self.injection_outdated(),
                    ReportState::Failed(_) => false,
                }
        });
        if !current && let Err(why) = self.request_framework_facts(&project) {
            self.injection.waiting = None;
            return Err(why);
        }
        let mut events = Vec::new();
        self.injection_tick(&mut events);
        Ok(events)
    }

    /// Answer the question that waited for the scan.
    pub(crate) fn injection_tick(&mut self, events: &mut Vec<IdeEvent>) {
        if self.injection.waiting.is_none() {
            return;
        }
        let state = self.framework_report().map(|r| r.state.clone());
        let why = match state {
            Some(ReportState::Running) => return,
            Some(ReportState::Done) => "No dependency injection was found in this project".into(),
            Some(ReportState::Failed(why)) => why,
            // The scan was given up.
            None => {
                self.injection.waiting = None;
                return;
            }
        };
        let Some(Waiting {
            want,
            name,
            file,
            line,
        }) = self.injection.waiting.take()
        else {
            return;
        };
        let Some(wired) = self.injection().cloned() else {
            events.push(IdeEvent::Notice(Notice::Info(why)));
            return;
        };
        let items = wired.meant(&name, &file, line);
        if want == Want::Registration {
            let all = items.iter();
            let all: Vec<usize> = all
                .flat_map(|i| wired.all.items[*i].registered.iter().copied())
                .collect();
            if let [one] = all[..] {
                let place = wired.registered[one].clone();
                self.go_to_path(&place.path, position_of(&place), events);
                return;
            }
            if all.is_empty() {
                let note = match wired.all.gaps.is_empty() {
                    true => "",
                    false => " Not all registrations could be read.",
                };
                events.push(IdeEvent::Notice(Notice::Info(format!(
                    "No registration of {name} was found.{note}"
                ))));
                return;
            }
        }
        if items.is_empty() {
            events.push(IdeEvent::Notice(Notice::Info(format!(
                "Nobody was found who registers {name} or asks for it"
            ))));
            return;
        }
        self.injection.shown = Some(Shown { name, items });
        events.push(IdeEvent::Changed);
    }

    /// What the window has to show now, once.
    pub fn take_injection_shown(&mut self) -> Option<Shown> {
        self.injection.shown.take()
    }

    /// The problems of what was found last, each at the first question it
    /// is about.
    pub(crate) fn injection_problems(&self) -> Vec<(PathBuf, Problem)> {
        let Some(wired) = self.injection().filter(|_| self.injection.on) else {
            return Vec::new();
        };
        let of = |p: &ide_injection::Problem| {
            let place = &wired.asked[*p.asks.first()?];
            let relative = match self.owner_root(&place.path) {
                Some(w) => place.path.strip_prefix(w.root()).unwrap_or(&place.path),
                None => &place.path,
            };
            let code = p.kind.id();
            let inspections = self.inspections_for(&place.path);
            let severity =
                inspections.severity(Severity::Warning, Some(SOURCE), Some(code), relative)?;
            Some((
                place.path.clone(),
                Problem {
                    severity,
                    message: p.message.clone(),
                    source: Some(SOURCE.to_owned()),
                    code: Some(code.to_owned()),
                    position: position_of(place),
                    certainty: None,
                    caveat: None,
                },
            ))
        };
        wired.all.problems.iter().filter_map(of).collect()
    }
}
