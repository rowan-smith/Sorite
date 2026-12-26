//! The AI management tabs (P4-035A): Agents & Skills, Capabilities and MCP
//! Connections, as rows and sentences to draw over the core's catalogue
//! ([`ide_core::guidance`]) and report ([`ide_core::ai_exposure`]).
//!
//! The models hold what the person filtered and selected. They never ask
//! the core for anything and offer no control that would run, connect or
//! grant something.

use std::path::Path;

use ide_core::ai_exposure::{CapabilityReport, CapabilityRole, CapabilityRow, Offer};
use ide_core::capabilities::CapabilityCounters;
use ide_core::config::GuidanceChoice;
use ide_core::guidance::{
    ChoiceState, FieldUse, Finding, GuidanceCatalogue, GuidanceEntry, GuidanceKind, GuidanceOrigin,
    SkillLink, Validity,
};

/// The kinds, in the order their buttons are shown.
pub const KINDS: [(GuidanceKind, &str); 3] = [
    (GuidanceKind::Agent, "Agents"),
    (GuidanceKind::Skill, "Skills"),
    (GuidanceKind::Instructions, "Instructions"),
];

/// Said when a kind has no file: where Sorite looks.
pub fn nothing_found(kind: GuidanceKind) -> &'static str {
    match kind {
        GuidanceKind::Agent => {
            "No agent definitions. Sorite reads .claude/agents in the open folders."
        }
        GuidanceKind::Skill => {
            "No skills. Sorite reads .skills and .claude/skills in the open folders."
        }
        GuidanceKind::Instructions => {
            "No instructions. Sorite reads AGENTS.md and CLAUDE.md at any level of the open folders."
        }
    }
}

/// One file's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuidanceRow {
    pub id: String,
    pub name: String,
    /// Where it is: its path in the folder, after the folder's name when
    /// there are several.
    pub place: String,
    pub validity: Validity,
    pub personal: bool,
    /// Chosen for this workspace's conversations.
    pub chosen: bool,
}

impl GuidanceRow {
    /// Everything the row says, for a screen reader.
    pub fn spoken(&self) -> String {
        let mut out = format!("{}, {}", self.name, self.place);
        if self.validity != Validity::Valid {
            out.push_str(", ");
            out.push_str(self.validity.label());
        }
        if self.chosen {
            out.push_str(", used in conversations");
        }
        out
    }
}

/// The person's state in Agents & Skills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuidanceModel {
    pub kind: GuidanceKind,
    /// Only files whose name, description or place contains this.
    pub filter: String,
    pub only_problems: bool,
    pub selected: Option<String>,
}

impl Default for GuidanceModel {
    fn default() -> Self {
        Self {
            kind: GuidanceKind::Skill,
            filter: String::new(),
            only_problems: false,
            selected: None,
        }
    }
}

/// The folder's own name, for places in several folders.
fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl GuidanceModel {
    pub fn count(&self, catalogue: &GuidanceCatalogue, kind: GuidanceKind) -> usize {
        catalogue
            .entries
            .iter()
            .filter(|e| e.kind() == kind)
            .count()
    }

    /// The rows of the selected kind that pass the filter.
    pub fn rows(
        &self,
        catalogue: &GuidanceCatalogue,
        choices: &[GuidanceChoice],
    ) -> Vec<GuidanceRow> {
        let filter = self.filter.trim().to_lowercase();
        let several = catalogue
            .entries
            .windows(2)
            .any(|w| w[0].origin.folder() != w[1].origin.folder());
        catalogue
            .entries
            .iter()
            .filter(|e| e.kind() == self.kind)
            .filter(|e| !self.only_problems || e.validity() != Validity::Valid)
            .filter(|e| {
                filter.is_empty()
                    || [&e.name, &e.description, &e.relative]
                        .iter()
                        .any(|t| t.to_lowercase().contains(&filter))
            })
            .map(|e| GuidanceRow {
                id: e.id.clone(),
                name: e.name.clone(),
                place: if several {
                    format!("{}/{}", folder_name(e.origin.folder()), e.relative)
                } else {
                    e.relative.clone()
                },
                validity: e.validity(),
                personal: matches!(e.origin, GuidanceOrigin::Personal(_)),
                chosen: choices.iter().any(|c| c.path == e.path),
            })
            .collect()
    }

    /// Keep the selection on a row that is shown: itself, else the first.
    pub fn settle(&mut self, rows: &[GuidanceRow]) {
        let shown = |id: &str| rows.iter().any(|r| r.id == id);
        if !self.selected.as_deref().is_some_and(shown) {
            self.selected = rows.first().map(|r| r.id.clone());
        }
    }

    /// Move the selection by `by` rows.
    pub fn step(&mut self, rows: &[GuidanceRow], by: isize) {
        self.selected = step(
            rows.iter().map(|r| r.id.as_str()),
            self.selected.as_deref(),
            by,
        );
    }
}

fn step<'a>(ids: impl Iterator<Item = &'a str>, at: Option<&str>, by: isize) -> Option<String> {
    let ids: Vec<&str> = ids.collect();
    let now = at.and_then(|a| ids.iter().position(|i| *i == a));
    let next = match now {
        None => 0,
        Some(i) => i.saturating_add_signed(by).min(ids.len().checked_sub(1)?),
    };
    ids.get(next).map(|i| (*i).to_owned())
}

/// Lines of a file's details: a label and what it says.
pub fn details(entry: &GuidanceEntry) -> Vec<(&'static str, String)> {
    let mut out = vec![("Format", entry.format.label().to_owned())];
    out.push((
        "Applies to",
        match (&entry.origin, entry.scope.as_str()) {
            (GuidanceOrigin::Personal(f), _) => format!("Your folder {}", f.display()),
            (GuidanceOrigin::Project(f), "") => format!("The whole folder {}", folder_name(f)),
            (GuidanceOrigin::Project(f), scope) => {
                format!("{scope} in {}, and everything below it", folder_name(f))
            }
        },
    ));
    if let Some(model) = &entry.model {
        out.push((
            "Asks for model",
            format!("{model} (Sorite does not switch models for it)"),
        ));
    }
    out
}

/// A tool a file names, and what Sorite knows about it.
pub fn tool_line(name: &str, known: bool) -> String {
    match known {
        true => format!("{name}: Sorite's own tool. Naming it here grants nothing."),
        false => format!("{name}: not a Sorite tool"),
    }
}

pub fn skill_line(name: &str, link: &SkillLink) -> String {
    match link {
        SkillLink::Found(_) => format!("{name}: found"),
        SkillLink::Missing => format!("{name}: not found in the same folder"),
        SkillLink::Ambiguous(n) => format!("{name}: {n} skills have this name"),
    }
}

/// The fields of a file no one reading it here acts on, as one sentence.
pub fn unused_fields(entry: &GuidanceEntry) -> Option<String> {
    let names: Vec<&str> = entry
        .fields
        .iter()
        .filter(|f| f.usage == FieldUse::NotUsed)
        .map(|f| f.name.as_str())
        .collect();
    (!names.is_empty()).then(|| {
        format!(
            "For Claude Code only, not used by Sorite: {}.",
            names.join(", ")
        )
    })
}

/// A finding as a sentence.
pub fn finding_line(finding: &Finding) -> String {
    let mut chars = finding.text.chars();
    let mut out: String = chars
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    out.push_str(chars.as_str());
    if !out.ends_with(['.', '`']) {
        out.push('.');
    }
    out
}

/// What is said about a chosen file.
pub fn choice_line(state: Option<&ChoiceState>) -> String {
    match state {
        None => "Checking the file…".into(),
        Some(ChoiceState::Current) => {
            "Used in this workspace's conversations, exactly as you reviewed it.".into()
        }
        Some(ChoiceState::Changed) => {
            "The file changed since you reviewed it, so it is left out. Review it and choose it again to use it."
                .into()
        }
        Some(ChoiceState::Unavailable(why)) => format!("Left out: {why}."),
    }
}

/// Which catalogue the explorer is narrowed to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Consumer {
    #[default]
    Everything,
    /// Tools Sorite's own agent is given.
    Agent,
    /// Tools an external agent is given.
    External,
    /// What you can add to a request.
    Context,
    /// What only Sorite uses.
    Internal,
}

impl Consumer {
    pub const ALL: [Self; 5] = [
        Self::Everything,
        Self::Agent,
        Self::External,
        Self::Context,
        Self::Internal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Everything => "Everything",
            Self::Agent => "Sorite's agent",
            Self::External => "External agents",
            Self::Context => "Context you can add",
            Self::Internal => "Sorite only",
        }
    }

    fn takes(self, row: &CapabilityRow) -> bool {
        match self {
            Self::Everything => true,
            Self::Agent => matches!(row.agent, Offer::Listed(_)),
            Self::External => matches!(row.external, Offer::Listed(_)),
            Self::Context => row.role == CapabilityRole::Context,
            Self::Internal => row.role == CapabilityRole::Internal,
        }
    }
}

/// The person's state in Capabilities.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilitiesModel {
    pub consumer: Consumer,
    pub filter: String,
    /// One access label, or all.
    pub access: Option<&'static str>,
    /// One origin label, or all.
    pub origin: Option<String>,
    pub only_missing: bool,
    pub selected: Option<String>,
}

impl CapabilitiesModel {
    /// The labels the report's rows have, for the filters.
    pub fn accesses(report: &CapabilityReport) -> Vec<&'static str> {
        let mut out: Vec<&str> = report.rows.iter().map(|r| r.access).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    pub fn origins(report: &CapabilityReport) -> Vec<String> {
        let mut out: Vec<String> = report.rows.iter().map(|r| r.origin.clone()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    pub fn rows<'r>(&self, report: &'r CapabilityReport) -> Vec<&'r CapabilityRow> {
        let filter = self.filter.trim().to_lowercase();
        report
            .rows
            .iter()
            .filter(|r| self.consumer.takes(r))
            .filter(|r| self.access.is_none_or(|a| r.access == a))
            .filter(|r| self.origin.as_ref().is_none_or(|o| r.origin == *o))
            .filter(|r| !self.only_missing || !r.missing.is_empty())
            .filter(|r| {
                filter.is_empty()
                    || r.id.to_lowercase().contains(&filter)
                    || r.description.to_lowercase().contains(&filter)
            })
            .collect()
    }

    pub fn settle(&mut self, rows: &[&CapabilityRow]) {
        if !self
            .selected
            .as_ref()
            .is_some_and(|id| rows.iter().any(|r| r.id == *id))
        {
            self.selected = rows.first().map(|r| r.id.clone());
        }
    }

    pub fn step(&mut self, rows: &[&CapabilityRow], by: isize) {
        self.selected = step(
            rows.iter().map(|r| r.id.as_str()),
            self.selected.as_deref(),
            by,
        );
    }
}

/// How one catalogue treats a capability.
pub fn offer_line(offer: &Offer) -> String {
    match offer {
        Offer::Listed(name) => format!("Yes, as {name}"),
        Offer::Not(why) => format!("No: {why}"),
    }
}

/// The states of a capability, kept apart: being registered says nothing
/// about being allowed.
pub fn states(row: &CapabilityRow) -> Vec<(&'static str, String)> {
    vec![
        (
            "Registered",
            format!("Yes, by {} ({} handler)", row.origin, row.handler),
        ),
        ("Given to Sorite's agent", offer_line(&row.agent)),
        ("Given to external agents", offer_line(&row.external)),
        (
            "Can answer now",
            if row.missing.is_empty() {
                "Nothing general is missing. It also depends on what a call asks for.".into()
            } else {
                format!("No: {}", row.missing.join("; "))
            },
        ),
        ("Who decides", row.authority.clone()),
    ]
}

/// "12 uses, 1 refused, 0 failed": tool calls and context reads together.
pub fn counters(c: &CapabilityCounters) -> String {
    format!(
        "{} {}, {} refused, {} failed",
        c.calls,
        if c.calls == 1 { "use" } else { "uses" },
        c.denials,
        c.failures
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::guidance::{FindingLevel, GuidanceFormat};
    use std::path::PathBuf;

    fn entry(relative: &str, format: GuidanceFormat, level: Option<FindingLevel>) -> GuidanceEntry {
        GuidanceEntry {
            id: relative.into(),
            format,
            origin: GuidanceOrigin::Project(PathBuf::from("/work")),
            path: Path::new("/work").join(relative),
            relative: relative.into(),
            scope: String::new(),
            name: relative.split('/').rev().nth(1).unwrap_or("x").into(),
            description: "Finds things".into(),
            fields: Vec::new(),
            tools: Vec::new(),
            skills: Vec::new(),
            model: None,
            findings: level
                .map(|level| Finding {
                    level,
                    text: "it is odd".into(),
                })
                .into_iter()
                .collect(),
        }
    }

    fn catalogue() -> GuidanceCatalogue {
        let mut c = GuidanceCatalogue::default();
        c.entries = vec![
            entry(
                ".skills/one/SKILL.md",
                GuidanceFormat::RepositorySkill,
                None,
            ),
            entry(
                ".skills/two/SKILL.md",
                GuidanceFormat::RepositorySkill,
                Some(FindingLevel::Error),
            ),
            entry("AGENTS.md", GuidanceFormat::AgentsMd, None),
        ];
        c
    }

    #[test]
    fn the_run_picker_ticks_project_files_only_and_one_definition() {
        use super::super::run_files::pick_rows;
        let mut c = catalogue();
        let agent = |name: &str| entry(name, GuidanceFormat::ClaudeAgent, None);
        c.entries.push(agent(".claude/agents/a.md"));
        c.entries.push(agent(".claude/agents/b.md"));
        let mut personal = entry("AGENTS.md", GuidanceFormat::AgentsMd, None);
        personal.origin = GuidanceOrigin::Personal("/home/me/.claude".into());
        personal.path = "/home/me/.claude/AGENTS.md".into();
        c.entries.push(personal);
        let one = c
            .entries
            .iter()
            .find(|e| e.relative == ".claude/agents/a.md")
            .unwrap()
            .path
            .clone();
        let rows = pick_rows(&c, &[], std::slice::from_ref(&one));
        let last = rows.last().unwrap();
        assert_eq!(last.refused.as_deref(), Some("stays on this computer"));
        let of = |name: &str| rows.iter().find(|r| r.place.ends_with(name)).unwrap();
        assert!(of("agents/a.md").refused.is_none(), "it can be unticked");
        assert!(
            of("agents/b.md")
                .refused
                .as_deref()
                .unwrap()
                .contains("one agent")
        );
        // What conversations use comes first and is not ticked by that.
        let choice = GuidanceChoice {
            path: of("agents/b.md").path.clone(),
            digest: "d".into(),
        };
        let rows = pick_rows(&c, &[choice], &[]);
        assert!(rows[0].in_conversations && rows[0].place.ends_with("agents/b.md"));
        assert!(rows[0].spoken().contains("used in conversations"));
    }

    #[test]
    fn rows_follow_the_kind_the_filter_and_the_choices() {
        let c = catalogue();
        let mut m = GuidanceModel::default();
        let choice = GuidanceChoice {
            path: "/work/.skills/one/SKILL.md".into(),
            digest: String::new(),
        };
        let rows = m.rows(&c, &[choice]);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0].spoken(),
            "one, .skills/one/SKILL.md, used in conversations"
        );
        assert_eq!(rows[1].spoken(), "two, .skills/two/SKILL.md, Invalid");
        m.only_problems = true;
        assert_eq!(m.rows(&c, &[]).len(), 1);
        m.only_problems = false;
        m.filter = "TWO".into();
        assert_eq!(m.rows(&c, &[])[0].name, "two");
        m.kind = GuidanceKind::Instructions;
        m.filter.clear();
        assert_eq!(m.rows(&c, &[]).len(), 1);
    }

    #[test]
    fn the_selection_stays_on_a_shown_row_and_steps_within_the_list() {
        let c = catalogue();
        let mut m = GuidanceModel::default();
        let rows = m.rows(&c, &[]);
        m.settle(&rows);
        assert_eq!(m.selected.as_deref(), Some(".skills/one/SKILL.md"));
        m.step(&rows, -1);
        assert_eq!(m.selected.as_deref(), Some(".skills/one/SKILL.md"));
        m.step(&rows, 5);
        assert_eq!(m.selected.as_deref(), Some(".skills/two/SKILL.md"));
        m.settle(&rows[..1]);
        assert_eq!(m.selected.as_deref(), Some(".skills/one/SKILL.md"));
        m.settle(&[]);
        m.step(&[], 1);
        assert_eq!(m.selected, None);
    }

    #[test]
    fn findings_read_as_sentences() {
        let f = Finding {
            level: FindingLevel::Note,
            text: "it is odd".into(),
        };
        assert_eq!(finding_line(&f), "It is odd.");
    }
}
