//! Phase 3 003: every consumer uses the one ignore service, each with its
//! own policy, and AI privacy stays a separate decision. Find in files
//! searches unsaved edits, honours include and exclude patterns, can
//! include ignored files on request, and reaches every root.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::ai::ToolCall;
use ide_core::ai::host::{AiHost, ContextRequest, HostError};
use ide_core::ai::tools::{ToolHost, ToolStart};
use ide_core::ai_tools::{AgentTools, ToolSession};
use ide_core::config::ConfigPaths;
use ide_core::exclusions::GlobalExcludes;
use ide_core::search::{SearchLimits, SearchQuery, SearchScope, SearchState};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};
use serde_json::json;

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    ide: Ide,
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("repo");
    let ok = Command::new("git")
        .args(["init", "-q"])
        .arg(&root)
        .status()
        .expect("these tests need git on PATH")
        .success();
    assert!(ok);
    write(&root.join(".gitignore"), "build/\n*.log\n");
    write(&root.join("src/main.rs"), "fn main() { needle(); }\n");
    write(&root.join("src/util.rs"), "// needle in util\n");
    write(&root.join("docs/guide.md"), "needle in docs\n");
    write(&root.join("build/out.rs"), "needle in build output\n");
    write(&root.join("run.log"), "needle in a log\n");
    write(&root.join("node_modules/pkg/i.js"), "needle in deps\n");
    write(&root.join("secret.env"), "needle=private\n");
    let config = base.join("config");
    write(
        &config.join("settings.toml"),
        "[ai]\nexclude = [\"secret*\"]\n",
    );
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.global_excludes = GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        base,
        root,
        ide,
    }
}

fn search(ide: &mut Ide, pattern: &str, scope: SearchScope) -> Vec<String> {
    let root = ide.workspace().unwrap().root().to_path_buf();
    let query = SearchQuery {
        scope,
        ..SearchQuery::literal(pattern)
    };
    ide.search_workspace(&query, SearchLimits::default())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
        if let SearchState::Done(results) = ide.search_state() {
            let mut files: Vec<String> = results
                .hits
                .iter()
                .map(|h| {
                    h.path
                        .strip_prefix(&root)
                        .unwrap_or_else(|_| {
                            h.path
                                .strip_prefix(h.path.parent().unwrap().parent().unwrap())
                                .unwrap()
                        })
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect();
            files.sort();
            files.dedup();
            return files;
        }
        assert!(Instant::now() < deadline, "{:?}", ide.search_state());
    }
}

#[test]
fn consumers_share_the_ignore_service_with_their_own_policies() {
    let mut f = fixture();
    // Explorer: ignored entries are listed and marked; excluded names are
    // hidden as before.
    let tree = &f.ide.workspace().unwrap().tree;
    let root = tree.node(tree.root());
    let entries: Vec<(String, bool)> = root
        .children
        .as_ref()
        .unwrap()
        .iter()
        .map(|id| tree.node(*id))
        .map(|n| (n.name.clone(), n.ignored))
        .collect();
    assert!(entries.contains(&("build".into(), true)), "{entries:?}");
    assert!(entries.contains(&("run.log".into(), true)));
    assert!(entries.contains(&("src".into(), false)));
    assert!(!entries.iter().any(|(n, _)| n == "node_modules"));

    // Search: ignored and excluded files are skipped; on request ignored
    // ones are searched, excluded names never.
    let plain = search(&mut f.ide, "needle", SearchScope::default());
    assert_eq!(
        plain,
        ["docs/guide.md", "secret.env", "src/main.rs", "src/util.rs"]
    );
    let all = search(
        &mut f.ide,
        "needle",
        SearchScope {
            include_ignored: true,
            ..SearchScope::default()
        },
    );
    assert_eq!(
        all,
        [
            "build/out.rs",
            "docs/guide.md",
            "run.log",
            "secret.env",
            "src/main.rs",
            "src/util.rs"
        ]
    );

    // Quick open uses the same decisions.
    f.ide.request_file_list().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f.ide.file_list_ready() {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(20));
        assert!(Instant::now() < deadline);
    }
    let found = f.ide.quick_open("out", 50);
    assert!(
        !found.iter().any(|p| p.ends_with("build/out.rs")),
        "{found:?}"
    );
    assert!(
        !f.ide
            .quick_open("run.log", 50)
            .iter()
            .any(|p| p.ends_with("run.log"))
    );

    // Agent scans skip ignored files too.
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    let registry = ide_core::capabilities::builtin_tool_registry();
    let (def, input) = registry
        .parse(&ToolCall {
            id: "c1".into(),
            name: "sorite__search_text__v1".into(),
            arguments: json!({"query": "needle"}),
        })
        .unwrap();
    let started = s.start_tool(1, &input, &def.limits, None).unwrap();
    let output = match started {
        ToolStart::Done(o) => o,
        ToolStart::Pending => {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                s.ide.wait_for_background(Duration::from_millis(20));
                if let Some(r) = s.poll_tool(1) {
                    break r.unwrap();
                }
                assert!(Instant::now() < deadline);
            }
        }
    };
    assert!(output.content.contains("src/main.rs"), "{}", output.content);
    assert!(!output.content.contains("build/out.rs"));
    assert!(!output.content.contains("run.log"));
    // AI privacy is its own decision on top of the shared service: the
    // AI-excluded file is searchable (above) but never shared, and an
    // ignored file is not shared either unless `[ai] include_ignored`
    // names it (036; see ai_privacy).
    assert!(!output.content.contains("secret.env"));
    let secret = f.ide.ai_context(&ContextRequest::File {
        path: f.root.join("secret.env"),
    });
    assert!(secret.is_err(), "{secret:?}");
    let ignored = f.ide.ai_context(&ContextRequest::File {
        path: f.root.join("run.log"),
    });
    assert!(
        matches!(&ignored, Err(HostError::Unavailable(why)) if why.contains("ignored by version control")),
        "{ignored:?}"
    );
}

#[test]
fn search_reads_unsaved_edits_scopes_and_every_root() {
    let mut f = fixture();
    // Unsaved edits are searched as edited: a new match, and a removed one.
    let util = f.ide.open_file(&f.root.join("src/util.rs")).unwrap();
    f.ide.set_selection(util, Selection::caret(0));
    f.ide
        .edit(util, EditCommand::Type("// fresh token\n".into()));
    let main = f.ide.open_file(&f.root.join("src/main.rs")).unwrap();
    f.ide.set_selection(
        main,
        Selection::new(0, f.ide.document(main).unwrap().text.len_chars()),
    );
    f.ide.edit(main, EditCommand::Type("fn main() {}\n".into()));
    assert_eq!(
        search(&mut f.ide, "fresh token", SearchScope::default()),
        ["src/util.rs"]
    );
    let needles = search(&mut f.ide, "needle", SearchScope::default());
    assert!(!needles.contains(&"src/main.rs".to_owned()), "{needles:?}");

    // Include and exclude patterns.
    let only_rs = search(
        &mut f.ide,
        "needle",
        SearchScope {
            include: vec!["*.rs".into()],
            ..SearchScope::default()
        },
    );
    assert_eq!(only_rs, ["src/util.rs"]);
    let no_docs = search(
        &mut f.ide,
        "needle",
        SearchScope {
            exclude: vec!["docs".into(), "*.env".into()],
            ..SearchScope::default()
        },
    );
    assert_eq!(no_docs, ["src/util.rs"]);
    let anchored = search(
        &mut f.ide,
        "needle",
        SearchScope {
            include: vec!["src/**".into()],
            ..SearchScope::default()
        },
    );
    assert_eq!(anchored, ["src/util.rs"]);
    let bad = SearchQuery {
        scope: SearchScope {
            include: vec!["src/[".into()],
            ..SearchScope::default()
        },
        ..SearchQuery::literal("needle")
    };
    assert!(
        f.ide
            .search_workspace(&bad, SearchLimits::default())
            .is_err()
    );

    // A second root: searched, and addressable by its label.
    let other = f.base.join("other");
    write(&other.join("x.rs"), "needle in other\n");
    f.ide.add_roots(vec![other.clone()]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while f.ide.roots().len() < 2 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(20));
        assert!(Instant::now() < deadline);
    }
    let labelled = search(
        &mut f.ide,
        "needle",
        SearchScope {
            include: vec!["other/**".into()],
            ..SearchScope::default()
        },
    );
    assert_eq!(labelled, ["other/x.rs"]);
    // A rule change is seen once reported (the watcher does this).
    write(&f.root.join(".gitignore"), "build/\n");
    f.ide.exclusions().file_changed(&f.root.join(".gitignore"));
    let logs = search(&mut f.ide, "needle in a log", SearchScope::default());
    assert_eq!(logs, ["run.log"]);
}
