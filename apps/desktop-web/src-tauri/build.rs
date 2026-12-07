fn main() {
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
        "close_document",
        "sync_document",
        "undo",
        "redo",
        "save_document",
        "syntax_spans",
        "document_state",
        "document_snapshot",
        "document_digest",
        "probe_transaction",
        "perf_mark",
        "renderer_report",
        "selftest_report",
        "quit",
    ]
}
