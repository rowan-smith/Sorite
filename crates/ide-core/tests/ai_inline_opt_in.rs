//! Phase 3 036: the inline suggestion opt-in is persisted, explicitly and
//! narrowly: for the folder and the exact route and endpoint the person
//! allowed, only while the folder allows sharing, and forgotten by Stop
//! Inline Suggestions. Nothing is contacted.

use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

fn inline_ide(config: &std::path::Path, root: &std::path::Path, endpoint: &str) -> Ide {
    std::fs::create_dir_all(config).unwrap();
    std::fs::write(
        config.join("settings.toml"),
        format!(
            "[ai]\nenabled = true\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{endpoint}\"\nmodels = [\"small\"]\n\n[ai.routes]\nchat = \"local/small\"\ninline = \"local/small\"\n"
        ),
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config)));
    ide.open_workspace(root).unwrap();
    ide
}

fn inline_allowed(ide: &mut Ide) -> bool {
    ide.with_ai(|ai, ide| {
        ai.setup(ide);
        ai.inline_granted(ide)
    })
}

#[test]
fn the_inline_opt_in_is_saved_for_its_folder_and_destination_only() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (config, root, other) = (base.join("config"), base.join("p"), base.join("q"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let local = "http://127.0.0.1:9/v1";

    let mut ide = inline_ide(&config, &root, local);
    assert!(!inline_allowed(&mut ide), "nothing is allowed until asked");
    ide.with_ai(|ai, ide| ai.allow_inline(ide)).unwrap();
    assert!(inline_allowed(&mut ide));
    assert!(config.join("ai-inline.toml").exists());

    // After a restart: allowed again for that folder and destination.
    let mut ide = inline_ide(&config, &root, local);
    assert!(inline_allowed(&mut ide));
    // Another folder, or another endpoint for the same route, asks again.
    let mut ide = inline_ide(&config, &other, local);
    assert!(!inline_allowed(&mut ide));
    let mut ide = inline_ide(&config, &root, "http://127.0.0.1:10/v1");
    assert!(!inline_allowed(&mut ide));
    // A folder whose sharing is off is never restored.
    let mut ide = inline_ide(&config, &root, local);
    ide.set_workspace_sharing(false).unwrap();
    let mut ide2 = inline_ide(&config, &root, local);
    assert!(!inline_allowed(&mut ide2));
    ide.set_workspace_sharing(true).unwrap();
    drop(ide);

    // Stop Inline Suggestions forgets every saved opt-in.
    let mut ide = inline_ide(&config, &root, local);
    assert!(inline_allowed(&mut ide));
    ide.ai_mut().stop_inline();
    assert!(!inline_allowed(&mut ide));
    assert!(!config.join("ai-inline.toml").exists());
    let mut ide = inline_ide(&config, &root, local);
    assert!(!inline_allowed(&mut ide));
}

/// What a crash or a bad disk leaves of the saved opt-in never allows
/// anything, and asking again works (P4H-014).
#[test]
fn a_damaged_opt_in_allows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (config, root) = (base.join("config"), base.join("p"));
    std::fs::create_dir_all(&root).unwrap();
    let local = "http://127.0.0.1:9/v1";
    let mut ide = inline_ide(&config, &root, local);
    assert!(!inline_allowed(&mut ide));
    ide.with_ai(|ai, ide| ai.allow_inline(ide)).unwrap();
    let file = config.join("ai-inline.toml");
    let whole = std::fs::read(&file).unwrap();
    let mut flipped = whole.clone();
    flipped[whole.len() / 2] ^= 0x80;
    for damaged in [
        Vec::new(),
        whole[..whole.len() / 2].to_vec(),
        vec![0; whole.len()],
        flipped,
    ] {
        std::fs::write(&file, &damaged).unwrap();
        let mut ide = inline_ide(&config, &root, local);
        assert!(!inline_allowed(&mut ide));
        ide.with_ai(|ai, ide| ai.allow_inline(ide)).unwrap();
        let mut ide = inline_ide(&config, &root, local);
        assert!(inline_allowed(&mut ide));
    }
}
