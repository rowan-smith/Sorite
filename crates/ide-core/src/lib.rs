//! Shared IDE core.
//!
//! Owns the application session: workspace and trust, open documents and
//! their files, configuration and profiles, themes, decorations, commands,
//! and coordination of language services. It depends on `ide-text`,
//! `ide-languages` and `ide-extensions`, and on no GUI toolkit; the desktop
//! app is one client of this API, the benchmark tool another.

pub mod access;
pub mod agent_builds;
pub mod agent_debug;
pub mod agent_debug_tools;
pub mod agent_evidence;
pub mod agent_http;
pub mod agent_inspect;
pub mod agent_observe;
pub mod agent_sessions;
pub mod agent_tests;
pub mod agent_vcs;
pub mod ai_citations;
mod ai_context_index;
mod ai_context_more;
mod ai_context_sources;
mod ai_edit;
pub mod ai_exposure;
mod ai_host;
pub mod ai_links;
pub mod ai_references;
pub mod ai_retrieval;
pub mod ai_session;
pub mod ai_tools;
pub mod ai_workbench;
pub mod appearance;
mod applied_changes;
mod artifact_listings;
pub mod artifacts;
pub mod attach;
mod background;
mod bounded;
pub mod breakpoints;
pub mod build_fingerprint;
mod build_outputs;
pub mod build_records;
pub mod capabilities;
mod capability_handlers;
mod command_handlers;
pub mod commands;
pub mod config;
pub mod conversation_store;
mod conversation_writer;
mod debug_requests;
pub mod decorations;
pub mod documents;
pub mod editorconfig;
pub mod exclusions;
pub mod facts;
mod file_lock;
pub mod fonts;
mod fsio;
pub mod icon_images;
pub mod icon_packs;
pub mod index_store;
pub mod indexing;
pub mod inspections;
pub mod invalidations;
pub mod keybindings;
pub mod launch_record;
pub mod metrics;
pub mod notifications;
pub mod output;
pub mod pool;
pub mod prepare;
pub mod presentation;
pub mod problem_format;
pub mod problem_report;
pub mod profile;
pub mod program_history;
pub mod project_env;
pub mod proposals;
pub mod run_configs;
pub(crate) mod run_pages;
pub mod run_sessions;
pub mod runconfig;
mod save_notes;
mod search_job;
mod session;
mod settings_merge;
mod shared_ids;
pub mod startup;
pub mod subjects;
mod subsystem;
pub mod targets;
mod task_requests;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod theme;
pub mod tickets;
mod tool_runs;
mod tool_waits;
pub mod trust;
pub mod workspace;
mod workspace_fs;

pub use background::{BackgroundLimits, Busy};
pub use session::extension_host::{ActivationFact, ActivationFacts, MAX_PROJECT_KINDS};
#[cfg(feature = "extension-modules")]
pub use session::extension_modules;
pub use session::{
    Authorization, CapabilityState, CloseError, CommandOutcome, Ide, IdeEvent, IdeOptions,
    LanguageStatus, Notice, OpenRequest, OpenWorkspaceError, ProjectsState, SemanticStatus,
    bundled_extensions, test_lab,
};
pub use session::{ToolchainReach, ToolchainUse, tables};
pub use session::{
    accessibility, agent_ownership, agent_revisions, ai_models, ai_providers, analysis,
    analysis_leases, api_contracts, architecture, architecture_graphs, binary_explorer, bookmarks,
    build_reports, change_impact, clipboard_history, code_health, components, coverage, crash_lab,
    credentials, data_tools, debug, dependencies, documentation, documentation_checks,
    extension_data, extension_diagnostics, extension_disable, extension_packages, extension_scopes,
    extension_suggestions, extension_surfaces, feature_owners, file_templates, fileops, font_files,
    frameworks, generated_code, gherkin, guidance, hex_view, history, history_context, hosting,
    http_client, ignore_files, image_files, injection, inspection_registry, json_schema,
    localization, markers, memory_layout, migrations, package_ops, pictures, prediction,
    prediction_insight, profiling, project_model, project_requirements, project_setup,
    project_templates, queries, recent_projects, recovery, refactoring, regex_play, replica,
    requirements, resource_monitor, resources, roots, schedules, scratchpads, search,
    search_targets, semantics, services, settings_catalogue, settings_transfer, smart_paste,
    snapshots, structural_search, stylesheets, symbols, tasks, templates, terminals, test_explorer,
    tool_discovery, toolchain_install, transaction, transaction_save, unused_code, vcs, watch,
    workspace_analysis, workspace_session,
};

pub use ide_ai as ai;
pub use ide_contracts as contracts;
pub use ide_extensions as extensions;
pub use ide_languages as languages;
/// The one outbound HTTP client and its request log (PF-012).
pub use ide_process::budget::{self as process_budget, HolderUse};
pub use ide_process::outbound;
pub mod containment;
pub use ide_schemas as schemas;
pub use ide_text as text;
pub use ide_toolchains as toolchains;
