//! Application shell: layout, menus, tabs, dialogs and status bar.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use ide_ai::commands::AiCommand;
use ide_core::architecture_graphs::Scope;
use ide_core::commands::ids;
use ide_core::config::ConfigPaths;
use ide_core::documents::{DiskState, DocumentId, ExternalVersion, SaveError};
use ide_core::keybindings::KeyChord;
use ide_core::metrics::{ProcessTreeMemory, process_tree_memory};
use ide_core::tasks::ActionTask;
use ide_core::{CommandOutcome, Ide, IdeEvent, IdeOptions, Notice, OpenRequest};
use ide_workbench::keys::Platform;
use ide_workbench::model::app_menu;
use ide_workbench::model::palette::Category;
use ide_workbench::model::run::Running;
use ide_workbench::model::toolbar::{self, Slot};

use crate::debug_ui::DebugPanel;
use crate::editor_host::{self, ViewState};
use crate::tasks_ui::{self, DraftAction, TaskDraft, TasksAction, TasksPanel};
use crate::workflows::{self, FindAction, FindBar, Picked, Picker, Review, ReviewAction};
use crate::{Args, style};
use ide_workbench::model::debug::{self as debug_model, DebugTarget, Intent as DebugAction};
use ide_workbench::model::layouts::Layouts;
use ide_workbench::model::palette::Palette;
use ide_workbench::model::shell::{Shell, TabKey};
use ide_workbench::model::views::{self, Dock};

/// Files opened from one drop on the window.
pub(crate) const MAX_DROPPED_FILES: usize = 32;

enum ConflictAction {
    Overwrite(ExternalVersion),
    Compare,
    Reload,
    SaveAs,
}

/// One line describing how the disk version differs from the buffer.
fn compare_summary(disk: &str, mine: &str) -> String {
    if disk == mine {
        return "The contents are identical.".into();
    }
    let first = disk
        .lines()
        .zip(mine.lines())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| disk.lines().count().min(mine.lines().count()));
    format!(
        "First difference at line {}. On disk: {} lines, yours: {} lines.",
        first + 1,
        disk.lines().count(),
        mine.lines().count()
    )
}

enum Dialog {
    /// Accept snapshots, or delete new values: the files that change.
    Snapshots(Box<ide_core::snapshots::Change>),
    /// Let an accessibility finding stay, with a reason.
    AllowAccessibility(accessibility_ui::Allowing),
    /// Another name for a variable of the style sheets.
    RenameStyle {
        name: String,
        input: String,
        problem: Option<String>,
        /// Its place among what was read.
        variable: usize,
    },
    /// New Scratch: where it goes, and the filter of the languages.
    NewScratch {
        keep: ide_core::scratchpads::Keep,
        picker: Picker,
    },
    RenameScratch {
        path: PathBuf,
        input: String,
        problem: Option<String>,
    },
    /// Paste from History: the filter of the texts.
    ClipboardHistory(Picker),
    /// Templates for a `.gitignore` (P4E-029).
    GenerateIgnoreFile(Box<ignore_files_ui::Generate>),
    TestIgnoreRules(Box<ignore_files_ui::Test>),
    /// Project and File Templates (P4E-039).
    NewFromTemplate(Box<ide_workbench::model::file_templates::NewFromTemplate>),
    KeepTemplate(Box<file_templates_ui::Keep>),
    /// A decision record (P4E-008).
    NewRecord(Box<ide_workbench::model::documentation_checks::NewRecord>),
    /// What the migrations' tool will run (P4E-015).
    AskMigration(Box<ide_workbench::model::migrations::Ask>),
    OwnTemplates,
    /// Paste Special: the ways to paste what the clipboard holds.
    Paste(std::sync::Arc<ide_core::smart_paste::Ways>, Picker),
    OpenFolder {
        input: String,
    },
    /// Customize Toolbar: the filter of the command list.
    CustomizeToolbar {
        filter: String,
    },
    /// Inspect Artifact: the file to inspect.
    InspectArtifact {
        input: String,
    },
    /// Binary Explorer: the file to read, or the one to compare with.
    ExploreBinary {
        input: String,
        compare: bool,
    },
    /// Crash Lab: the crash to read, or its program.
    ShowCrash {
        input: String,
        ask: crash_lab_ui::CrashAsk,
    },
    /// Memory Layout: the program to read, or the one to compare with.
    ShowLayouts {
        input: String,
        compare: bool,
    },
    /// Build Detective: the report to read.
    OpenBuildReport {
        input: String,
    },
    /// Generated Code Explorer: the generated lines that one line led to.
    GeneratedLines(Vec<(PathBuf, u32)>, crate::workflows::Picker),
    /// Hex Editor: the file to show, or the one to compare a shown one with.
    OpenBytes {
        input: String,
        compare: Option<ide_core::hex_view::BytesId>,
    },
    /// A choice an artifact command asks for.
    ArtifactChoice(artifacts_ui::ArtifactChoice, Picker),
    ConfirmClose(DocumentId),
    /// Close a contributed tab whose service gave a reason to ask.
    /// Delete a conversation (AW-007): it cannot be undone.
    ConfirmDeleteConversation {
        id: ide_core::conversation_store::ConversationId,
        title: String,
    },
    /// Send a conversation's recent messages to a destination the person
    /// has not agreed to for it yet (AW-008, W14).
    ConfirmConversationHistory {
        id: ide_core::conversation_store::ConversationId,
        destination: String,
        turns: usize,
    },
    /// Tick project files for the next run of a conversation (AW-015).
    RunFiles {
        target: run_files_ui::Target,
        ticked: Vec<PathBuf>,
    },
    /// What a run with files sends, before anything is sent. `again`: it
    /// changed after the person saw it.
    RunReview {
        target: run_files_ui::Target,
        review: Box<ide_core::guidance::RunReview>,
        again: bool,
    },
    /// The new text of a file a live run carries.
    RunFileChange {
        run: ide_core::ai::run::RunId,
        file: Box<ide_core::guidance::ReviewedFile>,
    },
    /// An agent run asks for an agent session (AG-010): the charter
    /// dialog, fixed first-party chrome. `draft` is what the person edits.
    AgentCharter {
        run: ide_core::ai::run::RunId,
        draft: Box<ide_core::agent_sessions::CharterDraft>,
    },
    /// AI > Chat while AI is off or not set up (AW-009: the chat lives in
    /// conversation tabs, which exist only while AI is on).
    AiSetup,
    ConfirmCloseTab {
        group: usize,
        tab: ide_workbench::model::contributed_tabs::ContributedTab,
        reason: String,
    },
    ConfirmExit,
    SaveConflict {
        id: DocumentId,
        external: Option<ExternalVersion>,
    },
    ConfirmReload(DocumentId),
    ConfirmTrust,
    /// Grant trust or sharing to one folder of a multi-root workspace.
    ConfirmRootPermission {
        root: ide_core::workspace::RootId,
        folder: PathBuf,
        permission: ide_core::trust::Permission,
    },
    Compare {
        id: DocumentId,
        /// Heading, and the title of the left column.
        title: String,
        left: String,
        disk: String,
        /// Buffer text captured when the dialog opened, not on every frame.
        mine: String,
    },
    SaveAs {
        id: DocumentId,
        input: String,
    },
    GoToLine {
        input: String,
    },
    /// Name for a new file or folder in `dir`, or a new name for `path`.
    Name {
        kind: NameKind,
        path: PathBuf,
        input: String,
    },
    /// Move or copy an Explorer entry to a typed place, with the core's
    /// checked steps shown before it runs.
    Transfer {
        key: ide_workbench::model::explorer::Key,
        copy: bool,
        input: String,
    },
    /// Download the document's remote schema (and those it references)
    /// after the person agrees: a network request (NF-014).
    ConfirmSchemaDownload {
        doc: DocumentId,
        url: String,
    },
    ConfirmDelete {
        path: PathBuf,
        unsaved: bool,
    },
    /// Invalidate Caches: delete the workspace's index store after the
    /// person agrees (P4-003).
    ConfirmInvalidateCaches,
    /// Evaluate Project Model: the provider's consent text, then the run
    /// (P4-008).
    ConfirmEvaluateProject {
        project: String,
        consent: String,
    },
    Recovery,
    Review(Box<Review>),
    /// Confirm a refactoring's protected, destructive or textual parts
    /// (P4-013); the approvals go to the core with the commit.
    ConfirmRefactoring {
        reasons: Vec<String>,
        approvals: Vec<ide_core::refactoring::Approval>,
    },
    /// Interrupted changes: roll back, complete (saves) or keep (P4-013).
    InterruptedChanges,
    /// New name for the symbol the language server prepared.
    RenameSymbol {
        input: String,
    },
    CodeActions(Picker),
    /// Surround With: the surround templates of the document's language.
    Surround(DocumentId, Picker),
    /// Code Lens Actions: the runnable lenses of a line.
    Lenses(
        DocumentId,
        Vec<ide_workbench::model::semantics::Lens>,
        Picker,
    ),
    Definitions(Picker),
    /// The core's open preview, approved by its id.
    AiPreview {
        id: u64,
    },
    /// What to change in the selection (AI: Edit Selection).
    AiInstruction {
        input: String,
    },
    /// A first-party AI approval: the agent's plan or task, the folder's
    /// inline opt-in, or debugger sharing (NF-020).
    AiApproval {
        what: ai_ui::Approval,
        confirmation: Box<ide_workbench::model::ai::Confirmation>,
    },
    RunTask(Picker),
    /// Several tasks could be what Build or Test starts: choose the one it
    /// starts from now on (P4-037).
    ChooseTask {
        action: ide_core::languages::provider::TaskAction,
        file: Option<PathBuf>,
        picker: Picker,
    },
    TaskEditor(Box<TaskDraft>),
    /// The run and debug configurations (U15, after NF-018).
    RunConfigurations(Box<ide_workbench::model::run_configs::Editor>),
    /// The settings dialog (U16).
    Settings(Box<ide_workbench::model::settings::Settings>),
    /// Shown once, after startup (Phase 3 038).
    FirstLaunch(Box<first_launch_ui::FirstLaunchUi>),
    /// An operation from the branch selector (UI-005).
    VcsOperation(Box<ide_workbench::model::vcs_form::OperationForm>),
    /// New Project (Phase 3 035).
    NewProject(Box<ide_workbench::model::welcome::NewProject>),
    /// A dialog of the Phase 3 035 frontend commands.
    Menu(menus_ui::MenuDialog),
    /// What a finished version control operation listed or left.
    VcsResults(Box<ide_workbench::model::vcs::RunResults>),
    /// Sign in to a hosted service (Phase 3 037): its web address and name.
    HostSignIn {
        web: String,
        label: String,
    },
    /// Write a comment on the selected change request, or on a line.
    HostComment {
        line: Option<(String, u32)>,
    },
    /// Write a review of the selected change request.
    HostReview {
        verdict: ide_workbench::model::change_requests::ReviewVerdict,
    },
    /// The comment, review or thread change exactly as it would be sent.
    HostSend(Box<ide_core::hosting::HostingActionPreview>),
    /// Version Control Operations…: the operations of the repository
    /// owning the active file, to pick one.
    VcsOperationPicker(Box<ide_core::vcs::ops::OperationsOffer>, Picker),
    /// Compare with Revision…: the revision to compare the file with.
    CompareRevision {
        path: PathBuf,
        input: String,
    },
    /// The key map: every command's shortcut, filterable and editable.
    KeyboardShortcuts {
        filter: String,
    },
}

/// A change mark's preview: where it was opened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ChangePopup {
    pub doc: DocumentId,
    pub line: usize,
    pub at: egui::Pos2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameKind {
    NewFile,
    NewFolder,
    Rename,
    /// A path in the open folder to move to, with the reference updates
    /// the language servers return (P4-014).
    MoveWithReferences,
}

struct Perf {
    process_start: Instant,
    startup: bool,
    idle_memory: Option<u64>,
    typing: Option<usize>,
    typing_samples: Vec<(f64, Option<f32>, f64)>,
    frame_started: Option<Instant>,
    /// A benchmark keystroke was applied this frame.
    synthetic_input: bool,
    frames: u64,
    first_ui_done: Option<Duration>,
    reported: bool,
    workload: Option<perf_workloads::Workload>,
    /// The renderer decision (diagnostics, perf reports).
    renderer: String,
}

pub struct SoriteApp {
    ide: Ide,
    /// The development agent bridge (P4-034A), when started with it.
    #[cfg(feature = "dev-agent-bridge")]
    bridge: Option<agent_bridge::Bridge>,
    /// A folder in WSL (P4-039A experiment), when started with `--remote`.
    #[cfg(feature = "remote-experiment")]
    elsewhere: Option<elsewhere_ui::Elsewhere>,
    /// Whose names shortcut hints outside menus use: this platform's, or
    /// one fixed by UI tests so recorded scenes read the same on every OS.
    pub(crate) key_labels: Platform,
    /// Docks, layout, editor groups, focus and pickers (NF-011): the
    /// shell draws this model and keeps none of it.
    shell: Shell,
    /// User text of the shell laid out by the editor view's layout.
    labels: crate::labels::Labels,
    views: HashMap<DocumentId, ViewState>,
    /// Fonts, layout cache and glyph atlas of the editor views.
    editor: editor_host::Host,
    explorer: ide_workbench::model::explorer::Explorer,
    /// The core's workspace epoch last seen (a new workspace switches the
    /// layout).
    workspace_epoch: u64,
    /// The notification centre (UI-006).
    notifications: ide_workbench::model::notifications::Centre,
    /// The Resources tool window over the core's monitor (Phase 3 030).
    resource_monitor: ide_workbench::model::resource_monitor::Monitor,
    tests: ide_workbench::model::tests_view::TestsView,
    dependencies: ide_workbench::model::dependencies_view::DependenciesView,
    profiler: ide_workbench::model::profiler::ProfilerView,
    /// HTTP Requests and Documentation tool windows (Phase 3 034).
    http: ide_workbench::model::http_requests::HttpRequestsView,
    /// An AI key being typed in the settings.
    ai_key: ai_keys_ui::Typed,
    pub(crate) change_requests: ide_workbench::model::change_requests::ChangeRequests,
    documentation: ide_workbench::model::documentation_view::DocumentationView,
    /// Focus the Documentation window's address field next frame.
    documentation_focus_address: bool,
    /// The welcome page (Phase 3 035).
    welcome: ide_workbench::model::welcome::Welcome,
    /// The Sessions window's list (AW-007) and the row being renamed.
    sessions: ide_workbench::model::sessions::Sessions,
    session_rename: Option<(ide_core::conversation_store::ConversationId, String)>,
    /// The Agents window's runs (AW-009).
    agents: ide_workbench::model::agents::Agents,
    /// Open conversation tabs (AW-008) and their transcripts' views.
    conversations: ide_workbench::model::conversation::ConversationTabs,
    conversation_texts: std::collections::BTreeMap<String, (ide_editor_view::View, bool)>,
    management: ai_management_ui::Management,
    /// The open chat request was asked in a conversation tab (AW-009); an
    /// edit asked from the editor is reviewed without leaving it.
    chat_in_tab: bool,
    /// The document last active in an editor group: what the chat in a
    /// conversation tab attaches from.
    last_document: Option<DocumentId>,
    /// Where the person was at the end of the last frame: the place a
    /// jump that arrives now leaves from (P4-011 navigation history).
    last_place: Option<ide_core::workspace_session::PlaceSession>,
    /// New windows asked for (tests do not start processes).
    #[cfg(test)]
    windows_started: Vec<Option<PathBuf>>,
    /// Dialogs raised by events while another was open (NF-024).
    waiting: ide_workbench::model::dialogs::Waiting<Dialog>,
    /// The Structure tool window (NF-014).
    pub(crate) structure: ide_workbench::model::structure::Structure,
    pub(crate) hierarchy: ide_workbench::model::hierarchy::HierarchyView,
    pub(crate) frameworks: ide_workbench::model::frameworks::FrameworksView,
    /// The Architecture window and diagram (P4-031).
    pub(crate) architecture: architecture_ui::ArchitectureUi,
    /// The Services window (DS-002).
    pub(crate) services: services_ui::ServicesUi,
    /// History at the point of use (P4-032).
    pub(crate) history_context: history_context_ui::HistoryContextUi,
    /// The input of the last generated file shown, read once per file.
    generator_input: Option<(DocumentId, Option<PathBuf>)>,
    /// Transient notifications on screen: (notification, since).
    toasts: Vec<(u64, Instant)>,
    /// Give the centre's selected row the keyboard next frame.
    notifications_focus: bool,
    dialog: Option<Dialog>,
    pub(crate) ai: ide_workbench::model::ai::Panel,
    ai_texts: ai_ui::AiTexts,
    /// Chat, previews, inline suggestions and the agent (the service is
    /// built on first use from the global settings; no provider is
    /// contacted until the user sends a previewed request).
    /// The Output view: the core's output channels and this window's own
    /// messages (bounded).
    output: ide_workbench::model::output::OutputView,
    /// The Local History view's waiting read and Clear confirmation.
    history: ide_workbench::model::history::HistoryView,
    /// Gives focus back where it was when a dialog closes (UI-003).
    dialog_focus: crate::components::DialogFocus,
    /// Every shortcut the window answers to and shows (UI-005).
    keymap: ide_workbench::model::keymap::NativeKeymap,
    /// The toolbar's run target and the run it started (UI-005).
    run: ide_workbench::model::run::RunControls,
    /// The run configuration selection and status, read on change.
    run_cache: run_configs_ui::RunCache,
    /// Startup stages and the splash (Phase 3 038).
    startup: startup_ui::Startup,
    /// First launch may be offered (not in benchmark runs; tests ask).
    first_launch_allowed: bool,
    /// The Extensions tool window (EM-005).
    extensions: ide_workbench::model::extensions::Pane,
    vcs: ide_workbench::model::vcs::VcsPane,
    /// Inspected artifacts shown in editor tabs (Phase 3 021 to 025).
    artifact_tabs: artifacts_ui::ArtifactTabs,
    diff_tabs: diff_ui::DiffTabs,
    history_tabs: vcs_history_ui::HistoryTabs,
    /// Markdown previews and their hosts (NF-021).
    pub(crate) previews: markdown_preview_ui::Previews,
    /// Contributed declarative views on screen (NF-022).
    pub(crate) contributed: ide_workbench::model::declarative::Panels,
    /// Contributed editor-area tabs (AW-002).
    pub(crate) contributed_tabs: ide_workbench::model::contributed_tabs::ContributedTabs,
    /// Workspace session restore and saving (P4-010).
    session: session_ui::SessionSync,
    /// View badges on the activity bars (AW-003).
    pub(crate) badges: ide_workbench::model::badges::Badges,
    /// Text of contributed status items (NF-022, NF-R20).
    pub(crate) status_texts: ide_workbench::model::status::Texts,
    merge_panes: merge_ui::MergePanes,
    /// Start again once the window has closed (Restart Sorite).
    restart: bool,
    /// A toolbar popup its command asked to open (a key, the palette).
    toolbar_open: Option<ide_workbench::model::toolbar::Slot>,
    /// Operations the branch selector started, reported when they end
    /// (bounded by the core's run list).
    vcs_pending: Vec<u64>,
    /// The component gallery, when asked for (`--gallery`).
    gallery: Option<crate::gallery::Gallery>,
    /// The reference list last seen (title, length): a new one shows the
    /// References view.
    locations_seen: Option<(String, usize)>,
    tasks: TasksPanel,
    debug: DebugPanel,
    terminal: crate::terminal_ui::TerminalUi,
    find: FindBar,
    /// The find bar's matches (char ranges, at most the core's
    /// `MAX_DOCUMENT_MATCHES`), recomputed only when they can change.
    find_count: Option<(ide_core::search::SearchQuery, DocumentId, u64, Found)>,
    pub(crate) search: ide_workbench::model::search::Search,
    pub(crate) problems: ide_workbench::model::problems::Problems,
    pub(crate) references: ide_workbench::model::references::References,
    /// The TODO Explorer (P4E-035).
    pub(crate) markers: ide_workbench::model::markers::MarkersModel,
    /// The Scratchpads window (P4E-044).
    pub(crate) scratchpads: ide_workbench::model::scratchpads::ScratchpadsModel,
    /// The Bookmarks window (P4E-036).
    pub(crate) bookmarks: ide_workbench::model::bookmarks::BookmarksModel,
    /// Cron Studio (P4E-062).
    pub(crate) cron_studio: ide_workbench::model::cron_studio::CronModel,
    /// The Regex Playground (P4E-009).
    pub(crate) regex_play: ide_workbench::model::regex_play::RegexPlayModel,
    /// The box of its text.
    regex_text_id: Option<egui::Id>,
    /// The API Explorer (P4E-017).
    pub(crate) api: ide_workbench::model::api_explorer::ApiModel,
    /// JSON Schema Studio (P4E-059).
    pub(crate) json_schema: ide_workbench::model::json_schema::JsonSchemaModel,
    pub(crate) build_reports: ide_workbench::model::build_reports::BuildReportsModel,
    pub(crate) generated_code: ide_workbench::model::generated_code::GeneratedCodeModel,
    pub(crate) snapshots: ide_workbench::model::snapshots::SnapshotsModel,
    /// Code Health (P4E-004).
    pub(crate) code_health: ide_workbench::model::code_health::CodeHealthModel,
    /// Sorite Documentation (P4E-008).
    pub(crate) documentation_checks: ide_workbench::model::documentation_checks::DocumentationModel,
    /// Sorite EF Core (P4E-015).
    pub(crate) migrations: ide_workbench::model::migrations::MigrationsModel,
    /// Crash Lab (P4E-055).
    pub(crate) crash_lab: ide_workbench::model::crash_lab::CrashLabModel,
    /// Memory Layout (P4E-056).
    pub(crate) memory_layout: ide_workbench::model::memory_layout::MemoryLayoutModel,
    /// Binary Explorer (P4E-012).
    pub(crate) binary_explorer: ide_workbench::model::binary_explorer::BinaryExplorerModel,
    /// What each tab that shows a file as bytes shows (P4E-058).
    pub(crate) hex: hex_ui::HexTabs,
    pub(crate) injection: ide_workbench::model::injection::InjectionModel,
    /// The Accessibility window (P4E-046).
    pub(crate) accessibility: ide_workbench::model::accessibility::AccessibilityModel,
    /// The Steps window (P4E-060).
    pub(crate) steps: ide_workbench::model::gherkin::StepsModel,
    /// The Translations window (P4E-022).
    pub(crate) translations: ide_workbench::model::localization::TranslationsModel,
    /// The Style Sheets window (P4E-045).
    pub(crate) style_sheets: ide_workbench::model::style_sheets::StylesModel,
    pub(crate) component_tree: ide_workbench::model::component_tree::ComponentsModel,
    /// The Test Lab window (P4E-014).
    pub(crate) test_lab: ide_workbench::model::test_lab::TestLabModel,
    pub(crate) data_tools: ide_workbench::model::data_tools::DataToolsModel,
    data_lines: data_tools_ui::Lines,
    /// The open preview of a change mark (NF-019).
    pub(crate) change_preview: Option<ChangePopup>,
    /// The colour being changed (P4E-027).
    pub(crate) colour_change: Option<colour_ui::Popup>,
    /// The number being explained (P4E-040).
    pub(crate) number_popup: Option<number_ui::Popup>,
    /// The characters being inspected (P4E-050).
    pub(crate) character_popup: Option<character_ui::Popup>,
    /// Who changed a line last, while its popup is open.
    pub(crate) line_change: Option<line_change_ui::Popup>,
    /// What is known of the dependency at a line, while it is open.
    pub(crate) requirement: Option<requirement_ui::Popup>,
    /// What the tests ran at a line, while it is open.
    pub(crate) coverage_line: Option<coverage_ui::Popup>,
    /// The SVG that a line names or writes (P4E-032).
    pub(crate) picture: Option<picture_ui::Popup>,
    /// A test run mark's menu (Run, Debug): where it was opened.
    pub(crate) test_menu: Option<(ChangePopup, u64)>,
    /// The theme's id, its own colours and the icon size last applied.
    applied_theme: Option<(
        String,
        Option<std::sync::Arc<ide_core::theme::OwnColours>>,
        style::LookSizes,
    )>,
    /// The fonts last applied, and those egui draws its own text with.
    applied_fonts: Option<ide_core::fonts::Fonts>,
    installed_fonts: style::InstalledFonts,
    font_list: fonts_ui::InstalledList,
    was_focused: bool,
    allow_close: bool,
    perf: Perf,
    /// The native menu bar, installed on the first frame.
    #[cfg(target_os = "macos")]
    menu_bar: Option<crate::macos_menu::MenuBar>,
}

/// The folder of a project id (`folder label:provider#folder in it`), for
/// a list that names several projects.
fn project_folder(id: &str) -> String {
    let local = ide_core::roots::local_project_id(id);
    let folder = local.rsplit('#').next().unwrap_or(local);
    match id.strip_suffix(local).map(|l| l.trim_end_matches(':')) {
        Some(label) if !label.is_empty() => format!("{label}/{folder}"),
        _ => folder.to_owned(),
    }
}

impl SoriteApp {
    pub fn new(cc: &eframe::CreationContext<'_>, mut args: Args, process_start: Instant) -> Self {
        let ctx = cc.egui_ctx.clone();
        crate::focus_ids::install(&ctx);
        let mut installed_fonts = style::InstalledFonts::default();
        match crate::symbol_font() {
            Some((font, bytes)) => {
                installed_fonts.symbols =
                    Some(std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                style::install_fonts(&ctx, &installed_fonts);
                log::debug!("key symbols drawn with {font}");
            }
            None if cfg!(target_os = "macos") => {
                log::warn!("no system symbol font found: key titles may show missing glyphs");
            }
            None => {}
        }
        let config = args
            .config
            .clone()
            .map_or_else(ConfigPaths::discover, ConfigPaths::at);
        let config_layouts = config.workbench_state();
        // Deciding reads one key of settings.toml; nothing else starts.
        let mut startup = ide_core::startup::StartupTracker::new(
            process_start,
            ide_core::startup::splash_decision(args.splash, &config),
        );
        startup.begin(ide_core::startup::StartupStage::Session, None);
        let mut options = IdeOptions::new(config);
        options.profile = args.profile.clone();
        options.prepared = args.prepared.take();
        // Extensions shipped with the application (ADR 0108 stage 2).
        if let Some(folder) = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join("server-extensions")))
        {
            options.server_extensions.push(folder);
        }
        options.waker = Box::new(move || ctx.request_repaint());
        #[cfg(test)]
        {
            options.server_overrides = args.language_servers.clone();
            options.vcs_providers = args.vcs_providers.clone();
            // Tests never touch the system's credential store.
            options.credentials = ide_core::credentials::CredentialChoice::Store(
                std::sync::Arc::new(ide_core::credentials::MemoryStore::default()),
            );
        }
        let layouts = Layouts::load(&config_layouts, None);
        let explorer = explorer_for(&layouts.layout.options);
        let mut ide = Ide::new(options);
        startup.finish(ide_core::startup::StartupStage::Session, Instant::now());
        for err in ide_workbench::model::shell::register_commands(&mut ide) {
            log::error!("shell command not registered: {err}");
        }
        // Overrides naming no command, once every command is registered
        // (NF-R7).
        ide.check_keybindings();
        #[cfg(test)]
        let key_labels = args.key_labels.unwrap_or_else(Platform::current);
        #[cfg(not(test))]
        let key_labels = Platform::current();
        let mut app = Self {
            ide,
            #[cfg(feature = "dev-agent-bridge")]
            bridge: args.agent_bridge.map(agent_bridge::Bridge::Pending),
            #[cfg(feature = "remote-experiment")]
            elsewhere: args
                .remote
                .then(|| elsewhere_ui::Elsewhere::new(&cc.egui_ctx)),
            key_labels,
            shell: Shell::new(layouts),
            labels: crate::labels::Labels::default(),
            views: HashMap::new(),
            editor: editor_host::Host::with(
                args.presenter.unwrap_or_default(),
                args.caret.unwrap_or_default(),
            ),
            explorer,
            workspace_epoch: 0,
            notifications: Default::default(),
            resource_monitor: Default::default(),
            tests: Default::default(),
            dependencies: Default::default(),
            profiler: Default::default(),
            http: Default::default(),
            ai_key: Default::default(),
            change_requests: Default::default(),
            documentation: Default::default(),
            documentation_focus_address: false,
            welcome: Default::default(),
            sessions: Default::default(),
            session_rename: None,
            agents: Default::default(),
            conversations: Default::default(),
            conversation_texts: Default::default(),
            management: Default::default(),
            chat_in_tab: false,
            last_document: None,
            last_place: None,
            #[cfg(test)]
            windows_started: Vec::new(),
            waiting: Default::default(),
            structure: ide_workbench::model::structure::Structure::new(),
            hierarchy: Default::default(),
            frameworks: Default::default(),
            architecture: Default::default(),
            services: Default::default(),
            history_context: Default::default(),
            generator_input: None,
            toasts: Vec::new(),
            notifications_focus: false,
            dialog: None,
            ai: ide_workbench::model::ai::Panel::default(),
            ai_texts: ai_ui::AiTexts::default(),
            output: Default::default(),
            history: Default::default(),
            dialog_focus: Default::default(),
            keymap: Default::default(),
            run: Default::default(),
            run_cache: Default::default(),
            startup: startup_ui::Startup::new(startup),
            first_launch_allowed: args.first_launch(),
            extensions: Default::default(),
            vcs: Default::default(),
            artifact_tabs: Default::default(),
            diff_tabs: Default::default(),
            history_tabs: Default::default(),
            previews: Default::default(),
            contributed: Default::default(),
            contributed_tabs: Default::default(),
            session: Default::default(),
            badges: Default::default(),
            status_texts: Default::default(),
            merge_panes: Default::default(),
            restart: false,
            toolbar_open: None,
            vcs_pending: Vec::new(),
            gallery: args.gallery.then(Default::default),
            #[cfg(target_os = "macos")]
            menu_bar: None,
            locations_seen: None,
            tasks: TasksPanel::default(),
            debug: DebugPanel::default(),
            terminal: crate::terminal_ui::TerminalUi::default(),
            find: FindBar::default(),
            find_count: None,
            search: Default::default(),
            problems: Default::default(),
            references: Default::default(),
            markers: Default::default(),
            scratchpads: Default::default(),
            bookmarks: Default::default(),
            cron_studio: Default::default(),
            regex_play: Default::default(),
            regex_text_id: None,
            api: Default::default(),
            json_schema: Default::default(),
            snapshots: Default::default(),
            build_reports: Default::default(),
            generated_code: Default::default(),
            binary_explorer: Default::default(),
            code_health: Default::default(),
            documentation_checks: Default::default(),
            migrations: Default::default(),
            crash_lab: Default::default(),
            memory_layout: Default::default(),
            hex: Default::default(),
            injection: Default::default(),
            component_tree: Default::default(),
            accessibility: Default::default(),
            steps: Default::default(),
            translations: Default::default(),
            style_sheets: Default::default(),
            test_lab: Default::default(),
            data_tools: Default::default(),
            data_lines: Default::default(),
            change_preview: None,
            colour_change: None,
            number_popup: None,
            character_popup: None,
            line_change: None,
            requirement: None,
            coverage_line: None,
            picture: None,
            test_menu: None,
            applied_theme: None,
            applied_fonts: None,
            installed_fonts,
            font_list: Default::default(),
            was_focused: true,
            allow_close: false,
            perf: Perf {
                process_start,
                startup: args.perf_startup,
                idle_memory: args.perf_idle_memory,
                typing: args.perf_typing,
                typing_samples: Vec::new(),
                frame_started: None,
                synthetic_input: false,
                frames: 0,
                first_ui_done: None,
                reported: false,
                renderer: args.renderer_note.clone(),
                workload: args
                    .perf_workload
                    .as_deref()
                    .map(perf_workloads::Workload::new),
            },
        };
        // Views extensions contribute join the window's catalogue.
        views::set_contributed(views::contributed_views(app.ide.presentation()));
        if let Some(reason) = app.shell.layouts.damaged.take() {
            app.notify(Notice::Warning(format!(
                "The window layout was reset to the default: {reason}"
            )));
        }
        match args.path {
            Some(path) => app.startup_project(&path, |app| app.open_path(&path)),
            // `startup.mode`: the welcome page, the last project, or the
            // last project with its editor tabs (Phase 3 035).
            None => match app.ide.startup_plan(None) {
                ide_core::recent_projects::StartupPlan::Welcome { note } => {
                    if let Some(note) = note {
                        app.notify(Notice::Info(note));
                    }
                }
                ide_core::recent_projects::StartupPlan::Open {
                    path,
                    kind,
                    tabs,
                    active,
                } => {
                    app.startup_project(&path, |app| app.open_recent(&path, kind));
                    // The saved session restores lazily; tabs an earlier
                    // version remembered open as before when there is none.
                    if app.shell.groups.groups.iter().all(|g| g.tabs.is_empty()) {
                        app.startup_tabs(tabs, active);
                    }
                }
            },
        }
        app
    }

    /// A message of this window: shown, and kept in the Output view's
    /// Workbench channel.
    fn notify(&mut self, notice: Notice) {
        let (level, text) = match &notice {
            Notice::Error(t) => (ide_core::output::OutputLevel::Error, t),
            Notice::Warning(t) => (ide_core::output::OutputLevel::Warning, t),
            Notice::Info(t) => (ide_core::output::OutputLevel::Info, t),
        };
        self.output.note(level, text);
        Self::log_notice(&notice);
        // The outcome of something done in this window: the person waits
        // for it.
        self.post_notice(&notice, true);
    }

    /// A core notice: the core already keeps it in its notifications
    /// (source `core`) and its `notices` channel; logged here.
    fn show_notice(&mut self, notice: Notice) {
        Self::log_notice(&notice);
    }

    fn log_notice(notice: &Notice) {
        match notice {
            Notice::Error(t) => log::error!("{t}"),
            Notice::Warning(t) => log::warn!("{t}"),
            Notice::Info(t) => log::info!("{t}"),
        }
    }

    /// Open a folder, or a file together with its parent folder.
    fn open_path(&mut self, path: &Path) {
        let (folder, file) = if path.is_file() {
            (self.ide.project_root_for(path), Some(path.to_path_buf()))
        } else {
            (path.to_path_buf(), None)
        };
        // The folder being left keeps its arrangement.
        self.save_session(true);
        match self.ide.open_workspace(&folder) {
            Ok(()) => {
                let root = self.ide.workspace().map(|w| w.root().to_path_buf());
                if let Err(err) = self.shell.layouts.switch(root.as_deref()) {
                    self.notify(Notice::Warning(format!(
                        "The layout could not be saved: {err}"
                    )));
                }
                self.shell.groups = Default::default();
                self.shell.closed.clear();
                self.views.clear();
                self.shell.restored = Default::default();
                self.shell.navigation = Default::default();
                self.explorer = explorer_for(&self.shell.layout().options);
                let editors = self.ide.restores_editor_session();
                self.restore_folder_session(editors);
                if let Some(file) = file {
                    self.open_file(&file);
                }
                if !self.ide.recoverable().is_empty() {
                    self.offer_dialog(Dialog::Recovery);
                }
            }
            Err(err) => self.notify(Notice::Error(err.to_string())),
        }
    }

    /// Files dropped on the window open in tabs (at most
    /// [`MAX_DROPPED_FILES`] at a time); a folder opens as the workspace
    /// when none is open.
    fn open_dropped(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let (folders, files): (Vec<_>, Vec<_>) = dropped.into_iter().partition(|p| p.is_dir());
        if files.len() > MAX_DROPPED_FILES {
            self.notify(Notice::Warning(format!(
                "Opened the first {MAX_DROPPED_FILES} of {} dropped files",
                files.len()
            )));
        }
        for file in files.iter().take(MAX_DROPPED_FILES) {
            self.open_file(file);
        }
        if let Some(folder) = folders.first() {
            if self.ide.workspace().is_none() && files.is_empty() {
                self.open_path(folder);
            } else {
                self.notify(Notice::Info(
                    "Folders dropped on the window are not opened while a workspace is open: use Open Folder".into(),
                ));
            }
        }
    }

    /// Open without blocking the frame: the file is read in the background
    /// and shown when `poll` reports it.
    fn open_file(&mut self, path: &Path) {
        if self.ide.opens_as_picture(path) || self.ide.opens_as_font(path) {
            self.inspect_artifact_path(path);
            return;
        }
        match self.ide.open_file_async(path) {
            Ok(OpenRequest::Existing(id)) => self.show_document(id),
            Ok(OpenRequest::Started) => {}
            Err(err) => self.notify(Notice::Error(err.to_string())),
        }
    }

    /// Ctrl+S: write in the background; typing continues meanwhile. With
    /// format on save on for the language and a server that formats, the
    /// file is formatted first (the save happens whatever it answers).
    fn save_in_background(&mut self, id: DocumentId) {
        #[cfg(feature = "remote-experiment")]
        if self.save_elsewhere(id) {
            return;
        }
        if self.ide.document(id).is_some_and(|d| d.untitled) {
            self.open_save_as(id);
            return;
        }
        if let Err(err) = self.ide.save_formatted_async(id) {
            self.notify(Notice::Error(err.to_string()));
        }
    }

    /// The document of the active editor group's active tab.
    pub(crate) fn active(&self) -> Option<DocumentId> {
        self.shell.active().or_else(|| self.comparison_document())
    }

    /// The document the chat works on: the active one, else the one last
    /// active (a conversation tab may be in front of it).
    pub(crate) fn chat_document(&self) -> Option<DocumentId> {
        self.active().or(self
            .last_document
            .filter(|d| self.ide.document(*d).is_some()))
    }

    /// Indexing goes to the active editor first, then the other groups'
    /// editors on screen (P4-004). The core ignores an unchanged focus.
    fn follow_indexing_focus(&mut self) {
        let path = |doc: Option<DocumentId>| {
            doc.and_then(|d| self.ide.document(d))
                .map(|d| d.path.clone())
        };
        let active = path(self.active());
        let visible: Vec<PathBuf> = self
            .shell
            .groups
            .groups
            .iter()
            .filter_map(|g| path(g.active.and_then(TabKey::document)))
            .collect();
        self.ide.set_indexing_focus(active.as_deref(), &visible);
    }

    pub(crate) fn show_document(&mut self, id: DocumentId) {
        self.shell.open(id);
        self.views.entry(id).or_default().scroll_to_caret = true;
    }

    /// Close the active group's tab of `id`; the document closes in the
    /// core when no other group shows it.
    fn close_document(&mut self, id: DocumentId, force: bool) {
        let group = self.shell.groups.active;
        let key = TabKey::Document(id);
        let group = if self.shell.groups.groups[group].tabs.contains(&key) {
            group
        } else {
            self.shell
                .groups
                .groups
                .iter()
                .position(|g| g.tabs.contains(&key))
                .unwrap_or(group)
        };
        self.close_tab(group, id, force);
    }

    fn close_tab(&mut self, group: usize, id: DocumentId, force: bool) {
        let elsewhere = self
            .shell
            .groups
            .groups
            .iter()
            .enumerate()
            .any(|(i, g)| i != group && g.tabs.contains(&TabKey::Document(id)));
        if elsewhere {
            self.shell.close_tab(group, id, None);
            return;
        }
        let path = self
            .ide
            .document(id)
            .filter(|d| !d.untitled)
            .map(|d| d.path.clone());
        match self.ide.close_document(id, force) {
            Ok(()) => {
                self.shell.close_tab(group, id, path);
                self.views.remove(&id);
            }
            Err(_) => self.dialog = Some(Dialog::ConfirmClose(id)),
        }
    }

    fn save(&mut self, id: DocumentId) -> bool {
        #[cfg(feature = "remote-experiment")]
        if self.save_elsewhere(id) {
            // The answer comes from another computer: not closed before it.
            self.notify(Notice::Info(
                "The file is being saved where it is. Close it once it is saved.".into(),
            ));
            return false;
        }
        match self.ide.save(id) {
            Ok(()) => true,
            Err(SaveError::Conflict { external, .. }) => {
                self.dialog = Some(Dialog::SaveConflict { id, external });
                false
            }
            Err(err) => {
                self.notify(Notice::Error(err.to_string()));
                false
            }
        }
    }

    /// Compare with Saved: the file on disk against the editor's text, as
    /// a comparison tab with the core's hunks (the same view and diff as
    /// version control, NF-028). A file outside the open folders falls
    /// back to the two texts side by side.
    fn open_compare(&mut self, id: DocumentId) {
        let path = self.ide.document(id).map(|d| d.path.clone());
        if let Some(path) = path
            && self.open_saved_comparison(path)
        {
            return;
        }
        match self.ide.disk_text(id) {
            Ok(disk) => {
                let mine = self
                    .ide
                    .document(id)
                    .map(|d| d.text.text())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::Compare {
                    id,
                    title: "Compare with disk".into(),
                    left: "On disk".into(),
                    disk,
                    mine,
                });
            }
            Err(err) => self.notify(Notice::Error(err.to_string())),
        }
    }

    fn open_save_as(&mut self, id: DocumentId) {
        let input = self
            .ide
            .document(id)
            .map(|d| {
                if d.untitled {
                    // Suggest the open folder for a new file.
                    self.ide
                        .workspace()
                        .map(|w| w.root().join(d.file_name()).display().to_string())
                        .unwrap_or_default()
                } else {
                    d.path.display().to_string()
                }
            })
            .unwrap_or_default();
        self.dialog = Some(Dialog::SaveAs { id, input });
    }

    fn ask_name(&mut self, kind: NameKind, path: PathBuf) {
        let input = match kind {
            NameKind::Rename => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            NameKind::NewFile | NameKind::NewFolder => String::new(),
            NameKind::MoveWithReferences => self
                .ide
                .owner_root(&path)
                .and_then(|w| path.strip_prefix(w.root()).ok())
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default(),
        };
        self.dialog = Some(Dialog::Name { kind, path, input });
    }

    fn ask_delete(&mut self, path: PathBuf) {
        let unsaved = self
            .ide
            .documents()
            .any(|d| d.path.starts_with(&path) && d.is_dirty());
        self.dialog = Some(Dialog::ConfirmDelete { path, unsaved });
    }

    /// Workspace-relative paths a proposal changes (for the agent).
    fn proposal_files(&self, proposal: &ide_core::transaction::EditProposal) -> Vec<String> {
        ide_core::ai_session::AiSession::proposal_files(&self.ide, proposal)
    }

    /// No one watches a measurement run: dialogs are refused (NF-024).
    fn unattended(&self) -> bool {
        self.perf.startup || self.perf.idle_memory.is_some() || self.perf.typing.is_some()
    }

    /// Show a dialog raised by an event: at once when none is open, else
    /// after the open one closes; refused in unattended runs.
    fn offer_dialog(&mut self, dialog: Dialog) {
        use ide_workbench::model::dialogs::Offer;
        let unattended = self.unattended();
        if let Offer::Refused(why) = self.waiting.offer(&mut self.dialog, dialog, unattended) {
            log::info!("dialog refused: {}", why.text());
            if !unattended {
                self.notify(Notice::Warning(format!(
                    "A question was not shown: {}",
                    why.text()
                )));
            }
        }
    }

    /// Show a proposal for review, or say why it cannot apply. A
    /// refactoring opens the Refactoring Preview tool window (P4-013), and
    /// so does what the person had made when it adds folders or takes files
    /// away: the dialog shows edits only, and those need a review too.
    fn review(&mut self, proposal: ide_core::transaction::EditProposal) {
        let own = proposal.source == ide_core::transaction::ProposalSource::User;
        if proposal.kind.is_refactoring() || (own && !proposal.resources.is_empty()) {
            self.preview_refactoring(proposal);
            return;
        }
        match self.ide.preview_proposal(&proposal) {
            Ok(preview) if preview.is_empty() => {
                self.notify(Notice::Info("Nothing to change".into()));
            }
            Ok(preview) => {
                self.offer_dialog(Dialog::Review(Box::new(Review::new(proposal, preview))));
            }
            Err(conflicts) => self.notify(Notice::Warning(format!(
                "The change cannot be applied: {}",
                conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            ))),
        }
    }

    fn find_action(&mut self, action: FindAction) {
        let Some(doc) = self.active() else { return };
        let query = self.find.fields.query();
        let replacement = self.find.fields.replacement.clone();
        let result = match action {
            FindAction::Next => self.ide.find_next(doc, &query, false).map(|_| ()),
            FindAction::Previous => self.ide.find_next(doc, &query, true).map(|_| ()),
            FindAction::Replace => self.ide.replace_next(doc, &query, &replacement).map(|_| ()),
            FindAction::ReplaceAll => self
                .ide
                .replace_all(doc, &query, &replacement)
                .map(|n| self.notify(Notice::Info(format!("Replaced {n}")))),
            FindAction::Close => {
                self.find.open = false;
                // Back to the editor, as the WebView find bar does.
                if let Some(active) = self.active() {
                    self.views.entry(active).or_default().request_focus = true;
                }
                Ok(())
            }
        };
        match result {
            Ok(()) => {
                self.views.entry(doc).or_default().scroll_to_caret = true;
            }
            Err(err) => self.notify(Notice::Warning(err)),
        }
    }

    /// Search Everywhere's hand-over: workspace search for `pattern`.
    pub(super) fn search_for(&mut self, pattern: &str) {
        self.show_view("search");
        if let Err(err) = self.search.search_for(&mut self.ide, pattern) {
            self.notify(Notice::Warning(err));
        }
    }

    fn search_panel(&mut self, ui: &mut egui::Ui) {
        use crate::search_ui::SearchAction;
        if self.ide.roots().is_empty() {
            ui.weak("Open a folder to search its files.");
            return;
        }
        // Shown: keep the results current (files edited or changed on disk
        // are read again in the background) and the history at hand.
        if matches!(
            self.ide.search_freshness(),
            ide_core::search::SearchFreshness::Changed(_)
        ) && let Err(err) = self.search.refresh(&mut self.ide)
        {
            self.notify(Notice::Warning(err));
        }
        self.search.memory(&mut self.ide);
        if self.search.structural.on {
            self.search.structural.saved(&mut self.ide);
            self.search.structural.server_offered =
                ide_workbench::model::structural::Structural::server_available(
                    &self.ide,
                    self.active(),
                );
        }
        let Some(action) =
            crate::search_ui::show(ui, &mut self.search, &mut self.labels, &self.ide)
        else {
            return;
        };
        match action {
            SearchAction::Run => {
                let active =
                    ide_workbench::model::search::ActiveEditor::of(&self.ide, self.active());
                if let Err(err) = self.search.run_in(&mut self.ide, &active) {
                    self.notify(Notice::Warning(err));
                }
            }
            SearchAction::Refresh => {
                if let Err(err) = self.search.refresh(&mut self.ide) {
                    self.notify(Notice::Warning(err));
                }
            }
            SearchAction::UseHistory(i) => {
                let entry = self
                    .search
                    .memory
                    .as_ref()
                    .and_then(|(h, _)| h.get(i).cloned());
                if let Some(entry) = entry {
                    self.search.use_history(&entry);
                }
            }
            SearchAction::ClearHistory => {
                self.ide.clear_search_history();
                self.search.forget_memory();
            }
            SearchAction::UseSet(i) => {
                let set = self
                    .search
                    .memory
                    .as_ref()
                    .and_then(|(_, s)| s.get(i).cloned());
                if let Some(set) = set {
                    self.search.use_set(&set);
                }
            }
            SearchAction::SaveSet => {
                let name = self.search.set_name.trim().to_owned();
                match self.search.save_set(&mut self.ide, &name) {
                    Ok(()) => {
                        self.search.set_name.clear();
                        self.search.forget_memory();
                        self.notify(Notice::Info(format!("Saved the set {name}")));
                    }
                    Err(err) => self.notify(Notice::Warning(err)),
                }
            }
            SearchAction::DeleteSet(name) => {
                self.ide.delete_search_set(&name);
                self.search.forget_memory();
            }
            SearchAction::Cancel => self.search.cancel(&mut self.ide),
            SearchAction::Mode(on) => {
                self.search.structural.on = on;
                self.search.focus = true;
            }
            SearchAction::StructuralRun => {
                let active =
                    ide_workbench::model::search::ActiveEditor::of(&self.ide, self.active());
                let doc = self.active();
                let scope = self.search.fields.scope;
                if let Err(err) = self
                    .search
                    .structural
                    .run(&mut self.ide, scope, &active, doc)
                {
                    self.notify(Notice::Warning(err));
                }
            }
            SearchAction::StructuralCancel => self.search.structural.cancel(&mut self.ide),
            SearchAction::StructuralReplace => match self.search.structural.replace(&self.ide) {
                Ok(proposal) => self.review(proposal),
                Err(err) => self.notify(Notice::Warning(err)),
            },
            SearchAction::UseQuery(i) => {
                let query = self
                    .search
                    .structural
                    .saved
                    .as_ref()
                    .and_then(|q| q.get(i).cloned());
                if let Some(query) = query
                    && let Err(err) = self.search.structural.use_saved(&mut self.ide, &query)
                {
                    self.notify(Notice::Warning(err));
                }
            }
            SearchAction::SaveQuery(kind) => {
                let doc = self.active();
                match self.search.structural.save(&mut self.ide, kind, doc) {
                    Ok(name) => self.notify(Notice::Info(format!("Saved the query {name}"))),
                    Err(err) => self.notify(Notice::Warning(err)),
                }
            }
            SearchAction::DeleteQuery(name) => {
                self.search.structural.delete_saved(&mut self.ide, &name);
            }
            SearchAction::Toggle(toggle) => {
                if let Err(err) = self.search.toggle(&mut self.ide, toggle) {
                    self.notify(Notice::Warning(err));
                }
            }
            SearchAction::Open(open) => match self.ide.open_file(&open.path) {
                Ok(doc) => {
                    self.show_document(doc);
                    self.ide
                        .go_to_line(doc, open.line + 1, Some(open.column + 1));
                    let view = self.views.entry(doc).or_default();
                    view.scroll_to_caret = true;
                }
                Err(err) => self.notify(Notice::Error(err.to_string())),
            },
            SearchAction::Replace(only) => match self.search.replace(&self.ide, only.as_deref()) {
                Ok(proposal) => self.review(proposal),
                Err(err) => self.notify(Notice::Warning(err)),
            },
        }
    }

    /// Surround With: pick a surround template for the active editor's
    /// selection (the editor wraps it on the next frame).
    fn surround_with(&mut self) {
        let Some(doc) = self.active() else {
            return;
        };
        if self
            .ide
            .document(doc)
            .is_none_or(|d| d.selection.is_empty())
        {
            self.notify(Notice::Info("Select the text to surround first".into()));
            return;
        }
        if !self.ide.templates_for(doc).iter().any(|t| t.surround) {
            self.notify(Notice::Info(
                "No surround templates for this language".into(),
            ));
            return;
        }
        self.dialog = Some(Dialog::Surround(doc, Picker::default()));
    }

    /// Toggle comments in the focused editor with its language's tokens
    /// (P4-023); a language that declares none says so.
    fn toggle_comment(&mut self, kind: ide_editor_view::CommentKind, ctx: &egui::Context) {
        let Some(doc) = self.active() else {
            self.notify(Notice::Info("Open a file first".into()));
            return;
        };
        let comments = self.ide.document(doc).and_then(|d| {
            self.ide
                .languages()
                .get(&d.language)
                .and_then(|l| l.comments.clone())
        });
        let tokens = comments.map(|c| ide_editor_view::CommentTokens {
            line: c.line,
            block: c.block,
        });
        let usable = tokens.as_ref().is_some_and(|t| match kind {
            ide_editor_view::CommentKind::Line => t.line.is_some() || t.block.is_some(),
            ide_editor_view::CommentKind::Block => t.block.is_some(),
        });
        let Some(tokens) = tokens.filter(|_| usable) else {
            let what = match kind {
                ide_editor_view::CommentKind::Line => "comments",
                ide_editor_view::CommentKind::Block => "block comments",
            };
            self.notify(Notice::Info(format!(
                "This file's language declares no {what}"
            )));
            return;
        };
        let view = self.views.entry(doc).or_default();
        view.scripted
            .push(ide_editor_view::Action::Comment(kind, tokens));
        view.request_focus = true;
        ctx.request_repaint();
    }

    fn run_command(&mut self, id: &str, ctx: &egui::Context) {
        if let Some(kind) = ide_workbench::model::shell::comment_command(id) {
            self.toggle_comment(kind, ctx);
            return;
        }
        if let Some(op) = ide_workbench::model::shell::line_command(id) {
            // The focused editor computes the edit from its own text, on
            // the next frame, through the same path as its keys.
            if let Some(doc) = self.active() {
                let view = self.views.entry(doc).or_default();
                view.scripted.push(ide_editor_view::Action::Lines(op));
                view.request_focus = true;
            }
            ctx.request_repaint();
            return;
        }
        if id == ide_core::commands::ids::SHOW_ARCHITECTURE {
            // The core asks for the model; the window lists it (P4-031).
            match self.ide.execute_command(id, self.active()) {
                Err(err) => self.notify(Notice::Info(err)),
                Ok(_) => {
                    let projects = self.ide.dependency_projects();
                    // One project alone has no references to others.
                    let scope = match projects.as_slice() {
                        [one]
                            if !self.ide.architecture_offered()
                                && matches!(
                                    self.ide.projects(),
                                    ide_core::ProjectsState::Ready(_)
                                ) =>
                        {
                            Scope::Project(one.id.clone())
                        }
                        _ => Scope::Workspace { packages: false },
                    };
                    self.show_graph_of(scope);
                }
            }
            ctx.request_repaint();
            return;
        }
        if id == ide_core::commands::ids::PROJECT_SHOW_FRAMEWORKS {
            // The native window lists the report (P4-020).
            let path = self
                .active()
                .and_then(|d| self.ide.document(d))
                .map(|d| d.path.clone());
            let project = path
                .as_deref()
                .and_then(|p| self.ide.framework_project_of(p));
            match (path, project) {
                (None, _) => self.notify(Notice::Info("Open a file of the project first".into())),
                (Some(_), None) => self.notify(Notice::Info(
                    "The current file belongs to no project".into(),
                )),
                (Some(_), Some(project)) => match self.ide.request_framework_facts(&project) {
                    Ok(()) => self.show_view(ide_workbench::model::frameworks::FRAMEWORKS_VIEW),
                    Err(err) => self.notify(Notice::Info(err)),
                },
            }
            ctx.request_repaint();
            return;
        }
        if id == ide_core::commands::ids::INSPECT_QUERIES {
            // The native window lists the facts (ADR 0108 stage 2).
            match self.active().map(|doc| self.ide.inspect_queries(doc)) {
                None => self.notify(Notice::Info("Open a file first".into())),
                Some(Ok(())) => self.show_view(ide_workbench::model::queries::QUERIES_VIEW),
                Some(Err(err)) => self.notify(Notice::Info(err)),
            }
            ctx.request_repaint();
            return;
        }
        if let Some(kind) = hierarchy_kind(id) {
            // The native window shows hierarchies as a tree (P4-012).
            match self.active() {
                Some(doc) => match self.ide.open_hierarchy(doc, kind) {
                    Ok(()) => self.show_view(ide_workbench::model::hierarchy::HIERARCHY_VIEW),
                    Err(err) => self.notify(Notice::Info(err)),
                },
                None => self.notify(Notice::Info("Open a file first".into())),
            }
            ctx.request_repaint();
            return;
        }
        if id == "editor.surroundWith" {
            self.surround_with();
            ctx.request_repaint();
            return;
        }
        if let Some(clip) = match id {
            "edit.cut" => Some(Ok(editor_host::Clip::Cut)),
            "edit.copy" => Some(Ok(editor_host::Clip::Copy)),
            "edit.paste" => Some(crate::clipboard::system_text().map(editor_host::Clip::Paste)),
            _ => None,
        } {
            match (self.active(), clip) {
                (Some(doc), Ok(clip)) => {
                    let view = self.views.entry(doc).or_default();
                    view.clipboard = Some(clip);
                    view.request_focus = true;
                }
                (_, Err(err)) => self.notify(Notice::Warning(format!(
                    "Could not read the clipboard: {err}"
                ))),
                (None, Ok(_)) => {}
            }
            ctx.request_repaint();
            return;
        }
        if id == "schema.download" {
            match self
                .active()
                .and_then(|doc| Some((doc, self.ide.schema_status(doc)?.downloadable?)))
            {
                Some((doc, url)) => self.dialog = Some(Dialog::ConfirmSchemaDownload { doc, url }),
                None => self.notify(Notice::Info("This file has no schema to download".into())),
            }
            ctx.request_repaint();
            return;
        }
        if id == "editor.codeLensActions" {
            if let Some(doc) = self.active()
                && let Some(d) = self.ide.document(doc)
            {
                let line = d.text.char_to_position(d.selection.head).line;
                self.code_lenses(doc, line, false);
            }
            ctx.request_repaint();
            return;
        }
        if id == "editor.changeColour" {
            self.change_colour_at_caret();
            ctx.request_repaint();
            return;
        }
        if id == "editor.inspectCharacters" {
            self.inspect_characters_at_caret();
            ctx.request_repaint();
            return;
        }
        if id == "editor.explainNumber" {
            self.explain_number_at_caret();
            ctx.request_repaint();
            return;
        }
        if id == "view.toggleStickyScroll" {
            self.editor.sticky = !self.editor.sticky;
            ctx.request_repaint();
            return;
        }
        if let Some(command) = ide_workbench::model::folding::fold_command(id) {
            if let Some(doc) = self.active() {
                let view = self.views.entry(doc).or_default();
                view.fold_commands.push(command);
                view.request_focus = true;
            }
            ctx.request_repaint();
            return;
        }
        if self.run_shell_command(id) {
            ctx.request_repaint();
            return;
        }
        if self.run_http_command(id, ctx)
            || self.run_hosting_command(id)
            || self.run_documentation_command(id, ctx)
            || self.run_frontend_command(id, ctx)
            || self.run_ai_workbench_command(id)
            || self.run_markers_command(id)
            || self.run_api_command(id)
            || self.run_json_schema_command(id)
            || self.run_snapshots_command(id)
            || self.run_build_reports_command(id)
            || self.run_generated_code_command(id)
            || self.run_injection_command(id)
            || self.run_components_command(id)
            || self.run_style_sheets_command(id)
            || self.run_accessibility_command(id)
            || self.run_gherkin_command(id)
            || self.run_localization_command(id)
            || self.run_binary_explorer_command(id)
            || self.run_memory_layout_command(id)
            || self.run_crash_lab_command(id, ctx)
            || self.run_code_health_command(id)
            || self.run_documentation_checks_command(id)
            || self.run_migrations_command(id)
            || self.run_hex_command(id)
            || self.run_test_lab_command(id)
            || self.run_architecture_command(id)
            || self.run_data_tools_command(id)
            || self.run_regex_play_command(id)
            || self.run_cron_studio_command(id)
            || self.run_smart_paste_command(id)
            || self.run_clipboard_history_command(id)
            || self.run_ignore_files_command(id)
            || self.run_file_templates_command(id)
            || self.run_image_command(id)
            || self.run_font_command(id)
            || self.run_table_command(id)
            || self.run_bookmarks_command(id)
            || self.run_scratchpads_command(id)
        {
            return;
        }
        let previewed = self.ide.ai().preview().map(|p| p.id);
        match id {
            "workspace.addFolder" => {
                if let Some(folder) = rfd::FileDialog::new().pick_folder()
                    && let Err(err) = self.ide.add_roots(vec![folder])
                {
                    self.notify(Notice::Error(err.to_string()));
                }
            }
            "workspace.openFile" => {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Sorite workspace", &["sorite-workspace"])
                    .pick_file()
                    && let Err(err) = self.ide.open_workspace_definition(&file)
                {
                    self.notify(Notice::Error(err.to_string()));
                }
            }
            "workspace.saveAs" => {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Sorite workspace", &["sorite-workspace"])
                    .set_file_name("workspace.sorite-workspace")
                    .save_file()
                    && let Err(err) = self.ide.save_workspace_definition(&file)
                {
                    self.notify(Notice::Error(err));
                }
            }
            ids::OPEN_FOLDER => {
                let input = self
                    .ide
                    .workspace()
                    .map(|w| w.root().display().to_string())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::OpenFolder { input });
            }
            ids::SAVE => {
                if let Some(doc) = self.active() {
                    self.save_in_background(doc);
                }
            }
            ids::SAVE_AS => {
                if let Some(doc) = self.active() {
                    self.open_save_as(doc);
                }
            }
            ids::CLOSE => {
                if let Some(doc) = self.active() {
                    self.close_document(doc, false);
                } else if let Some(TabKey::Contributed(tab)) = self.shell.active_tab() {
                    let group = self.shell.groups.active;
                    self.close_contributed_tab(group, tab, false);
                }
            }
            ids::COMMAND_PALETTE => self.open_palette(Palette::commands()),
            ids::NEW_FILE => {
                let id = self.ide.new_untitled();
                self.show_document(id);
            }
            ids::MOVE_WITH_REFERENCES => {
                let Some(path) = self
                    .active()
                    .and_then(|d| self.ide.document(d))
                    .filter(|d| !d.untitled)
                    .map(|d| d.path.clone())
                else {
                    self.notify(Notice::Info("Open a saved file first".into()));
                    return;
                };
                match self.ide.file_move_availability(&path) {
                    Ok(()) => self.ask_name(NameKind::MoveWithReferences, path),
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            ids::RENAME_FILE | ids::DELETE_FILE => {
                let Some(path) = self
                    .active()
                    .and_then(|d| self.ide.document(d))
                    .filter(|d| !d.untitled)
                    .map(|d| d.path.clone())
                else {
                    self.notify(Notice::Info("Open a saved file first".into()));
                    return;
                };
                if id == ids::RENAME_FILE {
                    self.ask_name(NameKind::Rename, path);
                } else {
                    self.ask_delete(path);
                }
            }
            ids::RECOVER => {
                if self.ide.recoverable().is_empty() {
                    self.notify(Notice::Info(
                        "There are no unsaved changes to recover".into(),
                    ));
                } else {
                    self.dialog = Some(Dialog::Recovery);
                }
            }
            ids::FIND | ids::REPLACE => {
                if let Some(TabKey::Bytes(_)) = self.shell.active_tab() {
                    self.hex.focus = Some(hex_ui::Field::Find);
                } else if self.active().is_some() {
                    self.find.open = true;
                    self.find.replace = id == ids::REPLACE;
                    self.find.focus = true;
                    if let Some(text) = self.active().and_then(|d| self.ide.selected_text(d))
                        && !text.contains('\n')
                    {
                        self.find.fields.pattern = text;
                    }
                }
            }
            ids::QUICK_OPEN => self.open_quick_open(""),
            ids::GO_TO_LINE => {
                if let Some(TabKey::Bytes(_)) = self.shell.active_tab() {
                    self.hex.focus = Some(hex_ui::Field::GoTo);
                } else if self.active().is_some() {
                    self.dialog = Some(Dialog::GoToLine {
                        input: String::new(),
                    });
                }
            }
            ids::UNDO_TRANSACTION => match self
                .ide
                .transactions()
                .last()
                .map(|t| (t.id, t.title.clone()))
            {
                Some((tx, title)) => match self.ide.undo_change(tx) {
                    Ok(()) => self.notify(Notice::Info(format!("Undid “{title}”"))),
                    Err(conflicts) => self.notify(Notice::Warning(format!(
                        "Cannot undo “{title}”: {}",
                        conflicts
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("; ")
                    ))),
                },
                None => self.notify(Notice::Info("No multi-file change to undo".into())),
            },
            ids::REDO_TRANSACTION => match self
                .ide
                .undone_transactions()
                .last()
                .map(|t| (t.id, t.title.clone()))
            {
                Some((tx, title)) => match self.ide.redo_transaction(tx) {
                    Ok(()) => self.notify(Notice::Info(format!("Redid “{title}”"))),
                    Err(conflicts) => self.notify(Notice::Warning(format!(
                        "Cannot redo “{title}”: {}",
                        conflicts
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("; ")
                    ))),
                },
                None => self.notify(Notice::Info("No multi-file change to redo".into())),
            },
            ids::SAVE_TRANSACTION => match self
                .ide
                .transactions()
                .last()
                .map(|t| (t.id, t.title.clone()))
            {
                Some((tx, title)) => match self.ide.save_transaction(tx) {
                    Ok(()) => self.notify(Notice::Info(format!("Saving “{title}” as one change…"))),
                    Err(conflicts) => self.notify(Notice::Warning(format!(
                        "Cannot save “{title}”: {}",
                        conflicts
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("; ")
                    ))),
                },
                None => self.notify(Notice::Info("No multi-file change to save".into())),
            },
            ids::CANCEL_TRANSACTION_SAVE => {
                let running = self
                    .ide
                    .transactions()
                    .iter()
                    .rev()
                    .map(|t| t.id)
                    .find(|t| self.ide.transaction_saving(*t));
                match running {
                    Some(tx) => {
                        self.ide.cancel_transaction_save(tx);
                        self.notify(Notice::Info(
                            "Cancelling: files already written are put back".into(),
                        ));
                    }
                    None => self.notify(Notice::Info("No multi-file change is being saved".into())),
                }
            }
            ids::INTERRUPTED_CHANGES => self.dialog = Some(Dialog::InterruptedChanges),
            ids::RUN_TASK => {
                self.discover_tasks();
                if self.ide.task_configs().is_empty() {
                    self.show_view("tasks");
                    self.notify(Notice::Info(
                        "No tasks yet; add a command in the Tasks panel".into(),
                    ));
                } else {
                    self.dialog = Some(Dialog::RunTask(Picker::default()));
                }
            }
            ids::BUILD_TASK | ids::TEST_TASK | ids::CHOOSE_BUILD_TASK | ids::CHOOSE_TEST_TASK => {
                self.discover_tasks();
                let action = if matches!(id, ids::BUILD_TASK | ids::CHOOSE_BUILD_TASK) {
                    ide_core::languages::provider::TaskAction::Build
                } else {
                    ide_core::languages::provider::TaskAction::Test
                };
                let file = self
                    .active()
                    .and_then(|d| self.ide.document(d))
                    .map(|d| d.path.clone());
                let choose = matches!(id, ids::CHOOSE_BUILD_TASK | ids::CHOOSE_TEST_TASK);
                match self.ide.task_for_action(action, file.as_deref()) {
                    ActionTask::None => self.notify(Notice::Warning(format!(
                        "no {} task is configured",
                        action.label().to_lowercase()
                    ))),
                    ActionTask::Run(task) if !choose => self.run_task(&task),
                    _ => {
                        self.dialog = Some(Dialog::ChooseTask {
                            action,
                            file,
                            picker: Picker::default(),
                        });
                    }
                }
            }
            ids::CONFIGURE_TASKS => {
                self.discover_tasks();
                self.show_view("tasks");
                let draft = self
                    .tasks
                    .model
                    .selected
                    .as_ref()
                    .and_then(|t| self.ide.task_config(t))
                    .map_or_else(TaskDraft::new_custom, TaskDraft::from_config);
                self.dialog = Some(Dialog::TaskEditor(Box::new(draft)));
            }
            ids::NEW_TERMINAL => self.new_terminal(),
            ids::DEBUG_START => match debug_model::start_or_continue(&self.ide) {
                debug_model::F5::Continue => self.debug_action(DebugAction::Continue),
                debug_model::F5::Nothing => self.show_view("debug"),
                // With run configurations, F5 debugs the selected one.
                debug_model::F5::Start
                    if self
                        .ide
                        .selected_run_configuration()
                        .is_some_and(|e| e.config.kind.debuggable()) =>
                {
                    self.start_configuration(ids::DEBUG_SELECTED)
                }
                debug_model::F5::Start => {
                    self.show_view("debug");
                    self.discover_tasks();
                    let targets = self.debug_targets();
                    let target = self
                        .debug
                        .model
                        .target
                        .clone()
                        .filter(|t| targets.contains(t))
                        .or_else(|| targets.first().cloned());
                    match target {
                        Some(target) => self.debug_action(DebugAction::Start(target)),
                        None => self.notify(Notice::Info(
                            "Nothing to debug yet: build a project or open a Python file".into(),
                        )),
                    }
                }
            },
            ids::DEBUG_STOP => self.debug_action(DebugAction::Stop),
            // The toolbar's Run, Stop and Rerun are the core's commands
            // (Phase 3 018). Until the native run configurations (after
            // NF-018), a workspace without a configuration runs the
            // toolbar's selected target as before (UI-005); with one, the
            // command goes to the core below. Delete these three arms when
            // the toolbar adopts run configurations.
            ids::RUN_SELECTED if self.ide.selected_run_configuration().is_none() => {
                self.run_start()
            }
            ids::RUN_SELECTED | ids::RUN_RERUN | ids::DEBUG_SELECTED
                if self.ide.selected_run_configuration().is_some() =>
            {
                self.start_configuration(id)
            }
            ids::EDIT_CONFIGURATIONS => {
                self.dialog = Some(Dialog::RunConfigurations(Box::new(
                    ide_workbench::model::run_configs::Editor::open(&self.ide),
                )))
            }
            ids::SELECT_CONFIGURATION => self.toolbar_open = Some(Slot::Target),
            ids::RUN_STOP if !self.core_run_going() => self.run_stop(),
            ids::RUN_RERUN if self.ide.selected_run_configuration().is_none() => {
                self.run_stop();
                self.run_start();
            }
            "search.everywhere" => self.open_palette(Palette::everywhere(Category::All, "")),
            toolbar::MENU => self.toolbar_open = Some(Slot::Menu),
            toolbar::PROJECTS => self.toolbar_open = Some(Slot::Project),
            toolbar::BRANCHES => self.toolbar_open = Some(Slot::Branch),
            "vcs.history" => self.show_repository_history(),
            "markdown.preview" => self.open_markdown_preview(),
            "vcs.fileHistory" => {
                if let Some(path) = self
                    .active()
                    .and_then(|d| self.ide.document(d))
                    .map(|d| d.path.clone())
                {
                    let _ = self.open_history(&path, false);
                }
            }
            "vcs.annotate" => self.toggle_annotations(),
            "extensions.installPackage" => self.pick_extension_package(),
            "extensions.showProfiles" => self.show_extension_profiles(),
            "vcs.lineChange" => self.show_line_change_at_caret(),
            "dependencies.atCaret" => self.show_requirement_at_caret(),
            "coverage.atCaret" => self.show_coverage_at_caret(),
            "coverage.next" => self.go_to_missed(true),
            "coverage.previous" => self.go_to_missed(false),
            "editor.pictureAtCaret" => self.show_picture_at_caret(),
            "vcs.symbolHistory" => self.show_symbol_history(),
            "vcs.merge" => {
                if let Some(path) = self
                    .active()
                    .and_then(|d| self.ide.document(d))
                    .map(|d| d.path.clone())
                {
                    self.open_merge(&path);
                }
            }
            "vcs.refresh" => self.ide.vcs_refresh(),
            "vcs.operations" => self.pick_vcs_operation(),
            "vcs.openChanges" => {
                if let Some(path) = self.active_path() {
                    self.open_comparison(&path, None);
                }
            }
            "vcs.compareWithRevision" => {
                if let Some(path) = self.active_path() {
                    self.dialog = Some(Dialog::CompareRevision {
                        path,
                        input: String::new(),
                    });
                }
            }
            "vcs.revertChange" => self.revert_change_at_caret(),
            "vcs.nextChange" => self.step_change(true),
            "vcs.previousChange" => self.step_change(false),
            "vcs.nextConflict" => self.step_conflict(true),
            "vcs.previousConflict" => self.step_conflict(false),
            toolbar::SETTINGS => self.open_settings(None),
            "file.compareWithSaved" => {
                if let Some(doc) = self.active() {
                    self.open_compare(doc);
                }
            }
            "view.customizeToolbar" => {
                self.dialog = Some(Dialog::CustomizeToolbar {
                    filter: String::new(),
                });
            }
            "file.compareWithClipboard" => {
                if let Some(doc) = self.active() {
                    let text = crate::clipboard::system_text().ok();
                    self.open_clipboard_comparison(doc, text);
                }
            }
            "view.selectTheme" => {
                self.open_settings(Some(ide_workbench::model::settings::Category::Appearance))
            }
            "view.toolchains" => {
                self.open_settings(Some(ide_workbench::model::settings::Category::Build))
            }
            "run.selectTarget" => self.toolbar_open = Some(Slot::Target),
            "app.openSettings" => {
                let path = self.ide.config_paths().settings();
                if path.is_file() {
                    self.open_file(&path);
                } else {
                    self.notify(Notice::Info(format!(
                        "No settings file yet: settings are the defaults. Create {} to change them.",
                        path.display()
                    )));
                }
            }
            "app.keyboardShortcuts" => {
                self.dialog = Some(Dialog::KeyboardShortcuts {
                    filter: String::new(),
                })
            }
            "app.createProblemReport" => {
                let host = [("Drawn with", self.perf.renderer.clone())];
                let id = self.ide.open_problem_report(&host);
                self.show_document(id);
            }
            ide_core::services::REMOVE_LEFT => self.ide.services_remove_left(),
            ide_core::services::KEEP_LEFT => self.ide.services_keep_left(),
            "app.invalidateCaches" => self.dialog = Some(Dialog::ConfirmInvalidateCaches),
            ids::PROJECT_EVALUATE_MODEL => {
                let path = self
                    .active()
                    .and_then(|d| self.ide.document(d))
                    .map(|d| d.path.clone());
                let found = self
                    .ide
                    .project_to_evaluate(path.as_deref())
                    .and_then(|project| {
                        let consent = self.ide.project_evaluation_consent(&project)?;
                        Some((project, consent))
                    });
                match found {
                    Some((project, consent)) => {
                        self.dialog = Some(Dialog::ConfirmEvaluateProject { project, consent })
                    }
                    None => self.notify(Notice::Info(
                        "Evaluate Project Model: no project here can be evaluated".into(),
                    )),
                }
            }
            "app.exit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            "app.restart" => {
                self.restart = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ids::DEBUG_PAUSE => self.debug_action(DebugAction::Pause),
            ids::DEBUG_STEP_OVER => self.debug_action(DebugAction::StepOver),
            ids::DEBUG_STEP_INTO => self.debug_action(DebugAction::StepIn),
            ids::DEBUG_STEP_OUT => self.debug_action(DebugAction::StepOut),
            ids::TOGGLE_BREAKPOINT => {
                if let Some(doc) = self.active()
                    && let Some((line, _)) = self.ide.caret_display(doc)
                    && let Some(path) = self.ide.document(doc).map(|d| d.path.clone())
                    && let Err(err) = self.ide.toggle_breakpoint(&path, line as u32)
                {
                    self.notify(Notice::Warning(err));
                }
            }
            ids::FOCUS_EDITOR => {
                if let Some(doc) = self.active() {
                    self.views.entry(doc).or_default().request_focus = true;
                }
            }
            ids::TRUST_WORKSPACE => {
                if self.ide.workspace().is_some() {
                    self.dialog = Some(Dialog::ConfirmTrust);
                }
            }
            ids::EXPLAIN_SELECTION => self.ai_command(AiCommand::ExplainSelection),
            ids::AI_EXPLAIN_SYMBOL => self.ai_command(AiCommand::ExplainSymbol),
            ids::AI_EXPLAIN_DIAGNOSTIC => self.ai_command(AiCommand::ExplainDiagnostic),
            ids::AI_SUGGEST_FIX => self.ai_command(AiCommand::SuggestFix),
            ids::AI_GENERATE_TESTS => self.ai_command(AiCommand::GenerateTests),
            ids::AI_REVIEW_CHANGES => self.ai_command(AiCommand::ReviewChanges),
            ids::AI_EXPLAIN_BUILD_FAILURE => self.ai_command(AiCommand::ExplainBuildFailure),
            ids::AI_EXPLAIN_TEST_FAILURE => self.ai_command(AiCommand::ExplainTestFailure),
            ids::AI_EXPLAIN_DEBUGGER => self.ai_command(AiCommand::ExplainDebuggerState),
            ids::AI_EXPLAIN_PREDICTION => self.ai_command(AiCommand::ExplainPrediction),
            ids::AI_DEBUG_FIX => self.ai_command(AiCommand::DebugFix),
            ids::AI_ALLOW_DEBUGGER => self.offer_debugger_sharing(None),
            ids::AI_STOP_DEBUGGER => self.stop_debugger_sharing(),
            ids::AI_AGENT => self.toggle_agent(),
            ids::AI_CHAT => self.open_chat(),
            ids::AI_EDIT_SELECTION => {
                self.dialog = Some(Dialog::AiInstruction {
                    input: String::new(),
                });
            }
            ids::AI_INLINE_SUGGEST => {
                if let Err(message) = self.ensure_ai_service() {
                    self.notify(Notice::Info(format!("AI is not set up. {message}")));
                } else {
                    self.request_inline(true);
                }
            }
            ids::AI_ALLOW_INLINE => {
                if let Err(message) = self.ensure_ai_service() {
                    self.notify(Notice::Info(format!("AI is not set up. {message}")));
                } else {
                    self.offer_inline_opt_in();
                }
            }
            ids::AI_STOP_INLINE => self.stop_inline(),
            ids::MANAGE_EXTENSIONS => self.show_view("extensions"),
            ids::NEW_PROJECT => self.open_new_project(),
            ids::CLONE_PROJECT => self.clone_into_picked_folder(),
            ids::OPEN_RECENT => self.toolbar_open = Some(Slot::Project),
            ids::INSPECT_ARTIFACT => self.inspect_artifact_command(),
            ids::COMPARE_ARTIFACTS => self.compare_artifacts_command(),
            ids::CANCEL_ARTIFACTS => self.cancel_artifacts_command(),
            ids::SHOW_LISTING => self.show_listing_command(),
            _ => match self.ide.execute_command(id, self.active()) {
                Ok(CommandOutcome::Done) => {
                    if let Some(doc) = self.active() {
                        self.views.entry(doc).or_default().scroll_to_caret = true;
                    }
                    // A core-run AI workflow (036) prepares a request: show
                    // its preview, which sends nothing until Send.
                    let prepared = self.ide.ai().preview().map(|p| p.id);
                    if prepared.is_some() && prepared != previewed {
                        self.dialog = prepared.map(|id| Dialog::AiPreview { id });
                    }
                }
                Ok(CommandOutcome::NotHandledByCore) if self.open_contributed(id) => {}
                Ok(CommandOutcome::NotHandledByCore) => {
                    self.notify(Notice::Warning(format!(
                        "command `{id}` is not available here"
                    )));
                }
                Err(message) => self.notify(Notice::Error(message)),
            },
        }
        ctx.request_repaint();
    }

    /// The when-context of a key: who has the keyboard (as drawn last
    /// frame). The macOS menu bar's key equivalents follow it too.
    pub(super) fn key_focus(&self, ctx: &egui::Context) -> ide_workbench::keys::Focus {
        use ide_workbench::keys::Focus;
        let focused = ctx.memory(|m| m.focused());
        if self.dialog.is_some() || self.shell.palette.is_some() {
            Focus::Dialog
        } else if self.terminal.focused {
            Focus::Terminal
        } else if focused.is_some() && focused == self.editor.focused_widget {
            Focus::Editor
        } else if focused.is_some_and(|id| self.find.fields_ids.contains(&id)) {
            Focus::FindBar
        } else if ctx.text_edit_focused() {
            Focus::TextField
        } else {
            Focus::Other
        }
    }

    /// What the menu bar shows besides commands.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn menu_bar_inputs(&self) -> app_menu::BarInputs {
        let available = self.available_views();
        let layout = self.shell.layout();
        let mut views_shown = Vec::new();
        for dock in [Dock::Left, Dock::Right, Dock::Bottom] {
            for v in views::views_in(layout, dock, &|id| available.contains(id)) {
                let shown = views::is_shown(layout, v.id, &|id| available.contains(id));
                views_shown.push((v.id.to_owned(), v.title.to_owned(), shown));
            }
        }
        let current = &self.ide.theme().id;
        app_menu::BarInputs {
            recent: self.shell.layouts.recent().to_vec(),
            views: views_shown,
            themes: self
                .ide
                .themes()
                .iter()
                .map(|t| {
                    (
                        t.id.clone(),
                        ide_workbench::model::tokens::theme_label(t).to_owned(),
                        &t.id == current,
                    )
                })
                .collect(),
            ai: self.ide.settings().ai.as_ref().map(|a| a.enabled),
        }
    }

    /// Carry out a menu bar entry: the same calls as the in-window menu.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn apply_bar_action(&mut self, action: app_menu::Action, ctx: &egui::Context) {
        use app_menu::Action;
        let mut picked = MenuPick::default();
        match action {
            Action::Command(id) => picked.command = Some(id),
            Action::OpenRecent(folder) => picked.recent = Some(folder),
            Action::ToggleView(id) => {
                // The registry's id, as `views` names it.
                picked.view = views::VIEWS.iter().find(|v| v.id == id).map(|v| v.id);
            }
            Action::Theme(id) => {
                if let Err(err) = self.ide.set_theme(&id) {
                    self.notify(Notice::Error(err));
                }
            }
            Action::DevEnvironment => {
                self.open_settings(Some(ide_workbench::model::settings::Category::Build));
            }
            Action::SetAi(on) => self.set_ai_enabled(on),
            Action::RefreshExplorer => picked.refresh = true,
        }
        self.apply_menu_pick(picked, ctx);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        use ide_workbench::keys::{self, Focus, Mods, Platform, Press};
        let focus = self.key_focus(ctx);
        if focus == Focus::Dialog {
            return; // dialogs own the keyboard
        }
        let platform = Platform::current();
        let mut commands = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                // Layout-independent, as `KeyboardEvent.code` in the
                // WebView workbench.
                let key = physical_key.unwrap_or(*key);
                let press = Press::new(
                    key.name(),
                    // egui's `command` is the platform's primary modifier
                    // (some sources set only it).
                    Mods {
                        ctrl: modifiers.ctrl || (platform == Platform::Other && modifiers.command),
                        shift: modifiers.shift,
                        alt: modifiers.alt,
                        meta: modifiers.mac_cmd || (platform == Platform::Mac && modifiers.command),
                    },
                );
                match keys::route(self.keymap.get(&self.ide), &press, focus, platform) {
                    Some(command) => {
                        commands.push(command.to_owned());
                        false
                    }
                    None => true,
                }
            });
        });
        for command in commands {
            #[cfg(target_os = "macos")]
            if let Some(bar) = &mut self.menu_bar {
                bar.note_shortcut(&command);
            }
            self.run_command(&command, ctx);
        }
    }

    /// Mirror the shared menu into the macOS menu bar and carry out what
    /// was picked there (the in-window menu's calls).
    #[cfg(target_os = "macos")]
    fn native_menu_bar(&mut self, ctx: &egui::Context) {
        // AppKit menus can only be made on the process's main thread; the
        // UI tests drive the app from the test harness's threads (and have
        // no application to own a menu bar).
        if cfg!(test) {
            return;
        }
        let mut bar = self
            .menu_bar
            .take()
            .unwrap_or_else(crate::macos_menu::MenuBar::new);
        let keymap = self.keymap.get(&self.ide).clone();
        let items = app_menu::bar(
            &self.ide,
            &keymap,
            &self.command_scene(),
            self.key_focus(ctx),
            &self.menu_bar_inputs(),
        );
        bar.sync(items, &keymap);
        let picks = bar.take_picks();
        self.menu_bar = Some(bar);
        for action in picks {
            self.apply_bar_action(action, ctx);
        }
    }

    fn process_events(&mut self, ctx: &egui::Context) {
        self.rest_api_explorer();
        self.rest_json_schema();
        self.follow_snapshots(ctx);
        if self.ide.build_reports().is_empty() && !self.build_reports.rows().is_empty() {
            // Also when its view is not there to do so: it was switched off.
            self.build_reports.clear();
        }
        self.follow_generated_code();
        self.follow_memory_layout();
        self.follow_crash_lab();
        self.follow_code_health();
        self.follow_documentation_checks();
        self.follow_migrations();
        self.follow_injection();
        self.follow_components();
        self.follow_style_sheets();
        self.follow_accessibility();
        self.follow_gherkin();
        self.follow_localization();
        self.rest_architecture();
        self.rest_bytes();
        self.rest_data_tools();
        self.rest_regex_play();
        self.follow_cron_studio();
        self.follow_smart_paste();
        self.rest_bookmarks();
        self.follow_scratchpads();
        let active = self.active();
        if let Some(wait) = self.ide.follow_table(active, Instant::now()) {
            ctx.request_repaint_after(wait);
        }
        let events = self.ide.poll(Instant::now());
        if let Some(terminal) = self.ide.take_opened_terminal() {
            self.show_view("terminal");
            self.terminal.model.active = Some(terminal);
            self.terminal.model.error = None;
        }
        for page in self.ide.take_run_pages() {
            ctx.open_url(egui::OpenUrl::new_tab(page));
        }
        self.history_context_frame();
        // A saved workspace opened in place of the folders: its own layout.
        if self.ide.workspace_epoch() != self.workspace_epoch {
            self.workspace_epoch = self.ide.workspace_epoch();
            let root = self.ide.workspace().map(|w| w.root().to_path_buf());
            if let Err(err) = self.shell.layouts.switch(root.as_deref()) {
                self.notify(Notice::Warning(format!(
                    "The layout could not be saved: {err}"
                )));
            }
            self.explorer = explorer_for(&self.shell.layout().options);
            self.history = Default::default();
            // A workspace file's own session: project choices always, the
            // editors when nothing is open yet.
            let editors = self.ide.restores_editor_session()
                && self.shell.groups.groups.iter().all(|g| g.tabs.is_empty());
            self.restore_folder_session(editors);
        }
        self.poll_history();
        // New change marks: the editors of those documents ask again.
        let (_, marked) = self.ide.vcs_take_diff_changes();
        for doc in &marked {
            if let Some(view) = self.views.get_mut(doc) {
                view.changes_changed();
            }
        }
        if !marked.is_empty() {
            ctx.request_repaint();
        }
        // What the core changed: built views refresh when next drawn.
        let fx = ide_workbench::model::events::route(
            self.ide.take_invalidations(),
            &mut self.shell.views,
        );
        if fx.notifications {
            self.pull_notifications();
        }
        if fx.appearance {
            // Icons and colours are resolved as they are drawn.
            ctx.request_repaint();
        }
        if fx.kinds.contains("resources") {
            self.resource_monitor.stale();
            ctx.request_repaint();
        }
        // The monitor samples only while its window shows.
        self.follow_resources();
        if fx.kinds.contains("coverage") {
            // Editors read their coverage marks again.
            self.editor.coverage_generation += 1;
        }
        if fx.kinds.contains("tests") {
            // Editors read their run marks again.
            self.editor.tests_generation += 1;
        }
        if fx.kinds.contains("tests") || fx.kinds.contains("coverage") {
            self.tests.stale();
            self.test_lab.stale();
            ctx.request_repaint();
        }
        self.follow_tests();
        self.follow_test_lab();
        // Package operations report through notifications.
        if fx.kinds.contains("dependencies") || fx.notifications {
            self.dependencies.stale();
        }
        self.follow_dependencies();
        if fx.kinds.contains("profiling") {
            self.profiler.stale();
        }
        self.follow_profiler();
        if fx.kinds.contains("services") || fx.kinds.contains("presentation") {
            self.services.view.stale();
        }
        self.follow_services();
        if fx.kinds.contains("httpClient") {
            self.http.stale();
        }
        self.follow_http();
        if fx.kinds.contains("documentation") {
            self.documentation.stale();
        }
        self.follow_documentation(ctx);
        if fx.kinds.contains("recentProjects") {
            self.welcome.stale();
        }
        // Conversations, and the runs their indicators come from.
        if fx.kinds.contains("conversations") || fx.kinds.contains("ai") {
            self.sessions.stale();
            self.conversations.stale();
        }
        // What a run read changing makes its context out of date (AW-012):
        // read again only while the window is shown.
        if fx.kinds.contains("ai")
            || fx.kinds.contains("agentSessions")
            || fx.kinds.contains("conversations")
            || fx.kinds.contains("document")
            || fx.kinds.contains("vcs")
            || fx.kinds.contains("projects")
            || fx.kinds.contains("roots")
            || fx.kinds.contains("permissions")
        {
            self.agents.stale();
        }
        if [
            "ai",
            "registry",
            "permissions",
            "roots",
            "settings",
            "debug",
        ]
        .iter()
        .any(|k| fx.kinds.contains(*k))
        {
            self.management.stale();
        }
        self.follow_sessions();
        self.follow_agents();
        if let Some(doc) = self.active() {
            self.last_document = Some(doc);
        }
        self.follow_indexing_focus();
        self.follow_welcome();
        if fx.projects {
            self.explorer.projects_changed();
        }
        // File icons are cached per path: anything that can change how a
        // path classifies (files, folders, settings, packs) forgets them.
        if fx.resync
            || fx.appearance
            || fx.projects
            || fx.extensions
            || fx.kinds.contains("explorer")
            || fx.kinds.contains("settings")
        {
            ide_workbench::model::file_icons::forget_icons();
        }
        if fx.run {
            self.run_cache.stale();
        }
        if fx.kinds.contains("settings")
            && let Some(Dialog::Settings(s)) = &mut self.dialog
        {
            s.read_values(&self.ide);
        }
        if fx.extensions {
            self.settings_extensions_changed();
            self.extensions.stale();
        } else if fx.run
            || ["debug", "vcs", "language"]
                .iter()
                .any(|k| fx.kinds.contains(*k))
        {
            self.extensions.diagnostics_stale();
        }
        if fx.kinds.contains("resources") {
            self.extensions.sampled();
        }
        self.follow_contributed(ctx, fx.presentation, &fx.kinds);
        self.follow_contributed_tabs(ctx, fx.presentation);
        for (doc, view) in &mut self.views {
            if fx
                .semantics
                .contains(&ide_core::invalidations::document(*doc))
            {
                view.semantics_changed();
            }
        }
        if !fx.closed.is_empty() {
            let gone: Vec<DocumentId> = self
                .shell
                .groups
                .groups
                .iter()
                .flat_map(|g| g.tabs.iter().filter_map(|t| t.document()))
                .filter(|d| fx.closed.contains(&ide_core::invalidations::document(*d)))
                .collect();
            // Questions about a closed document no longer apply.
            self.waiting.retain(|d| match d {
                Dialog::SaveConflict { id, .. } | Dialog::ConfirmClose(id) => {
                    !fx.closed.contains(&ide_core::invalidations::document(*id))
                }
                _ => true,
            });
            for doc in gone {
                self.shell.forget(doc);
                self.views.remove(&doc);
            }
        }
        if !events.is_empty() {
            // New highlights (or anything else the core finished): the
            // editors read colours again for the lines they show.
            for view in self.views.values() {
                view.forget_colours();
            }
        }
        for event in events {
            match event {
                IdeEvent::Notice(notice) => self.show_notice(notice),
                IdeEvent::Navigate(doc) => {
                    if !self.claim_for_comparison(doc) {
                        self.show_document(doc);
                        self.record_jump();
                    }
                }
                IdeEvent::Saved(_) | IdeEvent::Changed => {}
                IdeEvent::Review(proposal) => self.review(*proposal),
                IdeEvent::SaveFailed {
                    id,
                    error: SaveError::Conflict { external, .. },
                } => self.offer_dialog(Dialog::SaveConflict { id, external }),
                IdeEvent::SaveFailed { error, .. } => self.notify(Notice::Error(error.to_string())),
            }
        }
        // Language-service timers (idle eviction, restarts) without polling loops.
        if let Some(deadline) = self.ide.next_wakeup() {
            ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
        }
        // AI events. The service re-checks the workspace, permission epoch
        // and sharing permission first, and cancels work that lost them.
        self.process_ai_events(ctx);
        // External changes are checked when the window regains focus (no polling).
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.was_focused {
            // Probed on background threads; outcomes arrive through `poll`.
            self.ide.check_external_changes_async();
        }
        self.was_focused = focused;
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.allow_close {
            return;
        }
        self.settle_scratches();
        if self.ide.has_unsaved_documents() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            let exit = |d: &Dialog| matches!(d, Dialog::ConfirmExit);
            if !self.dialog.as_ref().is_some_and(exit) && !self.waiting.any(exit) {
                self.offer_dialog(Dialog::ConfirmExit);
            }
        }
    }

    // ---- panels -----------------------------------------------------------------

    /// The installed themes, the current one checked.
    pub(super) fn theme_menu(&mut self, ui: &mut egui::Ui) {
        let current = self.ide.theme().id.clone();
        let themes: Vec<_> = self
            .ide
            .themes()
            .iter()
            .map(|t| {
                (
                    t.id.clone(),
                    ide_workbench::model::tokens::theme_label(t).to_owned(),
                )
            })
            .collect();
        for (id, label) in themes {
            if ui.radio(current == id, label).clicked() {
                if let Err(err) = self.ide.set_theme(&id) {
                    self.notify(Notice::Error(err));
                }
                ui.close();
            }
        }
    }

    /// The application menu of the toolbar (U5), drawn from the shared
    /// structure (`model::app_menu`, also the macOS menu bar's). Titles
    /// and shortcuts come from the command registry and the key map, so a
    /// remapped key shows here; an entry whose contexts do not hold is
    /// disabled, and the core judges trust when it runs.
    pub(super) fn app_menu(&mut self, ui: &mut egui::Ui) {
        let mut picked = MenuPick::default();
        let keymap = self.keymap.get(&self.ide).clone();
        let scene = self.command_scene();
        let nodes = app_menu::structure();
        self.app_menu_nodes(ui, &nodes, &keymap, &scene, &mut picked);
        self.apply_menu_pick(picked, &ui.ctx().clone());
    }

    fn app_menu_nodes(
        &mut self,
        ui: &mut egui::Ui,
        nodes: &[app_menu::Node],
        keymap: &ide_core::keybindings::Keymap,
        scene: &ide_workbench::model::commands::Scene,
        picked: &mut MenuPick,
    ) {
        use app_menu::Node;
        let platform = Platform::current();
        for node in nodes {
            match node {
                Node::Command(id) => {
                    let Some(shown) = app_menu::shown(&self.ide, keymap, platform, scene, id)
                    else {
                        continue;
                    };
                    if let Some(mut on) = shown.checked {
                        if ui
                            .add_enabled(shown.enabled, egui::Checkbox::new(&mut on, &shown.title))
                            .changed()
                        {
                            picked.command = Some((*id).to_owned());
                            ui.close();
                        }
                        continue;
                    }
                    let button = menu_button(&shown);
                    if ui.add_enabled(shown.enabled, button).clicked() {
                        picked.command = Some((*id).to_owned());
                        ui.close();
                    }
                }
                Node::Separator => {
                    ui.separator();
                }
                Node::Submenu(title, items) => {
                    ui.menu_button(*title, |ui| {
                        self.app_menu_nodes(ui, items, keymap, scene, picked)
                    });
                }
                Node::RecentProjects => {
                    let recent: Vec<PathBuf> = self.shell.layouts.recent().to_vec();
                    if recent.is_empty() {
                        ui.weak("No recent projects");
                    }
                    for folder in &recent {
                        let name = folder.file_name().map_or_else(
                            || folder.display().to_string(),
                            |n| n.to_string_lossy().into_owned(),
                        );
                        if ui
                            .button(&name)
                            .on_hover_text(folder.display().to_string())
                            .clicked()
                        {
                            picked.recent = Some(folder.clone());
                            ui.close();
                        }
                    }
                }
                Node::Views => {
                    // The views come from the core's list (PF-010), those
                    // this window can show, in their docks' order.
                    let available = self.available_views();
                    let layout = self.shell.layout().clone();
                    for dock in [Dock::Left, Dock::Right, Dock::Bottom] {
                        for v in views::views_in(&layout, dock, &|id| available.contains(id)) {
                            let mut shown =
                                views::is_shown(&layout, v.id, &|id| available.contains(id));
                            if ui.checkbox(&mut shown, v.title).changed() {
                                picked.view = Some(v.id);
                                ui.close();
                            }
                        }
                    }
                }
                Node::Themes => self.theme_menu(ui),
                Node::DevEnvironment => {
                    if ui.button("Development Environment").clicked() {
                        self.open_settings(Some(ide_workbench::model::settings::Category::Build));
                        ui.close();
                    }
                }
                Node::AiEnabled => {
                    if let Some(ai) = self.ide.settings().ai.as_ref() {
                        let mut enabled = ai.enabled;
                        if ui.checkbox(&mut enabled, "AI Enabled").changed() {
                            self.set_ai_enabled(enabled);
                        }
                    }
                }
                Node::RefreshExplorer => {
                    if ui.button("Refresh Explorer").clicked() {
                        picked.refresh = true;
                        ui.close();
                    }
                }
            }
        }
    }

    /// Carry out what a menu (in-window or the macOS menu bar) chose.
    pub(super) fn apply_menu_pick(&mut self, picked: MenuPick, ctx: &egui::Context) {
        if let Some(folder) = picked.recent {
            self.open_path(&folder);
        }
        if let Some(id) = picked.view {
            let available = self.available_views();
            self.shell.toggle_view(id, &|v| available.contains(v));
        }
        if picked.refresh
            && let Err(err) = self.ide.refresh_tree()
        {
            self.notify(Notice::Error(err.to_string()));
        }
        if let Some(id) = picked.command {
            self.run_command(&id, ctx);
        }
    }

    /// A new reference list shows the References view.
    fn follow_locations(&mut self) {
        let now = self
            .ide
            .locations()
            .filter(|l| l.references)
            .map(|l| (l.title.clone(), l.items.len()));
        if now.is_some() && now != self.locations_seen {
            self.show_view("locations");
        }
        self.locations_seen = now;
    }

    fn problems_panel(&mut self, ui: &mut egui::Ui) {
        use crate::problems_ui::ProblemsAction;
        let Some(action) =
            crate::problems_ui::show(ui, &mut self.problems, &mut self.labels, &self.ide)
        else {
            return;
        };
        match action {
            ProblemsAction::Open(open) => {
                let events = self.ide.open_problem(&open.path, open.position);
                self.handle_ide_events(events);
            }
            ProblemsAction::QuickFix(open) => {
                let events = self.ide.open_problem(&open.path, open.position);
                self.handle_ide_events(events);
                let doc = self
                    .ide
                    .documents()
                    .find(|d| d.path == open.path)
                    .map(|d| d.id);
                match doc.map(|d| self.ide.request_code_actions(d)) {
                    Some(Ok(())) => {}
                    Some(Err(err)) => self.notify(Notice::Warning(err)),
                    None => self.notify(Notice::Warning("The file could not be opened".into())),
                }
            }
            ProblemsAction::Inspection(
                ide_workbench::model::problems::InspectionAction::SuppressInSource {
                    path,
                    position,
                    source,
                    code,
                },
            ) => {
                // A reviewed edit: shown before anything changes (P4-016).
                match self.ide.suppression_edit_at(
                    &path,
                    position,
                    source.as_deref(),
                    code.as_deref(),
                ) {
                    Ok(proposal) => self.review(proposal),
                    Err(err) => self.notify(Notice::Warning(format!("Not suppressed: {err}"))),
                }
            }
            ProblemsAction::Inspection(choice) => {
                if let Err(err) = ide_workbench::model::problems::apply(&mut self.ide, &choice) {
                    self.notify(Notice::Warning(err));
                }
            }
            ProblemsAction::Profile(profile) => {
                if let Err(err) = self.ide.set_inspection_profile(&profile) {
                    self.notify(Notice::Warning(err));
                }
            }
            ProblemsAction::Command(id) => {
                let ctx = ui.ctx().clone();
                self.run_command(id, &ctx);
            }
            ProblemsAction::CancelUnusedScan => self.ide.cancel_unused_declaration_scan(),
            ProblemsAction::PlanRemoval(project, finding) => {
                match self.ide.plan_dependency_removal(&project, &finding) {
                    Ok(plan) => self.notify(Notice::Info(format!(
                        "{} planned: review and run it in Dependencies",
                        plan.label
                    ))),
                    Err(err) => self.notify(Notice::Error(err)),
                }
            }
            ProblemsAction::ExportProfile => {
                let Some(file) = rfd::FileDialog::new()
                    .set_file_name("inspections.toml")
                    .save_file()
                else {
                    return;
                };
                match self.ide.export_inspection_profile(&file) {
                    Ok(()) => self.notify(Notice::Info(format!(
                        "Inspection settings exported to {}",
                        file.display()
                    ))),
                    Err(err) => self.notify(Notice::Error(err)),
                }
            }
            ProblemsAction::ImportProfile => {
                let Some(file) = rfd::FileDialog::new()
                    .add_filter("Inspection profile", &["toml"])
                    .pick_file()
                else {
                    return;
                };
                let name = file
                    .file_stem()
                    .map_or_else(|| "imported".into(), |s| s.to_string_lossy().into_owned());
                match self.ide.import_inspection_profile(&file, &name) {
                    Ok(n) => self.notify(Notice::Info(format!(
                        "Imported {n} rules as the profile “{name}”"
                    ))),
                    Err(err) => self.notify(Notice::Error(err)),
                }
            }
        }
    }

    /// Events returned directly by a core call (outside `poll`).
    /// Ask providers for projects (and so tasks) if not done yet.
    fn discover_tasks(&mut self) {
        if let Err(err) = self.ide.request_projects() {
            log::debug!("project discovery deferred: {err}");
        }
    }

    fn show_run(&mut self, run: ide_core::tasks::RunId) {
        self.show_view("tasks");
        self.tasks.show_run(run);
    }

    /// Run starts the toolbar's selected target (UI-005).
    /// A run session of the core's run configurations is going.
    fn core_run_going(&self) -> bool {
        self.ide.run_sessions().iter().any(|s| !s.is_finished())
    }

    /// Run, Debug or Rerun the selected run configuration through the
    /// core, and show where its output goes.
    fn start_configuration(&mut self, command: &str) {
        match self.ide.execute_command(command, self.active()) {
            Ok(_) => {
                self.run_cache.stale();
                if command == ids::DEBUG_SELECTED {
                    self.show_view("debug");
                } else {
                    self.show_view("tasks");
                }
            }
            Err(message) => self.notify(Notice::Error(message)),
        }
    }

    fn run_start(&mut self) {
        self.discover_tasks();
        let targets = ide_workbench::model::run::targets(self.ide.task_configs());
        let runs = self.ide.active_task_runs();
        let controls = self.run.controls(&targets, &runs, self.ide.debug_session());
        match controls.target {
            Some(target) => match self.ide.run_task(&target.task) {
                Ok(run) => {
                    self.run.last = Some(run);
                    self.show_run(run);
                }
                Err(err) => self.notify(Notice::Warning(err)),
            },
            None => self.notify(Notice::Info(
                "Nothing to run yet: the language modules found no run targets".into(),
            )),
        }
    }

    /// Stop ends the debug session, else the run Run started (or the
    /// latest active one).
    fn run_stop(&mut self) {
        let targets = ide_workbench::model::run::targets(self.ide.task_configs());
        let runs = self.ide.active_task_runs();
        match self
            .run
            .controls(&targets, &runs, self.ide.debug_session())
            .running
        {
            Some(Running::Debug) => self.debug_action(DebugAction::Stop),
            Some(Running::Task(run, _)) => self.ide.cancel_task(run),
            None => {}
        }
    }

    fn run_task(&mut self, task: &ide_core::tasks::TaskId) {
        match self.ide.run_task(task) {
            Ok(run) => self.show_run(run),
            Err(err) => self.notify(Notice::Warning(err)),
        }
    }

    fn tasks_panel(&mut self, ui: &mut egui::Ui) {
        let font_size = self.ide.fonts().editor_size;
        let actions = tasks_ui::tasks_panel(
            ui,
            &self.ide,
            &mut self.tasks,
            &mut self.editor,
            &mut self.labels,
            font_size,
        );
        for action in actions {
            match action {
                TasksAction::Run(task) => self.run_task(&task),
                TasksAction::Cancel(run) => self.ide.cancel_task(run),
                TasksAction::Resources(run) => {
                    self.show_program(ide_core::program_history::ProgramId::Task(run));
                }
                TasksAction::Configure(task) => {
                    let draft = task
                        .and_then(|t| self.ide.task_config(&t).map(TaskDraft::from_config))
                        .unwrap_or_else(TaskDraft::new_custom);
                    self.dialog = Some(Dialog::TaskEditor(Box::new(draft)));
                }
                TasksAction::NewCustom => {
                    self.dialog = Some(Dialog::TaskEditor(Box::new(TaskDraft::new_custom())));
                }
                TasksAction::OpenProblem(run, i) => {
                    let events = self.ide.open_task_problem(run, i);
                    self.handle_ide_events(events);
                }
                TasksAction::OpenTest(run, i) => {
                    let events = self.ide.open_task_test(run, i);
                    self.handle_ide_events(events);
                }
                TasksAction::SelectToolchain(project, path) => {
                    if let Err(err) = self.ide.select_toolchain(&project, path.as_deref()) {
                        self.notify(Notice::Warning(err));
                    }
                    self.tasks.refresh_toolchain();
                }
                TasksAction::OpenLink(target) => {
                    let root = self.ide.workspace().map(|w| w.root().to_path_buf());
                    self.open_link_under(root.as_deref(), target);
                }
            }
        }
    }

    pub(crate) fn debug_targets(&self) -> Vec<DebugTarget> {
        let active = self
            .active()
            .and_then(|d| self.ide.document(d))
            .map(|d| d.path.clone());
        debug_model::targets(&self.ide, active.as_deref())
    }

    fn debug_panel(&mut self, ui: &mut egui::Ui) {
        let targets = self.debug_targets();
        let font_size = self.ide.fonts().editor_size;
        let intents = crate::debug_ui::show(
            ui,
            &self.ide,
            &mut self.debug,
            &mut self.labels,
            &mut self.editor,
            font_size,
            targets,
        );
        for intent in intents {
            self.debug_action(intent);
        }
    }

    /// Hand a debugger intent to the core through the Debugger's model
    /// (the one debugger state); the editor follows frame changes.
    fn debug_action(&mut self, intent: DebugAction) {
        if matches!(intent, DebugAction::ShowResources) {
            if let Some((id, _)) = self.ide.debug_label() {
                self.show_program(ide_core::program_history::ProgramId::Debug(id));
            }
            return;
        }
        if let DebugAction::OpenTask(path, line) = &intent {
            return self.open_at(path, Some(*line as usize));
        }
        if let DebugAction::OpenSource(path) = &intent {
            self.open_file(&path.clone());
            return;
        }
        match self.debug.model.apply(&mut self.ide, intent) {
            Ok(events) => self.handle_ide_events(events),
            Err(err) => self.notify(Notice::Warning(err)),
        }
    }

    fn new_terminal(&mut self) {
        self.show_view("terminal");
        match self.ide.open_terminal(24, 80) {
            Ok(id) => {
                self.terminal.model.active = Some(id);
                self.terminal.model.error = None;
            }
            Err(err) => {
                self.terminal.model.error = Some(err.clone());
                self.notify(Notice::Warning(err));
            }
        }
    }

    fn terminal_panel(&mut self, ui: &mut egui::Ui) {
        use crate::terminal_ui::Action;
        let font_size = self.ide.fonts().editor_size;
        let actions = crate::terminal_ui::show(
            ui,
            &self.ide,
            &mut self.editor,
            &mut self.terminal,
            font_size,
        );
        for action in actions {
            match action {
                Action::New => self.new_terminal(),
                Action::Close(id) => self.ide.close_terminal(id),
                Action::Open(id, target) => self.open_terminal_link(id, target),
            }
        }
    }

    /// Ctrl+click on a terminal's file link: the file at its line, under
    /// the folder the terminal started in.
    fn open_terminal_link(
        &mut self,
        id: ide_workbench::term::TerminalId,
        target: ide_workbench::model::terminal::LinkTarget,
    ) {
        // A file named inside a service is not one of this computer, even
        // when one here has the same path.
        if self.ide.terminal_service(id).is_some() {
            self.notify(Notice::Info(
                "That file is inside the service, not on this computer.".into(),
            ));
            return;
        }
        let root = self.ide.terminal_root(id).map(Path::to_path_buf);
        self.open_link_under(root.as_deref(), target);
    }

    /// Open a file link (web links are opened where they are clicked);
    /// a relative path is under `root`. The core decides whether it may.
    fn open_link_under(
        &mut self,
        root: Option<&Path>,
        target: ide_workbench::model::terminal::LinkTarget,
    ) {
        use ide_workbench::model::terminal::LinkTarget;
        let LinkTarget::File { path, line, column } = target else {
            return;
        };
        let path = ide_workbench::model::terminal::link_path(root, &path);
        match self.ide.open_file(&path) {
            Ok(doc) => {
                self.show_document(doc);
                if let Some(line) = line {
                    self.ide
                        .go_to_line(doc, line as usize, column.map(|c| c as usize));
                }
                let view = self.views.entry(doc).or_default();
                view.scroll_to_caret = true;
            }
            Err(err) => self.notify(Notice::Error(err.to_string())),
        }
    }

    fn handle_ide_events(&mut self, events: Vec<IdeEvent>) {
        for event in events {
            match event {
                IdeEvent::Notice(notice) => self.notify(notice),
                IdeEvent::Navigate(doc) if self.claim_for_comparison(doc) => {}
                IdeEvent::Navigate(doc) => {
                    // A jump the user asked for (a problem, a location)
                    // lands in the editor with keyboard focus, as the
                    // WebView workbench's reveal does: editor shortcuts
                    // such as undo then apply there.
                    self.show_document(doc);
                    self.record_jump();
                    let group = self.shell.groups.active;
                    let view = self.views.entry(doc).or_default();
                    view.scroll_to_caret = true;
                    view.focus_pane(group);
                }
                IdeEvent::Review(proposal) => self.review(*proposal),
                _ => {}
            }
        }
    }

    /// Say where the active file comes from when it is not ordinary
    /// workspace source (P4-012): a dependency (read-only outside the
    /// workspace) or a generated file, with its input when known.
    fn source_origin_banner(&mut self, ui: &mut egui::Ui, active: DocumentId) {
        use ide_core::semantics::SourceOrigin;
        let Some(path) = self.ide.document(active).map(|d| d.path.clone()) else {
            return;
        };
        let origin = self.ide.source_origin(&path);
        let text = match &origin {
            SourceOrigin::Workspace | SourceOrigin::Generated if self.ide.is_read_only(active) => {
                "Generated source: read-only while the Generated Code window lists it.".to_owned()
            }
            SourceOrigin::Workspace | SourceOrigin::Outside => return,
            SourceOrigin::Dependency {
                kind,
                read_only: true,
            } => format!("{kind} source outside the workspace: read-only."),
            SourceOrigin::Dependency { kind, .. } => {
                format!("{kind} inside the workspace: changes are lost when it is installed again.")
            }
            SourceOrigin::Generated => {
                "Generated source: changes are lost when it is generated again.".to_owned()
            }
        };
        // The input's name is read once per document.
        if origin == SourceOrigin::Generated
            && self
                .generator_input
                .as_ref()
                .is_none_or(|(d, _)| *d != active)
        {
            self.generator_input = Some((active, self.ide.generator_input(active)));
        }
        let input = self
            .generator_input
            .as_ref()
            .filter(|(d, _)| *d == active && origin == SourceOrigin::Generated)
            .and_then(|(_, p)| p.clone());
        let actions: &[&str] = if input.is_some() {
            &["Open Input"]
        } else {
            &[]
        };
        if crate::components::banner(ui, &text, actions).is_some()
            && let Some(input) = input
        {
            self.open_file(&input);
        }
    }

    /// The framework report (P4-020).
    pub(crate) fn frameworks_view(&mut self, ui: &mut egui::Ui) {
        use ide_workbench::model::frameworks::{Go, place_of};
        let go = {
            let Some(report) = self.ide.framework_report() else {
                ui.weak("Run Show Frameworks of the Current Project to list its frameworks.");
                return;
            };
            let root = self.ide.project(&report.project).map(|p| p.root.clone());
            crate::frameworks_ui::show(ui, &mut self.frameworks, report, root.as_deref())
        };
        let Some(go) = go else { return };
        match go {
            Go::Rescan => {
                let project = self.ide.framework_report().map(|r| r.project.clone());
                if let Some(Err(err)) = project.map(|p| self.ide.request_framework_facts(&p)) {
                    self.notify(Notice::Info(err));
                }
            }
            Go::Cancel => self.ide.cancel_framework_facts(),
            Go::Close => {
                self.ide.clear_framework_report();
                self.hide_view(ide_workbench::model::frameworks::FRAMEWORKS_VIEW);
            }
            Go::AddRunConfiguration(fact) => match self.ide.framework_run_configuration(fact) {
                Ok(config) => {
                    let mut editor = ide_workbench::model::run_configs::Editor::open(&self.ide);
                    editor.create_from(&config);
                    self.dialog = Some(Dialog::RunConfigurations(Box::new(editor)));
                }
                Err(why) => self.notify(Notice::Info(why)),
            },
            open => {
                let place = self.ide.framework_report().and_then(|r| place_of(r, &open));
                if let Some(place) = place {
                    let events = self.ide.open_framework_place(&place);
                    self.handle_ide_events(events);
                }
            }
        }
    }

    /// The LINQ Inspector (ADR 0108 stage 2).
    pub(crate) fn queries_view(&mut self, ui: &mut egui::Ui) {
        use ide_workbench::model::queries::{Go, model};
        let Some(report) = self.ide.query_report() else {
            ui.weak("Run Inspect LINQ Queries in a C# file to list its queries.");
            return;
        };
        let doc = report.document;
        let text = |at: &ide_core::contracts::FactLocation| {
            let text = &self.ide.document(doc)?.text;
            let char_at = |p: ide_core::contracts::Position| {
                text.utf16_to_char(ide_core::text::Utf16Position {
                    line: p.line,
                    character: p.character,
                })
            };
            Some(text.slice_to_string(char_at(at.start)..char_at(at.end)))
        };
        let rows = model(report, &self.ide.query_intelligence(), &text);
        match crate::queries_ui::show(ui, &rows) {
            None => {}
            Some(Go::Refresh) => {
                if let Err(err) = self.ide.inspect_queries(doc) {
                    self.notify(Notice::Info(err));
                }
            }
            Some(Go::Close) => {
                self.ide.close_queries();
                self.hide_view(ide_workbench::model::queries::QUERIES_VIEW);
            }
            Some(Go::Open(at)) => {
                let events = self.ide.open_query_place(&at);
                self.handle_ide_events(events);
            }
        }
    }

    /// The hierarchy tree (P4-012).
    pub(crate) fn hierarchy_view(&mut self, ui: &mut egui::Ui) {
        use crate::hierarchy_ui::Header;
        use ide_workbench::model::hierarchy::Go;
        let (go, header) = crate::hierarchy_ui::show(
            ui,
            &mut self.hierarchy,
            &mut self.labels,
            self.ide.hierarchy(),
            self.ide.architecture_on(),
        );
        match go {
            Some(Go::Expand(node)) => {
                if let Err(err) = self.ide.expand_hierarchy_node(node) {
                    self.notify(Notice::Info(err));
                }
            }
            Some(Go::Open(node)) => {
                let events = self.ide.open_hierarchy_node(node);
                self.handle_ide_events(events);
            }
            None => {}
        }
        match header {
            Some(Header::Reverse) => {
                if let Err(err) = self.ide.reverse_hierarchy() {
                    self.notify(Notice::Info(err));
                }
            }
            Some(Header::Graph) => self.show_graph_of(Scope::Hierarchy),
            Some(Header::Close) => {
                self.ide.close_hierarchy();
                self.hide_view(ide_workbench::model::hierarchy::HIERARCHY_VIEW);
            }
            None => {}
        }
    }

    /// Definitions and references from the language server.
    fn references_panel(&mut self, ui: &mut egui::Ui) {
        match crate::references_ui::show(ui, &mut self.references, &mut self.labels, &self.ide) {
            Some(crate::references_ui::ReferencesAction::Open(index)) => {
                let events = self.ide.open_location(index);
                self.handle_ide_events(events);
            }
            Some(crate::references_ui::ReferencesAction::Close) => {
                self.ide.close_locations();
                self.hide_view("locations");
            }
            None => {}
        }
    }

    /// Open dialogs for semantic results that wait for the user.
    fn semantic_dialogs(&mut self) {
        if self.dialog.is_some() {
            return;
        }
        if let Some(target) = self.ide.rename_target() {
            self.dialog = Some(Dialog::RenameSymbol {
                input: target.placeholder.clone(),
            });
        } else if self.ide.code_actions().is_some() {
            self.dialog = Some(Dialog::CodeActions(Picker::default()));
        } else if self.ide.locations().is_some_and(|l| !l.references) {
            self.dialog = Some(Dialog::Definitions(Picker::default()));
        }
    }

    fn editor_area(&mut self, ui: &mut egui::Ui) {
        /// The empty editor's brand (unified UI reference): the Sorite
        /// mark, the name and the tagline, a little above the middle.
        fn brand(ui: &mut egui::Ui) {
            ui.add_space(ui.available_height() * 0.35); // not a size: a share of the free height
            let side = crate::style::sizes(ui.ctx()).toolbar;
            let (mark, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
            crate::icons::paint_mark(ui.painter(), mark);
            ui.heading("Sorite");
            ui.label(egui::RichText::new(ide_workbench::model::icons::TAGLINE).weak());
        }

        // A file elsewhere needs no folder here.
        #[cfg(feature = "remote-experiment")]
        let elsewhere = self.active().is_some_and(|id| self.ide.is_elsewhere(id));
        #[cfg(not(feature = "remote-experiment"))]
        let elsewhere = false;
        let trusted = match self.ide.workspace() {
            Some(workspace) => workspace.trust().is_trusted(),
            None if elsewhere => true,
            None => {
                self.welcome_page(ui);
                return;
            }
        };
        if !trusted {
            let trust = crate::components::banner(
                ui,
                "Restricted mode: files are editable, but language servers and other tools that can run code from this folder are off.",
                &["Trust this folder"],
            )
            .is_some();
            if trust {
                self.dialog = Some(Dialog::ConfirmTrust);
            }
        }

        if self.shell.active_tab().is_none() {
            ui.vertical_centered(|ui| {
                brand(ui);
                let palette = self
                    .keymap
                    .label("search.everywhere", self.key_labels)
                    .map(|s| format!(" Press {s} to search files, symbols and actions."))
                    .unwrap_or_default();
                ui.weak(format!(
                    "Open a file from the Project tool window.{palette}"
                ));
            });
            return;
        }
        let active_doc = self.active();
        if active_doc.is_none() {
            for view in self.views.values_mut() {
                view.find_matches = None;
            }
        }
        if let Some(active) = active_doc {
            if let Some(doc) = self.ide.document(active)
                && doc.disk_state != DiskState::InSync
            {
                // The banner's text and actions per disk state.
                let (text, actions): (&str, &[&str]) = match doc.disk_state {
                    DiskState::ModifiedOnDisk => (
                        "This file changed on disk and you have unsaved changes.",
                        &["Compare", "Reload from disk…", "Keep mine", "Save As…"],
                    ),
                    DiskState::DeletedOnDisk => (
                        "This file was deleted on disk. Saving will recreate it.",
                        &["Dismiss"],
                    ),
                    DiskState::ReplacedOnDisk => (
                        "This path is now a link, folder or special file. Saving there is refused.",
                        &["Save As…"],
                    ),
                    DiskState::Inaccessible => (
                        "This file can no longer be read. Your buffer is kept.",
                        &["Save As…"],
                    ),
                    DiskState::InSync => ("", &[]),
                };
                let chosen = crate::components::banner(ui, text, actions).map(|i| actions[i]);
                let reload = chosen == Some("Reload from disk…");
                let keep = matches!(chosen, Some("Keep mine" | "Dismiss"));
                let compare = chosen == Some("Compare");
                let save_as = chosen == Some("Save As…");
                if reload {
                    self.dialog = Some(Dialog::ConfirmReload(active));
                }
                if compare {
                    self.open_compare(active);
                }
                if keep {
                    self.ide.keep_buffer_over_disk(active);
                }
                if save_as {
                    self.open_save_as(active);
                }
            }
            self.source_origin_banner(ui, active);
            // Find marks belong to the active editor while the bar is open.
            for (doc, view) in self.views.iter_mut() {
                if !self.find.open || *doc != active {
                    view.find_matches = None;
                }
            }
            if self.find.open {
                let query = self.find.fields.query();
                let revision = self.ide.document(active).map(|d| d.revision().0);
                let found = match &self.find_count {
                    Some((q, d, r, found))
                        if *q == query && *d == active && Some(*r) == revision =>
                    {
                        found.clone()
                    }
                    _ => {
                        let found = self
                            .ide
                            .find_in_document(active, &query)
                            .map(std::rc::Rc::new);
                        self.find_count = revision.map(|r| (query, active, r, found.clone()));
                        found
                    }
                };
                // Every match is marked in the editor; the selected one is
                // counted ("3 of 12").
                let selected = self
                    .ide
                    .document(active)
                    .map(|d| d.selection.start()..d.selection.end());
                let status = found.as_ref().map(|m| workflows::FindStatus {
                    count: m.len(),
                    current: selected.and_then(|s| {
                        m.binary_search_by_key(&s.start, |r| r.start)
                            .ok()
                            .filter(|&i| m[i] == s)
                    }),
                });
                if let (Ok(m), Some(r)) = (&found, revision) {
                    self.views.entry(active).or_default().find_matches =
                        (!self.find.fields.pattern.is_empty()).then(|| (r, m.clone()));
                }
                let status = status.map_err(|e| e.clone());
                if let Some(action) = workflows::find_bar(ui, &mut self.find, &status) {
                    self.find_action(action);
                }
                ui.separator();
            }
        }
        let font_size = self.ide.fonts().editor_size;
        let ghost = self.ghost_view();
        // Editor groups side by side; each shows its active document with
        // its own view (scroll position and carets) of that document.
        let area = ui.available_rect_before_wrap();
        let panes = self.tab_strips(ui);
        self.diff_frame_start();
        self.merge_frame_start();
        let mut output = editor_host::EditorOutput::default();
        let mut lens_click = None;
        let mut fix_click = None;
        let mut menus = Vec::new();
        for (pane, rect) in panes {
            let Some(tab) = self.shell.groups.groups.get(pane).and_then(|g| g.active) else {
                continue;
            };
            let mut pane_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .id_salt(("pane", pane)),
            );
            let doc = match tab {
                TabKey::Document(doc) => doc,
                TabKey::Artifact(id) => {
                    self.artifact_pane(&mut pane_ui, id, pane);
                    continue;
                }
                TabKey::Comparison(id) => {
                    self.comparison_pane(&mut pane_ui, id, pane);
                    continue;
                }
                TabKey::History(id) => {
                    self.history_pane(&mut pane_ui, id, pane);
                    continue;
                }
                TabKey::Bytes(id) => {
                    self.bytes_pane(&mut pane_ui, id, pane);
                    continue;
                }
                TabKey::Architecture => {
                    self.architecture_pane(&mut pane_ui, pane);
                    continue;
                }
                key @ (TabKey::Preview(_) | TabKey::Documentation(_)) => {
                    self.preview_pane(&mut pane_ui, key, pane);
                    continue;
                }
                TabKey::Contributed(tab) => {
                    self.contributed_pane(&mut pane_ui, tab, pane);
                    continue;
                }
                // Opened at the start of the next frame.
                TabKey::Restored(_) => {
                    pane_ui.ctx().request_repaint();
                    continue;
                }
            };
            let focused_before = self.editor.focused_widget;
            // A merge (NF-019) puts its sides above the result, and line
            // annotations take a column before the editor.
            let whole = pane_ui.available_rect_before_wrap();
            let below = self.merge_area(&mut pane_ui, doc, pane, whole);
            let annotations = self.annotation_width(&pane_ui, doc).map(|w| {
                let full = below;
                let split = (full.min.x + w).min(full.max.x);
                (
                    egui::Rect::from_min_max(full.min, egui::pos2(split, full.max.y)),
                    egui::Rect::from_min_max(egui::pos2(split, full.min.y), full.max),
                )
            });
            let rest = match annotations {
                Some((_, rest)) => Some(rest),
                None => (below != whole).then_some(below),
            };
            let mut editor_ui = rest.map(|rest| {
                pane_ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rest)
                        .id_salt(("pane-editor", pane)),
                )
            });
            let out = editor_host::show(
                editor_ui.as_mut().unwrap_or(&mut pane_ui),
                &mut self.ide,
                doc,
                &mut self.editor,
                self.views.entry(doc).or_default(),
                pane,
                font_size,
                if Some(doc) == active_doc {
                    ghost.as_ref()
                } else {
                    None
                },
            );
            if let Some((strip, editor)) = annotations {
                self.annotation_column(&mut pane_ui, doc, pane, strip, editor);
            }
            // Typing or clicking in a group makes it the active one.
            if self.editor.focused_widget != focused_before
                && pane_ui.ctx().memory(|m| m.focused()) == self.editor.focused_widget
                && self.shell.groups.active != pane
            {
                self.shell.groups.focus_group(pane);
                self.shell
                    .focus
                    .focus(ide_workbench::model::focus::Region::Editors(pane));
            }
            output.goto_definition |= out.goto_definition;
            if let Some(response) = out.response {
                let anchor = out.caret_rect.unwrap_or(response.rect);
                menus.push((response, anchor));
            }
            if let Some(line) = out.lens_line {
                lens_click = Some((doc, line));
            }
            if let Some(at) = out.fix_at {
                fix_click = Some((doc, at));
            }
            if let (Some(popup), Some(caret)) = (self.colour_change.as_mut(), out.caret_rect)
                && popup.at.is_none()
                && popup.change.doc == doc
            {
                popup.at = Some(caret.left_bottom());
            }
            if let (Some(popup), Some(caret)) = (self.number_popup.as_mut(), out.caret_rect)
                && popup.at.is_none()
                && popup.number.doc == doc
            {
                popup.at = Some(caret.left_bottom());
            }
            if let (Some(popup), Some(caret)) = (self.character_popup.as_mut(), out.caret_rect)
                && popup.at.is_none()
                && popup.seen.doc == doc
            {
                popup.at = Some(caret.left_bottom());
            }
            if let (Some(popup), Some(caret)) = (self.line_change.as_mut(), out.caret_rect)
                && popup.at.is_none()
                && popup.doc == doc
            {
                popup.at = Some(caret.left_bottom());
            }
            if let (Some(popup), Some(caret)) = (self.requirement.as_mut(), out.caret_rect)
                && popup.at.is_none()
                && popup.doc == doc
            {
                popup.at = Some(caret.left_bottom());
            }
            if let (Some(popup), Some(caret)) = (self.picture.as_mut(), out.caret_rect)
                && popup.at.is_none()
                && popup.doc == doc
            {
                popup.at = Some(caret.left_bottom());
            }
            if let Some((offset, at)) = out.picture_at {
                self.show_picture(doc, offset, Some(at));
            }
            if let (Some(popup), Some(caret)) = (self.coverage_line.as_mut(), out.caret_rect)
                && popup.at.is_none()
                && popup.doc == doc
            {
                popup.at = Some(caret.left_bottom());
            }
            if let Some((line, at)) = out.coverage_at {
                self.show_coverage(doc, line, Some(at));
            }
            if let Some((offset, at)) = out.requirement_at {
                self.show_requirement(doc, offset, Some(at));
            }
            if let Some(at) = out.change_at {
                self.show_line_change(doc, Some(at));
            }
            if let Some((offset, at)) = out.character_at {
                self.inspect_characters_at(doc, offset, Some(at));
            }
            if let Some((offset, at)) = out.number_at {
                self.explain_number_at(doc, offset, Some(at));
            }
            if let Some((offset, at)) = out.colour_at {
                self.colour_popup_at(doc, offset, at);
            }
            if let Some((line, at)) = out.change_click {
                self.change_preview = Some(ChangePopup { doc, line, at });
            }
            if let Some((line, at)) = out.test_click {
                let pass = ui.ctx().cumulative_pass_nr();
                self.test_menu = Some((ChangePopup { doc, line, at }, pass));
            }
            output.typed |= out.typed;
            output.ghost_accept |= out.ghost_accept;
            output.ghost_dismiss |= out.ghost_dismiss;
            output.notice = output.notice.or(out.notice);
        }
        // The editor's context menu (NF-014): the shared structure, run
        // through the command path like the application menu.
        let mut picked = MenuPick::default();
        if !menus.is_empty() {
            let keymap = self.keymap.get(&self.ide).clone();
            let scene = self.command_scene();
            let entries = app_menu::editor_context_for(&self.ide, self.active());
            let platform = Platform::current();
            // Opened from the editor area, not the pane: the editor's own
            // accessibility node holds its text, not the menu.
            for (response, anchor) in &menus {
                crate::components::context_menu_at(ui, response, *anchor, |ui| {
                    for entry in &entries {
                        let Some(id) = entry else {
                            ui.separator();
                            continue;
                        };
                        let Some(shown) = app_menu::shown(&self.ide, &keymap, platform, &scene, id)
                        else {
                            continue;
                        };
                        let button = menu_button(&shown);
                        if ui.add_enabled(shown.enabled, button).clicked() {
                            picked.command = Some(id.clone());
                            ui.close();
                        }
                    }
                });
            }
        }
        ui.advance_cursor_after_rect(area);
        self.change_popup(&ui.ctx().clone());
        self.colour_popup(&ui.ctx().clone());
        self.show_number_popup(&ui.ctx().clone());
        self.show_character_popup(&ui.ctx().clone());
        self.show_line_change_popup(&ui.ctx().clone());
        self.show_requirement_popup(&ui.ctx().clone());
        self.show_coverage_popup(&ui.ctx().clone());
        self.show_picture_popup(&ui.ctx().clone());
        self.test_mark_menu(&ui.ctx().clone());
        self.apply_menu_pick(picked, &ui.ctx().clone());
        self.inline_after_editor(&output, &ui.ctx().clone());
        if let Some(notice) = output.notice.clone() {
            self.notify(notice);
        }
        if output.goto_definition {
            self.run_command(ids::GOTO_DEFINITION, &ui.ctx().clone());
        }
        if let Some((doc, line)) = lens_click {
            self.code_lenses(doc, line, true);
        }
        if let Some((doc, at)) = fix_click {
            self.ide
                .set_selection(doc, ide_core::text::Selection::caret(at));
            self.run_command(ide_core::commands::ids::QUICK_FIX, ui.ctx());
        }
    }

    /// The code lenses of `line` that do something: run the only one
    /// (`direct`, a click) or choose one (Code Lens Actions…). Lenses a
    /// server shows only are not offered.
    fn code_lenses(&mut self, doc: DocumentId, line: usize, direct: bool) {
        let Some(text) = self.ide.document(doc).map(|d| &d.text) else {
            return;
        };
        let lenses: Vec<ide_workbench::model::semantics::Lens> = self
            .views
            .get(&doc)
            .map(|v| v.semantic().line(text, line).lenses.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|l| l.runnable)
            .collect();
        match lenses.as_slice() {
            [] => self.notify(Notice::Info(
                "No code lens on this line runs anything in Sorite".into(),
            )),
            [only] if direct => {
                let index = only.index;
                if let Err(err) = self.ide.run_code_lens(doc, index) {
                    self.notify(Notice::Warning(err));
                }
            }
            _ => self.dialog = Some(Dialog::Lenses(doc, lenses, Picker::default())),
        }
    }

    // ---- dialogs ----------------------------------------------------------------

    /// The question that is open. Every one is drawn in the built-in
    /// colours: trust, permissions, approvals and sharing are among them.
    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(dialog) = self.dialog.take() {
            style::protected(ctx, || self.show_dialog(ctx, dialog));
        }
    }

    fn show_dialog(&mut self, ctx: &egui::Context, dialog: Dialog) {
        let mut keep_open = true;
        let mut next: Option<Dialog> = None;
        // One modal area per kind of dialog, so a dialog that replaces
        // another does not inherit its size and position.
        let modal = egui::Modal::new(egui::Id::unique((
            "dialog",
            std::mem::discriminant(&dialog),
        )));
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        match dialog {
            Dialog::OpenFolder { mut input } => {
                let mut open = None;
                modal.show(ctx, |ui| {
                    ui.heading("Open Folder");
                    let label = ui.label("Folder path:");
                    let response = ui
                        .add(
                            egui::TextEdit::singleline(&mut input)
                                .desired_width(crate::style::sizes(ui.ctx()).field_wide),
                        )
                        .labelled_by(label.id);
                    response.request_focus();
                    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Open").clicked() || enter {
                            open = Some(input.clone());
                        }
                        if ui.button("Browse…").clicked()
                            && let Some(folder) = rfd::FileDialog::new().pick_folder()
                        {
                            open = Some(folder.display().to_string());
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if let Some(path) = open {
                    self.open_path(&expand_home(path.trim()));
                } else if keep_open {
                    next = Some(Dialog::OpenFolder { input });
                }
            }
            Dialog::InspectArtifact { mut input } => {
                let mut open = None;
                modal.show(ctx, |ui| {
                    ui.heading("Inspect Artifact");
                    let label =
                        ui.label("File to inspect (an archive, assembly, class file or binary):");
                    let response = ui
                        .add(
                            egui::TextEdit::singleline(&mut input)
                                .desired_width(crate::style::sizes(ui.ctx()).field_wide),
                        )
                        .labelled_by(label.id);
                    response.request_focus();
                    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Inspect").clicked() || enter {
                            open = Some(input.clone());
                        }
                        if ui.button("Browse…").clicked()
                            && let Some(file) = rfd::FileDialog::new().pick_file()
                        {
                            open = Some(file.display().to_string());
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if let Some(path) = open {
                    self.inspect_artifact_path(&expand_home(path.trim()));
                } else if keep_open {
                    next = Some(Dialog::InspectArtifact { input });
                }
            }
            Dialog::ShowCrash { input, ask } => {
                next = self.show_crash_dialog(ctx, modal, input, ask);
            }
            Dialog::ShowLayouts { input, compare } => {
                next = self.show_layouts_dialog(ctx, modal, input, compare);
            }
            Dialog::ExploreBinary { input, compare } => {
                next = self.explore_binary_dialog(ctx, modal, input, compare);
            }
            Dialog::OpenBuildReport { input } => {
                next = self.build_report_dialog(ctx, modal, input);
            }
            Dialog::GeneratedLines(lines, picker) => {
                next = self.generated_lines_dialog(ctx, modal, lines, picker);
            }
            Dialog::Snapshots(change) => {
                next = self.snapshots_dialog(ctx, modal, change);
            }
            Dialog::OpenBytes { input, compare } => {
                next = self.open_bytes_dialog(ctx, modal, input, compare);
            }
            Dialog::NewScratch { keep, picker } => {
                next = self.new_scratch_dialog(ctx, modal, keep, picker);
            }
            Dialog::AllowAccessibility(allowing) => {
                next = self.allow_accessibility_dialog(ctx, modal, allowing);
            }
            Dialog::RenameStyle {
                name,
                input,
                problem,
                variable,
            } => {
                next = self.rename_style_dialog(ctx, modal, name, input, problem, variable);
            }
            Dialog::RenameScratch {
                path,
                input,
                problem,
            } => {
                next = self.rename_scratch_dialog(ctx, modal, path, input, problem);
            }
            Dialog::GenerateIgnoreFile(g) => {
                next = self.generate_ignore_file_dialog(ctx, modal, g);
            }
            Dialog::TestIgnoreRules(t) => {
                next = self.test_ignore_rules_dialog(ctx, modal, t);
            }
            Dialog::ClipboardHistory(picker) => {
                next = self.clipboard_history_dialog(ctx, modal, picker);
            }
            Dialog::Paste(ways, picker) => {
                next = self.paste_dialog(ctx, modal, ways, picker);
            }
            Dialog::ArtifactChoice(choice, picker) => {
                next = self.artifact_choice_dialog(ctx, modal, choice, picker);
            }
            Dialog::ConfirmClose(id) => {
                let name = self
                    .ide
                    .document(id)
                    .map(|d| d.file_name())
                    .unwrap_or_default();
                modal.show(ctx, |ui| {
                    ui.heading("Unsaved changes");
                    ui.label(format!("{name} has unsaved changes."));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            keep_open = false;
                            if self.save(id) {
                                self.close_document(id, false);
                            }
                        }
                        if ui.button("Discard changes").clicked() {
                            keep_open = false;
                            self.close_document(id, true);
                        }
                        if crate::components::safe_button(ui, "Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if keep_open {
                    next = Some(Dialog::ConfirmClose(id));
                }
            }
            Dialog::ConfirmDeleteConversation { id, title } => {
                let mut delete = false;
                modal.show(ctx, |ui| {
                    ui.heading(format!("Delete {title}?"));
                    ui.label(
                        "The conversation and its stored files are deleted. This cannot be undone.",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            keep_open = false;
                            delete = true;
                        }
                        if crate::components::safe_button(ui, "Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if delete {
                    self.delete_conversation(&id);
                } else if keep_open {
                    next = Some(Dialog::ConfirmDeleteConversation { id, title });
                }
            }
            Dialog::AgentCharter { run, draft } => {
                next = self.charter_dialog(ctx, modal, run, draft);
            }
            Dialog::RunFiles { target, ticked } => {
                next = self.run_files_dialog(ctx, modal, target, ticked);
                if escape && next.is_some() {
                    self.run_files_closed();
                }
            }
            Dialog::RunReview {
                target,
                review,
                again,
            } => {
                next = self.run_review_dialog(ctx, modal, target, review, again);
            }
            Dialog::RunFileChange { run, file } => {
                next = self.run_file_change_dialog(ctx, modal, run, file);
            }
            Dialog::AiSetup => {
                self.ai.refresh(&mut self.ide);
                let mut acts = Vec::new();
                let mut ready = false;
                if let Some(view) = self.ai.view() {
                    modal.show(ctx, |ui| {
                        ready = !ai_ui::setup(ui, view, &mut acts);
                        if crate::components::safe_button(ui, "Close").clicked() {
                            keep_open = false;
                        }
                    });
                }
                let enable = !acts.is_empty();
                for act in acts {
                    self.ai_act(act);
                }
                if enable || ready {
                    // Turned on (or set up meanwhile): open the chat.
                    self.open_chat();
                } else if keep_open {
                    next = Some(Dialog::AiSetup);
                }
            }
            Dialog::CustomizeToolbar { mut filter } => {
                modal.show(ctx, |ui| {
                    keep_open = self.customize_toolbar(ui, &mut filter);
                });
                if keep_open {
                    next = Some(Dialog::CustomizeToolbar { filter });
                }
            }
            Dialog::ConfirmConversationHistory {
                id,
                destination,
                turns,
            } => {
                let mut send = false;
                modal.show(ctx, |ui| {
                    ui.heading("Send this conversation's history?");
                    ui.label(format!(
                        "The agent run gets the last {turns} messages of this conversation as context. They will be sent to {destination}."
                    ));
                    ui.label("You are asked again when the conversation's model or provider changes. Nothing else is shared until you approve the run's plan.");
                    ui.horizontal(|ui| {
                        if ui.button("Send History").clicked() {
                            keep_open = false;
                            send = true;
                        }
                        if crate::components::safe_button(ui, "Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if send {
                    self.allow_conversation_history(&id, &destination);
                } else if keep_open {
                    next = Some(Dialog::ConfirmConversationHistory {
                        id,
                        destination,
                        turns,
                    });
                }
            }
            Dialog::ConfirmCloseTab { group, tab, reason } => {
                let name = self
                    .contributed_tabs
                    .label(&self.ide, tab)
                    .map(|l| l.title)
                    .unwrap_or_default();
                let mut close = false;
                modal.show(ctx, |ui| {
                    ui.heading(format!("Close {name}?"));
                    ui.label(&reason);
                    ui.label("Closing the tab does not stop its work.");
                    ui.horizontal(|ui| {
                        if ui.button("Close").clicked() {
                            keep_open = false;
                            close = true;
                        }
                        if crate::components::safe_button(ui, "Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if close {
                    self.close_contributed_tab(group, tab, true);
                } else if keep_open {
                    next = Some(Dialog::ConfirmCloseTab { group, tab, reason });
                }
            }
            Dialog::ConfirmExit => {
                let unsaved = self.ide.unsaved_paths();
                modal.show(ctx, |ui| {
                    ui.heading("Quit with unsaved changes?");
                    for path in &unsaved {
                        ui.label(path.display().to_string());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save all and quit").clicked() {
                            keep_open = false;
                            let errors = self.ide.save_all();
                            if errors.is_empty() {
                                self.allow_close = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            } else {
                                for err in errors {
                                    self.notify(Notice::Error(err.to_string()));
                                }
                            }
                        }
                        if ui.button("Quit without saving").clicked() {
                            keep_open = false;
                            self.allow_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if crate::components::safe_button(ui, "Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if keep_open {
                    next = Some(Dialog::ConfirmExit);
                } else if !self.allow_close {
                    // Cancelled: a Restart Sorite that asked is dropped too.
                    self.restart = false;
                }
            }
            Dialog::SaveConflict { id, external } => {
                let name = self
                    .ide
                    .document(id)
                    .map(|d| d.file_name())
                    .unwrap_or_default();
                let mut action = None;
                modal.show(ctx, |ui| {
                    ui.heading("File changed on disk");
                    ui.label(format!(
                        "{name} was modified by another program since it was opened."
                    ));
                    ui.horizontal(|ui| {
                        if let Some(external) = external
                            && ui.button("Overwrite that version").clicked()
                        {
                            action = Some(ConflictAction::Overwrite(external));
                        }
                        if ui.button("Compare").clicked() {
                            action = Some(ConflictAction::Compare);
                        }
                        if ui.button("Reload (discard mine)").clicked() {
                            action = Some(ConflictAction::Reload);
                        }
                        if ui.button("Save As…").clicked() {
                            action = Some(ConflictAction::SaveAs);
                        }
                        if crate::components::safe_button(ui, "Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                match action {
                    Some(ConflictAction::Overwrite(external)) => {
                        keep_open = false;
                        match self.ide.overwrite(id, external) {
                            Ok(()) => {}
                            // Changed again: ask about the new version.
                            Err(SaveError::Conflict { external, .. }) => {
                                next = Some(Dialog::SaveConflict { id, external });
                            }
                            Err(err) => self.notify(Notice::Error(err.to_string())),
                        }
                    }
                    Some(ConflictAction::Compare) => {
                        keep_open = false;
                        self.open_compare(id);
                        next = self.dialog.take();
                    }
                    Some(ConflictAction::Reload) => {
                        keep_open = false;
                        if let Err(err) = self.ide.reload_async(id) {
                            self.notify(Notice::Error(err.to_string()));
                        }
                    }
                    Some(ConflictAction::SaveAs) => {
                        keep_open = false;
                        self.open_save_as(id);
                        next = self.dialog.take();
                    }
                    None => {}
                }
                if keep_open {
                    next = Some(Dialog::SaveConflict { id, external });
                }
            }
            Dialog::ConfirmTrust => {
                let root = self
                    .ide
                    .workspace()
                    .map(|w| w.root().display().to_string())
                    .unwrap_or_default();
                modal.show(ctx, |ui| {
                    ui.heading("Trust this folder?");
                    ui.label(root.as_str());
                    ui.label(
                        "Trusting lets language servers and build tools run code from this folder, \
                         such as build scripts and procedural macros, with your user's permissions. \
                         Trust is not a sandbox. Only trust code you would run yourself.",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Trust and run tools").clicked() {
                            keep_open = false;
                            if let Err(err) = self.ide.set_workspace_trust(true) {
                                self.notify(Notice::Error(err));
                            }
                        }
                        if crate::components::safe_button(ui, "Stay restricted").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if keep_open && !escape {
                    next = Some(Dialog::ConfirmTrust);
                }
            }
            Dialog::ConfirmRootPermission {
                root,
                folder,
                permission,
            } => {
                use ide_core::trust::Permission;
                let shown = folder.display().to_string();
                let (title, message, accept) = match permission {
                    Permission::WorkspaceExecution => (
                        "Trust this folder?",
                        format!(
                            "Trusting {shown} lets Sorite start its language servers, build tools, \
                             tasks and debuggers. They run code from this folder with your permissions.\n\n\
                             Only trust folders whose contents you trust."
                        ),
                        "Trust Folder",
                    ),
                    Permission::ExternalSharing => (
                        "Allow sharing with external services?",
                        format!(
                            "AI features may then send content from {shown} to the AI providers you \
                             configured. Each request is still shown to you first, and files excluded \
                             in the [ai] settings are never sent."
                        ),
                        "Allow Sharing",
                    ),
                };
                modal.show(ctx, |ui| {
                    ui.heading(title);
                    self.labels.show(ui, &message, ui.visuals().text_color());
                    ui.horizontal(|ui| {
                        // Cancel first: the default.
                        let cancel = crate::components::safe_button(ui, "Cancel");
                        if cancel.clicked() {
                            keep_open = false;
                        }
                        if crate::components::granting_button(ui, accept, true).1 {
                            keep_open = false;
                            // The folders may have changed while asking.
                            if self.ide.root(root).map(|w| w.root()) == Some(folder.as_path()) {
                                if let Err(err) =
                                    self.ide.set_root_permission(root, permission, true)
                                {
                                    self.notify(Notice::Error(err));
                                }
                            } else {
                                self.notify(Notice::Warning(
                                    "The folders changed meanwhile.".into(),
                                ));
                            }
                        }
                    });
                });
                if keep_open && !escape {
                    next = Some(Dialog::ConfirmRootPermission {
                        root,
                        folder,
                        permission,
                    });
                }
            }
            Dialog::ConfirmReload(id) => {
                let name = self
                    .ide
                    .document(id)
                    .map(|d| d.file_name())
                    .unwrap_or_default();
                modal.show(ctx, |ui| {
                    ui.heading("Discard your changes?");
                    ui.label(format!(
                        "Reloading {name} replaces your unsaved changes with the version on disk."
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Reload and discard mine").clicked() {
                            keep_open = false;
                            if let Err(err) = self.ide.reload_async(id) {
                                self.notify(Notice::Error(err.to_string()));
                            }
                        }
                        if crate::components::safe_button(ui, "Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if keep_open {
                    next = Some(Dialog::ConfirmReload(id));
                }
            }
            Dialog::Compare {
                id,
                title,
                left,
                disk,
                mine,
            } => {
                modal.show(ctx, |ui| {
                    ui.heading(&title);
                    ui.label(compare_summary(&disk, &mine));
                    ui.columns(2, |columns| {
                        for (ui, (title, text)) in columns
                            .iter_mut()
                            .zip([(left.as_str(), disk.as_str()), ("Yours", mine.as_str())])
                        {
                            ui.strong(title);
                            egui::ScrollArea::both()
                                .id_salt(title)
                                .max_height(crate::style::sizes(ui.ctx()).list_max)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(text).monospace())
                                            .extend(),
                                    );
                                });
                        }
                    });
                    if ui.button("Close").clicked() {
                        keep_open = false;
                    }
                });
                if keep_open {
                    next = Some(Dialog::Compare {
                        id,
                        title,
                        left,
                        disk,
                        mine,
                    });
                }
            }
            Dialog::SaveAs { id, mut input } => {
                let mut submit = false;
                modal.show(ctx, |ui| {
                    ui.heading("Save As");
                    let label = ui.label("New file path (must not exist yet):");
                    let response = ui
                        .add(
                            egui::TextEdit::singleline(&mut input)
                                .desired_width(crate::style::sizes(ui.ctx()).field_wide),
                        )
                        .labelled_by(label.id);
                    response.request_focus();
                    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() || enter {
                            submit = true;
                        }
                        if ui.button("Browse…").clicked() {
                            let current = PathBuf::from(input.trim());
                            let mut picker = rfd::FileDialog::new();
                            if let Some(dir) = current.parent().filter(|d| d.is_dir()) {
                                picker = picker.set_directory(dir);
                            }
                            if let Some(name) = current.file_name() {
                                picker = picker.set_file_name(name.to_string_lossy());
                            }
                            if let Some(chosen) = picker.save_file() {
                                input = chosen.display().to_string();
                                submit = true;
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if submit {
                    match self.ide.save_as(id, &expand_home(input.trim())) {
                        Ok(()) => keep_open = false,
                        Err(err) => self.notify(Notice::Error(err.to_string())),
                    }
                }
                if keep_open {
                    next = Some(Dialog::SaveAs { id, input });
                }
            }
            Dialog::RenameSymbol { mut input } => {
                let mut submit = false;
                modal.show(ctx, |ui| {
                    ui.heading("Rename Symbol");
                    let response = workflows::named(
                        ui.add(
                            egui::TextEdit::singleline(&mut input)
                                .desired_width(crate::style::sizes(ui.ctx()).field),
                        ),
                        "New name",
                    );
                    response.request_focus();
                    submit = ui.input(|i| i.key_pressed(Key::Enter));
                    ui.weak("The changes are shown for review before anything is applied.");
                });
                if submit {
                    if let Err(err) = self.ide.rename(&input) {
                        self.notify(Notice::Warning(err));
                    }
                } else if escape {
                    self.ide.cancel_rename();
                } else {
                    next = Some(Dialog::RenameSymbol { input });
                }
            }
            Dialog::Surround(doc, mut picker) => {
                let list: Vec<(usize, String)> = self
                    .ide
                    .templates_for(doc)
                    .into_iter()
                    .filter(|t| t.surround)
                    .map(|t| {
                        let label = if t.description.is_empty() {
                            t.prefix
                        } else {
                            t.description
                        };
                        (t.index, label)
                    })
                    .collect();
                let filtered: Vec<usize> = list
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, l))| {
                        picker.query.is_empty()
                            || ide_core::search::fuzzy_score(&picker.query, l).is_some()
                    })
                    .map(|(i, _)| i)
                    .collect();
                let shown: Vec<String> = filtered.iter().map(|&i| list[i].1.clone()).collect();
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong("Surround With");
                    picked = workflows::picker(ui, &mut picker, "Filter templates", &shown);
                });
                match picked {
                    Picked::Chosen(i) => {
                        let view = self.views.entry(doc).or_default();
                        view.surround = Some(list[filtered[i]].0);
                        view.request_focus = true;
                    }
                    Picked::Cancelled => {
                        self.views.entry(doc).or_default().request_focus = true;
                    }
                    Picked::Nothing => next = Some(Dialog::Surround(doc, picker)),
                }
            }
            Dialog::Lenses(doc, lenses, mut picker) => {
                let labels: Vec<String> = lenses.iter().map(|l| l.title.clone()).collect();
                let filtered: Vec<usize> = (0..labels.len())
                    .filter(|i| {
                        picker.query.is_empty()
                            || ide_core::search::fuzzy_score(&picker.query, &labels[*i]).is_some()
                    })
                    .collect();
                let shown: Vec<String> = filtered.iter().map(|&i| labels[i].clone()).collect();
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong("Code Lens Actions");
                    picked = workflows::picker(ui, &mut picker, "Filter code lenses", &shown);
                });
                match picked {
                    Picked::Chosen(i) => {
                        if let Err(err) = self.ide.run_code_lens(doc, lenses[filtered[i]].index) {
                            self.notify(Notice::Warning(err));
                        }
                        self.views.entry(doc).or_default().request_focus = true;
                    }
                    Picked::Cancelled => {
                        self.views.entry(doc).or_default().request_focus = true;
                    }
                    Picked::Nothing => next = Some(Dialog::Lenses(doc, lenses, picker)),
                }
            }
            Dialog::CodeActions(mut picker) => {
                let actions = self.ide.code_actions().unwrap_or_default();
                let labels: Vec<String> = actions
                    .iter()
                    .map(|a| {
                        let mut label = a.title.clone();
                        if a.opens {
                            label.push('…');
                        }
                        if a.preferred {
                            label.push_str("  (preferred)");
                        }
                        if let Some(reason) = &a.disabled {
                            label.push_str(&format!("  — unavailable: {reason}"));
                        }
                        label
                    })
                    .collect();
                let filtered: Vec<usize> = labels
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| {
                        picker.query.is_empty()
                            || ide_core::search::fuzzy_score(&picker.query, l).is_some()
                    })
                    .map(|(i, _)| i)
                    .collect();
                let shown: Vec<String> = filtered.iter().map(|&i| labels[i].clone()).collect();
                let title = self.ide.code_action_group().unwrap_or("Quick Fix");
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong(title);
                    picked = workflows::picker(ui, &mut picker, "Filter actions", &shown);
                });
                match picked {
                    Picked::Chosen(i) => match self.ide.choose_code_action(filtered[i]) {
                        // The actions inside a group, from their top.
                        Ok(_) if self.ide.code_action_group().is_some() => {
                            next = Some(Dialog::CodeActions(Default::default()));
                        }
                        Ok(events) => self.handle_ide_events(events),
                        Err(err) => {
                            self.notify(Notice::Warning(err));
                            next = Some(Dialog::CodeActions(picker));
                        }
                    },
                    Picked::Cancelled => self.ide.close_code_actions(),
                    Picked::Nothing => next = Some(Dialog::CodeActions(picker)),
                }
            }
            Dialog::VcsOperationPicker(offer, mut picker) => {
                let shown: Vec<String> = offer
                    .operations
                    .iter()
                    .map(|o| format!("{}: {}", o.group.label, o.label))
                    .collect();
                let filtered: Vec<usize> = (0..shown.len())
                    .filter(|&i| {
                        picker.query.is_empty()
                            || ide_core::search::fuzzy_score(&picker.query, &shown[i]).is_some()
                    })
                    .collect();
                let list: Vec<String> = filtered.iter().map(|&i| shown[i].clone()).collect();
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong(format!("{} Operations", offer.provider_label));
                    picked = workflows::picker(ui, &mut picker, "Filter operations", &list);
                });
                match picked {
                    Picked::Chosen(i) => {
                        next = Some(Dialog::VcsOperation(Box::new(
                            ide_workbench::model::vcs_form::OperationForm::new(*offer, filtered[i]),
                        )));
                    }
                    Picked::Cancelled => {}
                    Picked::Nothing => next = Some(Dialog::VcsOperationPicker(offer, picker)),
                }
            }
            Dialog::CompareRevision { path, mut input } => {
                let mut submit = false;
                modal.show(ctx, |ui| {
                    ui.heading("Compare with Revision");
                    let response = workflows::named(
                        ui.add(
                            egui::TextEdit::singleline(&mut input)
                                .hint_text("A revision, branch or tag")
                                .desired_width(crate::style::sizes(ui.ctx()).field),
                        ),
                        "Revision",
                    );
                    response.request_focus();
                    submit = ui.input(|i| i.key_pressed(Key::Enter)) && !input.trim().is_empty();
                });
                if submit {
                    let revision = input.trim().to_owned();
                    match self.ide.vcs_compare_with_current(&path, &revision) {
                        Ok(cmp) => {
                            let page = ide_workbench::model::diff::Page::fixed(
                                path,
                                format!("{revision} and current"),
                            );
                            self.show_fixed_comparison(cmp, page);
                        }
                        Err(e) => self.notify(Notice::Warning(format!("Could not compare: {e}"))),
                    }
                } else if !escape {
                    next = Some(Dialog::CompareRevision { path, input });
                }
            }
            Dialog::RunTask(mut picker) => {
                let configs: Vec<(ide_core::tasks::TaskId, String)> = self
                    .ide
                    .task_configs()
                    .iter()
                    .map(|c| (c.id.clone(), format!("{} ({})", c.label, c.action.label())))
                    .collect();
                let filtered: Vec<usize> = configs
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, l))| {
                        picker.query.is_empty()
                            || ide_core::search::fuzzy_score(&picker.query, l).is_some()
                    })
                    .map(|(i, _)| i)
                    .collect();
                let shown: Vec<String> = filtered.iter().map(|&i| configs[i].1.clone()).collect();
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong("Run Task");
                    picked = workflows::picker(ui, &mut picker, "Filter tasks", &shown);
                });
                match picked {
                    Picked::Chosen(i) => {
                        let task = configs[filtered[i]].0.clone();
                        self.tasks.model.selected = Some(task.clone());
                        self.run_task(&task);
                    }
                    Picked::Cancelled => {}
                    Picked::Nothing => next = Some(Dialog::RunTask(picker)),
                }
            }
            Dialog::ChooseTask {
                action,
                file,
                mut picker,
            } => {
                let fitting: Vec<_> = self
                    .ide
                    .tasks_for_action(action, file.as_deref())
                    .into_iter()
                    .filter_map(|id| self.ide.task_config(&id).cloned())
                    .collect();
                // Where a task belongs is said only when that differs.
                let several = fitting.iter().any(|c| c.project != fitting[0].project);
                let tasks: Vec<(ide_core::tasks::TaskId, String)> = fitting
                    .into_iter()
                    .map(|c| {
                        let of = c.project.as_deref().filter(|_| several);
                        let label = match of {
                            Some(id) => format!("{} · {}", c.label, project_folder(id)),
                            None => c.label,
                        };
                        (c.id, label)
                    })
                    .filter(|(_, l)| {
                        picker.query.is_empty()
                            || ide_core::search::fuzzy_score(&picker.query, l).is_some()
                    })
                    .collect();
                let shown: Vec<String> = tasks.iter().map(|(_, l)| l.clone()).collect();
                let title = format!("Choose {} Task", action.label());
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong(&title);
                    ui.weak(format!(
                        "Several tasks fit. {} starts the one you choose from now on; \
                         \u{201c}{title}\u{2026}\u{201d} changes it.",
                        action.label()
                    ));
                    picked = workflows::picker(ui, &mut picker, "Filter tasks", &shown);
                });
                match picked {
                    Picked::Chosen(i) => {
                        let task = tasks[i].0.clone();
                        match self.ide.choose_action_task(action, file.as_deref(), &task) {
                            Ok(()) => {
                                self.tasks.model.selected = Some(task.clone());
                                self.run_task(&task);
                            }
                            Err(e) => self.notify(Notice::Warning(e)),
                        }
                    }
                    Picked::Cancelled => {}
                    Picked::Nothing => {
                        next = Some(Dialog::ChooseTask {
                            action,
                            file,
                            picker,
                        });
                    }
                }
            }
            Dialog::Settings(mut settings) => {
                if self.settings_dialog(ctx, &mut settings) {
                    next = Some(Dialog::Settings(settings));
                }
            }
            Dialog::FirstLaunch(mut first) => {
                if self.first_launch_dialog(ctx, &mut first) {
                    next = Some(Dialog::FirstLaunch(first));
                }
            }
            Dialog::RunConfigurations(mut editor) => {
                if self.run_config_editor(ctx, &mut editor) {
                    next = Some(Dialog::RunConfigurations(editor));
                } else {
                    self.run_cache.stale();
                }
            }
            Dialog::TaskEditor(mut draft) => {
                let action = tasks_ui::task_editor(ctx, &mut draft);
                match action {
                    DraftAction::Save => {
                        let base = draft
                            .id
                            .as_ref()
                            .and_then(|id| self.ide.task_config(id))
                            .cloned();
                        let config = draft.to_config(base.as_ref());
                        let result = match &draft.id {
                            Some(_) => self.ide.update_task(config.clone()).map(|()| config.id),
                            None => self.ide.add_custom_task(config),
                        };
                        match result {
                            Ok(id) => self.tasks.model.selected = Some(id),
                            Err(err) => {
                                draft.error = Some(err);
                                next = Some(Dialog::TaskEditor(draft));
                            }
                        }
                    }
                    DraftAction::Delete => {
                        if let Some(id) = &draft.id
                            && let Err(err) = self.ide.remove_custom_task(id)
                        {
                            self.notify(Notice::Warning(err));
                        }
                    }
                    DraftAction::Cancel => {}
                    DraftAction::None => next = Some(Dialog::TaskEditor(draft)),
                }
            }
            Dialog::Definitions(mut picker) => {
                let root = self.ide.workspace().map(|w| w.root().to_path_buf());
                let list = self.ide.locations().cloned();
                let items: Vec<String> = list
                    .iter()
                    .flat_map(|l| &l.items)
                    .map(|item| {
                        let shown = root
                            .as_ref()
                            .and_then(|r| item.path.strip_prefix(r).ok())
                            .unwrap_or(&item.path)
                            .display()
                            .to_string();
                        format!(
                            "{shown}:{}  {}",
                            item.position.line + 1,
                            item.preview.as_deref().unwrap_or("")
                        )
                    })
                    .collect();
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong(list.as_ref().map_or("Definitions", |l| l.title.as_str()));
                    picked = workflows::picker(ui, &mut picker, "Filter", &items);
                });
                match picked {
                    Picked::Chosen(i) => {
                        let events = self.ide.open_location(i);
                        self.ide.close_locations();
                        self.handle_ide_events(events);
                    }
                    Picked::Cancelled => self.ide.close_locations(),
                    Picked::Nothing => next = Some(Dialog::Definitions(picker)),
                }
            }
            Dialog::VcsOperation(form) => {
                next = self
                    .operation_dialog(ctx, modal, form, escape)
                    .map(Dialog::VcsOperation);
            }
            Dialog::NewFromTemplate(form) => {
                next = self.new_from_template_dialog(ctx, modal, form);
            }
            Dialog::NewRecord(form) => next = self.new_record_dialog(ctx, modal, form),
            Dialog::AskMigration(ask) => next = self.ask_migration_dialog(ctx, modal, ask),
            Dialog::KeepTemplate(keep) => {
                next = self.keep_template_dialog(ctx, modal, keep);
            }
            Dialog::OwnTemplates => next = self.own_templates_dialog(ctx, modal),
            Dialog::NewProject(form) => {
                next = self
                    .new_project_dialog(ctx, modal, form, escape)
                    .map(Dialog::NewProject);
            }
            Dialog::Menu(d) => {
                if let Some(d) = self.menu_dialog(ctx, modal, d, escape) {
                    next = Some(Dialog::Menu(d));
                }
            }
            Dialog::HostSignIn { web, label } => {
                next = self.host_sign_in_dialog(ctx, web, label, escape);
            }
            Dialog::HostComment { line } => next = self.host_comment_dialog(ctx, line, escape),
            Dialog::HostReview { verdict } => {
                next = self.host_review_dialog(ctx, verdict, escape);
            }
            Dialog::HostSend(preview) => next = self.host_send_dialog(ctx, preview, escape),
            Dialog::VcsResults(results) => {
                next = self
                    .results_dialog(ctx, modal, results, escape)
                    .map(Dialog::VcsResults);
            }
            Dialog::KeyboardShortcuts { filter } => {
                next = self
                    .shortcuts_dialog(ctx, modal, filter, escape)
                    .map(|filter| Dialog::KeyboardShortcuts { filter });
            }
            Dialog::GoToLine { mut input } => {
                let mut submit = false;
                let lines = self
                    .active()
                    .and_then(|d| self.ide.document(d))
                    .map_or(0, |d| d.text.len_lines());
                modal.show(ctx, |ui| {
                    let label = ui.label(format!("Go to line (1–{lines}), optionally line:column"));
                    let response = ui
                        .add(
                            egui::TextEdit::singleline(&mut input)
                                .desired_width(crate::style::sizes(ui.ctx()).field),
                        )
                        .labelled_by(label.id);
                    response.request_focus();
                    submit = ui.input(|i| i.key_pressed(Key::Enter));
                });
                match (submit, workflows::parse_line_column(&input), self.active()) {
                    (true, Some((line, column)), Some(doc)) => {
                        self.ide.go_to_line(doc, line, column);
                        self.views.entry(doc).or_default().scroll_to_caret = true;
                    }
                    _ if escape => {}
                    _ => next = Some(Dialog::GoToLine { input }),
                }
            }
            Dialog::Name {
                kind,
                path,
                mut input,
            } => {
                let mut submit = false;
                let title = match kind {
                    NameKind::NewFile => "New File",
                    NameKind::NewFolder => "New Folder",
                    NameKind::Rename => "Rename",
                    NameKind::MoveWithReferences => "Move or Rename with Reference Updates",
                };
                modal.show(ctx, |ui| {
                    ui.heading(title);
                    ui.label(path.display().to_string());
                    let response = workflows::named(
                        ui.add(
                            egui::TextEdit::singleline(&mut input)
                                .desired_width(crate::style::sizes(ui.ctx()).field),
                        ),
                        title,
                    );
                    response.request_focus();
                    let enter = ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui
                            .button(match kind {
                                NameKind::Rename => "Rename",
                                NameKind::MoveWithReferences => "Move",
                                _ => "Create",
                            })
                            .clicked()
                            || enter
                        {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                let mut done = false;
                if submit {
                    let name = input.trim();
                    let result = match kind {
                        NameKind::NewFile => self.ide.create_file(&path, name).map(|_| ()),
                        NameKind::NewFolder => self.ide.create_folder(&path, name).map(|_| ()),
                        NameKind::Rename => self.ide.rename_path(&path, name).map(|new| {
                            self.shell.navigation.renamed(&path, &new);
                        }),
                        NameKind::MoveWithReferences => {
                            match self.ide.owner_root(&path).map(|w| w.root().join(name)) {
                                Some(target) => self
                                    .ide
                                    .move_with_references(&path, &target)
                                    .map_err(ide_core::fileops::FileOpError::Io),
                                None => Err(ide_core::fileops::FileOpError::Outside(
                                    path.display().to_string(),
                                )),
                            }
                        }
                    };
                    match result {
                        Ok(()) => done = true,
                        Err(err) => self.notify(Notice::Warning(err.to_string())),
                    }
                }
                if !done && keep_open && !escape {
                    next = Some(Dialog::Name { kind, path, input });
                }
            }
            Dialog::Transfer {
                key,
                copy,
                mut input,
            } => {
                use ide_workbench::model::files::{self, Preview};
                let title = if copy { "Copy To" } else { "Move To" };
                let plan = files::transfer(&self.ide, &key, &input, copy);
                let preview = plan.as_ref().map(|p| files::preview(&self.ide, p));
                let mut submit = false;
                modal.show(ctx, |ui| {
                    ui.heading(title);
                    let from = files::place_text(&self.ide, &key);
                    self.labels.show(ui, &from, ui.visuals().text_color());
                    let response = workflows::named(
                        ui.add(
                            egui::TextEdit::singleline(&mut input)
                                .desired_width(crate::style::sizes(ui.ctx()).field),
                        ),
                        "Destination",
                    );
                    response.request_focus();
                    // The core's checked steps, or why it refuses.
                    let weak = ui.visuals().weak_text_color();
                    let warn = ui.visuals().warn_fg_color;
                    match &preview {
                        Ok(Preview::Steps(steps)) => {
                            for step in steps {
                                self.labels.show(ui, step, weak);
                            }
                        }
                        Ok(Preview::Unsaved(name)) => {
                            self.labels
                                .show(ui, &format!("{name} has unsaved changes"), warn);
                        }
                        Ok(Preview::Refused(why)) => {
                            for line in why {
                                self.labels.show(ui, line, warn);
                            }
                        }
                        Err(why) => {
                            self.labels.show(ui, why, weak);
                        }
                    }
                    let ready = matches!(preview, Ok(Preview::Steps(_)));
                    let enter = ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.add_enabled(ready, egui::Button::new(title)).clicked()
                            || (enter && ready)
                        {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                let mut done = false;
                if submit && let Ok(plan) = &plan {
                    match files::run(&mut self.ide, plan) {
                        Ok(_) => done = true,
                        Err(Preview::Refused(why)) => self.notify(Notice::Warning(why.join("; "))),
                        Err(Preview::Unsaved(name)) => {
                            self.notify(Notice::Warning(format!("{name} has unsaved changes")))
                        }
                        Err(Preview::Steps(_)) => {}
                    }
                }
                if !done && keep_open && !escape {
                    next = Some(Dialog::Transfer { key, copy, input });
                }
            }
            Dialog::ConfirmSchemaDownload { doc, url } => {
                let mut download = false;
                modal.show(ctx, |ui| {
                    ui.heading("Download Schema");
                    ui.label(format!(
                        "Sorite will download the schema at {url} and the schemas it references, \
                         and keep them in its cache. Nothing from your files is sent."
                    ));
                    ui.horizontal(|ui| {
                        // Cancel first: the default (focused) choice.
                        let cancel = crate::components::safe_button(ui, "Cancel");
                        if ui.memory(|m| m.focused().is_none()) {
                            cancel.request_focus();
                        }
                        if cancel.clicked() {
                            keep_open = false;
                        }
                        download = ui.button("Download").clicked();
                    });
                });
                if download {
                    match self.ide.download_schema(doc, true) {
                        Ok(url) => self.notify(Notice::Info(format!("Downloading schema {url}…"))),
                        Err(err) => self.notify(Notice::Warning(format!("Download Schema: {err}"))),
                    }
                } else if keep_open && !escape {
                    next = Some(Dialog::ConfirmSchemaDownload { doc, url });
                }
            }
            Dialog::ConfirmDelete { path, unsaved } => {
                let mut delete = false;
                modal.show(ctx, |ui| {
                    ui.heading("Delete permanently?");
                    ui.label(path.display().to_string());
                    ui.label("This cannot be undone.");
                    if unsaved {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "Open files inside have unsaved changes; they will be lost.",
                        );
                    }
                    ui.horizontal(|ui| {
                        delete = ui.button("Delete").clicked();
                        if crate::components::safe_button(ui, "Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if delete {
                    match self.ide.delete_path(&path, unsaved) {
                        Ok(()) => self.shell.navigation.removed(&path),
                        Err(err) => self.notify(Notice::Warning(err.to_string())),
                    }
                } else if keep_open && !escape {
                    next = Some(Dialog::ConfirmDelete { path, unsaved });
                }
            }
            Dialog::ConfirmInvalidateCaches => {
                let mut clear = false;
                modal.show(ctx, |ui| {
                    ui.heading("Invalidate caches?");
                    ui.label(
                        "Sorite will delete this workspace's index caches. Your files are not \
                         touched. Indexes are rebuilt when next needed, which takes a moment.",
                    );
                    ui.horizontal(|ui| {
                        // Cancel first: the default (focused) choice.
                        let cancel = crate::components::safe_button(ui, "Cancel");
                        if ui.memory(|m| m.focused().is_none()) {
                            cancel.request_focus();
                        }
                        if cancel.clicked() {
                            keep_open = false;
                        }
                        clear = ui.button("Invalidate and Rebuild").clicked();
                    });
                });
                if clear {
                    if let Err(err) = self.ide.invalidate_caches() {
                        self.notify(Notice::Info(format!("Invalidate Caches: {err}")));
                    }
                } else if keep_open && !escape {
                    next = Some(Dialog::ConfirmInvalidateCaches);
                }
            }
            Dialog::ConfirmEvaluateProject { project, consent } => {
                let mut run = false;
                modal.show(ctx, |ui| {
                    ui.heading("Evaluate project model?");
                    ui.label(&consent);
                    ui.horizontal(|ui| {
                        // Cancel first: the default (focused) choice.
                        let cancel = crate::components::safe_button(ui, "Cancel");
                        if ui.memory(|m| m.focused().is_none()) {
                            cancel.request_focus();
                        }
                        if cancel.clicked() {
                            keep_open = false;
                        }
                        run = ui.button("Evaluate").clicked();
                    });
                });
                if run {
                    if let Err(err) = self.ide.evaluate_project(&project) {
                        self.notify(Notice::Warning(format!("Evaluate Project Model: {err}")));
                    }
                } else if keep_open && !escape {
                    next = Some(Dialog::ConfirmEvaluateProject { project, consent });
                }
            }
            Dialog::ConfirmRefactoring { reasons, approvals } => {
                let mut answer = None;
                modal.show(ctx, |ui| {
                    answer = self.refactoring_confirm_dialog(ui, &reasons);
                });
                match answer {
                    Some(true) => self.apply_refactoring_now(&approvals),
                    Some(false) => {}
                    None if escape => {}
                    None => next = Some(Dialog::ConfirmRefactoring { reasons, approvals }),
                }
            }
            Dialog::InterruptedChanges => {
                let mut open = true;
                modal.show(ctx, |ui| {
                    open = self.interrupted_dialog(ui);
                });
                if open && !escape {
                    next = Some(Dialog::InterruptedChanges);
                }
            }
            Dialog::Recovery => {
                let entries = self.ide.recoverable().to_vec();
                let mut recover = None;
                let mut discard = None;
                modal.show(ctx, |ui| {
                    ui.heading("Recover unsaved changes");
                    ui.label("Sorite found changes that were not saved when it last closed. Recovering never changes the file on disk.");
                    for entry in &entries {
                        ui.horizontal(|ui| {
                            let name = if entry.untitled {
                                "Untitled buffer".to_owned()
                            } else {
                                entry.path.display().to_string()
                            };
                            ui.label(name);
                            if ui.button("Recover").clicked() {
                                recover = Some(entry.key.clone());
                            }
                            if ui.button("Discard").clicked() {
                                discard = Some(entry.key.clone());
                            }
                        });
                    }
                    if crate::components::safe_button(ui, "Later").clicked() {
                        keep_open = false;
                    }
                });
                if let Some(key) = recover {
                    match self.ide.recover(&key) {
                        Ok(doc) => self.show_document(doc),
                        Err(err) => self.notify(Notice::Warning(err)),
                    }
                }
                if let Some(key) = discard {
                    self.ide.discard_recovery(&key);
                }
                if keep_open && !escape && !self.ide.recoverable().is_empty() {
                    next = Some(Dialog::Recovery);
                }
            }
            Dialog::Review(mut review) => {
                let action = self.review_dialog(ctx, &mut review);
                match action {
                    Some(ReviewAction::Apply) => {
                        let accepted = |c: usize, e: usize| review.is_accepted(c, e);
                        // Bound to what the dialog showed: a file changed on
                        // disk or in the editor meanwhile is refused.
                        match self
                            .ide
                            .apply_reviewed(&review.proposal, &accepted, &review.preview)
                        {
                            Ok(_) => {
                                self.notify(Notice::Info(format!(
                                    "Applied “{}”. Review and save the changed files; Edit > Undo Last Multi-File Change reverts it.",
                                    review.proposal.title
                                )));
                                let files = self.proposal_files(&review.proposal);
                                self.agent_review_done(Some(files));
                            }
                            Err(conflicts) => {
                                self.notify(Notice::Warning(format!(
                                    "Nothing was changed: {}",
                                    conflicts
                                        .iter()
                                        .map(ToString::to_string)
                                        .collect::<Vec<_>>()
                                        .join("; ")
                                )));
                                self.agent_review_done(None);
                            }
                        }
                    }
                    Some(ReviewAction::Cancel) => self.agent_review_done(None),
                    None => next = Some(Dialog::Review(review)),
                }
            }
            Dialog::AiPreview { id } => {
                // Gone when replaced, or dropped when AI was switched off.
                next = self.preview_dialog(ctx, id);
            }
            Dialog::AiInstruction { mut input } => {
                let mut submit = false;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.heading("Edit with AI");
                    ui.label("Describe the change. The answer is a proposal you review; nothing changes until you apply it.");
                    let field = ui.add(
                        egui::TextEdit::multiline(&mut input)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    workflows::named(field.clone(), "Change to make");
                    field.request_focus();
                    ui.horizontal(|ui| {
                        submit = ui.button("Preview Request…").clicked();
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if submit && !input.trim().is_empty() {
                    self.ai_edit_selection(input.trim().to_owned());
                } else if keep_open && !escape {
                    next = Some(Dialog::AiInstruction { input });
                }
            }
            Dialog::AiApproval { what, confirmation } => {
                next = self.approval_dialog(ctx, what, confirmation);
            }
        }
        if self.dialog.is_none() {
            self.dialog = next;
        }
    }

    /// Called at the start of a frame: in typing mode, apply one keystroke so
    /// the frame includes re-highlighting and re-layout of the edited text.
    fn perf_before_frame(&mut self) {
        self.perf.frame_started = Some(Instant::now());
        self.perf.synthetic_input = false;
        self.workload_before_frame();
        if let (Some(remaining), Some(doc)) = (self.perf.typing, self.active())
            && remaining > 0
            && self.perf.frames >= 3
        {
            let ch = if remaining % 6 == 0 { " " } else { "x" };
            self.ide
                .edit(doc, ide_core::text::EditCommand::Type(ch.into()));
            self.perf.synthetic_input = true;
            self.views.entry(doc).or_default().scroll_to_caret = true;
        }
    }

    fn perf_hooks(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.perf.frames += 1;
        if self.perf.workload.is_some() {
            self.workload_after_frame(ctx);
            return;
        }
        if self.perf.reported {
            return;
        }
        if let Some(remaining) = self.perf.typing {
            if self.active().is_none() {
                // Files are opened in the background; give a large file
                // time to arrive before reporting that none was opened.
                if self.perf.process_start.elapsed() < Duration::from_secs(30) {
                    ctx.request_repaint();
                    return;
                }
                println!(
                    "{{\"metric\":\"typing\",\"error\":\"open a file: sorite --perf-typing N FILE\"}}"
                );
                self.perf.reported = true;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if self.perf.frames > 3 {
                let ui_ms = self
                    .perf
                    .frame_started
                    .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0); // not a size: seconds to ms
                // cpu_usage describes the previous frame (ui + tessellation + paint submission).
                // Parsing runs on the syntax worker; this is its latest
                // parse, not time spent in this frame.
                let parse_ms = self
                    .active()
                    .and_then(|d| self.ide.syntax_parse_time(d))
                    .map_or(0.0, |d| d.as_secs_f64() * 1000.0); // not a size: seconds to ms
                self.perf
                    .typing_samples
                    .push((ui_ms, frame.info().cpu_usage, parse_ms));
                self.perf.typing = Some(remaining - 1);
            }
            if remaining > 1 || self.perf.frames <= 3 {
                ctx.request_repaint();
                return;
            }
            let mut ui_times: Vec<f64> = self.perf.typing_samples.iter().map(|s| s.0).collect();
            let mut parse: Vec<f64> = self.perf.typing_samples.iter().map(|s| s.2).collect();
            let mut cpu: Vec<f64> = self
                .perf
                .typing_samples
                .iter()
                .filter_map(|s| s.1)
                .map(|c| f64::from(c) * 1000.0) // not a size: seconds to ms
                .collect();
            let stats = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                if v.is_empty() {
                    return "null".to_owned();
                }
                let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
                format!(
                    "{{\"median_ms\":{:.3},\"p95_ms\":{:.3},\"max_ms\":{:.3},\"samples\":{}}}",
                    q(0.5),
                    q(0.95), // not a size: a percentile
                    v[v.len() - 1],
                    v.len()
                )
            };
            let lines = self
                .active()
                .and_then(|d| self.ide.document(d))
                .map_or(0, |d| d.text.len_lines());
            println!(
                "{{\"metric\":\"typing\",\"renderer\":{:?},\"presenter\":\"{:?}\",\"surface_bytes\":{},\"document_lines\":{lines},\"ui_pass\":{},\"frame_cpu\":{},\"syntax_reparse\":{}}}",
                self.perf.renderer,
                self.editor.presenter(),
                self.editor.presenter_bytes(),
                stats(&mut ui_times),
                stats(&mut cpu),
                stats(&mut parse)
            );
            self.perf.reported = true;
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.perf.startup {
            if self.perf.frames == 1 {
                self.perf.first_ui_done = Some(self.perf.process_start.elapsed());
                ctx.request_repaint();
            } else if !self.startup.tracker.is_interactive() {
                // Reopened tabs are still being read: usable comes later.
                ctx.request_repaint_after(Duration::from_millis(5));
            } else {
                // The previous frame has been presented; the core's
                // tracker keeps the first visible frame and usable apart
                // (Phase 3 038).
                let presented = self.perf.process_start.elapsed();
                let memory = process_tree_memory(std::process::id());
                let report = self.startup.tracker.report();
                let ms = |d: Option<Duration>| match d {
                    Some(d) => format!("{:.1}", d.as_secs_f64() * 1000.0), // not a size: seconds to ms
                    None => "null".to_owned(),
                };
                let stages = report
                    .stages
                    .iter()
                    .map(|(stage, at)| format!("\"{stage:?}\":{}", ms(Some(*at))))
                    .collect::<Vec<_>>()
                    .join(",");
                println!(
                    "{{\"metric\":\"startup\",\"renderer\":{:?},\"first_ui_built_ms\":{:.1},\"first_frame_presented_ms\":{:.1},\"first_visible_frame_ms\":{},\"usable_ms\":{},\"splash_shown\":{},\"stages_ms\":{{{stages}}},\"rss_kib\":{},\"pss_kib\":{}}}",
                    self.perf.renderer,
                    self.perf.first_ui_done.unwrap_or_default().as_secs_f64() * 1000.0, // not a size: seconds to ms
                    presented.as_secs_f64() * 1000.0, // not a size: seconds to ms
                    ms(report.first_visible_frame),
                    ms(report.usable),
                    report.splash_shown,
                    memory.as_ref().map_or(0, ProcessTreeMemory::total_rss_kib),
                    memory
                        .as_ref()
                        .and_then(ProcessTreeMemory::total_pss_kib)
                        .map_or_else(|| "null".into(), |v| v.to_string()),
                );
                self.perf.reported = true;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if let Some(seconds) = self.perf.idle_memory {
            let wait = Duration::from_secs(seconds);
            let elapsed = self.perf.process_start.elapsed();
            if elapsed >= wait {
                if let Some(tree) = process_tree_memory(std::process::id()) {
                    for p in &tree.processes {
                        println!(
                            "{{\"metric\":\"idle_memory_process\",\"pid\":{},\"name\":\"{}\",\"rss_kib\":{},\"pss_kib\":{}}}",
                            p.pid,
                            p.name,
                            p.rss_kib,
                            p.pss_kib.map_or_else(|| "null".into(), |v| v.to_string())
                        );
                    }
                    let document_bytes: u64 = self
                        .ide
                        .documents()
                        .map(|d| d.text.rope().len_bytes() as u64)
                        .sum();
                    if let Some(scopes) = ide_workbench::scopes::split(
                        &tree,
                        &self.ide.service_pids(),
                        document_bytes,
                    ) {
                        println!("{}", scopes.to_json());
                    }
                    println!(
                        "{{\"metric\":\"idle_memory\",\"renderer\":{:?},\"after_s\":{seconds},\"frames\":{},\"processes\":{},\"rss_kib\":{},\"pss_kib\":{}}}",
                        self.perf.renderer,
                        self.perf.frames,
                        tree.processes.len(),
                        tree.total_rss_kib(),
                        tree.total_pss_kib()
                            .map_or_else(|| "null".into(), |v| v.to_string())
                    );
                } else if let Some(own) = ide_core::metrics::own_usage() {
                    // No process table to walk (Windows, macOS): this
                    // process alone, which starts no other for one file.
                    println!(
                        "{{\"metric\":\"idle_memory\",\"renderer\":{:?},\"after_s\":{seconds},\"frames\":{},\"processes\":1,\"own\":{}}}",
                        self.perf.renderer,
                        self.perf.frames,
                        own.measures_json()
                    );
                }
                self.perf.reported = true;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(wait - elapsed);
            }
        }
    }
}

/// The egui shortcut for a chord, if egui knows the key.
fn to_shortcut(chord: &KeyChord) -> Option<KeyboardShortcut> {
    let key = Key::from_name(&chord.key)?;
    let mut modifiers = Modifiers::NONE;
    if chord.primary {
        modifiers = modifiers.plus(Modifiers::COMMAND);
    }
    if chord.shift {
        modifiers = modifiers.plus(Modifiers::SHIFT);
    }
    if chord.alt {
        modifiers = modifiers.plus(Modifiers::ALT);
    }
    Some(KeyboardShortcut::new(modifiers, key))
}

fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

impl eframe::App for SoriteApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.perf_before_frame();
        self.startup_frame(&ctx);
        if std::env::var_os("SORITE_DEBUG_REPAINT").is_some() {
            eprintln!(
                "frame {} at {:.0} ms causes {:?}",
                self.perf.frames,
                self.perf.process_start.elapsed().as_secs_f64() * 1000.0, // not a size: seconds to ms
                ctx.repaint_causes()
            );
        }
        // An update of its extension may change a theme's colours.
        self.apply_fonts(&ctx);
        let sizes = style::LookSizes {
            icons: self.ide.appearance().settings().icon_size,
            interface_text: self.ide.fonts().interface_size,
        };
        let look = (
            self.ide.theme().id.clone(),
            self.ide.theme().own.clone(),
            sizes,
        );
        if self.applied_theme.as_ref() != Some(&look) {
            style::apply(&ctx, self.ide.theme(), sizes);
            self.applied_theme = Some(look);
        }
        self.process_events(&ctx);
        crate::pack_icons::begin_frame(&ctx, &self.ide);
        self.ide.begin_pictures();
        self.editor.pictures.begin_frame();
        self.release_pictures(&ctx);
        self.release_fonts(&ctx);
        #[cfg(feature = "dev-agent-bridge")]
        self.bridge_frame(&ctx);
        self.open_shown_restored();
        self.save_session(false);
        self.open_dropped(&ctx);
        self.handle_close_request(&ctx);
        self.handle_shortcuts(&ctx);
        #[cfg(target_os = "macos")]
        self.native_menu_bar(&ctx);
        self.semantic_dialogs();

        if let Some(gallery) = &mut self.gallery {
            egui::CentralPanel::default().show(ui, |ui| {
                if ui.button("Toggle Light/Dark Theme").clicked() {
                    self.ide.toggle_theme();
                }
                crate::gallery::show(ui, gallery);
            });
            return;
        }
        self.follow_locations();
        self.follow_vcs_runs();
        if self.previews.parent.is_none() && !self.previews.tabs.is_empty() {
            self.previews.parent = markdown_preview_ui::x11_window(frame);
        }
        self.follow_previews(&ctx);
        self.shell_frame(ui);
        #[cfg(feature = "remote-experiment")]
        self.elsewhere_frame(&ctx);

        // Before the dialog draws: it may move focus into itself.
        self.dialog_focus.track(&ctx, self.dialog.is_some());
        self.dialogs(&ctx);
        self.waiting.advance(&mut self.dialog);
        self.previews_after_frame();
        self.follow_notifications(&ctx);
        self.transient_notifications(&ctx);
        self.splash(&ctx);
        self.perf_hooks(&ctx, frame);
        self.last_place = self.current_place();

        // Syntax and file work run in the background; their waker repaints.
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.bookmarks.keep(&mut self.ide);
        // The arrangement is written before the core shuts down (which
        // waits for the session writer).
        self.save_session(true);
        self.ide.shutdown();
        if self.restart {
            let workspace = self.ide.workspace().map(|w| w.root().to_path_buf());
            if let Err(err) = crate::start_again(workspace.as_deref()) {
                log::error!("could not start Sorite again: {err}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::compare_summary;

    #[test]
    fn compare_summary_reports_the_first_differing_line() {
        assert_eq!(
            compare_summary("a\nb\n", "a\nb\n"),
            "The contents are identical."
        );
        assert_eq!(
            compare_summary("a\nb\nc\n", "a\nX\nc\n"),
            "First difference at line 2. On disk: 3 lines, yours: 3 lines."
        );
        assert_eq!(
            compare_summary("a\n", "a\nb\n"),
            "First difference at line 2. On disk: 1 lines, yours: 2 lines."
        );
    }
}

#[path = "accessibility_ui.rs"]
mod accessibility_ui;
#[cfg(feature = "dev-agent-bridge")]
#[path = "agent_bridge.rs"]
pub(crate) mod agent_bridge;
#[path = "agent_session_ui.rs"]
mod agent_session_ui;
#[path = "ai_management_ui.rs"]
mod ai_management_ui;
#[path = "ai_ui.rs"]
mod ai_ui;
#[path = "ai_workbench_ui.rs"]
mod ai_workbench_ui;
#[path = "api_ui.rs"]
mod api_ui;
#[path = "binary_explorer_ui.rs"]
mod binary_explorer_ui;
#[path = "bookmarks_ui.rs"]
mod bookmarks_ui;
#[path = "build_reports_ui.rs"]
mod build_reports_ui;
#[path = "clipboard_history_ui.rs"]
mod clipboard_history_ui;
#[path = "code_health_ui.rs"]
mod code_health_ui;
#[path = "component_tree_ui.rs"]
mod component_tree_ui;
#[path = "crash_lab_ui.rs"]
mod crash_lab_ui;
#[path = "cron_studio_ui.rs"]
mod cron_studio_ui;
#[path = "data_tools_ui.rs"]
mod data_tools_ui;
#[path = "documentation_checks_ui.rs"]
mod documentation_checks_ui;
#[path = "file_templates_ui.rs"]
mod file_templates_ui;
#[path = "font_ui.rs"]
mod font_ui;
#[path = "fonts_ui.rs"]
pub(crate) mod fonts_ui;
#[path = "generated_code_ui.rs"]
mod generated_code_ui;
#[path = "gherkin_ui.rs"]
mod gherkin_ui;
#[path = "hex_ui.rs"]
mod hex_ui;
#[path = "ignore_files_ui.rs"]
mod ignore_files_ui;
#[path = "image_ui.rs"]
mod image_ui;
#[path = "injection_ui.rs"]
mod injection_ui;
#[path = "json_schema_ui.rs"]
mod json_schema_ui;
#[path = "localization_ui.rs"]
mod localization_ui;
#[path = "markers_ui.rs"]
mod markers_ui;
#[path = "memory_layout_ui.rs"]
mod memory_layout_ui;
#[path = "migrations_ui.rs"]
mod migrations_ui;
#[path = "regex_play_ui.rs"]
mod regex_play_ui;
#[path = "run_files_ui.rs"]
mod run_files_ui;
#[path = "scratchpads_ui.rs"]
mod scratchpads_ui;
#[path = "smart_paste_ui.rs"]
mod smart_paste_ui;
#[path = "snapshots_ui.rs"]
mod snapshots_ui;
#[path = "style_sheets_ui.rs"]
mod style_sheets_ui;
#[path = "test_lab_ui.rs"]
mod test_lab_ui;

#[path = "shell_ui.rs"]
mod shell_ui;

#[path = "toolbar_ui.rs"]
mod toolbar_ui;

#[path = "run_configs_ui.rs"]
mod run_configs_ui;

#[cfg(feature = "remote-experiment")]
#[path = "elsewhere_ui.rs"]
pub(crate) mod elsewhere_ui;
#[path = "extension_profiles_ui.rs"]
mod extension_profiles_ui;
#[path = "extensions_ui.rs"]
mod extensions_ui;

#[path = "artifacts_ui.rs"]
mod artifacts_ui;
#[path = "contributed_tabs_ui.rs"]
mod contributed_tabs_ui;
#[path = "contributed_ui.rs"]
mod contributed_ui;
#[path = "diff_ui.rs"]
mod diff_ui;
#[path = "markdown_preview_ui.rs"]
mod markdown_preview_ui;
#[path = "merge_ui.rs"]
mod merge_ui;
#[path = "vcs_history_ui.rs"]
mod vcs_history_ui;

#[path = "notifications_ui.rs"]
mod notifications_ui;

#[path = "history_ui.rs"]
mod history_ui;

#[path = "architecture_ui.rs"]
mod architecture_ui;
#[path = "change_impact_ui.rs"]
mod change_impact_ui;
#[path = "history_context_ui.rs"]
mod history_context_ui;
#[path = "refactoring_ui.rs"]
mod refactoring_ui;
#[path = "service_connections_ui.rs"]
mod service_connections_ui;
#[path = "service_fields_ui.rs"]
mod service_fields_ui;
#[path = "service_streams_ui.rs"]
mod service_streams_ui;
#[path = "services_ui.rs"]
mod services_ui;

#[path = "colour_ui.rs"]
mod colour_ui;

#[path = "number_ui.rs"]
mod number_ui;

#[path = "coverage_ui.rs"]
mod coverage_ui;
#[path = "line_change_ui.rs"]
mod line_change_ui;
#[path = "picture_ui.rs"]
pub(crate) mod picture_ui;
#[path = "requirement_ui.rs"]
mod requirement_ui;

#[path = "character_ui.rs"]
mod character_ui;

#[path = "vcs_ui.rs"]
mod vcs_ui;

#[path = "perf_workloads.rs"]
mod perf_workloads;

#[path = "ai_keys_ui.rs"]
mod ai_keys_ui;
#[path = "change_requests_ui.rs"]
mod change_requests_ui;
#[path = "dependencies_ui.rs"]
mod dependencies_ui;
#[path = "documentation_ui.rs"]
mod documentation_ui;
#[path = "first_launch_ui.rs"]
mod first_launch_ui;
#[path = "http_ui.rs"]
mod http_ui;
#[path = "menus_ui.rs"]
mod menus_ui;
#[path = "navigation_ui.rs"]
mod navigation_ui;
#[path = "profiler_ui.rs"]
mod profiler_ui;
#[path = "resources_ui.rs"]
mod resources_ui;
#[path = "session_ui.rs"]
mod session_ui;
#[path = "settings_ui.rs"]
mod settings_ui;
#[path = "startup_ui.rs"]
mod startup_ui;
#[path = "tests_ui.rs"]
mod tests_ui;
#[path = "welcome_ui.rs"]
mod welcome_ui;

#[cfg(test)]
#[path = "ui_tests.rs"]
mod ui_tests;

/// A menu entry: its title, and its shortcut when it has one (an empty
/// shortcut text would end the accessible name with a space).
fn menu_button(shown: &app_menu::Shown) -> egui::Button<'_> {
    let button = egui::Button::new(&shown.title);
    match &shown.shortcut {
        Some(keys) => button.shortcut_text(keys),
        None => button,
    }
}

/// The project tool window of a workspace, in the view and with the
/// Follow Active File setting its layout stored (UI-007).
fn explorer_for(
    options: &std::collections::BTreeMap<String, String>,
) -> ide_workbench::model::explorer::Explorer {
    let mut explorer = ide_workbench::model::explorer::Explorer::default();
    explorer.load_options(options);
    explorer
}

/// The find bar's matches in a document, or the pattern's error.
type Found = Result<std::rc::Rc<Vec<std::ops::Range<usize>>>, String>;

/// What the application menu chose, carried out after drawing.
#[derive(Debug, Default)]
pub(super) struct MenuPick {
    pub(super) command: Option<String>,
    pub(super) recent: Option<PathBuf>,
    pub(super) view: Option<&'static str>,
    pub(super) refresh: bool,
}

/// The hierarchy a command opens, if it is a hierarchy command.
fn hierarchy_kind(id: &str) -> Option<ide_core::semantics::Hierarchy> {
    use ide_core::commands::ids;
    use ide_core::semantics::Hierarchy as H;
    match id {
        ids::INCOMING_CALLS => Some(H::IncomingCalls),
        ids::OUTGOING_CALLS => Some(H::OutgoingCalls),
        ids::SUPERTYPES => Some(H::Supertypes),
        ids::SUBTYPES => Some(H::Subtypes),
        _ => None,
    }
}
