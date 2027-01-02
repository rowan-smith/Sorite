//! The native Extensions tool window's state (EM-005), over the core's
//! extension view model (EM-004). The core filters, sorts and tracks
//! lifecycle; this module keeps only what the window must remember (the
//! query text, the selection, the first visible row, the page shown) and
//! turns clicks into query text, core calls and the native consent prompt.
//! It is not a second extension manager.

use ide_core::Ide;
use ide_core::extension_diagnostics::ExtensionDiagnostics;
use ide_core::extension_scopes::{EnablementScope, ExtensionEnablement};
use ide_core::extensions::Status;
use ide_core::extensions::query::{ExtensionQuery, SortKey, StatusFilter, TrustFilter};
use ide_core::extensions::settings::{
    ExtensionSettingsView, SettingData, SettingError, SettingLayer, SettingView,
};
use ide_core::extensions::view::{ExtensionDetails, ExtensionRow, ExtensionsView, ListState};
use ide_core::extensions::{EventKind, ExtensionEvent, Trust, categories};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use super::extension_packages::{self, PackagePrompt};
use super::extension_profiles::{self, ProfilesPage};
use super::frames::{Crumb, FrameStack};

/// The tool window's root title (the first crumb).
pub const TITLE: &str = "Extensions";

/// A page shown over the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    /// One extension's settings.
    Settings { id: String },
    /// The extension profiles and what suits the workspace (P4-035).
    Profiles,
}

/// What a chip filters by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChipKind {
    Trust(TrustFilter),
    Status(StatusFilter),
    Category(&'static str),
}

/// One filter chip: its label, how many installed extensions it would
/// list, and whether the query holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub kind: ChipKind,
    pub label: String,
    pub count: usize,
    pub on: bool,
}

/// The badge a row shows for its trust (verified is never shown: signing
/// does not exist yet).
pub fn trust_label(trust: Trust) -> &'static str {
    match trust {
        Trust::Bundled => "Bundled",
        Trust::Official => "Official",
        Trust::ThirdParty => "Third party",
    }
}

/// A category id as a label (`version-control` reads "Version control",
/// `ai` reads "AI").
pub fn category_label(id: &str) -> String {
    match id {
        "ai" => "AI".into(),
        "api" => "API".into(),
        _ => {
            let text = id.replace('-', " ");
            let mut chars = text.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        }
    }
}

/// A sort key as the sort menu names it.
pub fn sort_label(key: SortKey) -> &'static str {
    match key {
        SortKey::Name => "Name",
        SortKey::Author => "Author",
        SortKey::Publisher => "Publisher",
        SortKey::Category => "Category",
        SortKey::Status => "Status",
        SortKey::Version => "Version",
        SortKey::Memory => "Memory use",
        SortKey::Cpu => "CPU use",
        SortKey::Activation => "Activation time",
    }
}

/// A row's second line: version, status and categories.
pub fn row_detail(row: &ExtensionRow) -> String {
    let mut parts = Vec::new();
    if !row.version.is_empty() {
        parts.push(row.version.clone());
    }
    parts.push(row.status.status.label().to_owned());
    let categories: Vec<String> = row.categories.iter().map(|c| category_label(c)).collect();
    if !categories.is_empty() {
        parts.push(categories.join(", "));
    }
    parts.join(" \u{00b7} ")
}

/// A settings layer as the scope selector names it.
pub fn layer_label(layer: &SettingLayer) -> String {
    match layer {
        SettingLayer::Default => "Default".into(),
        SettingLayer::User => "User".into(),
        SettingLayer::Language(l) => format!("User, {l} files"),
        SettingLayer::Workspace => "Workspace".into(),
        SettingLayer::WorkspaceLanguage(l) => format!("Workspace, {l} files"),
    }
}

/// The native consent prompt (the same content the WebView host's native
/// prompt shows): what enabling an extension asks the user to approve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentPrompt {
    pub extension: String,
    pub title: String,
    pub intro: String,
    /// `(permission, what it allows, the reason the extension gives)`.
    pub permissions: Vec<(String, String, String)>,
    /// The programs its adapters would start, as resolved now.
    pub programs: Vec<String>,
    /// What the prompt showed; granting re-checks it.
    pub key: String,
    /// The extension works without what this allows.
    pub optional: bool,
}

/// Permissions and programs a prompt lists, at most.
const MAX_PROMPT_PERMISSIONS: usize = 32;
const MAX_PROMPT_PROGRAMS: usize = 8;

/// The prompt for what enabling `id` asks, if anything.
pub fn consent_prompt(ide: &Ide, id: &str) -> Option<ConsentPrompt> {
    Some(prompt_for(ide, ide.extension_consent(id)?, false))
}

fn prompt_for(
    ide: &Ide,
    request: ide_core::extensions::ConsentRequest,
    optional: bool,
) -> ConsentPrompt {
    ConsentPrompt {
        extension: request.extension.clone(),
        title: format!("Allow {}?", request.name),
        intro: format!(
            "{} ({}) asks for these permissions in this workspace.{}",
            request.name,
            request.extension,
            if ide
                .extensions()
                .get(&request.extension)
                .and_then(|r| r.manifest.as_ref())
                .is_some_and(|m| m.code.is_some())
            {
                " It has code of its own, which Sorite did not check."
            } else {
                ""
            }
        ),
        permissions: request
            .permissions
            .iter()
            .take(MAX_PROMPT_PERMISSIONS)
            .map(|p| {
                (
                    p.permission.to_string(),
                    p.permission.summary(),
                    p.reason.clone(),
                )
            })
            .collect(),
        programs: ide
            .extension_adapters(&request.extension)
            .iter()
            .take(MAX_PROMPT_PROGRAMS)
            .map(|a| a.text())
            .collect(),
        key: ide.extension_grant_key(&request),
        optional,
    }
}

/// The programs a built-in extension can use and does without until the
/// person allows them in this workspace (DS-014).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionalPrograms {
    pub allowed: bool,
    /// One of them is installed, so there is something to allow.
    pub found: bool,
    /// What each would start, or why it cannot.
    pub lines: Vec<String>,
}

fn optional_programs(ide: &Ide, id: &str) -> Option<OptionalPrograms> {
    let extensions = ide.extensions();
    let record = extensions.get(id)?;
    let programs = ide.extension_adapters(id);
    if !record.is_built_in() || !record.is_enabled() || programs.is_empty() {
        return None;
    }
    Some(OptionalPrograms {
        allowed: extensions.program_request(id).is_none(),
        found: programs.iter().any(|p| p.program.is_ok()),
        lines: programs
            .iter()
            .take(MAX_PROMPT_PROGRAMS)
            .map(|p| p.text())
            .collect(),
    })
}

/// Grant what `prompt` showed, after the user approved it. Refused when
/// the extension or a program it starts changed since the prompt was
/// built: the user is asked again.
pub fn grant(ide: &mut Ide, prompt: &ConsentPrompt) -> Result<(), String> {
    let now = ide
        .extension_consent(&prompt.extension)
        .or_else(|| ide.extension_program_consent(&prompt.extension))
        .map(|request| ide.extension_grant_key(&request));
    if now.as_deref() != Some(prompt.key.as_str()) {
        return Err("what the prompt showed has changed; open it again to review it".into());
    }
    ide.grant_extension(&prompt.extension, true)
}

/// Turn `id` on or off. Turning it on returns the consent prompt when it
/// asks for permissions not granted in this workspace (it stays waiting
/// until the prompt is approved).
pub fn set_enabled(ide: &mut Ide, id: &str, on: bool) -> Result<Option<ConsentPrompt>, String> {
    ide.set_extension_enabled(id, on)?;
    Ok(if on { consent_prompt(ide, id) } else { None })
}

/// What disabling asks before it runs (EM-008): the dependents that go
/// too, the work that stops, the unsaved documents that stay open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisablePrompt {
    pub title: String,
    /// Dependents by display name.
    pub dependents: Vec<String>,
    /// "Run: cargo build" and so on.
    pub operations: Vec<String>,
    /// File names.
    pub unsaved: Vec<String>,
    pub plan: ide_core::extension_disable::DisablePlan,
    /// The preference change that asked for it (EM-012); `None`: the
    /// Disable button.
    pub preference: Option<(EnablementScope, Option<bool>)>,
}

impl DisablePrompt {
    fn of(ide: &Ide, plan: ide_core::extension_disable::DisablePlan) -> Self {
        let name = |id: &str| {
            ide.extensions()
                .get(id)
                .and_then(|r| r.manifest.as_ref())
                .map_or_else(|| id.to_owned(), |m| m.name.clone())
        };
        let kind = |label: &str| {
            let mut chars = label.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        };
        Self {
            title: format!("Disable {}?", name(&plan.extension)),
            dependents: plan.dependents.iter().map(|d| name(d)).collect(),
            operations: plan
                .operations
                .iter()
                .map(|o| format!("{}: {}", kind(o.kind.label()), o.title))
                .collect(),
            unsaved: plan
                .unsaved
                .iter()
                .map(|p| {
                    p.file_name().map_or_else(
                        || p.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    )
                })
                .collect(),
            plan,
            preference: None,
        }
    }
}

/// The three choices a scope offers (EM-012).
pub const PREFERENCE_CHOICES: [Option<bool>; 3] = [None, Some(true), Some(false)];

/// How a preference reads in the view: `default` names what applies
/// without one.
pub fn preference_label(value: Option<bool>, default: &str) -> String {
    match value {
        None => format!("Not set ({default})"),
        Some(true) => "Enabled".into(),
        Some(false) => "Disabled".into(),
    }
}

/// One line for what decided the extension's state (EM-012): the layer,
/// and any restriction that keeps it from running.
pub fn enablement_summary(e: &ExtensionEnablement) -> String {
    let state = if e.wanted { "Enabled" } else { "Disabled" };
    let mut line = format!("{state} by {}", e.decided_by.label());
    if let Some(restriction) = &e.restriction {
        line.push_str(&format!("; not running: {restriction}"));
    }
    line
}

/// What reset all asks before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetAll {
    pub extension: String,
    pub name: String,
}

/// One extension's settings page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsPage {
    pub search: String,
    /// The layer new values are written to (`None`: each field's most
    /// specific writable layer).
    pub scope: Option<SettingLayer>,
    /// Refused writes, by setting id, until the field is written again.
    pub messages: BTreeMap<String, String>,
    /// Text being typed into a field before it is committed.
    pub drafts: BTreeMap<String, String>,
    pub view: Option<ExtensionSettingsView>,
    /// The fixed sample's decorations (language, text, count), when the
    /// extension has a previewable provider.
    pub preview: Option<Preview>,
    /// Reset all waits for confirmation.
    pub confirm: Option<ResetAll>,
}

/// A decoration provider's preview of its settings sample.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub language: &'static str,
    pub text: &'static str,
    pub decorations: Vec<ide_core::contracts::decorations::ComputedDecoration>,
}

impl Eq for Preview {}

/// The Extensions tool window.
#[derive(Debug, Clone)]
pub struct Pane {
    /// Query text, selection and first visible row: kept while a deeper
    /// page is shown, so returning restores the list.
    pub list: ListState,
    pub frames: FrameStack<Page>,
    pub settings: SettingsPage,
    pub view: Option<ExtensionsView>,
    pub details: Option<ExtensionDetails>,
    /// The selection's enablement layers (EM-012).
    pub enablement: Option<ExtensionEnablement>,
    /// What the selection did and runs now (EM-014).
    pub diagnostics: Option<ExtensionDiagnostics>,
    /// What of the selection's themes and icon packs is not used, and why.
    pub appearance_notes: Vec<String>,
    /// Programs the selection can use when the person allows them.
    pub programs: Option<OptionalPrograms>,
    /// Authors and publishers over every installed extension, for the
    /// pickers.
    pub authors: Vec<String>,
    pub publishers: Vec<String>,
    /// A consent prompt to show.
    pub consent: Option<ConsentPrompt>,
    /// A disable plan waiting for the person's answer (EM-008).
    pub disable: Option<DisablePrompt>,
    /// The extension a remove prompt asks about, and what it says (P4-035).
    pub remove: Option<(String, PackagePrompt)>,
    /// The Profiles page, read while it is shown.
    pub profiles: ProfilesPage,
    /// What suits the workspace and is not on, over the list.
    pub banner: Option<String>,
    /// The last refusal, to show at the top of the pane.
    pub error: Option<String>,
    /// The list was shown again: scroll its anchor row to the top once.
    pub scroll_to_anchor: bool,
    stale: bool,
    /// Only the diagnostics changed (a run, a session or a version control
    /// operation started or ended).
    diagnostics_stale: bool,
    /// The core samples processes for this window (EM-015).
    sampling: bool,
}

impl Default for Pane {
    fn default() -> Self {
        Self {
            list: ListState::default(),
            frames: FrameStack::new(TITLE),
            settings: SettingsPage::default(),
            view: None,
            details: None,
            enablement: None,
            diagnostics: None,
            appearance_notes: Vec::new(),
            programs: None,
            authors: Vec::new(),
            publishers: Vec::new(),
            consent: None,
            disable: None,
            remove: None,
            profiles: ProfilesPage::default(),
            banner: None,
            error: None,
            scroll_to_anchor: false,
            stale: true,
            diagnostics_stale: false,
            sampling: false,
        }
    }
}

impl Pane {
    /// Read everything again on the next [`Pane::refresh`].
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Read the selection's diagnostics again on the next
    /// [`Pane::refresh`]: a hidden window reads nothing.
    pub fn diagnostics_stale(&mut self) {
        self.diagnostics_stale = true;
    }

    /// Once per frame: have the core sample processes only while the
    /// window shows something it measures, which is a selection with
    /// processes or a list sorted by memory or CPU.
    pub fn follow_resources(&mut self, ide: &mut Ide, shown: bool) {
        let wanted = shown
            && self.frames.current().is_none()
            && (self.sort().is_measured()
                || self
                    .diagnostics
                    .as_ref()
                    .is_some_and(|d| d.processes_running > 0));
        if wanted != self.sampling {
            self.sampling = wanted;
            ide.set_extension_resources_visible(wanted);
            self.diagnostics_stale = true;
        }
    }

    /// The core took a sample: read what depends on it.
    pub fn sampled(&mut self) {
        if self.sampling {
            self.diagnostics_stale = true;
            self.stale |= self.sort().is_measured();
        }
    }

    fn read_diagnostics(&mut self, ide: &Ide) {
        self.diagnostics_stale = false;
        self.diagnostics = self
            .list
            .selected
            .as_deref()
            .and_then(|id| ide.extension_diagnostics(id));
        self.appearance_notes = self
            .list
            .selected
            .as_deref()
            .map(|id| appearance_notes(ide, id))
            .unwrap_or_default();
    }

    /// Rebuild what changed (cheap when nothing did): the list for the
    /// query, the selection's details, and the settings page shown.
    pub fn refresh(&mut self, ide: &Ide) {
        if !self.stale {
            if self.diagnostics_stale {
                self.read_diagnostics(ide);
            }
            return;
        }
        self.stale = false;
        let view = ide.extensions_view(&self.list.query);
        let all = ide.extensions_view("");
        let mut authors: Vec<String> = all.rows.iter().flat_map(|r| r.authors.clone()).collect();
        authors.sort_by_key(|a| a.to_lowercase());
        authors.dedup();
        let mut publishers: Vec<String> = all
            .rows
            .iter()
            .map(|r| r.publisher.clone())
            .filter(|p| !p.is_empty())
            .collect();
        publishers.sort_by_key(|p| p.to_lowercase());
        publishers.dedup();
        self.authors = authors;
        self.publishers = publishers;
        // A selection the query filters out moves to the first row listed
        // (the details always describe a row the list shows); nothing is
        // selected when nothing is listed.
        let listed = |id: &String| view.rows.iter().any(|r| &r.id == id);
        if !self.list.selected.as_ref().is_some_and(listed) {
            self.list.selected = view.rows.first().map(|r| r.id.clone());
        }
        self.details = self
            .list
            .selected
            .as_deref()
            .and_then(|id| ide.extension_details(id));
        self.programs = self
            .list
            .selected
            .as_deref()
            .and_then(|id| optional_programs(ide, id));
        self.enablement = self
            .list
            .selected
            .as_deref()
            .and_then(|id| ide.extension_enablement(id));
        self.read_diagnostics(ide);
        self.view = Some(view);
        self.banner = extension_profiles::banner(ide);
        if self.shows_profiles() {
            self.profiles.refresh(ide);
        }
        if let Some(Page::Settings { id }) = self.frames.current().cloned() {
            self.read_settings(ide, &id);
            if self.settings.view.is_none() {
                // The extension was removed: back to the list.
                self.frames.back_to(0);
            }
        }
    }

    fn read_settings(&mut self, ide: &Ide, id: &str) {
        self.settings.view = ide.extension_settings_view(id, None, &self.settings.search);
        self.settings.preview = ide
            .decoration_preview(id)
            .map(|(language, text, decorations)| Preview {
                language,
                text,
                decorations,
            });
    }

    /// The rows shown (empty before the first refresh).
    pub fn rows(&self) -> &[ExtensionRow] {
        self.view.as_ref().map_or(&[], |v| &v.rows)
    }

    /// Replace the query text (typed into the search field).
    pub fn set_query(&mut self, text: &str) {
        if self.list.query != text {
            self.list.query = text.to_owned();
            self.stale = true;
        }
    }

    fn edit_query(&mut self, edit: impl FnOnce(&mut ExtensionQuery)) {
        let mut query = ExtensionQuery::parse(&self.list.query);
        edit(&mut query);
        self.set_query(&query.to_text());
    }

    /// The chips: trust, then status, then every category any installed
    /// extension has (or the query holds), each with its count.
    pub fn chips(&self) -> Vec<Chip> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let f = &view.facets;
        let q = &view.query;
        let mut chips = Vec::new();
        for (filter, label, count) in [
            (TrustFilter::Bundled, "Bundled", f.bundled),
            (TrustFilter::Official, "Official", f.official),
            (TrustFilter::ThirdParty, "Third party", f.third_party),
        ] {
            chips.push(Chip {
                on: q.trust.contains(&filter),
                kind: ChipKind::Trust(filter),
                label: label.into(),
                count,
            });
        }
        for (filter, label, count) in [
            (StatusFilter::Enabled, "Enabled", f.enabled),
            (StatusFilter::Disabled, "Disabled", f.disabled),
            (StatusFilter::Active, "Active", f.active),
            (StatusFilter::Inactive, "Inactive", f.inactive),
            (
                StatusFilter::Permissions,
                "Awaiting permissions",
                f.awaiting_permissions,
            ),
            (StatusFilter::Failed, "Failed", f.failed),
            (StatusFilter::Incompatible, "Incompatible", f.incompatible),
        ] {
            let on = q.status.contains(&filter);
            // A state only appears while something is in it (or the
            // query holds it).
            if count == 0 && !on {
                continue;
            }
            chips.push(Chip {
                on,
                kind: ChipKind::Status(filter),
                label: label.into(),
                count,
            });
        }
        for &(id, count) in &f.categories {
            let on = q.categories.iter().any(|c| c == id);
            if count == 0 && !on {
                continue;
            }
            chips.push(Chip {
                kind: ChipKind::Category(id),
                label: category_label(id),
                count,
                on,
            });
        }
        chips
    }

    /// Add or remove a chip's filter.
    pub fn toggle(&mut self, kind: &ChipKind) {
        fn flip<T: PartialEq>(list: &mut Vec<T>, item: T) {
            if let Some(i) = list.iter().position(|x| *x == item) {
                list.remove(i);
            } else {
                list.push(item);
            }
        }
        let kind = kind.clone();
        self.edit_query(|q| match kind {
            ChipKind::Trust(t) => flip(&mut q.trust, t),
            ChipKind::Status(s) => flip(&mut q.status, s),
            ChipKind::Category(c) => flip(&mut q.categories, c.to_owned()),
        });
    }

    /// Whether the query filters by `author` (lower-case match, as the
    /// query keeps it).
    pub fn has_author(&self, author: &str) -> bool {
        ExtensionQuery::parse(&self.list.query)
            .authors
            .contains(&author.to_lowercase())
    }

    pub fn has_publisher(&self, publisher: &str) -> bool {
        ExtensionQuery::parse(&self.list.query)
            .publishers
            .contains(&publisher.to_lowercase())
    }

    /// Add or remove an author filter (from the picker).
    pub fn toggle_author(&mut self, author: &str) {
        let value = author.to_lowercase();
        self.edit_query(|q| match q.authors.iter().position(|a| *a == value) {
            Some(i) => {
                q.authors.remove(i);
            }
            None => q.authors.push(value),
        });
    }

    pub fn toggle_publisher(&mut self, publisher: &str) {
        let value = publisher.to_lowercase();
        self.edit_query(|q| match q.publishers.iter().position(|p| *p == value) {
            Some(i) => {
                q.publishers.remove(i);
            }
            None => q.publishers.push(value),
        });
    }

    /// The sort the query applies.
    pub fn sort(&self) -> SortKey {
        ExtensionQuery::parse(&self.list.query).sort
    }

    pub fn set_sort(&mut self, key: SortKey) {
        self.edit_query(|q| q.sort = key);
    }

    /// Whether anything but free words filters or sorts.
    pub fn filtered(&self) -> bool {
        let mut q = ExtensionQuery::parse(&self.list.query);
        q.words.clear();
        q.sort != SortKey::Name || !q.is_empty()
    }

    /// Drop every filter and the sort, keeping the typed words.
    pub fn clear_filters(&mut self) {
        self.edit_query(|q| {
            let words = std::mem::take(&mut q.words);
            *q = ExtensionQuery::default();
            q.words = words;
        });
    }

    /// Select a row; its details are read on the next refresh.
    pub fn select(&mut self, id: &str) {
        if self.list.selected.as_deref() != Some(id) {
            self.list.selected = Some(id.to_owned());
            self.stale = true;
        }
    }

    /// Move the selection by `step` rows (keyboard), clamped.
    pub fn step(&mut self, step: isize) {
        let rows = self.rows();
        if rows.is_empty() {
            return;
        }
        let at = self
            .list
            .selected
            .as_deref()
            .and_then(|id| rows.iter().position(|r| r.id == id));
        let next = match at {
            Some(i) => (i as isize + step).clamp(0, rows.len() as isize - 1) as usize,
            None => 0,
        };
        let id = rows[next].id.clone();
        self.select(&id);
    }

    /// Remember the first visible row (for returning to the list).
    pub fn set_anchor(&mut self, id: Option<&str>) {
        self.list.anchor = id.map(str::to_owned);
    }

    /// The selected row, as listed now.
    pub fn selected_row(&self) -> Option<&ExtensionRow> {
        self.view.as_ref().and_then(|v| v.restore(&self.list).0)
    }

    /// The row the list scrolls to when shown again.
    pub fn anchor_row(&self) -> Option<&ExtensionRow> {
        self.view.as_ref().and_then(|v| v.restore(&self.list).1)
    }

    /// Show `id`'s settings in place of the list (frame replacement).
    pub fn open_settings(&mut self, ide: &Ide, id: &str) {
        let Some(details) = ide.extension_details(id) else {
            return;
        };
        if !details.row.has_settings {
            return;
        }
        self.frames.back_to(0);
        self.settings = SettingsPage::default();
        self.frames.push(
            Page::Settings { id: id.to_owned() },
            vec![details.row.name.clone(), "Settings".into()],
        );
        self.read_settings(ide, id);
    }

    /// Show the Profiles page in place of the list.
    pub fn open_profiles(&mut self, ide: &mut Ide) {
        if !self.shows_profiles() {
            self.frames.back_to(0);
            self.profiles = ProfilesPage::default();
            self.frames
                .push(Page::Profiles, vec![extension_profiles::TITLE.into()]);
        }
        if !ide.extension_suggestions().ready {
            ide.request_extension_suggestions();
        }
        self.stale = true;
    }

    pub fn shows_profiles(&self) -> bool {
        matches!(self.frames.current(), Some(Page::Profiles))
    }

    /// Turn on what is ticked on the Profiles page; the consent prompt
    /// follows for the first extension that asks for permissions.
    pub fn turn_on_profiles(&mut self, ide: &mut Ide) {
        if let Some(waiting) = self.profiles.turn_on(ide) {
            self.review_permissions(ide, &waiting);
        }
        self.stale = true;
    }

    /// The header's crumbs (`Extensions > Name > Settings`).
    pub fn breadcrumb(&self) -> Vec<Crumb> {
        self.frames.breadcrumb()
    }

    /// Return to the page at `depth` (0 is the list, restored as it was).
    pub fn back_to(&mut self, depth: usize) {
        self.frames.back_to(depth);
        if depth == 0 {
            self.settings = SettingsPage::default();
            self.scroll_to_anchor = true;
            self.stale = true;
        }
    }

    /// The extension whose settings are shown.
    pub fn settings_extension(&self) -> Option<&str> {
        match self.frames.current() {
            Some(Page::Settings { id }) => Some(id),
            Some(Page::Profiles) | None => None,
        }
    }

    /// Filter the settings page.
    pub fn set_settings_search(&mut self, ide: &Ide, text: &str) {
        if self.settings.search == text {
            return;
        }
        self.settings.search = text.to_owned();
        if let Some(id) = self.settings_extension().map(str::to_owned) {
            self.read_settings(ide, &id);
        }
    }

    /// The scopes the selector offers: the union of every field's
    /// writable layers, in the order first met.
    pub fn scopes(&self) -> Vec<SettingLayer> {
        let mut out: Vec<SettingLayer> = Vec::new();
        for field in self.settings.view.iter().flat_map(|v| v.fields()) {
            for layer in &field.writable {
                if !out.contains(layer) {
                    out.push(layer.clone());
                }
            }
        }
        out.sort();
        out
    }

    /// The layer a write to `field` goes to: the selected scope when the
    /// field accepts it, else its most specific writable layer.
    pub fn write_layer(&self, field: &SettingView) -> Option<SettingLayer> {
        match &self.settings.scope {
            Some(scope) if field.writable.contains(scope) => Some(scope.clone()),
            Some(_) => None,
            None => field.writable.last().cloned(),
        }
    }

    /// Write one setting. A refusal is kept beside the field and nothing
    /// changes.
    pub fn set_setting(&mut self, ide: &mut Ide, field: &str, value: SettingData) {
        let Some(id) = self.settings_extension().map(str::to_owned) else {
            return;
        };
        let Some(view) = self.settings.view.as_ref().and_then(|v| v.field(field)) else {
            return;
        };
        let Some(layer) = self.write_layer(view) else {
            self.settings.messages.insert(
                field.to_owned(),
                "this setting cannot be set in this scope".into(),
            );
            return;
        };
        match ide.set_extension_setting(&id, field, layer, value) {
            Ok(()) => {
                self.settings.messages.remove(field);
                self.settings.drafts.remove(field);
            }
            Err(err) => {
                self.settings
                    .messages
                    .insert(field.to_owned(), message(&err));
            }
        }
        self.read_settings(ide, &id);
    }

    /// Commit a typed draft: an integer for number fields, text otherwise.
    pub fn commit_draft(&mut self, ide: &mut Ide, field: &str) {
        let Some(text) = self.settings.drafts.get(field).cloned() else {
            return;
        };
        let Some(view) = self.settings.view.as_ref().and_then(|v| v.field(field)) else {
            return;
        };
        let value = match view.value {
            SettingData::Integer(_) => match text.trim().parse::<i64>() {
                Ok(n) => SettingData::Integer(n),
                Err(_) => {
                    self.settings
                        .messages
                        .insert(field.to_owned(), "expected a whole number".into());
                    return;
                }
            },
            _ => SettingData::Text(text),
        };
        self.set_setting(ide, field, value);
    }

    /// Remove the value the field shows from its layer (the inherited
    /// value applies again).
    pub fn reset_setting(&mut self, ide: &mut Ide, field: &str) {
        let Some(id) = self.settings_extension().map(str::to_owned) else {
            return;
        };
        let Some(view) = self.settings.view.as_ref().and_then(|v| v.field(field)) else {
            return;
        };
        let layer = view.source.clone();
        if layer == SettingLayer::Default {
            return;
        }
        match ide.reset_extension_setting(&id, field, layer) {
            Ok(_) => {
                self.settings.messages.remove(field);
                self.settings.drafts.remove(field);
            }
            Err(err) => {
                self.settings
                    .messages
                    .insert(field.to_owned(), message(&err));
            }
        }
        self.read_settings(ide, &id);
    }

    /// Ask before resetting every setting of the shown extension.
    pub fn ask_reset_all(&mut self) {
        if let (Some(id), Some(view)) = (self.settings_extension(), &self.settings.view) {
            self.settings.confirm = Some(ResetAll {
                extension: id.to_owned(),
                name: view.name.clone(),
            });
        }
    }

    /// Answer the reset all confirmation.
    pub fn answer_reset_all(&mut self, ide: &mut Ide, confirmed: bool) {
        let Some(ask) = self.settings.confirm.take() else {
            return;
        };
        if confirmed {
            match ide.reset_extension_settings(&ask.extension) {
                Ok(()) => {
                    self.settings.messages.clear();
                    self.settings.drafts.clear();
                }
                Err(err) => self.error = Some(message(&err)),
            }
            self.read_settings(ide, &ask.extension);
        }
    }

    /// Turn the selected (or given) extension on or off; a consent prompt
    /// is kept to show when turning on needs one, and a disable prompt
    /// when turning off would stop work or dependents (EM-008).
    pub fn set_enabled(&mut self, ide: &mut Ide, id: &str, on: bool) {
        if !on {
            match ide.extension_disable_plan(id) {
                // Shown when it would stop work, take dependents with it
                // or turn unsaved files into plain text.
                Ok(plan) if plan.needs_confirmation() || !plan.unsaved.is_empty() => {
                    self.disable = Some(DisablePrompt::of(ide, plan));
                    self.error = None;
                    return;
                }
                Ok(_) => {}
                Err(err) => {
                    self.error = Some(err);
                    return;
                }
            }
        }
        match set_enabled(ide, id, on) {
            Ok(prompt) => {
                self.error = None;
                self.consent = prompt;
            }
            Err(err) => self.error = Some(err),
        }
        self.stale = true;
    }

    /// Set or clear the selected extension's preference in `scope`
    /// (EM-012). When that turns it off and would stop work or disable
    /// dependents, the disable prompt is shown first.
    pub fn set_preference(
        &mut self,
        ide: &mut Ide,
        id: &str,
        scope: EnablementScope,
        value: Option<bool>,
    ) {
        let choice = ide_core::extension_disable::DisableChoice {
            disable_dependents: false,
            stop_operations: false,
        };
        match ide.set_extension_preference(id, scope, value, choice) {
            Ok(_) => self.error = None,
            Err(ide_core::extension_disable::DisableError::NeedsConfirmation(plan)) => {
                let mut prompt = DisablePrompt::of(ide, *plan);
                prompt.preference = Some((scope, value));
                self.disable = Some(prompt);
                self.error = None;
            }
            Err(err) => self.error = Some(err.to_string()),
        }
        self.stale = true;
    }

    /// Answer the disable prompt: confirm disables the dependents too and
    /// stops the work listed; cancel changes nothing.
    pub fn answer_disable(&mut self, ide: &mut Ide, confirm: bool) {
        let Some(prompt) = self.disable.take() else {
            return;
        };
        if confirm {
            let choice = ide_core::extension_disable::DisableChoice {
                disable_dependents: true,
                stop_operations: true,
            };
            let id = &prompt.plan.extension;
            let result = match prompt.preference {
                Some((scope, value)) => ide
                    .set_extension_preference(id, scope, value, choice)
                    .map(|_| ()),
                None => ide.disable_extension(id, choice).map(|_| ()),
            };
            match result {
                Ok(()) => self.error = None,
                Err(err) => self.error = Some(err.to_string()),
            }
        }
        self.stale = true;
    }

    /// Ask before removing an installed extension (P4-035).
    pub fn ask_remove(&mut self, ide: &Ide, id: &str) {
        match extension_packages::remove_prompt(ide, id) {
            Ok(prompt) => {
                self.remove = Some((id.to_owned(), prompt));
                self.error = None;
            }
            Err(err) => self.error = Some(err),
        }
    }

    /// Answer the remove prompt; cancel changes nothing.
    pub fn answer_remove(&mut self, ide: &mut Ide, confirm: bool) {
        let Some((id, _)) = self.remove.take() else {
            return;
        };
        if confirm && let Err(err) = ide.remove_extension(&id, extension_packages::CONFIRMED) {
            self.error = Some(err.to_string());
        }
        self.stale = true;
    }

    /// Answer the install prompt; cancel forgets the package.
    pub fn answer_install(&mut self, ide: &mut Ide, confirm: bool) {
        if !confirm {
            ide.dismiss_extension_package();
        } else if let Err(err) = ide.install_extension_package(extension_packages::CONFIRMED) {
            self.error = Some(err.to_string());
        }
        self.stale = true;
    }

    /// Show the consent prompt for an extension awaiting permissions, or
    /// for the programs a built-in one can use.
    pub fn review_permissions(&mut self, ide: &Ide, id: &str) {
        self.consent = consent_prompt(ide, id).or_else(|| {
            let request = ide.extension_program_consent(id)?;
            Some(prompt_for(ide, request, true))
        });
    }

    /// Stop using what the person allowed `id` in this workspace.
    pub fn withdraw(&mut self, ide: &mut Ide, id: &str) {
        self.error = ide.revoke_extension(id).err();
        self.stale = true;
    }

    /// Answer the consent prompt. Declining leaves the extension waiting.
    pub fn answer_consent(&mut self, ide: &mut Ide, allow: bool) {
        let Some(prompt) = self.consent.take() else {
            return;
        };
        if allow && let Err(err) = grant(ide, &prompt) {
            self.error = Some(err);
        }
        self.stale = true;
    }
}

/// The contrast of a colour setting's value against the editor
/// background, for the colour controls (WCAG ratio; below 3:1 is marked
/// low, as for non-text marks). `None` for a value that is not a colour.
pub fn contrast_note(value: &str, background: ide_core::theme::Rgba) -> Option<String> {
    let colour = ide_core::theme::Rgba::parse(value)?;
    let ratio = super::tokens::contrast(super::tokens::over(colour, background), background);
    Some(if ratio < 3.0 {
        format!("Contrast {ratio:.1}:1 with the editor background (low)")
    } else {
        format!("Contrast {ratio:.1}:1 with the editor background")
    })
}

/// A refusal as the view shows it (sentence case).
fn message(err: &SettingError) -> String {
    let text = err.to_string();
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

/// Whether a status is a problem the list marks.
pub fn is_problem(status: Status) -> bool {
    matches!(
        status,
        Status::Failed | Status::Incompatible | Status::AwaitingPermissions
    )
}

/// The category ids in vocabulary order (for tests and pickers).
pub fn category_ids() -> &'static [&'static str] {
    categories::CATEGORIES
}

/// How long something took, with the precision it has.
fn took_text(took: Duration) -> String {
    let ms = took.as_secs_f64() * 1000.0;
    if ms < 0.1 {
        "less than 0.1 ms".into()
    } else if ms < 100.0 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.0} ms")
    }
}

/// One line of an extension's history.
pub fn event_text(event: &ExtensionEvent, now: SystemTime) -> String {
    let age = super::notifications::age(event.at, now);
    // "Just now" reads inside the sentence.
    let age = if age == "Just now" {
        "just now"
    } else {
        age.as_str()
    };
    let mut text = format!("{} {age}", event.kind.label());
    if event.times > 1 {
        text.push_str(&format!(" ({} times)", event.times));
    }
    if !event.reason.is_empty() {
        text.push_str(&format!(": {}", event.reason));
    }
    if event.kind == EventKind::Activated
        && let Some(time) = event.activation
    {
        let took = took_text(time.took);
        text.push_str(&match time.together {
            1 => format!(" (registered in {took})"),
            2 => format!(" (registered in {took} together with 1 other)"),
            n => format!(" (registered in {took} together with {} others)", n - 1),
        });
    }
    text
}

fn appearance_notes(ide: &Ide, id: &str) -> Vec<String> {
    let mut out = ide
        .extensions()
        .records()
        .iter()
        .find(|r| r.id == id)
        .and_then(|r| r.manifest.as_ref())
        .map(super::tokens::theme_notes)
        .unwrap_or_default();
    out.extend(ide.icon_pack_notes(id));
    out
}

/// What an extension runs now and how its programs fared, as lines (empty
/// kinds are said once).
pub fn activity_lines(d: &ExtensionDiagnostics) -> Vec<String> {
    let mut out = Vec::new();
    for (kind, n) in &d.operations {
        out.push(format!(
            "{n} {}{} running",
            kind.label(),
            if *n == 1 { "" } else { "s" }
        ));
    }
    for p in &d.processes {
        let mut line = format!("Process {}: {} ({})", p.pid, p.label, p.kind.title());
        if !p.shared_with.is_empty() {
            line.push_str(&format!(", shared with {}", p.shared_with.join(", ")));
        }
        out.push(line);
    }
    if d.processes_running > d.processes.len() {
        out.push(format!(
            "{} more processes",
            d.processes_running - d.processes.len()
        ));
    }
    if out.is_empty() {
        out.push("Nothing is running for it".into());
    }
    for (provider, c) in &d.launches {
        let mut line = match c.launched {
            1 => format!("{provider} started once"),
            n => format!("{provider} started {n} times"),
        };
        if c.failed_to_start > 0 {
            line.push_str(&format!(", {} could not start", c.failed_to_start));
        }
        if c.failed > 0 {
            line.push_str(&format!(", {} ended badly or were stopped", c.failed));
        }
        out.push(line);
    }
    out
}

/// What is said of an extension that has code of its own.
pub const HAS_CODE: &str = "It runs in a process apart and gets only what you allow. \
     Sorite did not check what it does.";

/// Its code: what Sorite says of it, and what it says itself. `true`:
/// something is wrong.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeLines {
    pub ours: Vec<(bool, String)>,
    pub theirs: Vec<String>,
}

pub fn code_lines(d: &ExtensionDiagnostics) -> CodeLines {
    let Some(code) = &d.code else {
        return CodeLines::default();
    };
    let mut ours = vec![(false, HAS_CODE.to_owned())];
    ours.push(if let Some(why) = &code.stays_off {
        (
            true,
            format!(
                "Its code failed too often and stays off: {why}. Turn it off and on to try again."
            ),
        )
    } else {
        let count = |n: u64, one: &str| match n {
            1 => format!("1 {one}"),
            n => format!("{n} {one}s"),
        };
        let state = if code.running {
            "Its code runs"
        } else {
            "Its code does not run now; it starts when it is called"
        };
        (
            false,
            format!(
                "{state}. {}, {}.",
                count(code.starts, "start"),
                count(code.calls, "call")
            ),
        )
    });
    let mut theirs = Vec::new();
    for (sorite, line) in &code.record {
        if *sorite {
            ours.push((true, line.clone()));
        } else {
            theirs.push(line.clone());
        }
    }
    CodeLines { ours, theirs }
}

/// What the system measures of an extension's processes, as lines. Its
/// share of the Sorite process is said to be unmeasured, never guessed.
pub fn usage_lines(d: &ExtensionDiagnostics) -> Vec<String> {
    use super::resource_monitor::{cpu_text, kib_text};
    let figures = |memory: Option<(ide_core::resource_monitor::MemoryMeasure, u64)>,
                   cpu: Option<f64>| {
        let memory = match memory {
            Some((m, kib)) => format!("{} {}", kib_text(Some(kib)), m.label()),
            None => format!("memory {}", kib_text(None)),
        };
        format!("{memory}, CPU {}", cpu_text(cpu))
    };
    let mut out = Vec::new();
    match &d.usage {
        None if d.processes_running > 0 => out.push("Measuring its processes…".to_owned()),
        None => {}
        Some(u) => {
            for p in &u.processes {
                let mut line = format!("{}: {}", p.label, figures(p.memory, p.cpu_percent));
                if p.processes > 1 {
                    line.push_str(&format!(" ({} processes)", p.processes));
                }
                if !p.shared_with.is_empty() {
                    line.push_str(&format!(
                        ", shared with {}: not counted as its own",
                        p.shared_with.join(", ")
                    ));
                }
                out.push(line);
            }
            let own = u
                .processes
                .iter()
                .filter(|p| p.shared_with.is_empty())
                .count();
            if own > 1 {
                out.push(format!(
                    "Its own processes together: {}",
                    figures(u.own_memory, u.own_cpu_percent)
                ));
            }
            out.extend(u.limitations.iter().cloned());
        }
    }
    out.push(
        "Its data and work inside Sorite share Sorite's memory and CPU, which are not measured per extension"
            .to_owned(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_read_as_sentences() {
        assert_eq!(category_label("version-control"), "Version control");
        assert_eq!(category_label("ai"), "AI");
        assert_eq!(category_label("api"), "API");
        assert_eq!(
            layer_label(&SettingLayer::Language("rust".into())),
            "User, rust files"
        );
        assert_eq!(sort_label(SortKey::Activation), "Activation time");
        let black = ide_core::theme::Rgba::rgb(0, 0, 0);
        assert_eq!(
            contrast_note("#ffffff", black).unwrap(),
            "Contrast 21.0:1 with the editor background"
        );
        assert!(contrast_note("#101010", black).unwrap().ends_with("(low)"));
        assert!(contrast_note("red", black).is_none());
    }

    #[test]
    fn words_of_an_extension_stay_apart_from_sorites() {
        use ide_core::extension_diagnostics::ExtensionCode;
        let mut d = ExtensionDiagnostics::default();
        assert_eq!(code_lines(&d), CodeLines::default());
        d.code = Some(ExtensionCode {
            running: true,
            starts: 1,
            calls: 2,
            stays_off: None,
            record: vec![(false, "Sorite: all is well".into())],
        });
        let lines = code_lines(&d);
        assert_eq!(lines.ours.len(), 2);
        assert_eq!(lines.ours[1].1, "Its code runs. 1 start, 2 calls.");
        assert_eq!(lines.theirs, ["Sorite: all is well"]);
        let code = d.code.as_mut().unwrap();
        code.stays_off = Some("it took too long".into());
        code.record.push((true, "it took too long".into()));
        let lines = code_lines(&d);
        assert!(lines.ours[1].0 && lines.ours[1].1.contains("stays off: it took too long"));
        assert_eq!(lines.ours[2], (true, "it took too long".into()));
    }

    #[test]
    fn events_say_when_why_and_how_long() {
        use ide_core::extensions::ExtensionRegistry;
        let mut registry = ExtensionRegistry::new();
        registry.add(
            ide_core::extensions::ExtensionSource::Bundled,
            "manifest_version = 2\nid = \"a.b\"\nname = \"T\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n",
            &Default::default(),
        );
        let event = |r: &ExtensionRegistry| {
            let e = r.get("a.b").unwrap().history.iter().next_back().unwrap();
            event_text(e, e.at + Duration::from_secs(120))
        };
        assert_eq!(event(&registry), "Activated 2 min ago: start-up");
        registry.time_activations(Duration::from_micros(1240));
        assert_eq!(
            event(&registry),
            "Activated 2 min ago: start-up (registered in 1.2 ms)"
        );
        registry.note_error("a.b", "server: gone");
        registry.note_error("a.b", "server: gone");
        assert_eq!(event(&registry), "Error 2 min ago (2 times): server: gone");
    }

    #[test]
    fn chips_pickers_sort_and_clear_write_the_query_text() {
        let mut pane = Pane::default();
        pane.set_query("rain");
        pane.toggle(&ChipKind::Trust(TrustFilter::Bundled));
        pane.toggle(&ChipKind::Category("editor"));
        pane.toggle_author("Sorite");
        pane.set_sort(SortKey::Status);
        assert_eq!(
            pane.list.query,
            "@bundled @category:editor @author:sorite @sort:status rain"
        );
        assert!(pane.has_author("Sorite") && pane.filtered());
        assert_eq!(pane.sort(), SortKey::Status);
        pane.toggle(&ChipKind::Trust(TrustFilter::Bundled));
        assert!(!pane.list.query.contains("@bundled"));
        pane.clear_filters();
        assert_eq!(pane.list.query, "rain");
        assert!(!pane.filtered());
    }
}
