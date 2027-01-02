//! What the Migrations window shows (P4E-015): the migrations of a context,
//! newest first, with what each step can do to data that is there; the
//! model that was written with the last one; what will run before it runs;
//! and how the last run ended.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use ide_core::Ide;
use ide_core::migrations::contract::{
    Answer, Cardinality, Entity, Model, Operation, Property, Risk, short,
};
use ide_core::migrations::{Ended, Found, Migration, PlanView, Ran, Set};

use super::code_health::{Line, MAX_LINES, many, matches};

/// Said as long as no database was asked.
pub const NOT_ASKED: &str =
    "Which of these a database has is not known here. Sorite asks no database.";

/// The lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    #[default]
    Migrations,
    Model,
}

/// What the lists are made of.
type Of = (u64, usize, List, String, u64);

/// State of the window.
#[derive(Debug, Default)]
pub struct MigrationsModel {
    /// The context, in [`Found::sets`].
    pub set: usize,
    /// The program that is started, in [`Set::programs`].
    pub program: usize,
    pub list: List,
    /// Part of a name.
    pub filter: String,
    /// Show what the last run printed.
    pub output: bool,
    open: BTreeSet<String>,
    turns: u64,
    of: Option<Of>,
    /// The chosen context by name, to find it after reading again.
    chosen: Option<(String, PathBuf)>,
    lines: Vec<Line>,
    /// The run whose end was shown.
    seen: u64,
}

/// What a person asks the tool for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Add,
    Remove,
    Pending,
    Script,
    Bundle,
    Describe,
}

/// All of them, with what their button says.
pub const WANTS: [(Want, &str); 6] = [
    (Want::Add, "Add…"),
    (Want::Pending, "Model Changed?"),
    (Want::Script, "SQL…"),
    (Want::Remove, "Remove Last…"),
    (Want::Bundle, "Build Program…"),
    (Want::Describe, "Connects To…"),
];

/// A question to the tool that is being put together, with what will run
/// for it.
#[derive(Debug, Clone)]
pub struct Ask {
    pub want: Want,
    /// Of the new migration.
    pub name: String,
    pub from: Option<String>,
    pub to: Option<String>,
    pub any_state: bool,
    set: usize,
    program: usize,
    /// What `plan` is of.
    of: Option<Operation>,
    pub plan: Result<PlanView, String>,
    /// Why it did not start.
    pub why: Option<String>,
}

impl Ask {
    pub fn title(&self) -> &'static str {
        match self.want {
            Want::Add => "Add a Migration",
            Want::Remove => "Remove the Last Migration",
            Want::Pending => "Has the Model Changed?",
            Want::Script => "SQL of Migrations",
            Want::Bundle => "Build a Program With the Migrations",
            Want::Describe => "What the Context Connects To",
        }
    }

    /// What its result will be, in a sentence.
    pub fn about(&self) -> &'static str {
        match self.want {
            Want::Add => {
                "Writes a migration for what changed in the model since the last one. You review it before it is kept."
            }
            Want::Remove => {
                "Takes the last migration out of the source. You review it before anything goes."
            }
            Want::Pending => "Compares the model of the source with the last migration.",
            Want::Script => "Writes the statements into a new document. They are not run.",
            Want::Bundle => {
                "Builds a program that applies the migrations where you start it. It is not started here."
            }
            Want::Describe => {
                "Asks the context for its provider and its database. Passwords are left out."
            }
        }
    }

    fn operation(&self, ide: &Ide) -> Result<Operation, String> {
        Ok(match self.want {
            Want::Add => Operation::Add {
                name: self.name.trim().to_owned(),
            },
            Want::Remove => Operation::Remove,
            Want::Pending => Operation::Pending,
            Want::Script => Operation::Script {
                from: self.from.clone(),
                to: self.to.clone(),
                any_state: self.any_state,
            },
            Want::Bundle => Operation::Bundle {
                to: (ide.migration_bundle_path(self.set)).ok_or("Read the migrations again.")?,
            },
            Want::Describe => Operation::Describe,
        })
    }

    /// Say again what will run when something of the question changed.
    pub fn follow(&mut self, ide: &mut Ide) {
        let operation = match self.operation(ide) {
            Ok(operation) => operation,
            Err(why) => {
                (self.of, self.plan) = (None, Err(why));
                return;
            }
        };
        let gone = self.plan.is_ok() && ide.migration_plan().is_none();
        if self.of.as_ref() == Some(&operation) && !gone {
            return;
        }
        ide.discard_migration_plan();
        self.plan = match &operation {
            Operation::Add { name } if name.is_empty() => Err("Give it a name.".into()),
            _ => plan(ide, self.set, self.program, &operation),
        };
        (self.of, self.why) = (Some(operation), None);
    }
}

fn plan(
    ide: &mut Ide,
    set: usize,
    program: usize,
    operation: &Operation,
) -> Result<PlanView, String> {
    let (found, _) = ide.migrations().ok_or("Read the migrations again.")?;
    let programs = found.sets.get(set).map(|s| s.programs.as_slice());
    let program = (programs.unwrap_or_default().get(program).copied())
        .ok_or("No project that can be started uses this one. The tool has to start one.")?;
    ide.plan_migration(set, program, None, operation.clone())
}

/// A migration's name without what orders it.
fn name_of(id: &str) -> &str {
    let (stamp, name) = id.split_once('_').unwrap_or(("", id));
    match stamp.len() == 14 && stamp.bytes().all(|b| b.is_ascii_digit()) {
        true => name,
        false => id,
    }
}

/// When it was written, from its id.
fn day_of(id: &str) -> Option<String> {
    let stamp = id.get(..8).filter(|_| name_of(id) != id)?;
    Some(format!("{}-{}-{}", &stamp[..4], &stamp[4..6], &stamp[6..]))
}

fn risk(risk: Risk) -> &'static str {
    match risk {
        Risk::None => "",
        Risk::CanLose => "can lose data or fail",
        Risk::Loses => "removes stored data",
        Risk::Unknown => "own statements, not read",
    }
}

/// The worst that a migration can do, in words.
fn worst(migration: &Migration) -> &'static str {
    let steps = migration.steps.as_deref().unwrap_or_default();
    let has = |r: Risk| steps.iter().any(|s| s.risk == r);
    [Risk::Loses, Risk::CanLose, Risk::Unknown]
        .into_iter()
        .find(|r| has(*r))
        .map_or("", risk)
}

fn file_name(path: &std::path::Path) -> String {
    (path.file_name().unwrap_or_default())
        .to_string_lossy()
        .into_owned()
}

/// What a context is called in the list of them.
pub fn set_name(found: &Found, set: &Set) -> String {
    format!("{} in {}", set.context, found.units[set.unit].name)
}

/// The framework, its tool, and how the context is made.
pub fn about(set: &Set) -> String {
    let version = (set.version.as_deref()).map_or_else(String::new, |v| format!(" {v}"));
    let tool = match &set.tool {
        Some(tool) => match &tool.version {
            Some(v) => format!("its tool {v}"),
            None => "its tool is installed".into(),
        },
        None => format!("its tool is not installed ({})", set.install()),
    };
    let made = match set.factory {
        true => "A factory in the source makes the context for the tool.",
        false => "The tool starts the program to get the context.",
    };
    format!("{}{version}, {tool}. {made}", set.framework())
}

/// What a person must know to read the lists rightly.
pub fn notes(found: &Found) -> Vec<String> {
    let mut out = Vec::new();
    if found.nameless > 0 {
        let some = many(found.nameless, "migration has", "migrations have");
        out.push(format!("{some} no id. The tool does not see them."));
    }
    if found.unread > 0 {
        let files = many(found.unread, "file", "files");
        out.push(format!("{files} could not be read."));
    }
    if found.more {
        out.push("There are more files than are read.".into());
    }
    out
}

/// How a run ended, in a sentence, and whether that is bad.
pub fn outcome(ran: &Ran) -> (String, bool) {
    let label = &ran.view.label;
    let text = match &ran.ended {
        Ended::Proposed(_) => format!("{label}: done in a copy. Review it to keep it."),
        Ended::Unchanged => format!("{label}: the tool changed nothing."),
        Ended::Answered(Answer::Pending(true)) => {
            "The model has changed since the last migration.".into()
        }
        Ended::Answered(Answer::Pending(false)) => {
            "The last migration has everything of the model.".into()
        }
        Ended::Answered(Answer::Script(_)) => format!("{label}: written into a new document."),
        Ended::Answered(Answer::Described(_)) => {
            format!("{} connects to:", ran.view.context)
        }
        Ended::Answered(Answer::Done) => match &ran.view.operation {
            Operation::Bundle { to } => format!("The program is {}.", to.display()),
            _ => format!("{label}: done."),
        },
        Ended::Failed(why) => return (format!("{label} did not work. {why}"), true),
        Ended::Cancelled => format!("{label}: stopped."),
    };
    (text, false)
}

impl MigrationsModel {
    /// Bring the lists up to date. Nothing is done while nothing changed.
    pub fn view(&mut self, ide: &Ide) {
        let Some((found, times)) = ide.migrations() else {
            if self.of.take().is_some() {
                *self = Self {
                    seen: self.seen,
                    ..Self::default()
                };
            }
            return;
        };
        let found = Arc::clone(found);
        if self.of.as_ref().is_none_or(|of| of.0 != times) {
            // The same context after reading again.
            let same = |s: &Set| {
                Some((s.context.clone(), found.units[s.unit].file.clone())) == self.chosen
            };
            self.set = (found.sets.iter().position(same))
                .unwrap_or_else(|| self.set.min(found.sets.len().saturating_sub(1)));
        }
        let Some(set) = found.sets.get(self.set) else {
            self.lines.clear();
            self.of = None;
            return;
        };
        self.chosen = Some((set.context.clone(), found.units[set.unit].file.clone()));
        if self.program >= set.programs.len() {
            self.program = 0;
        }
        let filter = self.filter.trim().to_lowercase();
        let of = (times, self.set, self.list, filter, self.turns);
        if self.of.as_ref() == Some(&of) {
            return;
        }
        let mut lines = match (self.list, &set.model) {
            (List::Migrations, _) => self.migrations(set, &of.3),
            (List::Model, Some((path, model))) => self.entities(path, model, &of.3),
            (List::Model, None) => Vec::new(),
        };
        if lines.len() > MAX_LINES {
            let more = lines.len() - MAX_LINES;
            lines.truncate(MAX_LINES);
            let text = format!("{} that are not listed", many(more, "line", "lines"));
            lines.push(Line::new("more".into(), 1, text, String::new()));
        }
        self.lines = lines;
        self.of = Some(of);
    }

    /// Show another context.
    pub fn choose(&mut self, set: usize) {
        if self.set != set {
            (self.set, self.program, self.of) = (set, 0, None);
            self.chosen = None;
            self.open.clear();
        }
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Open a line or close it.
    pub fn toggle(&mut self, line: &Line) {
        if line.expanded.is_some() {
            if !self.open.remove(&line.key) {
                self.open.insert(line.key.clone());
            }
            self.turns += 1;
        }
    }

    /// Start to ask the tool for something.
    pub fn ask(&self, want: Want) -> Ask {
        Ask {
            want,
            name: String::new(),
            from: None,
            to: None,
            any_state: false,
            set: self.set,
            program: self.program,
            of: None,
            plan: Err(String::new()),
            why: None,
        }
    }

    /// The run that ended since the last call.
    pub fn ended(&mut self, ide: &Ide) -> Option<Arc<Ran>> {
        let ran = ide.migration_ran()?;
        if ran.view.id == self.seen {
            return None;
        }
        self.seen = ran.view.id;
        self.output = false;
        Some(Arc::clone(ran))
    }

    fn migrations(&self, set: &Set, filter: &str) -> Vec<Line> {
        let mut out = Vec::new();
        for migration in set.migrations.iter().rev() {
            if !matches(&migration.id, filter) {
                continue;
            }
            let name = name_of(&migration.id).to_owned();
            let steps = migration.steps.as_deref();
            let said = [
                day_of(&migration.id).unwrap_or_default(),
                match steps {
                    Some([]) => "changes nothing".into(),
                    Some(steps) => many(steps.len(), "step", "steps"),
                    None => "no file says its steps".into(),
                },
                worst(migration).to_owned(),
            ];
            let more = said.iter().filter(|s| !s.is_empty()).cloned();
            let more = more.collect::<Vec<_>>().join(", ");
            let mut line = Line::new(format!("m {}", migration.id), 1, name, more);
            line.whole = migration.id.clone();
            let open = self.open.contains(&line.key);
            line.expanded = Some(open);
            out.push(line);
            if !open {
                continue;
            }
            for (n, step) in steps.unwrap_or_default().iter().enumerate() {
                let key = format!("m {} {n}", migration.id);
                let mut line = Line::new(key, 2, step.text.clone(), risk(step.risk).into());
                line.go = Some((migration.path.clone(), step.line + 1));
                out.push(line);
            }
            let key = format!("m {} file", migration.id);
            let mut line = Line::new(key, 2, "Open it".into(), file_name(&migration.path));
            line.go = Some((migration.path.clone(), migration.line + 1));
            out.push(line);
        }
        out
    }

    fn entities(&self, path: &std::path::Path, model: &Model, filter: &str) -> Vec<Line> {
        let mut all: Vec<&Entity> = model.entities.iter().collect();
        all.sort_by_key(|e| e.short().to_lowercase());
        let mut out = Vec::new();
        for entity in all {
            let table = entity.table.as_deref().unwrap_or_default();
            if !matches(&entity.name, filter) && !matches(table, filter) {
                continue;
            }
            let mut said = Vec::new();
            match (&entity.table, &entity.view, &entity.base) {
                (Some(table), ..) => said.push(format!("table {table}")),
                (None, Some(view), _) => said.push(format!("view {view}")),
                _ => {}
            }
            if let Some(base) = &entity.base {
                said.push(format!("is a {}", short(base)));
            }
            if let Some(owner) = &entity.owner {
                said.push(format!("part of {}", short(owner)));
            }
            said.push(many(entity.properties.len(), "property", "properties"));
            let name = entity.short().to_owned();
            let mut line = Line::new(format!("e {}", entity.name), 1, name, said.join(", "));
            line.whole = entity.name.clone();
            let open = self.open.contains(&line.key);
            line.expanded = Some(open);
            let key = line.key.clone();
            out.push(line);
            if open {
                let mut add = |name: String, more: String, at: u32| {
                    let key = format!("{key} {}", out.len());
                    let mut line = Line::new(key, 2, name, more);
                    line.go = Some((path.to_path_buf(), at + 1));
                    out.push(line);
                };
                members(entity, &mut add);
            }
        }
        out
    }
}

fn property(entity: &Entity, p: &Property) -> String {
    let mut said = vec![p.type_name.clone()];
    if entity.key.contains(&p.name) {
        said.push("key".into());
    } else if !p.required {
        said.push("can be empty".into());
    }
    if p.generated {
        said.push("given by the database".into());
    }
    if let Some(n) = p.max_length {
        said.push(format!("at most {n} long"));
    }
    match (&p.column, &p.column_type) {
        (Some(column), Some(of)) => said.push(format!("column {column} {of}")),
        (Some(column), None) => said.push(format!("column {column}")),
        (None, Some(of)) => said.push(of.clone()),
        (None, None) => {}
    }
    said.join(", ")
}

fn members(entity: &Entity, add: &mut dyn FnMut(String, String, u32)) {
    for p in &entity.properties {
        add(p.name.clone(), property(entity, p), p.line);
    }
    for r in &entity.relations {
        let name = (r.navigation.clone()).unwrap_or_else(|| short(&r.to).to_owned());
        let how = match r.cardinality {
            Cardinality::OneToOne => "one",
            Cardinality::ManyToOne => "many",
        };
        let mut said = vec![format!("{how} to one {}", short(&r.to))];
        if !r.foreign_key.is_empty() {
            said.push(format!("by {}", r.foreign_key.join(", ")));
        }
        if let Some(what) = &r.on_delete {
            said.push(format!("on delete {what}"));
        }
        add(name, said.join(", "), r.line);
    }
    for key in &entity.alternate_keys {
        add(
            format!("Key of {}", key.join(", ")),
            String::new(),
            entity.line,
        );
    }
    for index in &entity.indexes {
        let more = if index.unique { "unique" } else { "" };
        let name = format!("Index of {}", index.properties.join(", "));
        add(name, more.into(), entity.line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_split_into_its_day_and_its_name() {
        assert_eq!(name_of("20260102000000_Prices"), "Prices");
        assert_eq!(
            day_of("20260102000000_Prices").as_deref(),
            Some("2026-01-02")
        );
        for other in ["Prices", "v1_Prices", "é0260102000000_x"] {
            assert_eq!((name_of(other), day_of(other)), (other, None));
        }
    }
}
