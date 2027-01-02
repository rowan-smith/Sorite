//! The workbench model of the native frontend (NF-007): which views exist
//! and where they are docked, editor groups and tabs, the one command
//! path, menus and popups, keyboard focus, and how core changes reach
//! views. Toolkit-free: a host renders this state and forwards input; it
//! keeps none of it, so every behaviour is tested without a window.
//!
//! The core says what exists (commands, and later the presentation
//! registry of PF-010); this model says where it is. Pieces that stand in
//! for a core contract not built yet are marked "adapter" with the
//! package that replaces them; the ledger lists them.

pub mod agents;
pub mod ai;
pub mod ai_management;
pub mod api_explorer;
pub mod app_menu;
pub mod architecture;
pub mod artifacts;
pub mod badges;
pub mod binary_explorer;
pub mod bookmarks;
pub mod brackets;
pub mod breadcrumbs;
pub mod build_reports;
pub mod change_impact;
pub mod change_requests;
pub mod changes;
pub mod characters;
pub mod colours;
pub mod commands;
pub mod components;
pub mod contributed_tabs;
pub mod conversation;
pub mod coverage_line;
pub mod cron_studio;
pub mod data_tools;
pub mod debug;
pub mod debug_threads;
pub mod debug_value;
pub mod declarative;
pub mod dependencies_view;
pub mod dialogs;
pub mod diff;
pub mod documentation_view;
pub mod events;
pub mod explorer;
pub mod extension_packages;
pub mod extension_profiles;
pub mod extensions;
pub mod file_icons;
pub mod file_templates;
pub mod files;
pub mod focus;
pub mod folding;
pub mod fonts;
pub mod frames;
pub mod frameworks;
pub mod frontend_commands;
pub mod generated_code;
pub mod geometry;
pub mod hex_view;
pub mod hierarchy;
pub mod history;
pub mod history_context;
pub mod http_requests;
pub mod icons;
pub mod ignore_files;
pub mod images;
pub mod injection;
pub mod json_schema;
pub mod keymap;
pub mod layouts;
pub mod line_change;
pub mod markdown_preview;
pub mod markers;
pub mod menus;
pub mod merge;
pub mod navigation;
pub mod notifications;
pub mod numbers;
pub mod output;
pub mod palette;
pub mod picture;
pub mod problems;
pub mod profiler;
pub mod program_monitor;
pub mod queries;
pub mod references;
pub mod regex_play;
pub mod requirement;
pub mod resource_monitor;
pub mod resources;
pub mod roots;
pub mod run;
pub mod run_configs;
pub mod run_files;
pub mod scratchpads;
pub mod search;
pub mod semantics;
pub mod service;
pub mod service_connections;
pub mod service_fields;
pub mod service_log;
pub mod service_runs;
pub mod services;
pub mod session;
pub mod sessions;
pub mod settings;
pub mod shell;
pub mod snapshots;
pub mod snippets;
pub mod status;
pub mod structural;
pub mod structure;
pub mod tabs;
pub mod tasks;
pub mod terminal;
pub mod test_lab;
pub mod tests_view;
pub mod tokens;
pub mod toolbar;
pub mod toolchains;
pub mod vcs;
pub mod vcs_form;
pub mod vcs_history;
pub mod views;
pub mod welcome;

pub use geometry::{Point, Rect, Size};
