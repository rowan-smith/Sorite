//! The Problems tool window (NF-015, a port of the WebView's Problems.tsx
//! and problemsModel.ts): the core's problems grouped by file or project,
//! filtered by severity and text, keyboard selection, and the inspection
//! menu (suppress a rule in a file or folder, change its level, choose a
//! profile). Quick fixes are the language server's code actions at the
//! problem, asked through the core like the editor's.
//!
//! The core owns the problems ([`Ide::problems`]: open documents' live
//! diagnostics, other files' last publication, inspection settings
//! applied, bounded by its diagnostic store); this model only arranges
//! them. It builds only when the view is drawn.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ide_core::contracts::Place;
use ide_core::documents::Severity;
use ide_core::inspections::Level;
use ide_core::semantics::{Problem, ProblemFile};
use ide_core::text::Utf16Position;
use ide_core::{Ide, ProjectsState};

use super::resources::Resources;

/// The most specific rule name of a problem (`ruleOf`): `source/code`,
/// else `code`, else `source`.
pub fn rule_of(source: Option<&str>, code: Option<&str>) -> Option<String> {
    match (source, code) {
        (Some(s), Some(c)) => Some(format!("{s}/{c}")),
        (_, Some(c)) => Some(c.to_owned()),
        (Some(s), None) => Some(s.to_owned()),
        (None, None) => None,
    }
}

/// The folder of a workspace-relative path as a glob (`*` at the top).
fn folder_glob(path: &str) -> String {
    match path.rfind('/') {
        Some(slash) => format!("{}/**", &path[..slash]),
        None => "*".into(),
    }
}

/// What an inspection choice does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectionAction {
    /// Turn the rule off for files matching the glob.
    Suppress { rule: String, path: String },
    /// Set the rule's level; `None` uses the server's severity.
    Level { rule: String, level: Option<Level> },
    /// Write the tool's own suppression into the source, after review
    /// (P4-016); offered for open files whose tool defines one.
    SuppressInSource {
        path: PathBuf,
        position: Utf16Position,
        source: Option<String>,
        code: Option<String>,
    },
}

/// The in-source suppression choice for a problem, when the tool defines
/// one and the file is open.
pub fn source_suppression(ide: &Ide, file: &ProblemFile, p: &Problem) -> Option<Choice> {
    file.open?;
    let info = ide.inspection_info(p.source.as_deref(), p.code.as_deref(), None);
    if !info.suppress_in_source {
        return None;
    }
    Some(Choice {
        label: format!("Suppress “{}” Here in the Source…", info.id),
        action: InspectionAction::SuppressInSource {
            path: file.path.clone(),
            position: p.position,
            source: p.source.clone(),
            code: p.code.clone(),
        },
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub action: InspectionAction,
}

/// What the inspection menu offers for a problem in `path` (relative to
/// its root, `/`-separated) (`inspectionChoices`).
pub fn inspection_choices(source: Option<&str>, code: Option<&str>, path: &str) -> Vec<Choice> {
    let Some(rule) = rule_of(source, code) else {
        return Vec::new();
    };
    let level = |label: String, level: Option<Level>| Choice {
        label,
        action: InspectionAction::Level {
            rule: rule.clone(),
            level,
        },
    };
    vec![
        Choice {
            label: format!("Suppress “{rule}” in This File"),
            action: InspectionAction::Suppress {
                rule: rule.clone(),
                path: path.to_owned(),
            },
        },
        Choice {
            label: format!("Suppress “{rule}” in This Folder"),
            action: InspectionAction::Suppress {
                rule: rule.clone(),
                path: folder_glob(path),
            },
        },
        level(format!("Turn Off “{rule}”"), Some(Level::Off)),
        level("Show as Error".into(), Some(Level::Error)),
        level("Show as Warning".into(), Some(Level::Warning)),
        level("Show as Info".into(), Some(Level::Info)),
        level("Show as Hint".into(), Some(Level::Hint)),
        level("Use the Server's Severity".into(), None),
    ]
}

/// Carry out an inspection choice (saved to settings.toml by the core).
pub fn apply(ide: &mut Ide, action: &InspectionAction) -> Result<(), String> {
    match action {
        InspectionAction::Suppress { rule, path } => ide.suppress_inspection(rule, path),
        InspectionAction::Level { rule, level } => ide.set_inspection_level(rule, *level),
        InspectionAction::SuppressInSource {
            path,
            position,
            source,
            code,
        } => {
            let proposal = ide
                .suppression_edit_at(path, *position, source.as_deref(), code.as_deref())
                .map_err(|e| e.to_string())?;
            ide.open_refactoring(proposal).map_err(|c| {
                c.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
        }
    }
}

/// The inspection profiles and the active one (empty: none).
pub fn profiles(ide: &Ide) -> (Vec<String>, String) {
    (
        ide.inspection_profile_names(),
        ide.settings().inspections.profile.clone(),
    )
}

/// How problems are grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Grouping {
    #[default]
    File,
    /// By the project a language module found (the root outside every
    /// project).
    Project,
}

/// Which problems are shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub errors: bool,
    pub warnings: bool,
    /// Information and hints.
    pub other: bool,
    /// Text the message, rule or path must contain (any case).
    pub text: String,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            errors: true,
            warnings: true,
            other: true,
            text: String::new(),
        }
    }
}

impl Filter {
    fn admits(&self, shown: &str, p: &Problem) -> bool {
        let level = match p.severity {
            Severity::Error => self.errors,
            Severity::Warning => self.warnings,
            Severity::Information | Severity::Hint => self.other,
        };
        if !level {
            return false;
        }
        let text = self.text.trim().to_lowercase();
        text.is_empty()
            || p.message.to_lowercase().contains(&text)
            || shown.to_lowercase().contains(&text)
            || rule_of(p.source.as_deref(), p.code.as_deref())
                .is_some_and(|r| r.to_lowercase().contains(&text))
    }
}

/// How a file with problems is named and grouped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// As lists show it ([`super::resources::Resources::label`]).
    pub shown: String,
    /// Relative to its root, `/`-separated (suppression globs).
    pub relative: String,
    /// The deepest project holding it, else its root's label.
    pub project: String,
}

/// Roots and projects, to name files and group them.
#[derive(Debug, Default)]
pub struct Places {
    resources: Resources,
    roots: Vec<(PathBuf, String)>,
    /// Project folders and their names.
    projects: Vec<(PathBuf, String)>,
}

impl Places {
    pub fn of(ide: &Ide) -> Self {
        let mut resources = Resources::default();
        resources.set_roots(Resources::local_roots(ide));
        let roots: Vec<(PathBuf, String)> = ide
            .roots()
            .iter()
            .map(|r| (r.root().to_path_buf(), r.label().to_owned()))
            .collect();
        let projects = match ide.projects() {
            ProjectsState::Ready(report) => report
                .projects
                .iter()
                .map(|p| {
                    let path = match roots.first() {
                        Some((r, _)) if !p.root.is_absolute() => r.join(&p.root),
                        _ => p.root.clone(),
                    };
                    let name = path
                        .file_name()
                        .map_or_else(|| p.id.clone(), |n| n.to_string_lossy().into_owned());
                    (path, name)
                })
                .collect(),
            _ => Vec::new(),
        };
        Self {
            resources,
            roots,
            projects,
        }
    }

    pub fn describe(&mut self, ide: &Ide, path: &Path) -> FileInfo {
        let id = self.resources.from_local(ide, path);
        let shown = id
            .as_ref()
            .map_or_else(|| path.display().to_string(), |id| self.resources.label(id));
        let relative = match id.as_ref().map(|id| &id.place) {
            Some(Place::Workspace { path, .. }) => path.as_str().to_owned(),
            _ => shown.clone(),
        };
        let project = self
            .projects
            .iter()
            .chain(&self.roots)
            .filter(|(dir, _)| path.starts_with(dir))
            .max_by_key(|(dir, _)| dir.as_os_str().len())
            .map_or_else(|| "Other files".into(), |(_, name)| name.clone());
        FileInfo {
            shown,
            relative,
            project,
        }
    }
}

/// A problem: index of its file in the core's list, and of the problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    pub file: usize,
    pub problem: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub label: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Group { group: usize, expanded: bool },
    Problem { group: usize, item: Item },
}

/// Problem counts by severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub errors: usize,
    pub warnings: usize,
    pub other: usize,
}

impl Counts {
    pub fn total(&self) -> usize {
        self.errors + self.warnings + self.other
    }

    fn add(&mut self, s: Severity) {
        match s {
            Severity::Error => self.errors += 1,
            Severity::Warning => self.warnings += 1,
            Severity::Information | Severity::Hint => self.other += 1,
        }
    }

    /// "2 errors, 1 warning, 3 other".
    pub fn text(&self) -> String {
        let n =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        format!(
            "{}, {}, {} other",
            n(self.errors, "error", "errors"),
            n(self.warnings, "warning", "warnings"),
            self.other
        )
    }
}

/// One frame of the tool window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemsView {
    pub files: Vec<ProblemFile>,
    /// How each file is named and grouped.
    pub info: Vec<FileInfo>,
    pub groups: Vec<Group>,
    pub rows: Vec<Row>,
    /// Every problem, before filtering.
    pub all: Counts,
    /// The problems shown.
    pub visible: Counts,
    /// Files whose problems the core dropped at its limit.
    pub dropped: usize,
}

/// What a click or Enter asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub path: PathBuf,
    pub position: Utf16Position,
}

pub type Key = (PathBuf, u32, u32, String);

/// Which tab of the Problems dock is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProblemsTab {
    #[default]
    Problems,
    /// Workspace analysis and the rule registry (P4-016, U14).
    Inspections,
}

/// Findings and rules the Inspections tab shows at most.
pub const INSPECTIONS_SHOWN: usize = 200;

/// What the Inspections tab shows; built only while it is drawn.
#[derive(Debug, Clone)]
pub struct InspectionsView {
    pub units: Vec<ide_core::workspace_analysis::UnitStatus>,
    pub running: bool,
    pub findings: ide_core::workspace_analysis::AnalysisPage,
    pub rules: Vec<ide_core::inspection_registry::RegistryEntry>,
    /// The unreferenced-declaration scan, if one was asked for (P4-017).
    pub unused: Option<ide_core::unused_code::UnusedScan>,
    /// Each project's newest unused-dependency report (P4-017).
    pub dependencies: Vec<ide_core::package_ops::UnusedDependencies>,
}

impl InspectionsView {
    pub fn of(ide: &Ide, page: usize) -> Self {
        let mut rules = ide.inspection_registry();
        rules.truncate(INSPECTIONS_SHOWN);
        Self {
            unused: ide.unused_declaration_scan().cloned(),
            dependencies: ide.unused_dependency_reports(),
            units: ide.workspace_analysis_status(),
            running: ide.workspace_analysis_running(),
            findings: ide.workspace_analysis_page(
                None,
                page * INSPECTIONS_SHOWN,
                INSPECTIONS_SHOWN,
            ),
            rules,
        }
    }

    /// One line on the run: what ran, what is stale.
    pub fn summary(&self) -> String {
        if self.units.is_empty() {
            return "No workspace analysis yet. Analyze Workspace runs each project's check or build task, which runs its tools.".into();
        }
        use ide_core::workspace_analysis::UnitState;
        let running = self
            .units
            .iter()
            .filter(|u| u.state == UnitState::Running)
            .count();
        let failed = self
            .units
            .iter()
            .filter(|u| matches!(u.state, UnitState::Failed(_)))
            .count();
        let cancelled = self
            .units
            .iter()
            .filter(|u| u.state == UnitState::Cancelled)
            .count();
        let stale = self.units.iter().filter(|u| u.stale).count();
        let mut parts = vec![format!(
            "{} findings in {} projects",
            self.findings.total,
            self.units.len()
        )];
        if running > 0 {
            parts.push(format!("{running} running"));
        }
        if failed > 0 {
            parts.push(format!("{failed} failed"));
        }
        if cancelled > 0 {
            parts.push(format!("{cancelled} stopped"));
        }
        if stale > 0 {
            parts.push(format!("{stale} changed since"));
        }
        let dropped: usize = self.units.iter().map(|u| u.dropped).sum();
        if dropped > 0 {
            parts.push(format!("{dropped} not kept (limit)"));
        }
        parts.join(", ")
    }
}

/// A finding's row text: message, then certainty, rule and place.
pub fn finding_text(f: &ide_core::workspace_analysis::AnalysisFinding) -> (String, String) {
    let message = f.message.lines().next().unwrap_or_default().to_owned();
    let mut detail = String::new();
    if f.certainty == Some(ide_core::languages::inspections::Certainty::Heuristic) {
        detail.push_str("Heuristic · ");
    }
    if let Some(rule) = rule_of(f.source.as_deref(), f.code.as_deref()) {
        detail.push_str(&rule);
        detail.push(' ');
    }
    if let Some(path) = &f.path {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        detail.push_str(&format!("{name}:{}", f.line));
    }
    if let Some(why) = f.caveat {
        detail.push_str(&format!(" · {why}"));
    }
    (message, detail)
}

/// Where a finding opens (tools count columns in characters; this is the
/// nearest position).
pub fn finding_open(f: &ide_core::workspace_analysis::AnalysisFinding) -> Option<Open> {
    let path = f.path.clone()?;
    Some(Open {
        path,
        position: Utf16Position {
            line: f.line.saturating_sub(1),
            character: f.column.unwrap_or(1).saturating_sub(1),
        },
    })
}

/// One line on the unreferenced-declaration scan (P4-017).
pub fn unused_scan_summary(scan: &ide_core::unused_code::UnusedScan) -> String {
    use ide_core::unused_code::ScanState;
    let partial = scan
        .truncated
        .as_deref()
        .map_or(String::new(), |why| format!(" Partial: {why}."));
    match &scan.state {
        ScanState::Running => "Looking for declarations nothing refers to…".into(),
        ScanState::Done if scan.findings.is_empty() => format!(
            "No unreferenced declarations in {} files ({} skipped).{partial}",
            scan.files, scan.skipped
        ),
        ScanState::Done => format!(
            "{} declarations with no reference in the workspace, from {} files ({} skipped).{partial} {}",
            scan.findings.len(),
            scan.files,
            scan.skipped,
            ide_core::unused_code::UNREFERENCED_CAVEAT
        ),
        ScanState::Failed(why) => format!("The scan failed: {why}"),
        ScanState::Cancelled => "The scan was stopped.".into(),
    }
}

/// An unreferenced declaration as a row: message, detail, where it opens.
pub fn unused_declaration_row(
    d: &ide_core::unused_code::UnusedDeclaration,
) -> (String, String, Open) {
    let name = d.path.file_name().map_or_else(
        || d.path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let what = match &d.container {
        Some(c) => format!("{} {c}.{}", d.kind, d.name),
        None => format!("{} {}", d.kind, d.name),
    };
    (
        format!("{what}: {}", d.usage.label()),
        format!("Heuristic · {} {name}:{}", d.usage.rule(), d.line + 1),
        Open {
            path: d.path.clone(),
            position: Utf16Position {
                line: d.line,
                character: d.character,
            },
        },
    )
}

/// A dependency finding as a row: message and detail (P4-017).
pub fn dependency_row(
    project: &str,
    f: &ide_core::languages::packages::DependencyFinding,
) -> (String, String) {
    let place = f
        .file
        .as_deref()
        .map_or(String::new(), |file| match f.line {
            Some(l) => format!(" {file}:{}", l + 1),
            None => format!(" {file}"),
        });
    (
        format!("{}: {}", f.name, f.issue.label()),
        format!("Heuristic · {project}{place} · {}", f.message),
    )
}

/// Problems' state: grouping, filter, collapsed groups, selection.
#[derive(Debug, Default)]
pub struct Problems {
    pub tab: ProblemsTab,
    /// The Inspections tab's findings page.
    pub page: usize,
    pub grouping: Grouping,
    pub filter: Filter,
    collapsed: HashSet<String>,
    selected: Option<Key>,
    pub builds: u64,
}

impl Problems {
    pub fn view(&mut self, ide: &Ide) -> ProblemsView {
        let mut places = Places::of(ide);
        let files = ide.problems();
        let info = files
            .iter()
            .map(|f| places.describe(ide, &f.path))
            .collect();
        self.view_of(files, info, ide.problems_dropped())
    }

    /// The view of given problems (tests, and [`Problems::view`]).
    pub fn view_of(
        &mut self,
        files: Vec<ProblemFile>,
        info: Vec<FileInfo>,
        dropped: usize,
    ) -> ProblemsView {
        self.builds += 1;
        let mut all = Counts::default();
        let mut visible = Counts::default();
        let mut groups: Vec<Group> = Vec::new();
        for (fi, file) in files.iter().enumerate() {
            let label = match self.grouping {
                Grouping::File => info[fi].shown.clone(),
                Grouping::Project => info[fi].project.clone(),
            };
            for (pi, p) in file.problems.iter().enumerate() {
                all.add(p.severity);
                if !self.filter.admits(&info[fi].shown, p) {
                    continue;
                }
                visible.add(p.severity);
                let item = Item {
                    file: fi,
                    problem: pi,
                };
                match groups.iter_mut().find(|g| g.label == label) {
                    Some(g) => g.items.push(item),
                    None => groups.push(Group {
                        label: label.clone(),
                        items: vec![item],
                    }),
                }
            }
        }
        let mut rows = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            let expanded = !self.collapsed.contains(&group.label);
            rows.push(Row::Group { group: g, expanded });
            if expanded {
                rows.extend(
                    group
                        .items
                        .iter()
                        .map(|&item| Row::Problem { group: g, item }),
                );
            }
        }
        ProblemsView {
            files,
            info,
            groups,
            rows,
            all,
            visible,
            dropped,
        }
    }

    pub fn toggle_group(&mut self, label: &str) {
        if !self.collapsed.remove(label) {
            self.collapsed.insert(label.to_owned());
        }
    }

    pub fn row_key(row: Row, view: &ProblemsView) -> Option<Key> {
        match row {
            Row::Group { group, .. } => {
                Some((PathBuf::new(), 0, 0, view.groups.get(group)?.label.clone()))
            }
            Row::Problem { item, .. } => {
                let f = view.files.get(item.file)?;
                let p = f.problems.get(item.problem)?;
                Some((
                    f.path.clone(),
                    p.position.line,
                    p.position.character,
                    p.message.clone(),
                ))
            }
        }
    }

    pub fn is_selected(&self, row: Row, view: &ProblemsView) -> bool {
        self.selected.is_some() && self.selected == Self::row_key(row, view)
    }

    pub fn select(&mut self, row: Row, view: &ProblemsView) {
        self.selected = Self::row_key(row, view);
    }

    pub fn selected_index(&self, view: &ProblemsView) -> Option<usize> {
        let s = self.selected.as_ref()?;
        view.rows
            .iter()
            .position(|&r| Self::row_key(r, view).as_ref() == Some(s))
    }

    pub fn selected_row(&self, view: &ProblemsView) -> Option<Row> {
        self.selected_index(view).map(|i| view.rows[i])
    }

    pub fn move_selection(&mut self, delta: isize, view: &ProblemsView) {
        if view.rows.is_empty() {
            return;
        }
        let next = match self.selected_index(view) {
            Some(i) => i.saturating_add_signed(delta).min(view.rows.len() - 1),
            None if delta < 0 => view.rows.len() - 1,
            None => 0,
        };
        self.selected = Self::row_key(view.rows[next], view);
    }

    /// Left collapses (or goes to the group), Right expands.
    pub fn expand_selected(&mut self, expand: bool, view: &ProblemsView) {
        let Some(i) = self.selected_index(view) else {
            return;
        };
        match view.rows[i] {
            Row::Group { group, expanded } if expanded != expand => {
                self.toggle_group(&view.groups[group].label.clone());
            }
            Row::Problem { group, .. } if !expand => {
                self.selected = Self::row_key(
                    Row::Group {
                        group,
                        expanded: true,
                    },
                    view,
                );
            }
            _ => {}
        }
    }

    /// Enter or a click: a problem opens at its position; a group folds.
    pub fn activate(&mut self, row: Row, view: &ProblemsView) -> Option<Open> {
        self.selected = Self::row_key(row, view);
        match row {
            Row::Group { group, .. } => {
                self.toggle_group(&view.groups[group].label.clone());
                None
            }
            Row::Problem { item, .. } => {
                let f = view.files.get(item.file)?;
                let p = f.problems.get(item.problem)?;
                Some(Open {
                    path: f.path.clone(),
                    position: p.position,
                })
            }
        }
    }
}

/// A severity's word, as the rows and screen readers say it.
pub fn severity_label(s: Severity) -> &'static str {
    match s {
        Severity::Error => "Error",
        Severity::Warning => "Warning",
        Severity::Information => "Info",
        Severity::Hint => "Hint",
    }
}

/// A problem's row text: message (first line), rule, position.
pub fn row_text(p: &Problem) -> (String, String) {
    let message = p.message.lines().next().unwrap_or_default().to_owned();
    let mut detail = String::new();
    // Heuristic findings are marked (P4-016); confirmed ones are not.
    if p.certainty == Some(ide_core::languages::inspections::Certainty::Heuristic) {
        detail.push_str("Heuristic · ");
    }
    if let Some(rule) = [p.source.as_deref(), p.code.as_deref()]
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .reduce(|a, b| format!("{a} {b}"))
    {
        detail.push_str(&rule);
        detail.push(' ');
    }
    detail.push_str(&format!(
        "[{}:{}]",
        p.position.line + 1,
        p.position.character + 1
    ));
    // Why an unused-code finding is not confirmed (P4-017).
    if let Some(why) = p.caveat {
        detail.push_str(&format!(" · {why}"));
    }
    (message, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(
        severity: Severity,
        message: &str,
        source: Option<&str>,
        code: Option<&str>,
        line: u32,
    ) -> Problem {
        Problem {
            severity,
            message: message.into(),
            source: source.map(Into::into),
            code: code.map(Into::into),
            position: Utf16Position { line, character: 2 },
            certainty: None,
            caveat: None,
        }
    }

    fn files() -> Vec<ProblemFile> {
        vec![
            ProblemFile {
                path: "/w/app/src/main.rs".into(),
                open: None,
                problems: vec![
                    problem(
                        Severity::Error,
                        "mismatched types",
                        Some("rustc"),
                        Some("E0308"),
                        4,
                    ),
                    problem(Severity::Warning, "unused variable", Some("rustc"), None, 9),
                ],
            },
            ProblemFile {
                path: "/w/lib/x.py".into(),
                open: None,
                problems: vec![problem(
                    Severity::Hint,
                    "line too long",
                    Some("ruff"),
                    Some("E501"),
                    0,
                )],
            },
        ]
    }

    fn info() -> Vec<FileInfo> {
        let info = |shown: &str, project: &str| FileInfo {
            shown: shown.into(),
            relative: shown.into(),
            project: project.into(),
        };
        vec![info("app/src/main.rs", "app"), info("lib/x.py", "w")]
    }

    // Ported from apps/desktop-web/tests/problems.test.ts.
    #[test]
    fn rules_are_named_by_source_and_code_then_code_then_source() {
        assert_eq!(
            rule_of(Some("clippy"), Some("needless_return")).as_deref(),
            Some("clippy/needless_return")
        );
        assert_eq!(rule_of(None, Some("E501")).as_deref(), Some("E501"));
        assert_eq!(rule_of(Some("ruff"), None).as_deref(), Some("ruff"));
        assert_eq!(rule_of(None, None), None);
        assert!(inspection_choices(None, None, "a.rs").is_empty());
    }

    #[test]
    fn choices_suppress_per_file_and_folder_or_set_the_level() {
        let c = inspection_choices(Some("ruff"), Some("E501"), "src/gen/x.py");
        assert_eq!(
            c[0].action,
            InspectionAction::Suppress {
                rule: "ruff/E501".into(),
                path: "src/gen/x.py".into()
            }
        );
        assert_eq!(
            c[1].action,
            InspectionAction::Suppress {
                rule: "ruff/E501".into(),
                path: "src/gen/**".into()
            }
        );
        assert_eq!(
            c[2].action,
            InspectionAction::Level {
                rule: "ruff/E501".into(),
                level: Some(Level::Off)
            }
        );
        assert_eq!(
            c.last().unwrap().action,
            InspectionAction::Level {
                rule: "ruff/E501".into(),
                level: None
            }
        );
        assert_eq!(
            inspection_choices(Some("x"), None, "top.py")[1].action,
            InspectionAction::Suppress {
                rule: "x".into(),
                path: "*".into()
            }
        );
    }

    #[test]
    fn problems_group_by_file_or_project_and_filter() {
        let mut m = Problems::default();
        let v = m.view_of(files(), info(), 0);
        assert_eq!(
            v.groups
                .iter()
                .map(|g| g.label.as_str())
                .collect::<Vec<_>>(),
            ["app/src/main.rs", "lib/x.py"]
        );
        assert_eq!(v.rows.len(), 5);
        assert_eq!(v.all.text(), "1 error, 1 warning, 1 other");

        m.grouping = Grouping::Project;
        let v = m.view_of(files(), info(), 0);
        assert_eq!(
            v.groups
                .iter()
                .map(|g| g.label.as_str())
                .collect::<Vec<_>>(),
            ["app", "w"]
        );

        m.filter.warnings = false;
        m.filter.other = false;
        let v = m.view_of(files(), info(), 0);
        assert_eq!(v.visible.total(), 1);
        assert_eq!(v.all.total(), 3);
        assert_eq!(v.groups.len(), 1);

        m.filter = Filter {
            text: "e501".into(),
            ..Filter::default()
        };
        let v = m.view_of(files(), info(), 0);
        assert_eq!(v.visible.other, 1);
        assert_eq!(v.visible.total(), 1);
    }

    #[test]
    fn the_keyboard_moves_folds_and_opens() {
        let mut m = Problems::default();
        let v = m.view_of(files(), info(), 0);
        m.move_selection(1, &v);
        assert_eq!(m.selected_index(&v), Some(0));
        m.move_selection(1, &v);
        let open = m.activate(m.selected_row(&v).unwrap(), &v).unwrap();
        assert_eq!(open.path, PathBuf::from("/w/app/src/main.rs"));
        assert_eq!(open.position.line, 4);
        // Left goes to the group, Left again collapses it.
        m.expand_selected(false, &v);
        assert_eq!(m.selected_index(&v), Some(0));
        m.expand_selected(false, &v);
        let v = m.view_of(files(), info(), 0);
        assert_eq!(v.rows.len(), 3);
        assert_eq!(m.selected_index(&v), Some(0));
        m.expand_selected(true, &v);
        let v = m.view_of(files(), info(), 0);
        assert_eq!(v.rows.len(), 5);
    }

    #[test]
    fn rows_say_the_message_rule_and_position() {
        let (message, detail) = row_text(&problem(
            Severity::Error,
            "bad\nmore",
            Some("rustc"),
            Some("E1"),
            0,
        ));
        assert_eq!(message, "bad");
        assert_eq!(detail, "rustc E1 [1:3]");
    }
}
