//! The status bar of the native shell (NF-011): the core's status items
//! (presentation registry, PF-010) in its order, with the text of each
//! built-in item worked out from core state. A port of the WebView's
//! status bar, `languageStatus.ts` and `repositorySummary`; the host only
//! draws the entries and runs their command when clicked.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ide_core::capabilities::CallTicket;
use ide_core::contracts::wire::ExecutionTarget;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::ServiceState;
use ide_core::presentation::{Side, StatusData, StatusText};
use ide_core::targets::TargetState;
use ide_core::trust::{DecisionSource, Permission, Resolved};
use ide_core::vcs::{RepoStatus, VcsRepositoryView};
use ide_core::{Ide, SemanticStatus};

/// The built-in profile most people use: not worth a status entry.
pub const DEFAULT_PROFILE: &str = "generic";

/// One item as the bar shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub side: Side,
    pub text: String,
    /// Plain text on hover; also the accessible description.
    pub tooltip: String,
    /// Run when clicked.
    pub command: Option<String>,
    /// Drawn as a warning (a failed server, an unavailable schema).
    pub problem: bool,
}

/// The status bar for the active document, left items then right ones,
/// each side by ascending priority then id (the registry's rule).
/// Built-in items only; see [`entries_with`] for contributed ones.
pub fn entries(ide: &Ide, active: Option<DocumentId>) -> Vec<Entry> {
    entries_with(ide, active, &Texts::default())
}

/// The bar with contributed items whose text a capability answered
/// (NF-022): an item is left out until its first answer, and a failed
/// one shows nothing (its reason is in its tooltip only once it had text).
pub fn entries_with(ide: &Ide, active: Option<DocumentId>, texts: &Texts) -> Vec<Entry> {
    let mut items: Vec<_> = ide.presentation().status_items().iter().collect();
    items.sort_by(|a, b| (a.side, a.priority, &a.id).cmp(&(b.side, b.priority, &b.id)));
    let entries: Vec<Entry> = items
        .into_iter()
        .filter_map(|item| {
            let mut e = match &item.text {
                StatusText::BuiltIn => built_in(ide, active, &item.id)?,
                StatusText::Capability(_) => texts.entry(item)?,
                StatusText::Fixed => fixed(item)?,
            };
            e.side = item.side;
            if e.command.is_none() {
                e.command.clone_from(&item.command);
            }
            if e.tooltip.is_empty() {
                e.tooltip = item.tooltip.clone().unwrap_or_default();
            }
            Some(e)
        })
        .collect();
    entries
}

/// The text of contributed status items, asked of their capabilities
/// through the core (NF-R20) and kept between answers.
#[derive(Debug, Default)]
pub struct Texts {
    items: BTreeMap<String, Text>,
    /// Requests made (tests count them).
    pub requests: u64,
}

#[derive(Debug, Default)]
struct Text {
    ticket: Option<CallTicket>,
    /// Something changed since the request in flight was made.
    stale: bool,
    /// The last answer: text and tooltip.
    shown: Option<(String, Option<String>)>,
    /// Why the last request failed.
    failed: Option<String>,
}

impl Texts {
    /// Ask again for every contributed item when `changed` (the registry
    /// or a presentation invalidation) and for the ones that refresh on
    /// one of `kinds`, ask for new items, forget items no longer
    /// registered, and take answers. Returns whether any answer is still
    /// awaited.
    pub fn follow(&mut self, ide: &mut Ide, changed: bool, kinds: &BTreeSet<String>) -> bool {
        let ids: Vec<(String, bool)> = ide
            .presentation()
            .status_items()
            .iter()
            .filter(|i| matches!(i.text, StatusText::Capability(_)))
            .map(|i| {
                let again = changed || i.refresh_on.iter().any(|k| kinds.contains(k));
                (i.id.clone(), again)
            })
            .collect();
        self.items.retain(|id, text| {
            let keep = ids.iter().any(|(i, _)| i == id);
            if !keep && let Some(ticket) = text.ticket {
                ide.cancel_capability(ticket);
            }
            keep
        });
        for (id, again) in ids {
            let fresh = !self.items.contains_key(&id);
            let text = self.items.entry(id.clone()).or_default();
            text.stale |= again || fresh;
            if text.stale && text.ticket.is_none() {
                text.stale = false;
                self.requests += 1;
                match ide.request_status_text(&id) {
                    Ok(ticket) => text.ticket = Some(ticket),
                    Err(why) => text.failed = Some(why),
                }
            }
        }
        let mut waiting = false;
        for (id, text) in &mut self.items {
            let Some(ticket) = text.ticket else {
                continue;
            };
            match ide.status_text(id, ticket) {
                StatusData::Pending => waiting = true,
                StatusData::Ready { text: t, tooltip } => {
                    text.ticket = None;
                    text.failed = None;
                    text.shown = Some((t, tooltip));
                }
                StatusData::Failed(why) => {
                    text.ticket = None;
                    text.failed = Some(why);
                }
            }
        }
        waiting
    }

    /// The entry of a contributed item, once it has text. An empty answer
    /// hides it. The tooltip names who contributed it; a failure after
    /// earlier text keeps that text and says the newer request failed.
    fn entry(&self, item: &ide_core::presentation::StatusItemDescriptor) -> Option<Entry> {
        let text = self.items.get(&item.id)?;
        let (shown, tooltip) = text.shown.as_ref()?;
        if shown.is_empty() {
            return None;
        }
        let from = ide_core::capabilities::origin_label(&item.origin);
        let mut tip = match tooltip.as_deref().or(item.tooltip.as_deref()) {
            Some(t) if !t.is_empty() => format!("{t}\nFrom {from}"),
            _ => format!("From {from}"),
        };
        if let Some(why) = &text.failed {
            tip.push_str(&format!("\nNot updated: {why}"));
        }
        Some(Entry {
            id: item.id.clone(),
            side: item.side,
            text: shown.clone(),
            tooltip: tip,
            command: None,
            problem: text.failed.is_some(),
        })
    }
}

/// The entry of a contributed item whose text its manifest gives.
fn fixed(item: &ide_core::presentation::StatusItemDescriptor) -> Option<Entry> {
    let from = ide_core::capabilities::origin_label(&item.origin);
    Some(Entry {
        id: item.id.clone(),
        side: item.side,
        text: item.label.clone()?,
        tooltip: match &item.tooltip {
            Some(tip) => format!("{tip}\nFrom {from}"),
            None => format!("From {from}"),
        },
        command: None,
        problem: false,
    })
}

/// Items off the bar until the person shows them: the Git item repeats
/// the toolbar's branch selector (UI-008 owner decision).
pub const HIDDEN_BY_DEFAULT: &[&str] = &["sorite.status.vcs"];

/// Items that are always shown: trust is never hidden by layout (U21,
/// ADR 0062 rule 5 and the tokens' rule for trust chrome).
pub const ALWAYS_SHOWN: &[&str] = &["sorite.status.trust"];

/// Items no colour theme may restyle (ADR 0065): what may run and what is
/// shared.
pub const PROTECTED: &[&str] = &["sorite.status.trust", "sorite.status.sharing"];

/// Layout option key (`WorkbenchLayout::options`, per workspace) holding
/// `shown` or `hidden` for an item the person changed.
pub fn option_key(id: &str) -> String {
    format!("status.{id}")
}

/// Whether the bar shows `id` with these layout options.
pub fn visible(id: &str, options: &BTreeMap<String, String>) -> bool {
    if ALWAYS_SHOWN.contains(&id) {
        return true;
    }
    match options.get(&option_key(id)).map(String::as_str) {
        Some("shown") => true,
        Some("hidden") => false,
        _ => !HIDDEN_BY_DEFAULT.contains(&id),
    }
}

/// Show or hide `id`: back to no option when that is the default, so
/// the layout keeps only what the person changed.
pub fn set_visible(id: &str, shown: bool, options: &mut BTreeMap<String, String>) {
    if ALWAYS_SHOWN.contains(&id) {
        return;
    }
    let key = option_key(id);
    if shown == !HIDDEN_BY_DEFAULT.contains(&id) {
        options.remove(&key);
    } else {
        options.insert(key, if shown { "shown" } else { "hidden" }.into());
    }
}

/// The items a person can show or hide, with their names, in the
/// registry's order: the built-in items the bar knows how to draw,
/// except the ones that are always shown.
pub fn choices(ide: &Ide) -> Vec<(String, String)> {
    let mut items: Vec<_> = ide.presentation().status_items().iter().collect();
    items.sort_by(|a, b| (a.side, a.priority, &a.id).cmp(&(b.side, b.priority, &b.id)));
    items
        .into_iter()
        .filter(|i| !ALWAYS_SHOWN.contains(&i.id.as_str()))
        .filter_map(|i| match &i.text {
            StatusText::BuiltIn => title(&i.id).map(|t| (i.id.clone(), t.to_owned())),
            // A contributed item: its id, which names its contributor.
            StatusText::Capability(_) | StatusText::Fixed => Some((i.id.clone(), i.id.clone())),
        })
        .collect()
}

/// The name of a built-in item in the bar's menu.
pub fn title(id: &str) -> Option<&'static str> {
    Some(match id {
        "sorite.status.trust" => "Workspace Trust",
        "sorite.status.sharing" => "AI Sharing",
        "sorite.status.profile" => "Profile",
        "sorite.status.vcs" => "Version Control Status",
        "sorite.status.run" => "Run Configuration",
        "sorite.status.caret" => "Cursor Position",
        "sorite.status.language" => "Language",
        "sorite.status.language_service" => "Language Server",
        "sorite.status.generated" => "Generated File",
        "sorite.status.indent" => "Indentation",
        "sorite.status.encoding" => "File Encoding",
        "sorite.status.eol" => "Line Endings",
        "sorite.status.activity" => "Background Activity",
        "sorite.status.indexing" => "Indexing",
        "sorite.status.power_save" => "Power Save Mode",
        "sorite.status.ai" => "AI Assistant",
        "sorite.status.tests" => "Continuous Testing",
        "sorite.status.schema" => "Schema",
        "sorite.status.sync" => "Remote Sync",
        ide_core::tables::STATUS => "CSV Column",
        _ => return None,
    })
}

/// [`entries`] without the items the layout hides.
pub fn shown_entries(
    ide: &Ide,
    active: Option<DocumentId>,
    options: &BTreeMap<String, String>,
    texts: &Texts,
) -> Vec<Entry> {
    let mut e = entries_with(ide, active, texts);
    e.retain(|e| visible(&e.id, options));
    e
}

/// Encoding and line endings of the active file (U17): the text of the
/// core's encoding and line ending items.
pub fn file_format(ide: &Ide, active: Option<DocumentId>) -> Vec<Entry> {
    let Some(doc) = active.and_then(|a| ide.document(a)) else {
        return Vec::new();
    };
    let encoding = doc.text.encoding();
    let mut enc = entry(
        "sorite.native.encoding",
        if encoding.bom {
            "UTF-8 with BOM"
        } else {
            "UTF-8"
        },
        "File encoding (kept when saved)",
    );
    enc.side = Side::Right;
    let ending = doc.text.line_ending();
    let mut eol = entry(
        "sorite.native.lineEndings",
        ending.label(),
        if doc.text.had_mixed_line_endings() {
            format!(
                "Line endings: the file had mixed endings; it is saved with {}",
                ending.label()
            )
        } else {
            format!("Line endings: {}", ending.label())
        },
    );
    eol.side = Side::Right;
    vec![enc, eol]
}

fn entry(id: &str, text: impl Into<String>, tooltip: impl Into<String>) -> Entry {
    Entry {
        id: id.into(),
        side: Side::Left,
        text: text.into(),
        tooltip: tooltip.into(),
        command: None,
        problem: false,
    }
}

/// The indexing item, or `None` when there is nothing to say.
fn indexing_entry(ide: &Ide, id: &str) -> Option<Entry> {
    let paused = ide.indexing_paused();
    let Some(status) = ide.indexing_status() else {
        return paused.then(|| entry(id, "Indexing paused", "Indexing is paused. Click to resume"));
    };
    let mut lines = Vec::new();
    let (text, problem) = if let Some(error) = &status.error {
        lines.push(format!("The index could not be saved: {error}"));
        ("Index not saved", true)
    } else if paused {
        ("Indexing paused", false)
    } else if status.busy() {
        // Typing only slows indexing; the label stays put so it does not
        // flicker with each key.
        let paused_by = matches!(
            status.reason,
            ide_core::indexing::Reason::PowerSave
                | ide_core::indexing::Reason::MemoryCritical
                | ide_core::indexing::Reason::DiskLow
        );
        if paused_by {
            ("Indexing paused", false)
        } else if ide.indexing_reported() {
            ("Indexing…", false)
        } else {
            // A short run (a small folder opening) is not announced; the
            // item appears with the progress notification, after 3 s.
            return None;
        }
    } else if status.incomplete() {
        ("Index incomplete", true)
    } else {
        return None;
    };
    lines.insert(0, format!("Indexing: {}", status.progress_text()));
    let limits = status.limit_lines();
    if !limits.is_empty() {
        lines.push(if status.incomplete() {
            "The index is incomplete:".to_owned()
        } else {
            "Notes:".to_owned()
        });
        lines.extend(limits.into_iter().map(|l| format!("  {l}")));
    }
    lines.push(if paused {
        "Click to resume".into()
    } else {
        "Click to pause".into()
    });
    let mut e = entry(id, text, lines.join("\n"));
    e.problem = problem;
    Some(e)
}

/// Which column of a CSV file the caret is in, and what the file is.
fn table_entry(ide: &Ide, doc: DocumentId, id: &str) -> Option<Entry> {
    use ide_core::tables::{COMMANDS, Step, called};
    let table = ide.table_summary(doc)?;
    let count = |n: usize, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    let records = count(table.records, "record");
    let most = if table.cut_off { "more than " } else { "" };
    let mut lines = vec![format!(
        "{most}{records}, {}, separator: {}",
        count(table.columns, "column"),
        called(table.separator)
    )];
    let text = match ide.table_caret(doc) {
        Some(place) => {
            lines.insert(0, format!("Record {}", place.record + 1));
            match &place.name {
                Some(name) => format!("Column {}: {name}", place.column + 1),
                None => format!("Column {} of {}", place.column + 1, place.columns),
            }
        }
        None => records,
    };
    let wrong = table.mistakes > 0;
    if wrong {
        lines.push(format!(
            "{}: click for the next one",
            count(table.mistakes, "mistake")
        ));
    }
    let mut e = entry(id, text, lines.join("\n"));
    e.problem = wrong;
    e.command = COMMANDS
        .iter()
        .find(|c| wrong && c.2 == Step::NextMistake)
        .map(|c| c.0.to_owned());
    Some(e)
}

/// Status-bar label and hover detail for execution trust.
pub fn trust_label(resolved: Option<Resolved>) -> (&'static str, String) {
    let Some(resolved) = resolved else {
        return ("Restricted", String::new());
    };
    let label = if resolved.is_granted() {
        "Trusted"
    } else {
        "Restricted"
    };
    let detail = match resolved.source {
        DecisionSource::Explicit => format!("{label}: set for this folder"),
        DecisionSource::Inherited(from) => {
            format!("{label}: inherited from {}", from.display())
        }
        DecisionSource::Default => "Restricted: folders are restricted until you trust them".into(),
        DecisionSource::Unavailable => {
            "Restricted: trust settings could not be read, so everything is restricted".into()
        }
    };
    (label, detail)
}

fn built_in(ide: &Ide, active: Option<DocumentId>, id: &str) -> Option<Entry> {
    let doc = active.and_then(|a| ide.document(a));
    match id {
        "sorite.status.trust" => {
            ide.workspace()?;
            let resolved = ide.workspace_permission(Permission::WorkspaceExecution);
            let trusted = resolved.as_ref().is_some_and(Resolved::is_granted);
            let (label, detail) = trust_label(resolved);
            let action = if trusted {
                "click to restrict this folder"
            } else {
                "click to trust this folder"
            };
            let mut e = entry(id, label, format!("{detail}. {action}"));
            e.command = Some(
                if trusted {
                    "workspace.restrict"
                } else {
                    "workspace.trust"
                }
                .into(),
            );
            Some(e)
        }
        "sorite.status.sharing" => {
            ide.workspace()?;
            let on = ide
                .workspace_permission(Permission::ExternalSharing)
                .is_some_and(|r| r.is_granted());
            let mut e = if on {
                entry(
                    id,
                    "Sharing on",
                    "Sharing this folder with external services is allowed: click to turn it off",
                )
            } else {
                entry(
                    id,
                    "Sharing off",
                    "Sharing this folder with external services is off: click to allow it",
                )
            };
            e.command = Some(
                if on {
                    "workspace.denySharing"
                } else {
                    "workspace.allowSharing"
                }
                .into(),
            );
            Some(e)
        }
        // The selected run configuration and its running sessions (cheap:
        // why it cannot run is worked out on change, by
        // `run_configs::status_item`).
        "sorite.status.run" => {
            let mut e = entry(
                id,
                ide.run_status()?,
                "Run configuration: click to choose another",
            );
            e.command = Some(ide_core::commands::ids::SELECT_CONFIGURATION.into());
            Some(e)
        }
        // Only when it is not the everyday one (U17: no constant text).
        "sorite.status.profile" => (ide.profile().id != DEFAULT_PROFILE).then(|| {
            entry(
                id,
                format!("Profile: {}", ide.profile().name),
                "Active profile",
            )
        }),
        "sorite.status.vcs" => {
            ide.workspace()?;
            let repos = ide.vcs_repositories();
            let path = doc
                .map(|d| d.path.clone())
                .or_else(|| ide.workspace().map(|w| w.root().to_path_buf()))?;
            let repo = owning_repository(&repos, &path)?;
            let (text, tooltip) = repository_summary(repo);
            let mut e = entry(id, text, tooltip);
            e.command = Some("vcs.refresh".into());
            e.problem = matches!(repo.status, RepoStatus::Failed(_));
            Some(e)
        }
        "sorite.status.caret" => {
            let (line, column) = ide.caret_display(active?)?;
            Some(entry(id, format!("Ln {line}, Col {column}"), "Go to Line")).map(|mut e| {
                e.command = Some(ide_core::commands::ids::GO_TO_LINE.into());
                e
            })
        }
        "sorite.status.language" => {
            doc?;
            let s = ide.language_status(active?);
            let syntax = match s.grammar {
                Some(g) => {
                    let version = ide.language_version(active?);
                    let mut text = format!("Syntax: Tree-sitter ({})", g.name());
                    if let Some(v) = &version {
                        text.push_str(&format!("\nVersion: {} ({})", v.text, v.from));
                    }
                    if let Some(note) = ide_core::languages::syntax_versions::of(g)
                        .and_then(|t| t.describe(version.as_ref()))
                    {
                        text.push('\n');
                        text.push_str(&note);
                    }
                    text
                }
                None if s.syntax_too_large => "Syntax: off (file over 1 MiB)".into(),
                None => "Syntax: none".into(),
            };
            Some(entry(id, s.language, syntax))
        }
        "sorite.status.language_service" => {
            doc?;
            let semantic = ide.language_status(active?).semantic;
            let (text, tooltip, problem) = match ide.document_readiness(active?) {
                Some(r) => {
                    readiness_badge(&semantic, &r.state).or_else(|| language_badge(&semantic))?
                }
                None => language_badge(&semantic)?,
            };
            let mut e = entry(id, text, tooltip);
            e.problem = problem;
            Some(e)
        }
        "sorite.status.generated" => {
            doc?;
            let g = ide.language_status(active?).generated?;
            Some(entry(
                id,
                format!("Generated by {}", g.tool),
                format!(
                    "Written by {}: change the project's manifest and run `{}` instead of editing it. Sorite never runs it for you.",
                    g.tool, g.regenerate
                ),
            ))
        }
        // The indentation and the EditorConfig that applies (Phase 3 035
        // made it its own item, clicked to change the indentation); the
        // older editing item has nothing else to show.
        "sorite.status.indent" => {
            doc?;
            let mut e = editing_badge(ide, active?);
            e.id = id.into();
            Some(e)
        }
        "sorite.status.editing" => None,
        "sorite.status.encoding" | "sorite.status.eol" => {
            let [enc, eol] = <[Entry; 2]>::try_from(file_format(ide, active)).ok()?;
            let mut e = if id == "sorite.status.encoding" {
                enc
            } else {
                eol
            };
            e.id = id.into();
            Some(e)
        }
        // The shell's notification centre draws the running operations
        // under this id (`notifications::status_entry`).
        "sorite.status.activity" => None,
        // Continuous testing (Phase 3 027): only while it is running,
        // waiting, blocked or paused; clicking pauses or resumes it.
        "sorite.status.tests" => {
            use ide_core::test_explorer::ContinuousState as S;
            let status = ide.continuous_tests();
            let text = match &status.state {
                S::Off | S::Idle => return None,
                S::Paused => "Tests: paused",
                S::Waiting { .. } => "Tests: waiting",
                S::Running { .. } => "Tests: running",
                S::Blocked(_) => "Tests: blocked",
            };
            let tooltip = super::tests_view::continuous_text(&status).unwrap_or_default();
            let mut e = entry(id, text, format!("{tooltip}. Click to pause or resume"));
            e.problem = matches!(status.state, S::Blocked(_));
            Some(e)
        }
        // Indexing (P4-004): nothing while idle and complete; "Indexing"
        // while files wait, "Index incomplete" when a limit was hit.
        // Clicking pauses or resumes.
        "sorite.status.indexing" => indexing_entry(ide, id),
        // Power Save Mode (P4-004): shown only while on; clicking ends it.
        "sorite.status.power_save" => ide.power_save().then(|| {
            entry(
                id,
                "Power Save",
                "Power Save Mode is on: background indexing is paused. Click to turn it off",
            )
        }),
        "sorite.status.ai" => ide
            .ai_enabled()
            .then(|| entry(id, "AI", "AI assistant: click to open the chat")),
        "sorite.status.schema" => {
            doc?;
            let s = ide.schema_status(active?)?;
            let mut e = if s.downloading {
                entry(
                    id,
                    "Schema: downloading…",
                    s.downloadable.clone().unwrap_or(s.name.clone()),
                )
            } else if let Some(problem) = &s.problem {
                let download = s.downloadable.is_some() && problem == "not downloaded";
                if download {
                    let mut e = entry(
                        id,
                        "Schema: download",
                        format!(
                            "Download {} ({})",
                            s.downloadable.as_deref().unwrap_or_default(),
                            s.provenance
                        ),
                    );
                    e.command = Some("schema.download".into());
                    e
                } else {
                    let mut e = entry(id, "Schema: unavailable", format!("{}: {problem}", s.name));
                    e.problem = true;
                    e
                }
            } else {
                entry(
                    id,
                    format!("Schema: {}", s.name),
                    format!("{}, {}", s.name, s.provenance),
                )
            };
            e.id = id.into();
            Some(e)
        }
        // Saved state is on the editor tab and the core revision is a
        // diagnostic: the unified status bar leaves both out (U17).
        "sorite.status.saved" | "sorite.status.revision" => None,
        // The WebView shows its replica's sync state here. The native
        // workbench edits the core's document directly, so it shows the
        // connection of the folder's target instead (nothing when local).
        ide_core::tables::STATUS => table_entry(ide, active?, id),
        "sorite.status.sync" => {
            let path = doc
                .map(|d| d.path.clone())
                .or_else(|| ide.workspace().map(|w| w.root().to_path_buf()))?;
            let target = ide.target_of(&path);
            let ExecutionTarget::Named { id: name } = &target else {
                return None;
            };
            let state = ide.target_status(&target)?.state;
            let mut e = match state {
                TargetState::Connected => entry(
                    id,
                    format!("Connected: {name}"),
                    format!("The folder is served by {name}"),
                ),
                TargetState::Resynchronising => entry(
                    id,
                    format!("Reconnecting: {name}…"),
                    format!("{name} reconnected; views are reading again"),
                ),
                TargetState::Disconnected => entry(
                    id,
                    format!("Disconnected: {name}"),
                    format!(
                        "{name} is not reachable: open, save and file operations wait or fail; editing continues"
                    ),
                ),
            };
            e.problem = state == TargetState::Disconnected;
            Some(e)
        }
        _ => None,
    }
}

/// The deepest repository holding `path` (`owningRepository`).
pub fn owning_repository<'a>(
    repos: &'a [VcsRepositoryView],
    path: &Path,
) -> Option<&'a VcsRepositoryView> {
    // A repository without a working tree (a bare one) owns no files.
    repos
        .iter()
        .filter(|r| r.working_tree && path.starts_with(&r.root))
        .max_by_key(|r| r.root.components().count())
}

/// Text and hover of a repository (`repositorySummary`; the provider name
/// stands in for its branch glyph, which the shell's font may lack).
pub fn repository_summary(repo: &VcsRepositoryView) -> (String, String) {
    let name = repo
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let revision = repo.revision.clone().unwrap_or_else(|| name.clone());
    let kinds: Vec<&str> = repo.labels.iter().map(|l| l.label.as_str()).collect();
    let kinds = if kinds.is_empty() {
        String::new()
    } else {
        format!(" ({})", kinds.join(", "))
    };
    let place = format!("{} repository {name}{kinds}", repo.provider_label);
    match &repo.status {
        RepoStatus::Loading => (
            format!("{} {revision} …", repo.provider_label),
            format!("{place}: reading status"),
        ),
        RepoStatus::Ready(report) => {
            let details: Vec<&str> = report.details.iter().map(|d| d.label.as_str()).collect();
            let changes = format!(
                "{}{} changed",
                repo.changes,
                if report.truncated { "+" } else { "" }
            );
            let shown = if repo.changes > 0 {
                format!(" · {changes}")
            } else {
                String::new()
            };
            let refreshing = if repo.refreshing { " …" } else { "" };
            let details = if details.is_empty() {
                String::new()
            } else {
                format!("; {}", details.join(", "))
            };
            (
                format!("{} {revision}{shown}{refreshing}", repo.provider_label),
                format!("{place}: {changes}{details}. Click to refresh."),
            )
        }
        RepoStatus::Failed(message) => (
            format!("{} {revision} (failed)", repo.provider_label),
            format!("{place}: {message}. Click to try again."),
        ),
        RepoStatus::Unavailable(reason) => (
            format!("{} {revision}", repo.provider_label),
            format!("{place}: {reason}"),
        ),
    }
}

/// Text, hover and problem flag of a document's language server
/// (`languageBadge`); `None` when the language has none.
pub fn language_badge(status: &SemanticStatus) -> Option<(String, String, bool)> {
    Some(match status {
        SemanticStatus::NoServer | SemanticStatus::OutsideWorkspace => return None,
        SemanticStatus::DisabledByProfile { server } => (
            format!("{server}: off"),
            format!("The profile turns {server} off"),
            false,
        ),
        SemanticStatus::LargeDocument { server } => (
            format!("{server}: off (large file)"),
            format!(
                "Large file: {server} is not given files over {} MiB or {} lines",
                ide_core::text::LARGE_DOCUMENT_BYTES / (1024 * 1024),
                ide_core::text::LARGE_DOCUMENT_LINES
            ),
            false,
        ),
        SemanticStatus::RestrictedWorkspace { server } => (
            format!("{server}: restricted"),
            format!("Trust this folder to start {server} (it may run code from the folder)"),
            false,
        ),
        SemanticStatus::Service {
            server,
            state: ServiceState::Starting,
            slow_start: true,
            ..
        } => (
            format!("{server}: still starting"),
            format!(
                "Language server {server} takes longer than usual to start. It is at work, so Sorite waits for it, up to five minutes in all. You can go on editing."
            ),
            false,
        ),
        SemanticStatus::Service { server, state, .. } => match state {
            ServiceState::Starting | ServiceState::Running | ServiceState::Stopping => (
                format!("{server}: {}", state.label()),
                format!("Language server {server} is {}", state.label()),
                false,
            ),
            ServiceState::Stopped => (
                format!("{server}: idle"),
                format!("{server} is not running; it starts when a file needs it"),
                false,
            ),
            ServiceState::Crashed { message } => (
                format!("{server}: crashed"),
                format!("{message} (restarts while files need it)"),
                true,
            ),
            ServiceState::Failed { message } => {
                (format!("{server}: failed"), message.clone(), true)
            }
        },
    })
}

/// The badge of a running server that is still loading or indexing its
/// project, or whose readiness cannot be established (contract 3.29):
/// rename and other project-wide refactorings are refused meanwhile, so the
/// badge says why. `None` when it is ready or not running.
pub fn readiness_badge(
    status: &SemanticStatus,
    readiness: &ide_core::languages::lsp::Readiness,
) -> Option<(String, String, bool)> {
    use ide_core::languages::lsp::Readiness;
    let SemanticStatus::Service {
        server,
        state: ServiceState::Running,
        ..
    } = status
    else {
        return None;
    };
    match readiness {
        Readiness::Ready => None,
        Readiness::Loading(doing) => Some((
            format!("{server}: indexing"),
            format!(
                "{doing}. Rename, move and other project-wide refactorings wait until it has finished, so they cannot miss uses it has not read."
            ),
            false,
        )),
        Readiness::Unverified(why) => Some((
            format!("{server}: running"),
            format!("{why}: rename, move and other project-wide refactorings are off for it."),
            false,
        )),
    }
}

/// Indentation, with what EditorConfig applies on save (`editingBadge`).
fn editing_badge(ide: &Ide, id: DocumentId) -> Entry {
    let config = ide.editorconfig_of(id);
    let unit = ide.indent_unit_of(id);
    let tab_size = ide.formatting_of(id).map(|f| f.tab_size).unwrap_or(4);
    let tab_size = config.tab_width.unwrap_or(tab_size);
    let text = match unit {
        ide_core::text::IndentUnit::Tab => format!("Tabs: {tab_size}"),
        ide_core::text::IndentUnit::Spaces(n) => format!("Spaces: {n}"),
    };
    let mut lines = Vec::new();
    if config.files.is_empty() {
        lines.push("From settings (no .editorconfig applies)".to_owned());
    } else {
        let files: Vec<String> = config
            .files
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        lines.push(format!("EditorConfig: {}", files.join(", ")));
        let mut on_save = Vec::new();
        if config.trim_trailing_whitespace == Some(true) {
            on_save.push("trim trailing whitespace".to_owned());
        }
        if config.insert_final_newline == Some(true) {
            on_save.push("insert a final newline".to_owned());
        }
        if let Some(eol) = config.end_of_line {
            on_save.push(format!(
                "write {} line endings",
                match eol {
                    ide_core::editorconfig::EndOfLine::Lf => "LF",
                    ide_core::editorconfig::EndOfLine::Crlf => "CRLF",
                }
            ));
        }
        if !on_save.is_empty() {
            lines.push(format!("On save: {}", on_save.join(", ")));
        }
    }
    for u in &config.unsupported {
        lines.push(format!("Not applied: {u}"));
    }
    let mut e = entry("sorite.status.editing", text, lines.join("\n"));
    e.problem = !config.unsupported.is_empty();
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(provider: &str, root: &str) -> VcsRepositoryView {
        VcsRepositoryView {
            provider: provider.into(),
            provider_label: if provider == "git" {
                "Git"
            } else {
                "Synthetic"
            }
            .into(),
            root: std::path::PathBuf::from(root),
            labels: Vec::new(),
            revision: Some("main".into()),
            head: None,
            read_only: false,
            initialised: true,
            working_tree: true,
            capabilities: vec!["status", "ignore"],
            provider_capabilities: Vec::new(),
            status: RepoStatus::Ready(ide_vcs::StatusReport::default()),
            changes: 2,
            refreshing: false,
        }
    }

    /// `vcs.test.ts`: the deepest repository across providers.
    #[test]
    fn finds_the_deepest_repository_across_providers() {
        let outer = repo("git", "/w");
        let depot = repo("synthetic", "/w/depot");
        let bare = VcsRepositoryView {
            working_tree: false,
            ..repo("git", "/w/depot/archive.git")
        };
        let repos = [outer, depot, bare];
        let owner = |p: &str| owning_repository(&repos, Path::new(p)).map(|r| r.root.clone());
        assert_eq!(owner("/w/src/a.rs").unwrap(), Path::new("/w"));
        assert_eq!(owner("/w/depot/asset.bin").unwrap(), Path::new("/w/depot"));
        assert_eq!(owner("/w/depot").unwrap(), Path::new("/w/depot"));
        assert_eq!(owner("/w/depotx/a").unwrap(), Path::new("/w"));
        // A repository without a working tree owns no files.
        assert_eq!(
            owner("/w/depot/archive.git/HEAD").unwrap(),
            Path::new("/w/depot")
        );
        assert!(owner("/elsewhere").is_none());
    }

    /// `vcs.test.ts`: the status bar's summary (the provider's name stands
    /// in for the branch glyph).
    #[test]
    fn summarises_status_for_the_status_bar() {
        assert_eq!(
            repository_summary(&repo("git", "/w")).0,
            "Git main · 2 changed"
        );
        let failed = VcsRepositoryView {
            status: RepoStatus::Failed("Git was not found on PATH".into()),
            ..repo("git", "/w")
        };
        assert!(repository_summary(&failed).1.contains("Git was not found"));
        let loading = VcsRepositoryView {
            status: RepoStatus::Loading,
            ..repo("git", "/w")
        };
        assert_eq!(repository_summary(&loading).0, "Git main …");
        let refreshing = VcsRepositoryView {
            refreshing: true,
            ..repo("git", "/w")
        };
        assert_eq!(repository_summary(&refreshing).0, "Git main · 2 changed …");
    }
    use ide_core::IdeOptions;
    use ide_core::config::ConfigPaths;

    fn ide(name: &str) -> (Ide, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nf-status-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ws")).unwrap();
        let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
        (ide, dir)
    }

    fn ids(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn the_git_item_is_off_by_default_and_trust_is_always_on() {
        let mut options = BTreeMap::new();
        assert!(!visible("sorite.status.vcs", &options));
        assert!(visible("sorite.status.caret", &options));
        set_visible("sorite.status.vcs", true, &mut options);
        assert!(visible("sorite.status.vcs", &options));
        set_visible("sorite.status.caret", false, &mut options);
        assert!(!visible("sorite.status.caret", &options));
        // Back to the defaults leaves no option behind.
        set_visible("sorite.status.vcs", false, &mut options);
        set_visible("sorite.status.caret", true, &mut options);
        assert!(options.is_empty(), "{options:?}");
        // Trust cannot be hidden, by the menu or by a hand-edited layout.
        set_visible("sorite.status.trust", false, &mut options);
        assert!(options.is_empty());
        options.insert(option_key("sorite.status.trust"), "hidden".into());
        assert!(visible("sorite.status.trust", &options));
        let (ide, dir) = ide("choices");
        let ids: Vec<_> = choices(&ide).into_iter().map(|(id, _)| id).collect();
        assert!(ids.contains(&"sorite.status.vcs".to_string()));
        assert!(!ids.contains(&"sorite.status.trust".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn items_follow_the_registry_order_and_the_open_editor() {
        let (mut ide, dir) = ide("order");
        assert!(entries(&ide, None).is_empty(), "nothing to report");
        ide.open_workspace(&dir.join("ws")).unwrap();
        let doc = ide.new_untitled();
        let e = entries(&ide, Some(doc));
        assert_eq!(
            ids(&e),
            [
                "sorite.status.trust",
                "sorite.status.sharing",
                "sorite.status.caret",
                "sorite.status.indent",
                "sorite.status.encoding",
                "sorite.status.eol",
                "sorite.status.language",
            ]
        );
        assert_eq!(e[4].text, "UTF-8");
        assert_eq!(e[5].text, "LF");
        assert_eq!(
            e[5].command.as_deref(),
            Some(ide_core::commands::ids::CHANGE_LINE_ENDINGS)
        );
        let trust = &e[0];
        assert_eq!(trust.text, "Restricted");
        assert_eq!(trust.command.as_deref(), Some("workspace.trust"));
        assert_eq!(e[2].text, "Ln 1, Col 1");
        assert!(e.iter().all(|e| !e.text.is_empty()));
        assert!(
            e.iter().take(2).all(|e| e.side == Side::Left)
                && e.iter().skip(2).all(|e| e.side == Side::Right)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tests_item_shows_only_while_continuous_testing_needs_attention() {
        use ide_core::settings_catalogue::SettingScope;
        let (mut ide, dir) = ide("continuous");
        ide.open_workspace(&dir.join("ws")).unwrap();
        let tests = |ide: &Ide| {
            entries(ide, None)
                .into_iter()
                .find(|e| e.id == "sorite.status.tests")
        };
        assert!(tests(&ide).is_none(), "off");
        ide.set_setting(
            "tests.continuous",
            &SettingScope::Application,
            serde_json::Value::Bool(true),
        )
        .unwrap();
        assert!(tests(&ide).is_none(), "on and idle: nothing to say");
        ide.execute_command(ide_core::commands::ids::TEST_PAUSE_CONTINUOUS, None)
            .unwrap();
        let e = tests(&ide).expect("paused is shown");
        assert_eq!(e.text, "Tests: paused");
        assert_eq!(
            e.command.as_deref(),
            Some(ide_core::commands::ids::TEST_PAUSE_CONTINUOUS)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trust_label_distinguishes_inherited_and_explicit() {
        use ide_core::trust::Decision;
        let inherited = Resolved {
            decision: Decision::Granted,
            source: DecisionSource::Inherited("/work".into()),
        };
        let (label, detail) = trust_label(Some(inherited));
        assert_eq!(label, "Trusted");
        assert!(detail.contains("inherited from /work"), "{detail}");
        let explicit = Resolved {
            decision: Decision::Denied,
            source: DecisionSource::Explicit,
        };
        assert_eq!(
            trust_label(Some(explicit)),
            ("Restricted", "Restricted: set for this folder".to_owned())
        );
        assert_eq!(trust_label(None).0, "Restricted");
    }

    #[test]
    fn language_badges_match_the_webview() {
        assert_eq!(language_badge(&SemanticStatus::NoServer), None);
        let crashed = SemanticStatus::Service {
            server: "rust-analyzer".into(),
            state: ServiceState::Crashed {
                message: "exit 1".into(),
            },
            capabilities: Default::default(),
            slow_start: false,
        };
        assert_eq!(
            language_badge(&crashed),
            Some((
                "rust-analyzer: crashed".into(),
                "exit 1 (restarts while files need it)".into(),
                true
            ))
        );
        let idle = SemanticStatus::Service {
            server: "pyright".into(),
            state: ServiceState::Stopped,
            capabilities: Default::default(),
            slow_start: false,
        };
        assert_eq!(language_badge(&idle).unwrap().0, "pyright: idle");
        let running = SemanticStatus::Service {
            server: "rust-analyzer".into(),
            state: ServiceState::Running,
            capabilities: Default::default(),
            slow_start: false,
        };
        use ide_core::languages::lsp::Readiness;
        let loading = Readiness::Loading("rust-analyzer is loading the project (Indexing)".into());
        let (text, tip, _) = readiness_badge(&running, &loading).unwrap();
        assert_eq!(text, "rust-analyzer: indexing");
        assert!(tip.contains("Indexing") && tip.contains("Rename"), "{tip}");
        assert_eq!(readiness_badge(&running, &Readiness::Ready), None);
        assert_eq!(readiness_badge(&idle, &loading), None);
    }
}
