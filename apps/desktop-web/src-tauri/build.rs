fn main() {
    // The contract test (src/contract.rs) derives TypeScript declarations
    // only in this crate's own tests; hosts that reuse app.rs never do.
    println!("cargo::rustc-check-cfg=cfg(contract_types)");
    println!("cargo::rustc-cfg=contract_types");
    // App commands must be granted explicitly in capabilities/main.json.
    let manifest = tauri_build::AppManifest::new().commands(sorite_commands());
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri build script");
}

fn sorite_commands() -> &'static [&'static str] {
    &[
        "hello",
        "subscribe",
        "list_files",
        "open_document",
        "cancel_request",
        "close_document",
        "save_document_as",
        "reload_document",
        "switch_workspace",
        "list_recoverable",
        "recover_document",
        "discard_recovery",
        "set_workspace_permission",
        "list_commands",
        "execute_command",
        "workbench_state",
        "save_layout",
        "open_recent",
        "sync_document",
        "undo",
        "redo",
        "save_document",
        "syntax_spans",
        "document_state",
        "document_snapshot",
        "document_digest",
        "document_diagnostics",
        "problems",
        "find_in_document",
        "replace_in_document",
        "compare_with_disk",
        "appearance",
        "set_theme",
        "document_decorations",
        "breakpoints",
        "toggle_breakpoint",
        "language_status",
        "check_external_changes",
        "disk_state",
        "keep_buffer",
        "quick_open",
        "search_workspace",
        "cancel_search",
        "search_results",
        "list_folder",
        "create_entry",
        "rename_entry",
        "delete_entry",
        "semantic_request",
        "semantic_action",
        "semantic_state",
        "locations",
        "location_action",
        "attach_document",
        "review_state",
        "review_answer",
        "probe_transaction",
        "perf_mark",
        "renderer_report",
        "selftest_report",
        "quit",
    ]
}
