//! Command registry. Commands are identified by string ids so built-in,
//! UI and extension commands share one namespace and one palette.
//!
//! Every command carries its metadata here (title, description, category,
//! icon, default shortcut, contexts, menus, permission), so the palette,
//! main menu, keys, toolbar, rails and context menus of every frontend list
//! the same commands from one source and run them through one path. The
//! core checks a command's contexts and permission again when it runs one
//! ([`CommandRegistry::availability`]).
//!
//! Every command also carries its handler (PF-007, ADR 0051): a native
//! function owned by a subsystem, a declarative manifest action, a
//! frontend's own implementation, or an endpoint of a future executable
//! tier (reserved). First-party commands, a frontend's local commands and
//! extension commands register through the same path; an id is registered
//! once, so nothing can replace, wrap or observe another origin's command.

use std::collections::{BTreeMap, HashMap};

use ide_extensions::ActiveContributions;
pub use ide_extensions::{CommandAction, CommandContext, MenuLocation};

/// Built-in command ids. UI-only commands (dialogs, palette) are listed so
/// they appear in the palette; the UI executes them.
pub mod ids {
    pub const OPEN_FOLDER: &str = "file.openFolder";
    pub const SAVE: &str = "file.save";
    pub const SAVE_ALL: &str = "file.saveAll";
    pub const SAVE_AS: &str = "file.saveAs";
    pub const CLOSE: &str = "file.close";
    pub const UNDO: &str = "edit.undo";
    pub const REDO: &str = "edit.redo";
    pub const SELECT_ALL: &str = "edit.selectAll";
    /// Grow every selection to the next syntax node (P4-023).
    pub const EXPAND_SELECTION: &str = "edit.expandSelection";
    /// Back to the selections before the last expansion (P4-023).
    pub const SHRINK_SELECTION: &str = "edit.shrinkSelection";
    pub const TOGGLE_THEME: &str = "view.toggleTheme";
    pub const COMMAND_PALETTE: &str = "view.commandPalette";
    pub const TOGGLE_PROBLEMS: &str = "view.toggleProblems";
    pub const TRUST_WORKSPACE: &str = "workspace.trust";
    pub const RESTRICT_WORKSPACE: &str = "workspace.restrict";
    pub const ALLOW_SHARING: &str = "workspace.allowSharing";
    pub const DENY_SHARING: &str = "workspace.denySharing";
    pub const GOTO_DEFINITION: &str = "language.gotoDefinition";
    pub const RESTART_SERVERS: &str = "language.restartServers";
    pub const EXPLAIN_SELECTION: &str = "ai.explainSelection";
    pub const AI_CHAT: &str = "ai.toggleChat";
    pub const AI_INLINE_SUGGEST: &str = "ai.inlineSuggest";
    pub const AI_ALLOW_INLINE: &str = "ai.allowInline";
    pub const AI_STOP_INLINE: &str = "ai.stopInline";
    pub const AI_EDIT_SELECTION: &str = "ai.editSelection";
    pub const AI_EXPLAIN_SYMBOL: &str = "ai.explainSymbol";
    pub const AI_EXPLAIN_DIAGNOSTIC: &str = "ai.explainDiagnostic";
    pub const AI_SUGGEST_FIX: &str = "ai.suggestFix";
    pub const AI_GENERATE_TESTS: &str = "ai.generateTests";
    pub const AI_REVIEW_CHANGES: &str = "ai.reviewChanges";
    pub const AI_EXPLAIN_BUILD_FAILURE: &str = "ai.explainBuildFailure";
    pub const AI_EXPLAIN_TEST_FAILURE: &str = "ai.explainTestFailure";
    pub const AI_EXPLAIN_DEBUGGER: &str = "ai.explainDebuggerState";
    pub const AI_EXPLAIN_PREDICTION: &str = "ai.explainPrediction";
    pub const AI_DEBUG_FIX: &str = "ai.suggestDebugFix";
    pub const AI_COMMIT_MESSAGE: &str = "ai.generateCommitMessage";
    pub const AI_EXPLAIN_CONFLICT: &str = "ai.explainConflict";
    pub const AI_EXPLAIN_COVERAGE: &str = "ai.explainCoverage";
    pub const AI_EXPLAIN_PROFILE: &str = "ai.explainProfile";
    pub const AI_EXPLAIN_DEPENDENCIES: &str = "ai.explainDependencies";
    pub const AI_EXPLAIN_ARTIFACT: &str = "ai.explainArtifact";
    pub const AI_REVIEW_WITH_EVIDENCE: &str = "ai.reviewWithEvidence";
    pub const AI_EXPLAIN_ARCHITECTURE: &str = "ai.explainArchitecture";
    pub const AI_DOCUMENT_CODE: &str = "ai.documentCode";
    pub const AI_ALLOW_DEBUGGER: &str = "ai.allowDebuggerSharing";
    pub const AI_STOP_DEBUGGER: &str = "ai.stopDebuggerSharing";
    pub const AI_AGENT: &str = "ai.toggleAgent";
    pub const MANAGE_EXTENSIONS: &str = "extensions.manage";
    pub const NEW_FILE: &str = "file.new";
    pub const RENAME_FILE: &str = "file.rename";
    pub const DELETE_FILE: &str = "file.delete";
    pub const RECOVER: &str = "file.recover";
    pub const FIND: &str = "edit.find";
    pub const REPLACE: &str = "edit.replace";
    pub const FIND_IN_FILES: &str = "search.findInFiles";
    pub const QUICK_OPEN: &str = "go.quickOpen";
    pub const GO_TO_LINE: &str = "go.toLine";
    pub const GO_BACK: &str = "go.back";
    pub const GO_FORWARD: &str = "go.forward";
    pub const UNDO_TRANSACTION: &str = "edit.undoLastChangeSet";
    pub const REDO_TRANSACTION: &str = "edit.redoLastChangeSet";
    pub const SAVE_TRANSACTION: &str = "edit.saveLastChangeSet";
    pub const CANCEL_TRANSACTION_SAVE: &str = "edit.cancelChangeSetSave";
    pub const INTERRUPTED_CHANGES: &str = "edit.reviewInterruptedChanges";
    pub const NEXT_TAB: &str = "app.nextTab";
    pub const PREVIOUS_TAB: &str = "app.previousTab";
    pub const TRIGGER_SUGGEST: &str = "editor.triggerSuggest";
    pub const SIGNATURE_HELP: &str = "editor.signatureHelp";
    pub const SHOW_HOVER: &str = "editor.showHover";
    pub const FIND_REFERENCES: &str = "language.findReferences";
    pub const GOTO_IMPLEMENTATIONS: &str = "language.goToImplementations";
    pub const INCOMING_CALLS: &str = "language.showIncomingCalls";
    pub const OUTGOING_CALLS: &str = "language.showOutgoingCalls";
    pub const SUPERTYPES: &str = "language.showSupertypes";
    pub const SUBTYPES: &str = "language.showSubtypes";
    pub const GO_TO_TEST: &str = "language.goToTestOrSource";
    pub const RELATED_SYMBOLS: &str = "language.showRelatedSymbols";
    pub const CROSS_LANGUAGE: &str = "language.showCrossLanguageRelations";
    pub const EXPAND_MACRO: &str = "language.expandMacro";
    /// List the query pipelines of the document (LINQ) with their types
    /// and when they run (ADR 0108 stage 2; runs nothing).
    pub const INSPECT_QUERIES: &str = "language.inspectQueries";
    pub const SWITCH_SOURCE_HEADER: &str = "language.switchSourceHeader";
    pub const SHOW_INCLUDES: &str = "language.showIncludes";
    pub const SELECT_BUILD_CONTEXT: &str = "project.selectBuildConfiguration";
    pub const RENAME_SYMBOL: &str = "language.renameSymbol";
    pub const FORMAT_DOCUMENT: &str = "language.formatDocument";
    pub const FORMAT_SELECTION: &str = "language.formatSelection";
    /// Format the embedded region at the caret (ADR 0096 decision 4).
    pub const FORMAT_EMBEDDED: &str = "language.formatEmbeddedCode";
    pub const QUICK_FIX: &str = "language.quickFix";
    pub const REFACTOR: &str = "language.refactor";
    pub const EXTRACT: &str = "language.extract";
    pub const MOVE_SYMBOL: &str = "language.move";
    pub const ORGANIZE_IMPORTS: &str = "language.organizeImports";
    pub const REMOVE_UNUSED_IMPORTS: &str = "language.removeUnusedImports";
    pub const FIX_ALL: &str = "language.fixAll";
    /// The preferred quick fixes of the file as one reviewed change (P4-016).
    pub const APPLY_SAFE_FIXES: &str = "language.applySafeFixes";
    // The refactoring catalogue (P4-014): each offered only where the
    // document's provider can perform it.
    pub const MOVE_WITH_REFERENCES: &str = "language.moveWithReferences";
    pub const EXTRACT_VARIABLE: &str = "language.extractVariable";
    pub const EXTRACT_CONSTANT: &str = "language.extractConstant";
    pub const EXTRACT_FUNCTION: &str = "language.extractFunction";
    pub const EXTRACT_TYPE: &str = "language.extractType";
    pub const INTRODUCE_PARAMETER: &str = "language.introduceParameter";
    pub const INLINE: &str = "language.inline";
    pub const CHANGE_SIGNATURE: &str = "language.changeSignature";
    pub const SAFE_DELETE: &str = "language.safeDelete";
    pub const CONVERT: &str = "language.convert";
    pub const RUN_TASK: &str = "tasks.runTask";
    pub const BUILD_TASK: &str = "tasks.build";
    pub const TEST_TASK: &str = "tasks.test";
    pub const CHOOSE_BUILD_TASK: &str = "tasks.chooseBuild";
    pub const CHOOSE_TEST_TASK: &str = "tasks.chooseTest";
    pub const CONFIGURE_TASKS: &str = "tasks.configure";
    pub const TOGGLE_TASKS: &str = "view.toggleTasks";
    pub const NEW_TERMINAL: &str = "terminal.new";
    pub const FOCUS_EDITOR: &str = "view.focusEditor";
    pub const DEBUG_START: &str = "debug.startOrContinue";
    pub const DEBUG_STOP: &str = "debug.stop";
    pub const DEBUG_PAUSE: &str = "debug.pause";
    pub const DEBUG_STEP_OVER: &str = "debug.stepOver";
    pub const DEBUG_STEP_INTO: &str = "debug.stepInto";
    pub const DEBUG_STEP_OUT: &str = "debug.stepOut";
    pub const TOGGLE_BREAKPOINT: &str = "debug.toggleBreakpoint";
    pub const TOGGLE_DEBUG: &str = "view.toggleDebug";
    /// End every debug session (019).
    pub const DEBUG_STOP_ALL: &str = "debug.stopAll";
    /// Step one machine instruction in the focused native session.
    pub const DEBUG_STEP_INSTRUCTION: &str = "debug.stepInstruction";
    /// Remove every line breakpoint of the workspace.
    pub const REMOVE_ALL_BREAKPOINTS: &str = "debug.removeAllBreakpoints";
    /// Run the selected run configuration without the debugger (018).
    pub const RUN_SELECTED: &str = "run.run";
    /// Debug the selected run configuration.
    pub const DEBUG_SELECTED: &str = "run.debug";
    /// Stop the newest running session (the selected configuration's
    /// first).
    pub const RUN_STOP: &str = "run.stop";
    /// Start the last configuration again in the same mode.
    pub const RUN_RERUN: &str = "run.rerun";
    /// Open the configuration editor (a frontend view).
    pub const EDIT_CONFIGURATIONS: &str = "run.editConfigurations";
    /// Pick the selected configuration (a frontend picker).
    pub const SELECT_CONFIGURATION: &str = "run.selectConfiguration";
    /// Inspect the chosen compiled artifact (a frontend picks the file;
    /// Phase 3 021).
    pub const INSPECT_ARTIFACT: &str = "artifact.inspect";
    /// Compare two inspected artifacts (a frontend picks them).
    pub const COMPARE_ARTIFACTS: &str = "artifact.compare";
    /// Cancel every running artifact inspection.
    pub const CANCEL_ARTIFACTS: &str = "artifact.cancel";
    /// Compile the current Rust, C or C++ file to a listing (assembly,
    /// LLVM IR or MIR; a frontend picks the kind and profile; Phase 3 024).
    pub const SHOW_LISTING: &str = "artifact.showListing";
    /// Run every test of every project with a tests provider (Phase 3 026).
    pub const TEST_RUN_ALL: &str = "test.runAll";
    /// Run again the tests whose latest result failed or errored.
    pub const TEST_RERUN_FAILED: &str = "test.rerunFailed";
    /// Ask each project's test tool for its tests.
    pub const TEST_DISCOVER: &str = "test.discover";
    /// Cancel every running test run.
    pub const TEST_CANCEL: &str = "test.cancel";
    /// Run the test or suite declared at the cursor.
    pub const TEST_RUN_AT_CURSOR: &str = "test.runAtCursor";
    /// Debug the test or suite declared at the cursor.
    pub const TEST_DEBUG_AT_CURSOR: &str = "test.debugAtCursor";
    /// Run every project's tests with its coverage tool (Phase 3 027).
    pub const TEST_RUN_WITH_COVERAGE: &str = "test.runWithCoverage";
    /// Read a coverage report file (a frontend picks it).
    pub const TEST_IMPORT_COVERAGE: &str = "test.importCoverage";
    /// Compare two coverage results (a frontend picks them).
    pub const TEST_COMPARE_COVERAGE: &str = "test.compareCoverage";
    /// Run, debug or cover one test, suite or project from its menu (a
    /// test subject, AW-003).
    pub const TEST_RUN_SUBJECT: &str = "test.run";
    pub const TEST_DEBUG_SUBJECT: &str = "test.debug";
    pub const TEST_COVER_SUBJECT: &str = "test.runOneWithCoverage";
    /// Forget the coverage results.
    pub const TEST_CLEAR_COVERAGE: &str = "test.clearCoverage";
    /// Find the tests likely affected by the files version control lists
    /// as changed (P4-024).
    pub const TEST_FIND_AFFECTED: &str = "test.findAffected";
    /// Run the affected tests last found.
    pub const TEST_RUN_AFFECTED: &str = "test.runAffected";
    /// Forget recorded test results and coverage totals (P4-024).
    pub const TEST_CLEAR_HISTORY: &str = "test.clearHistory";
    /// Turn continuous testing on or off (P2, saved in the settings).
    pub const TEST_TOGGLE_CONTINUOUS: &str = "test.toggleContinuous";
    /// Pause or resume continuous testing for this session.
    pub const TEST_PAUSE_CONTINUOUS: &str = "test.pauseContinuous";
    /// Power Save Mode: pause background indexing and analysis (P4-004).
    pub const TOGGLE_POWER_SAVE: &str = "app.togglePowerSave";
    /// Pause or resume indexing for this session (P4-004; the indexing
    /// status item's action).
    pub const PAUSE_INDEXING: &str = "workspace.pauseIndexing";
    // Explicit workspace-wide analysis (P4-016).
    pub const ANALYZE_WORKSPACE: &str = "workspace.analyze";
    pub const ANALYZE_CHANGED: &str = "workspace.analyzeChanged";
    pub const CANCEL_ANALYSIS: &str = "workspace.cancelAnalysis";
    /// Scan the workspace for declarations nothing refers to (P4-017;
    /// reads files only).
    pub const FIND_UNUSED_DECLARATIONS: &str = "workspace.findUnusedDeclarations";
    /// What the working changes may affect (P4-030, experimental).
    pub const CHANGE_IMPACT: &str = "vcs.analyzeChangeImpact";
    /// What the open refactoring preview may affect (P4-030).
    pub const REFACTORING_IMPACT: &str = "language.analyzeRefactoringImpact";
    /// Stop a change impact analysis.
    pub const CANCEL_CHANGE_IMPACT: &str = "vcs.cancelChangeImpact";
    /// The architecture graph of the projects (P4-031).
    pub const SHOW_ARCHITECTURE: &str = "project.showArchitecture";
    /// Check the boundary rules of `.sorite/architecture.toml` now.
    pub const CHECK_BOUNDARIES: &str = "workspace.checkBoundaries";
    /// Read every project's dependency graph from its manifests and
    /// lockfiles (Phase 3 028; runs nothing).
    pub const DEPENDENCIES_REFRESH: &str = "dependencies.refresh";
    /// Ask each project's build tool for the graph it resolves.
    pub const DEPENDENCIES_RESOLVE: &str = "dependencies.resolve";
    pub const PROJECT_EVALUATE_MODEL: &str = "project.evaluateModel";
    /// Detect the current project's frameworks and list their facts
    /// (P4-020; reads files only).
    pub const PROJECT_SHOW_FRAMEWORKS: &str = "project.showFrameworks";
    /// Stop running resolutions.
    pub const DEPENDENCIES_CANCEL: &str = "dependencies.cancel";
    /// From a dependency in a manifest to its lockfile entry, and back.
    pub const DEPENDENCIES_COUNTERPART: &str = "dependencies.goToCounterpart";
    /// Search the project's registry (Phase 3 029; a frontend asks for
    /// the words and shows the plan for consent).
    pub const PACKAGES_SEARCH: &str = "packages.search";
    /// Add a package (a frontend asks for the project, name, version and
    /// kind; the change comes back as a proposal to review).
    pub const PACKAGES_ADD: &str = "packages.add";
    /// Update the selected dependency (a frontend picks it and the version).
    pub const PACKAGES_UPDATE: &str = "packages.update";
    /// Remove the selected dependency (a frontend picks it).
    pub const PACKAGES_REMOVE: &str = "packages.remove";
    /// Plan an outdated report for each project; runs nothing until the
    /// person consents.
    pub const PACKAGES_OUTDATED: &str = "packages.outdated";
    /// Plan a vulnerability audit for each project.
    pub const PACKAGES_AUDIT: &str = "packages.audit";
    /// Plan an unused-dependency check for each project (P4-017).
    pub const PACKAGES_UNUSED: &str = "packages.findUnused";
    /// Plan a restore for each project.
    pub const PACKAGES_RESTORE: &str = "packages.restore";
    /// Stop running package operations.
    pub const PACKAGES_CANCEL: &str = "packages.cancel";
    /// Run the selected `profile` run configuration under its language's
    /// profiler (Phase 3 031).
    pub const PROFILE_SELECTED: &str = "profiling.profileSelected";
    /// Stop profiled programs; what the profiler wrote is kept.
    pub const PROFILE_STOP: &str = "profiling.stop";
    /// Import a capture file (a frontend picks it).
    pub const PROFILE_IMPORT: &str = "profiling.importProfile";
    /// Export a profile's capture to a file (a frontend picks both).
    pub const PROFILE_EXPORT: &str = "profiling.exportProfile";
    /// Compare two profiles (a frontend picks them).
    pub const PROFILE_COMPARE: &str = "profiling.compareProfiles";
    /// Import a benchmark results file (a frontend picks it).
    pub const BENCHMARK_IMPORT: &str = "profiling.importBenchmark";
    /// Compare two benchmark runs (a frontend picks them).
    pub const BENCHMARK_COMPARE: &str = "profiling.compareBenchmarks";
    /// Send the `.http` request at the caret (Phase 3 034).
    pub const HTTP_SEND: &str = "http.sendRequest";
    /// Cancel requests being sent.
    pub const HTTP_CANCEL: &str = "http.cancelRequests";
    /// Pick the environment requests use (a frontend shows the list).
    pub const HTTP_SELECT_ENVIRONMENT: &str = "http.selectEnvironment";
    /// Copy the request at the caret as a `curl` command, secrets masked
    /// (a frontend writes the clipboard).
    pub const HTTP_COPY_AS_CURL: &str = "http.copyAsCurl";
    /// Export an exchange to a file (a frontend picks both).
    pub const HTTP_EXPORT: &str = "http.exportExchange";
    /// Forget finished exchanges.
    pub const HTTP_CLEAR_HISTORY: &str = "http.clearHistory";
    /// Show the documentation of the symbol at the caret (a frontend asks
    /// for the hover and shows the page).
    pub const DOCUMENTATION_SYMBOL: &str = "documentation.showSymbol";
    /// Fetch a documentation page from the web (a frontend asks for the
    /// address).
    pub const DOCUMENTATION_FETCH: &str = "documentation.fetchPage";
    /// Show pull and merge requests in the version control tool window
    /// (a frontend opens the view; Phase 3 037).
    pub const HOSTING_SHOW: &str = "vcs.showChangeRequests";
    /// Find which open repositories GitHub, GitLab or a configured
    /// instance hosts (local: reads the remotes).
    pub const HOSTING_DETECT: &str = "vcs.findHostedRepositories";
    /// Save a token for an instance in the credential store (a frontend
    /// asks for the instance and the token).
    pub const HOSTING_SIGN_IN: &str = "vcs.signInToHost";
    /// Remove an instance's token (a frontend picks the instance).
    pub const HOSTING_SIGN_OUT: &str = "vcs.signOutOfHost";
    /// Comment on the selected pull or merge request (a frontend takes
    /// the text and shows exactly what will be sent first).
    pub const HOSTING_COMMENT: &str = "vcs.commentOnChangeRequest";

    // Phase 3 035: clipboard, Explorer, tab, project and recent-project
    // commands. A frontend carries them out (it owns the clipboard, the
    // tabs, windows and the system file manager) except `recent.clear`.
    pub const CUT: &str = "edit.cut";
    pub const COPY: &str = "edit.copy";
    pub const PASTE: &str = "edit.paste";
    pub const NEW_FOLDER: &str = "file.newFolder";
    pub const DUPLICATE_FILE: &str = "file.duplicate";
    pub const COPY_PATH: &str = "file.copyPath";
    pub const COPY_RELATIVE_PATH: &str = "file.copyRelativePath";
    pub const REVEAL_IN_OS: &str = "file.revealInOs";
    /// A terminal in the folder (runs a shell: trusted folders only).
    pub const OPEN_IN_TERMINAL: &str = "file.openInTerminal";
    pub const FIND_IN_FOLDER: &str = "search.findInFolder";
    pub const CLOSE_OTHERS: &str = "tabs.closeOthers";
    pub const CLOSE_TO_THE_RIGHT: &str = "tabs.closeToTheRight";
    /// Close the tabs without unsaved changes.
    pub const CLOSE_SAVED: &str = "tabs.closeSaved";
    pub const CLOSE_ALL: &str = "tabs.closeAll";
    pub const PIN_TAB: &str = "tabs.pin";
    pub const REOPEN_CLOSED: &str = "tabs.reopenClosed";
    pub const SPLIT_RIGHT: &str = "tabs.splitRight";
    /// The welcome page's "New project" (templates, [`crate::project_templates`]).
    pub const NEW_PROJECT: &str = "project.new";
    /// Clone through a version control provider into a picked folder.
    pub const CLONE_PROJECT: &str = "project.clone";
    pub const OPEN_RECENT: &str = "project.openRecent";
    pub const NEW_WINDOW: &str = "app.newWindow";
    pub const SHOW_WELCOME: &str = "app.showWelcome";
    /// Actions on one recent project (its context menu); the frontend
    /// passes the entry it was invoked on to the core's recent-project
    /// methods.
    pub const RECENT_OPEN: &str = "recent.open";
    pub const RECENT_OPEN_NEW_WINDOW: &str = "recent.openInNewWindow";
    pub const RECENT_PIN: &str = "recent.togglePin";
    pub const RECENT_LABEL: &str = "recent.setLabel";
    pub const RECENT_RELOCATE: &str = "recent.relocate";
    pub const RECENT_REMOVE: &str = "recent.remove";
    pub const RECENT_COPY_PATH: &str = "recent.copyPath";
    pub const RECENT_REVEAL: &str = "recent.reveal";
    /// Forget every unpinned recent project (native).
    pub const RECENT_CLEAR: &str = "recent.clear";
    /// Export settings without secrets to a new file the frontend picks
    /// ([`crate::settings_transfer`]).
    pub const SETTINGS_EXPORT: &str = "settings.export";
    /// Import settings from a file the frontend picks.
    pub const SETTINGS_IMPORT: &str = "settings.import";
    // Status bar items' actions (Phase 3 035), carried out by a frontend
    // through the core's own setters.
    /// Pick LF or CRLF ([`crate::Ide::set_document_line_ending`]).
    pub const CHANGE_LINE_ENDINGS: &str = "editor.changeLineEndings";
    /// Pick the language for files like this one (a `files.associations`
    /// entry).
    pub const CHANGE_LANGUAGE: &str = "editor.changeLanguage";
    /// Indentation of this language (`editor.tab_size` and
    /// `editor.insert_spaces` in its language scope).
    pub const CHANGE_INDENTATION: &str = "editor.changeIndentation";
    /// Pick a branch or other revision to switch to (the VCS provider's
    /// operation, reviewed as usual).
    pub const SWITCH_BRANCH: &str = "vcs.switchBranch";
    /// Show the folder's trust and sharing decisions.
    pub const SHOW_TRUST: &str = "workspace.showTrust";
    /// Show the language services of the active document and their state.
    pub const LANGUAGE_STATUS: &str = "language.showStatus";
    /// Show notifications and background activity.
    pub const SHOW_ACTIVITY: &str = "view.showActivity";
}

/// Context menu groups, in the order they are shown; a frontend draws a
/// separator (or a submenu, for a long group) between groups.
pub const MENU_GROUPS: &[&str] = &[
    "open",
    "clipboard",
    "edit",
    "navigate",
    "refactor",
    "format",
    "run",
    "vcs",
    "ai",
    "file",
    "path",
    "close",
    "tabs",
    "project",
    "other",
];

/// Who registered a command.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommandSource {
    /// The core's own table.
    BuiltIn,
    /// An extension manifest (format 3 `[[contributes.commands]]`).
    Extension(String),
    /// A frontend's own commands (`web` for the WebView workbench): the
    /// frontend carries them out, the registry lists them.
    Frontend(String),
}

impl CommandSource {
    /// Where the registry lists this origin's commands: built-ins, then
    /// extensions, then frontend-local commands (the palette's order).
    fn rank(&self) -> usize {
        match self {
            CommandSource::BuiltIn => 0,
            CommandSource::Extension(_) => 1,
            CommandSource::Frontend(_) => 2,
        }
    }

    /// A stable label for counters and errors.
    pub fn label(&self) -> String {
        match self {
            CommandSource::BuiltIn => "built-in".into(),
            CommandSource::Extension(id) => format!("extension {id}"),
            CommandSource::Frontend(name) => format!("frontend {name}"),
        }
    }
}

/// What a native handler is given: the command, the active document and
/// the caller's context. A handler that runs another command passes
/// `cx` on, so the originator's restrictions follow (no confused deputy).
#[derive(Debug)]
pub struct NativeCall<'a> {
    pub id: &'a str,
    pub active: Option<crate::documents::DocumentId>,
    pub cx: &'a crate::access::CallContext,
    /// The subject a context action runs on, as the core resolved it
    /// ([`crate::Ide::execute_command_on`]).
    pub subject: Option<&'a crate::subjects::Subject>,
}

/// A native handler: called directly on the owner thread, no isolation.
pub type NativeFn = fn(&mut crate::Ide, &NativeCall<'_>) -> Result<(), String>;

/// A native handler and the subsystem that owns it.
#[derive(Clone, Copy)]
pub struct NativeHandler {
    /// The owning subsystem, for diagnostics (`documents`, `semantics`).
    pub owner: &'static str,
    pub run: NativeFn,
}

impl std::fmt::Debug for NativeHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Native({})", self.owner)
    }
}

impl PartialEq for NativeHandler {
    fn eq(&self, other: &Self) -> bool {
        self.owner == other.owner && std::ptr::fn_addr_eq(self.run, other.run)
    }
}

impl Eq for NativeHandler {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandHandler {
    /// A function owned by a core subsystem, called directly.
    Native(NativeHandler),
    /// A declarative manifest action (insert text, set the theme), executed
    /// by the core.
    Declarative(CommandAction),
    /// A frontend carries it out (views, dialogs, panels): the core checks
    /// access and enablement and answers [`crate::CommandOutcome::NotHandledByCore`].
    /// Never privileged: anything privileged it leads to goes through that
    /// operation's own check.
    Frontend,
    /// Reserved for an executable extension tier (ADR 0051). Defined so
    /// the shape is fixed; registering one is refused.
    Endpoint,
}

impl CommandHandler {
    pub fn kind(&self) -> &'static str {
        match self {
            CommandHandler::Native(_) => "native",
            CommandHandler::Declarative(_) => "declarative",
            CommandHandler::Frontend => "frontend",
            CommandHandler::Endpoint => "endpoint",
        }
    }
}

/// Why a registration was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegisterError {
    #[error("command `{id}` from {new} is already registered by {existing}")]
    Duplicate {
        id: String,
        existing: String,
        new: String,
    },
    #[error("{origin} cannot register `{id}` with a {kind} handler")]
    HandlerNotAllowed {
        id: String,
        origin: String,
        kind: &'static str,
    },
    #[error("command id `{id}` is not valid for {origin}: {why}")]
    InvalidId {
        id: String,
        origin: String,
        why: &'static str,
    },
    #[error("frontend command `{id}` cannot need a trusted workspace")]
    PrivilegedFrontend { id: String },
    #[error("only built-in commands can be agent operations (`{id}` from {origin})")]
    AgentOperationNotAllowed { id: String, origin: String },
}

/// Per-origin counters (saturating).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OriginCounters {
    pub registrations: u64,
    pub invocations: u64,
    pub denials: u64,
    pub failures: u64,
}

/// Origins counted one by one; the rest share one entry.
const MAX_COUNTED_ORIGINS: usize = 64;
/// The shared entry past [`MAX_COUNTED_ORIGINS`].
pub const OTHER_ORIGINS: &str = "other";

/// One counter of [`OriginCounters`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Counter {
    Invocation,
    Denial,
    Failure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandDescriptor {
    pub id: String,
    pub title: String,
    /// The effective shortcut, for display (see [`crate::keybindings`]).
    pub shortcut: Option<String>,
    pub source: CommandSource,
    pub handler: CommandHandler,
    pub meta: CommandMeta,
}

impl CommandDescriptor {
    /// A frontend-local command: listed in the palette, carried out by the
    /// frontend `frontend`.
    pub fn frontend(
        frontend: &str,
        id: &str,
        title: &str,
        category: &str,
        when: &[CommandContext],
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            shortcut: None,
            source: CommandSource::Frontend(frontend.into()),
            handler: CommandHandler::Frontend,
            meta: CommandMeta {
                category: category.into(),
                when: when.to_vec(),
                menus: vec![MenuLocation::Palette],
                ..CommandMeta::default()
            },
        }
    }

    /// A default key for this command. Like an extension's, it gives way
    /// to a built-in default that uses the same chord (with a notice), and
    /// the person's `[keybindings]` override it.
    pub fn with_default_shortcut(mut self, chord: &str) -> Self {
        self.meta.default_shortcut = Some(chord.to_owned());
        self
    }
}

/// What a command needs before it can run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommandPermission {
    #[default]
    None,
    /// The workspace must be trusted (it runs or starts tools).
    Trusted,
}

/// Command metadata shared by every place a command is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandMeta {
    pub description: String,
    /// Palette and menu group (`File`, `Edit`, ...).
    pub category: String,
    pub icon: Option<String>,
    /// The default shortcut, before the user's overrides.
    pub default_shortcut: Option<String>,
    /// All must hold for the command to be available.
    pub when: Vec<CommandContext>,
    /// Where it is listed besides key bindings.
    pub menus: Vec<MenuLocation>,
    /// Its group in context menus, one of [`MENU_GROUPS`]; a contributed
    /// command has `other` or its extension's own `<extension>/<group>`.
    pub group: String,
    pub permission: CommandPermission,
    /// Capability contracts it needs (`sorite.language.tasks`, ...).
    pub capabilities: Vec<&'static str>,
    /// What an agent in an agent session may reach this command as
    /// (ADR 0077, specification section 8). Only built-in commands carry
    /// one ([`AGENT_OPERATIONS`]); without one a command stays denied to
    /// agents. Presentational commands never get one.
    pub agent: Option<AgentOperation>,
    /// The kind of subject it runs on (ADR 0080 decision 4): such a
    /// command runs only from that subject's menu, through
    /// [`crate::Ide::execute_command_on`].
    pub subject: Option<crate::subjects::SubjectKind>,
}

/// An agent operation descriptor: the operation class a command is for
/// an agent caller, and the resource it acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AgentOperation {
    pub class: ide_contracts::wire::OperationClass,
    pub target: AgentTarget,
}

/// How the core finds what an agent operation command acts on. The
/// agent session must own it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentTarget {
    /// The focused debug session (a session an agent holds is never
    /// focused, so through a command an agent reaches only what it owns
    /// and the person focused, which is refused).
    FocusedDebugSession,
}

/// Every built-in command an agent may reach, with its descriptor. Not
/// listed, on purpose: start-or-continue (it may launch the selected
/// configuration), instruction stepping (separately gated), toggling a
/// breakpoint at the caret, removing every breakpoint, stopping every
/// session, run configuration commands (the person's selection), and
/// every presentational command.
pub const AGENT_OPERATIONS: &[(&str, AgentOperation)] = {
    use ide_contracts::wire::OperationClass as C;
    const fn on_focused(class: C) -> AgentOperation {
        AgentOperation {
            class,
            target: AgentTarget::FocusedDebugSession,
        }
    }
    &[
        (ids::DEBUG_PAUSE, on_focused(C::DebugExecution)),
        (ids::DEBUG_STEP_OVER, on_focused(C::DebugExecution)),
        (ids::DEBUG_STEP_INTO, on_focused(C::DebugExecution)),
        (ids::DEBUG_STEP_OUT, on_focused(C::DebugExecution)),
        (ids::DEBUG_STOP, on_focused(C::DebugTerminate)),
    ]
};

/// The state a command is invoked in, as the frontend reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommandState {
    pub workspace: bool,
    pub trusted: bool,
    pub editor: bool,
    pub selection: bool,
    pub explorer_file: bool,
    pub explorer_folder: bool,
}

impl CommandState {
    fn holds(&self, context: CommandContext) -> bool {
        match context {
            CommandContext::Workspace => self.workspace,
            CommandContext::Trusted => self.trusted,
            CommandContext::Editor => self.editor,
            CommandContext::Selection => self.selection,
            CommandContext::ExplorerFile => self.explorer_file,
            CommandContext::ExplorerFolder => self.explorer_folder,
        }
    }
}

/// One context menu entry ([`CommandRegistry::context_menu`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub id: String,
    pub title: String,
    pub group: String,
    pub shortcut: Option<String>,
    pub icon: Option<String>,
    pub availability: Availability,
}

/// Whether a command can run now, and why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable(String),
}

fn context_label(context: CommandContext) -> &'static str {
    match context {
        CommandContext::Workspace => "open a folder first",
        CommandContext::Trusted => "trust the workspace first",
        CommandContext::Editor => "open an editor first",
        CommandContext::Selection => "select some text first",
        CommandContext::ExplorerFile => "run it on a file in the Explorer",
        CommandContext::ExplorerFolder => "run it on a folder in the Explorer",
    }
}

/// The context menu group of a built-in command.
fn builtin_group(id: &str) -> &'static str {
    use ids::*;
    match id {
        RECENT_OPEN
        | RECENT_OPEN_NEW_WINDOW
        | NEW_PROJECT
        | CLONE_PROJECT
        | OPEN_RECENT
        | NEW_WINDOW
        | OPEN_FOLDER => "open",
        CUT | COPY | PASTE | SELECT_ALL => "clipboard",
        UNDO | REDO | FIND | REPLACE | EXPAND_SELECTION | SHRINK_SELECTION => "edit",
        GOTO_DEFINITION
        | GOTO_IMPLEMENTATIONS
        | FIND_REFERENCES
        | INCOMING_CALLS
        | OUTGOING_CALLS
        | SUPERTYPES
        | SUBTYPES
        | GO_TO_TEST
        | RELATED_SYMBOLS
        | CROSS_LANGUAGE
        | EXPAND_MACRO
        | INSPECT_QUERIES
        | SWITCH_SOURCE_HEADER
        | SHOW_INCLUDES
        | GO_TO_LINE
        | GO_BACK
        | GO_FORWARD
        | SHOW_HOVER
        | SIGNATURE_HELP
        | TRIGGER_SUGGEST
        | DEPENDENCIES_COUNTERPART
        | DOCUMENTATION_SYMBOL
        | SHOW_LISTING => "navigate",
        RENAME_SYMBOL
        | REFACTOR
        | EXTRACT
        | MOVE_SYMBOL
        | QUICK_FIX
        | FIX_ALL
        | APPLY_SAFE_FIXES
        | ORGANIZE_IMPORTS
        | REMOVE_UNUSED_IMPORTS
        | MOVE_WITH_REFERENCES
        | EXTRACT_VARIABLE
        | EXTRACT_CONSTANT
        | EXTRACT_FUNCTION
        | EXTRACT_TYPE
        | INTRODUCE_PARAMETER
        | INLINE
        | CHANGE_SIGNATURE
        | SAFE_DELETE
        | CONVERT => "refactor",
        FORMAT_DOCUMENT | FORMAT_SELECTION | FORMAT_EMBEDDED => "format",
        TOGGLE_BREAKPOINT => "run",
        NEW_FILE | NEW_FOLDER | RENAME_FILE | DUPLICATE_FILE | DELETE_FILE | SAVE | SAVE_AS
        | INSPECT_ARTIFACT => "file",
        COPY_PATH | COPY_RELATIVE_PATH | REVEAL_IN_OS | OPEN_IN_TERMINAL | FIND_IN_FOLDER
        | RECENT_COPY_PATH | RECENT_REVEAL => "path",
        CLOSE | CLOSE_OTHERS | CLOSE_TO_THE_RIGHT | CLOSE_SAVED | CLOSE_ALL => "close",
        PIN_TAB | REOPEN_CLOSED | SPLIT_RIGHT => "tabs",
        RECENT_PIN | RECENT_LABEL | RECENT_RELOCATE | RECENT_REMOVE | RECENT_CLEAR => "project",
        _ => match id.split('.').next().unwrap_or("") {
            "test" | "debug" | "run" | "tasks" | "http" | "profiling" => "run",
            "ai" => "ai",
            "vcs" | "git" => "vcs",
            _ => "other",
        },
    }
}

/// The catalogue operation a command runs.
pub fn refactor_op_of(id: &str) -> Option<ide_languages::refactoring::RefactorOp> {
    use ide_languages::refactoring::RefactorOp as O;
    Some(match id {
        ids::RENAME_SYMBOL => O::RenameSymbol,
        ids::MOVE_WITH_REFERENCES => O::MoveFile,
        ids::EXTRACT_VARIABLE => O::ExtractVariable,
        ids::EXTRACT_CONSTANT => O::ExtractConstant,
        ids::EXTRACT_FUNCTION => O::ExtractFunction,
        ids::EXTRACT_TYPE => O::ExtractType,
        ids::INTRODUCE_PARAMETER => O::IntroduceParameter,
        ids::INLINE => O::Inline,
        ids::CHANGE_SIGNATURE => O::ChangeSignature,
        ids::SAFE_DELETE => O::SafeDelete,
        ids::ORGANIZE_IMPORTS => O::OrganizeImports,
        ids::CONVERT => O::Convert,
        _ => return None,
    })
}

/// Category of a built-in command, from its id's prefix.
fn builtin_category(id: &str) -> &'static str {
    match id.split('.').next().unwrap_or("") {
        "file" => "File",
        "edit" => "Edit",
        "view" | "app" => "View",
        "go" => "Go",
        "search" => "Search",
        "language" | "editor" => "Language",
        "tasks" | "run" => "Run",
        "terminal" => "Terminal",
        "debug" => "Debug",
        "ai" => "AI",
        "workspace" => "Workspace",
        "extensions" => "Extensions",
        "artifact" => "View",
        "test" => "Run",
        "dependencies" | "packages" => "Workspace",
        "profiling" | "http" => "Run",
        "documentation" => "View",
        "tabs" => "View",
        "vcs" => "Workspace",
        "project" | "recent" | "settings" => "File",
        _ => "Other",
    }
}

/// Contexts, menus, permission and contracts of the built-in commands.
fn builtin_meta(id: &str) -> CommandMeta {
    use CommandContext as C;
    use MenuLocation as M;
    let mut meta = CommandMeta {
        category: builtin_category(id).to_owned(),
        default_shortcut: crate::keybindings::DEFAULT_BINDINGS
            .iter()
            .find(|(c, _)| *c == id)
            .map(|(_, k)| (*k).to_owned()),
        menus: vec![M::Palette, M::MainMenu],
        agent: AGENT_OPERATIONS
            .iter()
            .find(|(c, _)| *c == id)
            .map(|(_, op)| *op),
        ..CommandMeta::default()
    };
    let editor = [
        ids::SAVE,
        ids::SAVE_AS,
        ids::CLOSE,
        ids::UNDO,
        ids::REDO,
        ids::SELECT_ALL,
        ids::EXPAND_SELECTION,
        ids::SHRINK_SELECTION,
        ids::FIND,
        ids::REPLACE,
        ids::GO_TO_LINE,
        ids::TRIGGER_SUGGEST,
        ids::SIGNATURE_HELP,
        ids::SHOW_HOVER,
        ids::GOTO_DEFINITION,
        ids::FIND_REFERENCES,
        ids::GOTO_IMPLEMENTATIONS,
        ids::INCOMING_CALLS,
        ids::OUTGOING_CALLS,
        ids::SUPERTYPES,
        ids::SUBTYPES,
        ids::GO_TO_TEST,
        ids::RELATED_SYMBOLS,
        ids::CROSS_LANGUAGE,
        ids::EXPAND_MACRO,
        ids::INSPECT_QUERIES,
        ids::SWITCH_SOURCE_HEADER,
        ids::SHOW_INCLUDES,
        ids::RENAME_SYMBOL,
        ids::FORMAT_DOCUMENT,
        ids::FORMAT_SELECTION,
        ids::FORMAT_EMBEDDED,
        ids::QUICK_FIX,
        ids::REFACTOR,
        ids::EXTRACT,
        ids::MOVE_SYMBOL,
        ids::ORGANIZE_IMPORTS,
        ids::REMOVE_UNUSED_IMPORTS,
        ids::FIX_ALL,
        ids::APPLY_SAFE_FIXES,
        ids::MOVE_WITH_REFERENCES,
        ids::EXTRACT_VARIABLE,
        ids::EXTRACT_CONSTANT,
        ids::EXTRACT_FUNCTION,
        ids::EXTRACT_TYPE,
        ids::INTRODUCE_PARAMETER,
        ids::INLINE,
        ids::CHANGE_SIGNATURE,
        ids::SAFE_DELETE,
        ids::CONVERT,
        ids::TOGGLE_BREAKPOINT,
        ids::AI_INLINE_SUGGEST,
        ids::AI_EXPLAIN_SYMBOL,
        ids::AI_GENERATE_TESTS,
        ids::HTTP_SEND,
        ids::HTTP_COPY_AS_CURL,
        ids::DOCUMENTATION_SYMBOL,
    ];
    let workspace = [
        ids::FIND_IN_FILES,
        ids::QUICK_OPEN,
        ids::NEW_FILE,
        ids::RENAME_FILE,
        ids::DELETE_FILE,
        ids::TRUST_WORKSPACE,
        ids::RESTRICT_WORKSPACE,
        ids::ALLOW_SHARING,
        ids::DENY_SHARING,
        ids::CONFIGURE_TASKS,
        ids::TOGGLE_TASKS,
        ids::TOGGLE_DEBUG,
        ids::EDIT_CONFIGURATIONS,
        ids::SELECT_CONFIGURATION,
        ids::RUN_STOP,
        ids::REMOVE_ALL_BREAKPOINTS,
        ids::INSPECT_ARTIFACT,
        ids::COMPARE_ARTIFACTS,
        // Reading reports and continuous testing's switches run nothing;
        // continuous runs check trust when they start.
        ids::TEST_IMPORT_COVERAGE,
        ids::TEST_COMPARE_COVERAGE,
        ids::TEST_CLEAR_COVERAGE,
        // Finding affected tests reads test files; it runs nothing.
        ids::TEST_FIND_AFFECTED,
        ids::TEST_CLEAR_HISTORY,
        ids::TEST_TOGGLE_CONTINUOUS,
        ids::TEST_PAUSE_CONTINUOUS,
        ids::PAUSE_INDEXING,
        // Stopping a run starts nothing.
        ids::CANCEL_ANALYSIS,
        // Counting names in the files runs nothing.
        ids::FIND_UNUSED_DECLARATIONS,
        // Change impact reads files and repository contents only.
        ids::CHANGE_IMPACT,
        ids::REFACTORING_IMPACT,
        ids::CANCEL_CHANGE_IMPACT,
        // The architecture graph and rules read the model and manifests.
        ids::SHOW_ARCHITECTURE,
        ids::CHECK_BOUNDARIES,
        // Framework modules read files; they run nothing.
        ids::PROJECT_SHOW_FRAMEWORKS,
        // Reading manifests and lockfiles runs nothing.
        ids::DEPENDENCIES_REFRESH,
        ids::DEPENDENCIES_CANCEL,
        // Package commands only plan (or cancel); running a plan needs
        // trust and the person's consent, checked when it runs.
        ids::PACKAGES_SEARCH,
        ids::PACKAGES_ADD,
        ids::PACKAGES_UPDATE,
        ids::PACKAGES_REMOVE,
        ids::PACKAGES_OUTDATED,
        ids::PACKAGES_AUDIT,
        ids::PACKAGES_UNUSED,
        ids::PACKAGES_RESTORE,
        ids::PACKAGES_CANCEL,
        // Reading captures and results files runs nothing; profiling runs
        // the program, so it is in `trusted` below.
        ids::PROFILE_STOP,
        ids::PROFILE_IMPORT,
        ids::PROFILE_EXPORT,
        ids::PROFILE_COMPARE,
        ids::BENCHMARK_IMPORT,
        ids::BENCHMARK_COMPARE,
        // Servers only run in trusted folders; restarting elsewhere is a
        // harmless no-op, so it needs no trust of its own.
        ids::RESTART_SERVERS,
    ];
    let trusted = [
        ids::RUN_TASK,
        ids::BUILD_TASK,
        ids::TEST_TASK,
        ids::CHOOSE_BUILD_TASK,
        ids::CHOOSE_TEST_TASK,
        // Run each project's analysis task.
        ids::ANALYZE_WORKSPACE,
        ids::ANALYZE_CHANGED,
        ids::NEW_TERMINAL,
        ids::DEBUG_START,
        ids::RUN_SELECTED,
        ids::DEBUG_SELECTED,
        ids::RUN_RERUN,
        // Runs the compiler.
        ids::SHOW_LISTING,
        // Run the workspace's test tools.
        ids::TEST_RUN_ALL,
        ids::TEST_RERUN_FAILED,
        ids::TEST_RUN_AFFECTED,
        ids::TEST_DISCOVER,
        ids::TEST_RUN_AT_CURSOR,
        ids::TEST_DEBUG_AT_CURSOR,
        ids::TEST_RUN_WITH_COVERAGE,
        // Runs the project's build tool, which may use the network.
        ids::DEPENDENCIES_RESOLVE,
        // Runs the project's build tool to evaluate its model (P4-008).
        ids::PROJECT_EVALUATE_MODEL,
        // Runs the program under its profiler.
        ids::PROFILE_SELECTED,
    ];
    if editor.contains(&id)
        || [
            ids::SHOW_LISTING,
            ids::TEST_RUN_AT_CURSOR,
            ids::TEST_DEBUG_AT_CURSOR,
            ids::DEPENDENCIES_COUNTERPART,
        ]
        .contains(&id)
    {
        meta.when.push(C::Editor);
    }
    if workspace.contains(&id) || trusted.contains(&id) {
        meta.when.push(C::Workspace);
    }
    if trusted.contains(&id) {
        meta.when.push(C::Trusted);
        meta.permission = CommandPermission::Trusted;
    }
    if [
        ids::EXPLAIN_SELECTION,
        ids::AI_EDIT_SELECTION,
        ids::FORMAT_SELECTION,
    ]
    .contains(&id)
    {
        meta.when.extend([C::Editor, C::Selection]);
    }
    if [
        ids::GOTO_DEFINITION,
        ids::FIND_REFERENCES,
        ids::GOTO_IMPLEMENTATIONS,
        ids::INCOMING_CALLS,
        ids::RENAME_SYMBOL,
        ids::FORMAT_DOCUMENT,
        ids::QUICK_FIX,
        ids::OUTGOING_CALLS,
        ids::SUPERTYPES,
        ids::SUBTYPES,
        ids::GO_TO_TEST,
        ids::RELATED_SYMBOLS,
        ids::CROSS_LANGUAGE,
        ids::EXPAND_MACRO,
        ids::INSPECT_QUERIES,
        ids::SWITCH_SOURCE_HEADER,
        ids::SHOW_INCLUDES,
        ids::REFACTOR,
        ids::EXTRACT,
        ids::MOVE_SYMBOL,
        ids::ORGANIZE_IMPORTS,
        ids::REMOVE_UNUSED_IMPORTS,
        ids::FIX_ALL,
        ids::APPLY_SAFE_FIXES,
        ids::MOVE_WITH_REFERENCES,
        ids::EXTRACT_VARIABLE,
        ids::EXTRACT_CONSTANT,
        ids::EXTRACT_FUNCTION,
        ids::EXTRACT_TYPE,
        ids::INTRODUCE_PARAMETER,
        ids::INLINE,
        ids::CHANGE_SIGNATURE,
        ids::SAFE_DELETE,
        ids::CONVERT,
        ids::FORMAT_SELECTION,
        ids::FORMAT_EMBEDDED,
        ids::EXPLAIN_SELECTION,
        ids::AI_EDIT_SELECTION,
        ids::SHOW_LISTING,
        ids::TEST_RUN_AT_CURSOR,
        ids::TEST_DEBUG_AT_CURSOR,
        ids::DEPENDENCIES_COUNTERPART,
        ids::CUT,
        ids::COPY,
        ids::PASTE,
    ]
    .contains(&id)
    {
        meta.menus.push(M::EditorContext);
    }
    if [
        ids::SAVE,
        ids::CLOSE,
        ids::CLOSE_OTHERS,
        ids::CLOSE_TO_THE_RIGHT,
        ids::CLOSE_SAVED,
        ids::CLOSE_ALL,
        ids::PIN_TAB,
        ids::REOPEN_CLOSED,
        ids::SPLIT_RIGHT,
        ids::COPY_PATH,
        ids::COPY_RELATIVE_PATH,
        ids::REVEAL_IN_OS,
    ]
    .contains(&id)
    {
        meta.menus.push(M::TabContext);
    }
    if [
        ids::NEW_FILE,
        ids::NEW_FOLDER,
        ids::RENAME_FILE,
        ids::DUPLICATE_FILE,
        ids::DELETE_FILE,
        ids::INSPECT_ARTIFACT,
        ids::MOVE_WITH_REFERENCES,
        ids::COPY_PATH,
        ids::COPY_RELATIVE_PATH,
        ids::REVEAL_IN_OS,
        ids::OPEN_IN_TERMINAL,
        ids::FIND_IN_FOLDER,
    ]
    .contains(&id)
    {
        meta.menus.push(M::ExplorerContext);
    }
    if id.starts_with("recent.") {
        // One entry's actions: listed on the entry, not in the palette
        // (except clearing the list).
        meta.menus = if id == ids::RECENT_CLEAR {
            vec![M::Palette, M::MainMenu, M::RecentProjectContext]
        } else {
            vec![M::RecentProjectContext]
        };
    }
    if [ids::DUPLICATE_FILE].contains(&id) {
        meta.when.extend([C::Workspace, C::ExplorerFile]);
    }
    if [ids::NEW_FOLDER, ids::FIND_IN_FOLDER].contains(&id) {
        meta.when.push(C::Workspace);
    }
    if id == ids::OPEN_IN_TERMINAL {
        meta.when.extend([C::Workspace, C::Trusted]);
        meta.permission = CommandPermission::Trusted;
    }
    if [
        ids::CUT,
        ids::COPY,
        ids::PASTE,
        ids::CHANGE_LINE_ENDINGS,
        ids::CHANGE_LANGUAGE,
        ids::CHANGE_INDENTATION,
        ids::LANGUAGE_STATUS,
        ids::SELECT_BUILD_CONTEXT,
    ]
    .contains(&id)
    {
        meta.when.push(C::Editor);
    }
    if [ids::SWITCH_BRANCH, ids::SHOW_TRUST].contains(&id) {
        meta.when.push(C::Workspace);
    }
    meta.group = builtin_group(id).to_owned();
    if [
        ids::SAVE,
        ids::DEBUG_START,
        ids::BUILD_TASK,
        ids::RUN_SELECTED,
        ids::DEBUG_SELECTED,
        ids::RUN_STOP,
        ids::RUN_RERUN,
        ids::SELECT_CONFIGURATION,
        ids::EDIT_CONFIGURATIONS,
    ]
    .contains(&id)
    {
        meta.menus.push(M::Toolbar);
    }
    meta.icon = match id {
        ids::SAVE | ids::SAVE_ALL | ids::SAVE_AS | ids::NEW_FILE => Some("file"),
        ids::OPEN_FOLDER => Some("folder"),
        ids::FIND | ids::FIND_IN_FILES | ids::QUICK_OPEN => Some("search"),
        ids::RUN_TASK | ids::BUILD_TASK | ids::TEST_TASK | ids::RUN_SELECTED => Some("play"),
        ids::DEBUG_START | ids::DEBUG_SELECTED => Some("debug"),
        ids::DEBUG_STOP | ids::DEBUG_STOP_ALL | ids::RUN_STOP => Some("stop"),
        ids::RUN_RERUN | ids::TEST_RERUN_FAILED => Some("refresh"),
        ids::TEST_RUN_ALL | ids::TEST_RUN_AT_CURSOR | ids::TEST_RUN_WITH_COVERAGE => Some("play"),
        ids::TEST_DEBUG_AT_CURSOR => Some("debug"),
        ids::TEST_CANCEL | ids::PROFILE_STOP | ids::HTTP_CANCEL => Some("stop"),
        ids::HTTP_SEND => Some("play"),
        ids::PROFILE_SELECTED => Some("play"),
        ids::EDIT_CONFIGURATIONS => Some("settings"),
        ids::NEW_TERMINAL | ids::OPEN_IN_TERMINAL => Some("terminal"),
        ids::CUT | ids::COPY | ids::PASTE | ids::COPY_PATH | ids::COPY_RELATIVE_PATH => {
            Some("copy")
        }
        ids::NEW_FOLDER | ids::NEW_PROJECT | ids::CLONE_PROJECT | ids::OPEN_RECENT => {
            Some("folder")
        }
        _ if id.starts_with("ai.") => Some("sparkle"),
        _ => None,
    }
    .map(str::to_owned);
    meta.capabilities = match id {
        ids::RUN_TASK
        | ids::BUILD_TASK
        | ids::TEST_TASK
        | ids::CHOOSE_BUILD_TASK
        | ids::CHOOSE_TEST_TASK
        | ids::ANALYZE_WORKSPACE
        | ids::ANALYZE_CHANGED
        | ids::CANCEL_ANALYSIS
        | ids::CONFIGURE_TASKS
        | ids::RUN_SELECTED
        | ids::RUN_RERUN => {
            vec!["sorite.language.tasks"]
        }
        ids::DEBUG_START | ids::DEBUG_SELECTED => vec!["sorite.language.debug"],
        ids::TEST_RUN_ALL
        | ids::TEST_RERUN_FAILED
        | ids::TEST_FIND_AFFECTED
        | ids::TEST_RUN_AFFECTED
        | ids::TEST_DISCOVER
        | ids::TEST_RUN_AT_CURSOR
        | ids::TEST_DEBUG_AT_CURSOR
        | ids::TEST_RUN_WITH_COVERAGE
        | ids::TEST_TOGGLE_CONTINUOUS
        | ids::TEST_PAUSE_CONTINUOUS => vec!["sorite.language.tests"],
        ids::DEPENDENCIES_REFRESH
        | ids::DEPENDENCIES_RESOLVE
        | ids::DEPENDENCIES_CANCEL
        | ids::DEPENDENCIES_COUNTERPART
        | ids::PACKAGES_SEARCH
        | ids::PACKAGES_ADD
        | ids::PACKAGES_UPDATE
        | ids::PACKAGES_REMOVE
        | ids::PACKAGES_OUTDATED
        | ids::PACKAGES_AUDIT
        | ids::PACKAGES_UNUSED
        | ids::PACKAGES_RESTORE
        | ids::PACKAGES_CANCEL => vec!["sorite.language.dependencies"],
        ids::PROFILE_SELECTED => vec!["sorite.language.profiling"],
        ids::GOTO_DEFINITION
        | ids::FIND_REFERENCES
        | ids::GOTO_IMPLEMENTATIONS
        | ids::EXPAND_MACRO
        | ids::INSPECT_QUERIES
        | ids::SWITCH_SOURCE_HEADER
        | ids::SHOW_INCLUDES
        | ids::INCOMING_CALLS
        | ids::OUTGOING_CALLS
        | ids::SUPERTYPES
        | ids::SUBTYPES
        | ids::RENAME_SYMBOL
        | ids::FORMAT_DOCUMENT
        | ids::FORMAT_SELECTION
        | ids::QUICK_FIX
        | ids::REFACTOR
        | ids::EXTRACT
        | ids::MOVE_SYMBOL
        | ids::ORGANIZE_IMPORTS
        | ids::REMOVE_UNUSED_IMPORTS
        | ids::FIX_ALL
        | ids::APPLY_SAFE_FIXES
        | ids::MOVE_WITH_REFERENCES
        | ids::EXTRACT_VARIABLE
        | ids::EXTRACT_CONSTANT
        | ids::EXTRACT_FUNCTION
        | ids::EXTRACT_TYPE
        | ids::INTRODUCE_PARAMETER
        | ids::INLINE
        | ids::CHANGE_SIGNATURE
        | ids::SAFE_DELETE
        | ids::CONVERT
        | ids::TRIGGER_SUGGEST
        | ids::SIGNATURE_HELP
        | ids::SHOW_HOVER
        | ids::RESTART_SERVERS => vec!["sorite.language.semantic"],
        _ => Vec::new(),
    };
    // Subject commands (AW-003): only in their subject's menu, never in
    // the palette or main menu, since they need a subject.
    if let Some(kind) = builtin_subject(id) {
        meta.subject = Some(kind);
        meta.menus = vec![kind.menu()];
        meta.group = "run".into();
        meta.when = vec![C::Workspace, C::Trusted];
        meta.permission = CommandPermission::Trusted;
        meta.icon = match id {
            ids::TEST_DEBUG_SUBJECT => Some("debug"),
            _ => Some("play"),
        }
        .map(str::to_owned);
    }
    meta
}

/// The subject a built-in command runs on.
fn builtin_subject(id: &str) -> Option<crate::subjects::SubjectKind> {
    match id {
        ids::TEST_RUN_SUBJECT | ids::TEST_DEBUG_SUBJECT | ids::TEST_COVER_SUBJECT => {
            Some(crate::subjects::SubjectKind::Test)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct CommandRegistry {
    /// By origin rank, in listing order: built-ins, extensions,
    /// frontend-local commands. Registration appends to its group.
    groups: [Vec<CommandDescriptor>; 3],
    /// Id to (group, position).
    index: HashMap<String, (usize, usize)>,
    /// Keyed by [`CommandSource::label`], at most
    /// [`MAX_COUNTED_ORIGINS`] + 1 entries.
    counters: BTreeMap<String, OriginCounters>,
    /// Base keymaps the enabled extensions contribute.
    keymaps: Vec<crate::keybindings::BaseKeymap>,
}

impl CommandRegistry {
    pub fn with_builtins() -> Self {
        let builtins: &[(&str, &str)] = &[
            (ids::NEW_FILE, "New File"),
            (ids::OPEN_FOLDER, "Open Folder…"),
            (ids::SAVE, "Save"),
            (ids::SAVE_ALL, "Save All"),
            (ids::SAVE_AS, "Save As…"),
            (ids::CLOSE, "Close Editor"),
            (ids::RENAME_FILE, "Rename File…"),
            (ids::DELETE_FILE, "Delete File…"),
            (ids::RECOVER, "Recover Unsaved Changes…"),
            (ids::UNDO, "Undo"),
            (ids::REDO, "Redo"),
            (ids::UNDO_TRANSACTION, "Undo Last Multi-File Change"),
            (ids::REDO_TRANSACTION, "Redo Last Multi-File Change"),
            (ids::SAVE_TRANSACTION, "Save Last Multi-File Change"),
            (
                ids::CANCEL_TRANSACTION_SAVE,
                "Cancel Saving Multi-File Change",
            ),
            (ids::INTERRUPTED_CHANGES, "Review Interrupted Changes…"),
            (ids::SELECT_ALL, "Select All"),
            (ids::EXPAND_SELECTION, "Expand Selection"),
            (ids::SHRINK_SELECTION, "Shrink Selection"),
            (ids::FIND, "Find"),
            (ids::REPLACE, "Replace"),
            (ids::FIND_IN_FILES, "Find in Files"),
            (ids::QUICK_OPEN, "Go to File…"),
            (ids::GO_TO_LINE, "Go to Line…"),
            (ids::GO_BACK, "Back"),
            (ids::GO_FORWARD, "Forward"),
            (ids::NEXT_TAB, "Next Editor"),
            (ids::PREVIOUS_TAB, "Previous Editor"),
            (ids::TOGGLE_THEME, "Toggle Light/Dark Theme"),
            (ids::COMMAND_PALETTE, "Command Palette"),
            (ids::TOGGLE_PROBLEMS, "Toggle Problems Panel"),
            (ids::TRUST_WORKSPACE, "Trust This Workspace"),
            (ids::RESTRICT_WORKSPACE, "Restrict This Workspace"),
            (ids::ALLOW_SHARING, "Allow Sharing This Folder with AI"),
            (ids::DENY_SHARING, "Turn Off Sharing This Folder with AI"),
            (ids::TRIGGER_SUGGEST, "Trigger Suggestions"),
            (ids::SIGNATURE_HELP, "Show Parameter Hints"),
            (ids::SHOW_HOVER, "Show Hover"),
            (ids::GOTO_DEFINITION, "Go to Definition"),
            (ids::FIND_REFERENCES, "Find References"),
            (ids::GOTO_IMPLEMENTATIONS, "Go to Implementations"),
            (ids::INCOMING_CALLS, "Show Incoming Calls"),
            (ids::OUTGOING_CALLS, "Show Outgoing Calls"),
            (ids::SUPERTYPES, "Show Supertypes"),
            (ids::SUBTYPES, "Show Subtypes"),
            (ids::GO_TO_TEST, "Go to Test or Source"),
            (ids::RELATED_SYMBOLS, "Show Related Symbols"),
            (ids::EXPAND_MACRO, "Expand Macro"),
            (ids::INSPECT_QUERIES, "Inspect LINQ Queries"),
            (ids::SWITCH_SOURCE_HEADER, "Switch Header/Source"),
            (ids::SHOW_INCLUDES, "Show Includes"),
            (ids::SELECT_BUILD_CONTEXT, "Select Build Configuration…"),
            (ids::CROSS_LANGUAGE, "Show Cross-Language Relations"),
            (ids::RENAME_SYMBOL, "Rename Symbol…"),
            (ids::FORMAT_DOCUMENT, "Format Document"),
            (ids::FORMAT_SELECTION, "Format Selection"),
            (ids::FORMAT_EMBEDDED, "Format Embedded Code"),
            (ids::QUICK_FIX, "Quick Fix…"),
            (ids::REFACTOR, "Refactor…"),
            (ids::EXTRACT, "Extract…"),
            (ids::MOVE_SYMBOL, "Move…"),
            (ids::ORGANIZE_IMPORTS, "Organize Imports"),
            (ids::REMOVE_UNUSED_IMPORTS, "Remove Unused Imports"),
            (ids::FIX_ALL, "Fix All"),
            (ids::APPLY_SAFE_FIXES, "Apply Safe Fixes"),
            (
                ids::MOVE_WITH_REFERENCES,
                "Move or Rename with Reference Updates…",
            ),
            (ids::EXTRACT_VARIABLE, "Extract Variable"),
            (ids::EXTRACT_CONSTANT, "Extract Constant"),
            (ids::EXTRACT_FUNCTION, "Extract Method or Function"),
            (ids::EXTRACT_TYPE, "Extract Interface or Type"),
            (ids::INTRODUCE_PARAMETER, "Introduce Parameter"),
            (ids::INLINE, "Inline"),
            (ids::CHANGE_SIGNATURE, "Change Signature"),
            (ids::SAFE_DELETE, "Safe Delete"),
            (ids::CONVERT, "Convert…"),
            (ids::RESTART_SERVERS, "Restart Language Servers"),
            (ids::RUN_TASK, "Run Task…"),
            (ids::BUILD_TASK, "Run Build Task"),
            (ids::TEST_TASK, "Run Test Task"),
            (ids::CHOOSE_BUILD_TASK, "Choose Build Task…"),
            (ids::CHOOSE_TEST_TASK, "Choose Test Task…"),
            (ids::CONFIGURE_TASKS, "Configure Tasks…"),
            (ids::TOGGLE_TASKS, "Toggle Tasks Panel"),
            (ids::NEW_TERMINAL, "New Terminal"),
            (ids::DEBUG_START, "Start or Continue Debugging"),
            (ids::DEBUG_STOP, "Stop Debugging"),
            (ids::DEBUG_PAUSE, "Pause"),
            (ids::DEBUG_STEP_OVER, "Step Over"),
            (ids::DEBUG_STEP_INTO, "Step Into"),
            (ids::DEBUG_STEP_OUT, "Step Out"),
            (ids::TOGGLE_BREAKPOINT, "Toggle Breakpoint"),
            (ids::DEBUG_STOP_ALL, "Stop All Debug Sessions"),
            (ids::DEBUG_STEP_INSTRUCTION, "Step Instruction"),
            (ids::REMOVE_ALL_BREAKPOINTS, "Remove All Breakpoints"),
            (ids::TOGGLE_DEBUG, "Toggle Debug Panel"),
            (ids::RUN_SELECTED, "Run"),
            (ids::DEBUG_SELECTED, "Debug"),
            (ids::RUN_STOP, "Stop"),
            (ids::RUN_RERUN, "Rerun"),
            (ids::EDIT_CONFIGURATIONS, "Edit Run Configurations…"),
            (ids::SELECT_CONFIGURATION, "Select Run Configuration…"),
            (ids::INSPECT_ARTIFACT, "Inspect Artifact"),
            (ids::COMPARE_ARTIFACTS, "Compare Artifacts…"),
            (ids::CANCEL_ARTIFACTS, "Cancel Artifact Inspection"),
            (ids::SHOW_LISTING, "Show Compiler Listing…"),
            (ids::TEST_RUN_ALL, "Run All Tests"),
            (ids::TEST_RERUN_FAILED, "Rerun Failed Tests"),
            (ids::TEST_DISCOVER, "Discover Tests"),
            (ids::TEST_CANCEL, "Cancel Test Runs"),
            (ids::TEST_RUN_AT_CURSOR, "Run Test at Cursor"),
            (ids::TEST_DEBUG_AT_CURSOR, "Debug Test at Cursor"),
            (ids::TEST_RUN_WITH_COVERAGE, "Run All Tests with Coverage"),
            (ids::TEST_IMPORT_COVERAGE, "Import Coverage Report…"),
            (ids::TEST_COMPARE_COVERAGE, "Compare Coverage…"),
            (ids::TEST_CLEAR_COVERAGE, "Clear Coverage"),
            (ids::TEST_FIND_AFFECTED, "Find Affected Tests"),
            (ids::TEST_RUN_AFFECTED, "Run Affected Tests"),
            (ids::TEST_CLEAR_HISTORY, "Clear Test History"),
            (ids::TEST_RUN_SUBJECT, "Run"),
            (ids::TEST_DEBUG_SUBJECT, "Debug"),
            (ids::TEST_COVER_SUBJECT, "Run with Coverage"),
            (
                ids::TEST_TOGGLE_CONTINUOUS,
                "Toggle Continuous Testing (Experimental)",
            ),
            (
                ids::TEST_PAUSE_CONTINUOUS,
                "Pause or Resume Continuous Testing",
            ),
            (ids::TOGGLE_POWER_SAVE, "Power Save Mode"),
            (ids::PAUSE_INDEXING, "Pause or Resume Indexing"),
            (ids::ANALYZE_WORKSPACE, "Analyze Workspace"),
            (ids::ANALYZE_CHANGED, "Analyze Changed Projects"),
            (ids::CANCEL_ANALYSIS, "Stop Workspace Analysis"),
            (ids::FIND_UNUSED_DECLARATIONS, "Find Unused Declarations"),
            (
                ids::CHANGE_IMPACT,
                "Version Control: Analyze Impact of Changes",
            ),
            (ids::REFACTORING_IMPACT, "Refactoring: Analyze Impact"),
            (ids::SHOW_ARCHITECTURE, "Show Architecture"),
            (ids::CHECK_BOUNDARIES, "Check Architecture Boundaries"),
            (
                ids::CANCEL_CHANGE_IMPACT,
                "Version Control: Cancel Impact Analysis",
            ),
            (ids::DEPENDENCIES_REFRESH, "Refresh Dependencies"),
            (ids::DEPENDENCIES_RESOLVE, "Resolve Dependency Graph"),
            (ids::PROJECT_EVALUATE_MODEL, "Evaluate Project Model"),
            (
                ids::PROJECT_SHOW_FRAMEWORKS,
                "Show Frameworks of the Current Project",
            ),
            (ids::DEPENDENCIES_CANCEL, "Cancel Dependency Resolution"),
            (
                ids::DEPENDENCIES_COUNTERPART,
                "Go to Lockfile Entry or Manifest",
            ),
            (ids::PACKAGES_SEARCH, "Search Packages…"),
            (ids::PACKAGES_ADD, "Add Package…"),
            (ids::PACKAGES_UPDATE, "Update Package…"),
            (ids::PACKAGES_REMOVE, "Remove Package…"),
            (ids::PACKAGES_OUTDATED, "Check for Outdated Packages"),
            (ids::PACKAGES_AUDIT, "Audit Packages for Vulnerabilities"),
            (ids::PACKAGES_UNUSED, "Find Unused Dependencies"),
            (ids::PACKAGES_RESTORE, "Restore Packages"),
            (ids::PACKAGES_CANCEL, "Cancel Package Operations"),
            (ids::PROFILE_SELECTED, "Profile"),
            (ids::PROFILE_STOP, "Stop Profiling"),
            (ids::PROFILE_IMPORT, "Import Profile…"),
            (ids::PROFILE_EXPORT, "Export Profile…"),
            (ids::PROFILE_COMPARE, "Compare Profiles…"),
            (ids::BENCHMARK_IMPORT, "Import Benchmark Results…"),
            (ids::BENCHMARK_COMPARE, "Compare Benchmark Runs…"),
            (ids::HTTP_SEND, "HTTP: Send Request"),
            (ids::HTTP_CANCEL, "HTTP: Cancel Requests"),
            (ids::HTTP_SELECT_ENVIRONMENT, "HTTP: Select Environment…"),
            (ids::HTTP_COPY_AS_CURL, "HTTP: Copy Request as cURL"),
            (ids::HTTP_EXPORT, "HTTP: Export Exchange…"),
            (ids::HTTP_CLEAR_HISTORY, "HTTP: Clear History"),
            (ids::DOCUMENTATION_SYMBOL, "Documentation: Show for Symbol"),
            (ids::DOCUMENTATION_FETCH, "Documentation: Fetch Web Page…"),
            (
                ids::HOSTING_SHOW,
                "Version Control: Show Pull and Merge Requests",
            ),
            (
                ids::HOSTING_DETECT,
                "Version Control: Find Hosted Repositories",
            ),
            (
                ids::HOSTING_SIGN_IN,
                "Version Control: Sign In to GitHub or GitLab…",
            ),
            (
                ids::HOSTING_SIGN_OUT,
                "Version Control: Sign Out of GitHub or GitLab…",
            ),
            (
                ids::HOSTING_COMMENT,
                "Version Control: Comment on Pull or Merge Request…",
            ),
            (ids::CUT, "Cut"),
            (ids::COPY, "Copy"),
            (ids::PASTE, "Paste"),
            (ids::NEW_FOLDER, "New Folder…"),
            (ids::DUPLICATE_FILE, "Duplicate"),
            (ids::COPY_PATH, "Copy Path"),
            (ids::COPY_RELATIVE_PATH, "Copy Relative Path"),
            (ids::REVEAL_IN_OS, "Reveal in File Manager"),
            (ids::OPEN_IN_TERMINAL, "Open in Terminal"),
            (ids::FIND_IN_FOLDER, "Find in Folder…"),
            (ids::CLOSE_OTHERS, "Close Others"),
            (ids::CLOSE_TO_THE_RIGHT, "Close to the Right"),
            (ids::CLOSE_SAVED, "Close Saved"),
            (ids::CLOSE_ALL, "Close All"),
            (ids::PIN_TAB, "Pin Tab"),
            (ids::REOPEN_CLOSED, "Reopen Closed Editor"),
            (ids::SPLIT_RIGHT, "Split Right"),
            (ids::NEW_PROJECT, "New Project…"),
            (ids::CLONE_PROJECT, "Clone Repository…"),
            (ids::OPEN_RECENT, "Open Recent…"),
            (ids::NEW_WINDOW, "New Window"),
            (ids::SHOW_WELCOME, "Welcome"),
            (ids::RECENT_OPEN, "Open"),
            (ids::RECENT_OPEN_NEW_WINDOW, "Open in New Window"),
            (ids::RECENT_PIN, "Pin or Unpin"),
            (ids::RECENT_LABEL, "Set Label…"),
            (ids::RECENT_RELOCATE, "Locate…"),
            (ids::RECENT_REMOVE, "Remove from Recent"),
            (ids::RECENT_COPY_PATH, "Copy Path"),
            (ids::RECENT_REVEAL, "Reveal in File Manager"),
            (ids::RECENT_CLEAR, "Clear Recent Projects"),
            (ids::SETTINGS_EXPORT, "Export Settings…"),
            (ids::SETTINGS_IMPORT, "Import Settings…"),
            (ids::CHANGE_LINE_ENDINGS, "Change Line Endings…"),
            (ids::CHANGE_LANGUAGE, "Change Language Mode…"),
            (ids::CHANGE_INDENTATION, "Change Indentation…"),
            (ids::SWITCH_BRANCH, "Switch Branch…"),
            (ids::SHOW_TRUST, "Workspace Trust…"),
            (ids::LANGUAGE_STATUS, "Language Services…"),
            (ids::SHOW_ACTIVITY, "Show Notifications and Activity"),
            (ids::FOCUS_EDITOR, "Focus Editor"),
            (ids::EXPLAIN_SELECTION, "AI: Explain Selection"),
            (ids::AI_CHAT, "AI: Toggle Chat"),
            (ids::AI_INLINE_SUGGEST, "AI: Inline Suggestion"),
            (
                ids::AI_ALLOW_INLINE,
                "AI: Allow Inline Suggestions in This Folder…",
            ),
            (ids::AI_STOP_INLINE, "AI: Stop Inline Suggestions"),
            (ids::AI_EDIT_SELECTION, "AI: Edit Selection…"),
            (ids::AI_EXPLAIN_SYMBOL, "AI: Explain Symbol"),
            (ids::AI_EXPLAIN_DIAGNOSTIC, "AI: Explain Diagnostics"),
            (ids::AI_SUGGEST_FIX, "AI: Suggest Fix"),
            (ids::AI_GENERATE_TESTS, "AI: Generate Tests"),
            (ids::AI_REVIEW_CHANGES, "AI: Review Changes"),
            (ids::AI_EXPLAIN_BUILD_FAILURE, "AI: Explain Build Failure"),
            (ids::AI_EXPLAIN_TEST_FAILURE, "AI: Explain Test Failure"),
            (ids::AI_EXPLAIN_DEBUGGER, "AI: Explain Debugger State"),
            (ids::AI_EXPLAIN_PREDICTION, "AI: Explain Prediction"),
            (ids::AI_DEBUG_FIX, "AI: Suggest Fix from Debugger"),
            (ids::AI_COMMIT_MESSAGE, "AI: Generate Commit Message"),
            (ids::AI_EXPLAIN_CONFLICT, "AI: Explain Merge Conflict"),
            (ids::AI_EXPLAIN_COVERAGE, "AI: Explain Coverage"),
            (ids::AI_EXPLAIN_PROFILE, "AI: Explain Profile"),
            (
                ids::AI_EXPLAIN_DEPENDENCIES,
                "AI: Explain Dependencies and Vulnerabilities",
            ),
            (ids::AI_EXPLAIN_ARTIFACT, "AI: Explain Artifact"),
            (
                ids::AI_REVIEW_WITH_EVIDENCE,
                "AI: Review Changes with Evidence",
            ),
            (ids::AI_EXPLAIN_ARCHITECTURE, "AI: Explain Architecture"),
            (ids::AI_DOCUMENT_CODE, "AI: Document Code"),
            (ids::AI_ALLOW_DEBUGGER, "AI: Allow Sharing Debugger State…"),
            (ids::AI_STOP_DEBUGGER, "AI: Stop Sharing Debugger State"),
            (ids::AI_AGENT, "AI: Toggle Agent"),
            (ids::MANAGE_EXTENSIONS, "Manage Extensions"),
        ];
        let mut registry = Self::default();
        for (id, title) in builtins {
            let handler = match crate::command_handlers::native(id) {
                Some(native) => CommandHandler::Native(native),
                None => CommandHandler::Frontend,
            };
            let result = registry.register(CommandDescriptor {
                id: (*id).into(),
                title: (*title).into(),
                shortcut: None,
                source: CommandSource::BuiltIn,
                handler,
                meta: builtin_meta(id),
            });
            debug_assert!(result.is_ok(), "{result:?}");
        }
        registry
    }

    /// The context menu at `location` in `state`: every command listed
    /// there, grouped in [`MENU_GROUPS`] order (registration order within
    /// a group), each with its shortcut and the same availability the
    /// palette and key bindings use. Choosing an entry runs its command
    /// through the one dispatch path ([`crate::Ide::execute_command_in`]),
    /// so a menu entry, the palette, the toolbar and a key do the same.
    pub fn context_menu(&self, location: MenuLocation, state: &CommandState) -> Vec<MenuItem> {
        // An extension's own groups (`<extension>/<group>`) follow the
        // built-in ones, by extension and name.
        let rank = |group: &str| match MENU_GROUPS.iter().position(|g| *g == group) {
            Some(at) => (at, String::new()),
            None if group.contains('/') => (MENU_GROUPS.len(), group.to_owned()),
            None => (MENU_GROUPS.len() - 1, String::new()),
        };
        let mut items: Vec<((usize, String), MenuItem)> = self
            .iter()
            .filter(|d| d.meta.menus.contains(&location))
            .map(|d| {
                let group = if d.meta.group.is_empty() {
                    "other".to_owned()
                } else {
                    d.meta.group.clone()
                };
                (
                    rank(&group),
                    MenuItem {
                        id: d.id.clone(),
                        title: d.title.clone(),
                        group,
                        shortcut: d.shortcut.clone(),
                        icon: d.meta.icon.clone(),
                        availability: self.availability(&d.id, state),
                    },
                )
            })
            .collect();
        items.sort_by(|(a, _), (b, _)| a.cmp(b));
        items.into_iter().map(|(_, item)| item).collect()
    }

    /// Register one command. Refused for a duplicate id (whoever holds
    /// it), a handler its origin may not use, an extension id outside the
    /// extension's namespace, and a frontend command that needs trust.
    pub fn register(&mut self, descriptor: CommandDescriptor) -> Result<(), RegisterError> {
        let origin = descriptor.source.label();
        let id = descriptor.id.clone();
        if id.is_empty() || id.len() > 256 || id.chars().any(char::is_whitespace) {
            return Err(RegisterError::InvalidId {
                id,
                origin,
                why: "ids are 1 to 256 characters without spaces",
            });
        }
        let allowed = match (&descriptor.source, &descriptor.handler) {
            (_, CommandHandler::Endpoint) => false,
            (CommandSource::BuiltIn, _) => true,
            (CommandSource::Extension(_), CommandHandler::Declarative(_)) => true,
            (CommandSource::Frontend(_), CommandHandler::Frontend) => true,
            _ => false,
        };
        if descriptor.meta.agent.is_some() && descriptor.source != CommandSource::BuiltIn {
            return Err(RegisterError::AgentOperationNotAllowed { id, origin });
        }
        if !allowed {
            return Err(RegisterError::HandlerNotAllowed {
                id,
                origin,
                kind: descriptor.handler.kind(),
            });
        }
        if let CommandSource::Extension(extension) = &descriptor.source
            && !id
                .strip_prefix(extension.as_str())
                .is_some_and(|rest| rest.starts_with('/') && rest.len() > 1)
        {
            return Err(RegisterError::InvalidId {
                id,
                origin,
                why: "an extension's command ids start with `<extension id>/`",
            });
        }
        if matches!(descriptor.source, CommandSource::Frontend(_))
            && descriptor.meta.permission != CommandPermission::None
        {
            return Err(RegisterError::PrivilegedFrontend { id });
        }
        if let Some(existing) = self.get(&id) {
            return Err(RegisterError::Duplicate {
                existing: existing.source.label(),
                new: origin,
                id,
            });
        }
        let group = descriptor.source.rank();
        self.count_registration(&descriptor.source);
        self.index.insert(id, (group, self.groups[group].len()));
        self.groups[group].push(descriptor);
        Ok(())
    }

    /// Remove `id` if `origin` registered it. Built-ins are never removed.
    /// Returns whether something was removed.
    pub fn unregister(&mut self, id: &str, origin: &CommandSource) -> bool {
        if *origin == CommandSource::BuiltIn {
            return false;
        }
        let Some(&(group, at)) = self.index.get(id) else {
            return false;
        };
        if self.groups[group][at].source != *origin {
            return false;
        }
        self.index.remove(id);
        self.groups[group].remove(at);
        for (i, c) in self.groups[group].iter().enumerate().skip(at) {
            self.index.insert(c.id.clone(), (group, i));
        }
        true
    }

    fn counters_mut(&mut self, source: &CommandSource) -> &mut OriginCounters {
        let label = source.label();
        let key = if self.counters.contains_key(&label) || self.counters.len() < MAX_COUNTED_ORIGINS
        {
            label
        } else {
            OTHER_ORIGINS.to_owned()
        };
        self.counters.entry(key).or_default()
    }

    fn count_registration(&mut self, source: &CommandSource) {
        let c = self.counters_mut(source);
        c.registrations = c.registrations.saturating_add(1);
    }

    /// Count an invocation, denial or failure of command `id`.
    pub(crate) fn count(&mut self, id: &str, counter: Counter) {
        let Some(source) = self.get(id).map(|c| c.source.clone()) else {
            return;
        };
        let c = self.counters_mut(&source);
        let slot = match counter {
            Counter::Invocation => &mut c.invocations,
            Counter::Denial => &mut c.denials,
            Counter::Failure => &mut c.failures,
        };
        *slot = slot.saturating_add(1);
    }

    /// Counters per origin label ([`CommandSource::label`], or
    /// [`OTHER_ORIGINS`] past the bound).
    pub fn counters(&self) -> &BTreeMap<String, OriginCounters> {
        &self.counters
    }

    /// Whether `id` can run in `state`: it exists, every context holds and
    /// its permission is granted.
    pub fn availability(&self, id: &str, state: &CommandState) -> Availability {
        let Some(command) = self.get(id) else {
            return Availability::Unavailable(format!("unknown command `{id}`"));
        };
        if let Some(missing) = command.meta.when.iter().find(|c| !state.holds(**c)) {
            return Availability::Unavailable(format!(
                "{}: {}",
                command.title,
                context_label(*missing)
            ));
        }
        if command.meta.permission == CommandPermission::Trusted && !state.trusted {
            return Availability::Unavailable(format!(
                "{}: {}",
                command.title,
                context_label(CommandContext::Trusted)
            ));
        }
        Availability::Available
    }

    /// Default shortcuts of frontend and extension commands, for the
    /// keymap: frontend commands first, so on a clash between the two the
    /// first-party key stays.
    /// Base keymaps of the enabled extensions.
    pub fn keymaps(&self) -> &[crate::keybindings::BaseKeymap] {
        &self.keymaps
    }

    pub fn contributed_defaults(&self) -> Vec<(String, String)> {
        let defaults = |frontend: bool| {
            self.iter()
                .filter(move |c| match c.source {
                    CommandSource::Frontend(_) => frontend,
                    CommandSource::Extension(_) => !frontend,
                    CommandSource::BuiltIn => false,
                })
                .filter_map(|c| Some((c.id.clone(), c.meta.default_shortcut.clone()?)))
        };
        defaults(true).chain(defaults(false)).collect()
    }

    /// Show the effective shortcuts.
    pub fn apply_keymap(&mut self, keymap: &crate::keybindings::Keymap) {
        for command in self.groups.iter_mut().flatten() {
            command.shortcut = keymap.chord_for(&command.id).map(ToString::to_string);
        }
    }

    /// Replace extension commands with those from `contributions`.
    /// Returns the refused registrations (a repeated id keeps the first).
    pub fn set_extension_commands(
        &mut self,
        contributions: &ActiveContributions,
    ) -> Vec<RegisterError> {
        let group = CommandSource::Extension(String::new()).rank();
        for old in std::mem::take(&mut self.groups[group]) {
            self.index.remove(&old.id);
        }
        self.keymaps = contributions
            .keymaps
            .iter()
            .map(|c| crate::keybindings::BaseKeymap {
                id: c.qualified_id(&c.item.id),
                label: c.item.label.clone(),
                description: c.item.description.clone(),
                extension: c.extension_id.clone(),
                bindings: c.item.bindings.clone(),
            })
            .collect();
        let mut refused = Vec::new();
        for contributed in &contributions.commands {
            let item = &contributed.item;
            let id = contributed.qualified_id(&item.id);
            let mut when = item.when.clone();
            if matches!(
                item.action,
                CommandAction::InsertText(_) | CommandAction::InsertComment(_)
            ) && !when.contains(&CommandContext::Editor)
            {
                // Inserting text needs an editor whatever the manifest says.
                when.push(CommandContext::Editor);
            }
            let descriptor = CommandDescriptor {
                id,
                title: item.title.clone(),
                shortcut: None,
                source: CommandSource::Extension(contributed.extension_id.clone()),
                handler: CommandHandler::Declarative(item.action.clone()),
                meta: CommandMeta {
                    description: item.description.clone(),
                    category: if item.category.is_empty() {
                        "Extensions".into()
                    } else {
                        item.category.clone()
                    },
                    icon: item.icon.clone(),
                    default_shortcut: item.key.clone(),
                    when,
                    menus: if item.menus.is_empty() {
                        vec![MenuLocation::Palette]
                    } else {
                        item.menus.clone()
                    },
                    permission: CommandPermission::None,
                    // An extension's command is never an agent operation.
                    agent: None,
                    // Nor a subject command: a declarative action cannot
                    // take one, so manifests may not name subject menus.
                    subject: None,
                    capabilities: Vec::new(),
                    // Its own groups come after every built-in one, each
                    // extension's together.
                    group: match &item.menu_group {
                        Some(group) => format!("{}/{group}", contributed.extension_id),
                        None => "other".into(),
                    },
                },
            };
            // A repeated id (two copies of an extension) keeps the first.
            if let Err(err) = self.register(descriptor) {
                log::warn!("{err}");
                refused.push(err);
            }
        }
        refused
    }

    /// The command named `id`.
    pub fn get(&self, id: &str) -> Option<&CommandDescriptor> {
        self.index.get(id).map(|&(g, i)| &self.groups[g][i])
    }

    pub fn iter(&self) -> impl Iterator<Item = &CommandDescriptor> {
        self.groups.iter().flatten()
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Case-insensitive subsequence match on titles, for the palette.
    pub fn search(&self, query: &str) -> Vec<&CommandDescriptor> {
        let query = query.to_lowercase();
        self.iter()
            .filter(|c| is_subsequence(&query, &c.title.to_lowercase()))
            .collect()
    }
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    needle.chars().all(|n| chars.any(|h| h == n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_extensions::{CommandContribution, Contributed};

    #[test]
    fn extension_commands_are_namespaced_and_replaceable() {
        let mut registry = CommandRegistry::with_builtins();
        let contributions = ActiveContributions {
            commands: vec![Contributed {
                extension_id: "ex.one".into(),
                item: CommandContribution {
                    menu_group: None,
                    id: "hi".into(),
                    title: "Say Hi".into(),
                    action: CommandAction::InsertText("hi".into()),
                    description: String::new(),
                    category: String::new(),
                    icon: None,
                    key: Some("Ctrl+Alt+H".into()),
                    when: vec![CommandContext::Selection],
                    menus: Vec::new(),
                },
            }],
            ..Default::default()
        };
        registry.set_extension_commands(&contributions);
        let command = registry.get("ex.one/hi").unwrap();
        assert_eq!(command.source, CommandSource::Extension("ex.one".into()));
        assert_eq!(registry.search("sayhi").len(), 1);
        // Metadata: an insert needs an editor; the default key is offered
        // to the keymap; the palette is the default menu.
        assert_eq!(
            command.meta.when,
            [CommandContext::Selection, CommandContext::Editor]
        );
        assert_eq!(command.meta.menus, [MenuLocation::Palette]);
        assert_eq!(command.meta.category, "Extensions");
        assert_eq!(
            registry.contributed_defaults(),
            [("ex.one/hi".to_owned(), "Ctrl+Alt+H".to_owned())]
        );
        let editor = CommandState {
            editor: true,
            ..CommandState::default()
        };
        assert!(matches!(
            registry.availability("ex.one/hi", &editor),
            Availability::Unavailable(why) if why.contains("select")
        ));
        let selection = CommandState {
            selection: true,
            ..editor
        };
        assert_eq!(
            registry.availability("ex.one/hi", &selection),
            Availability::Available
        );
        registry.set_extension_commands(&ActiveContributions::default());
        assert!(registry.get("ex.one/hi").is_none());
        assert!(registry.get(ids::SAVE).is_some());
    }

    #[test]
    fn counters_are_bounded_per_origin() {
        let mut registry = CommandRegistry::with_builtins();
        for i in 0..100 {
            let origin = format!("f{i}");
            let id = format!("f{i}.c");
            registry
                .register(CommandDescriptor::frontend(&origin, &id, "C", "View", &[]))
                .unwrap();
            registry.count(&id, Counter::Invocation);
        }
        let counters = registry.counters();
        assert_eq!(counters.len(), MAX_COUNTED_ORIGINS + 1);
        // 63 frontends counted one by one (built-ins took one slot); the
        // other 37 share one entry.
        assert_eq!(counters[OTHER_ORIGINS].registrations, 37);
        assert_eq!(counters[OTHER_ORIGINS].invocations, 37);
        assert_eq!(counters["frontend f0"].invocations, 1);
        assert!(registry.unregister("f0.c", &CommandSource::Frontend("f0".into())));
        assert!(registry.get("f0.c").is_none());
        assert_eq!(registry.get("f99.c").unwrap().id, "f99.c");
    }

    #[test]
    fn built_ins_carry_metadata_and_tool_commands_need_trust() {
        let registry = CommandRegistry::with_builtins();
        let build = registry.get(ids::BUILD_TASK).unwrap();
        assert_eq!(build.meta.category, "Run");
        assert_eq!(build.meta.default_shortcut.as_deref(), Some("Ctrl+Shift+B"));
        assert_eq!(build.meta.permission, CommandPermission::Trusted);
        assert_eq!(build.meta.capabilities, ["sorite.language.tasks"]);
        let open = CommandState {
            workspace: true,
            ..CommandState::default()
        };
        assert!(matches!(
            registry.availability(ids::BUILD_TASK, &open),
            Availability::Unavailable(why) if why.contains("trust")
        ));
        let trusted = CommandState {
            trusted: true,
            ..open
        };
        assert_eq!(
            registry.availability(ids::BUILD_TASK, &trusted),
            Availability::Available
        );
        assert!(
            registry
                .get(ids::GOTO_DEFINITION)
                .unwrap()
                .meta
                .menus
                .contains(&MenuLocation::EditorContext)
        );
        assert!(matches!(
            registry.availability("no.such", &trusted),
            Availability::Unavailable(_)
        ));
        // Every built-in has a category, every capability is a known contract.
        for c in registry.iter() {
            assert_ne!(c.meta.category, "Other", "{}", c.id);
            for cap in &c.meta.capabilities {
                assert!(ide_extensions::contracts::contract(cap).is_some(), "{cap}");
            }
        }
    }
}
