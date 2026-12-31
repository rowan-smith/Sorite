//! Agent listings and searches run on the background scan pool: bounded
//! (deep empty trees, long lines, byte and match limits), cancellable while
//! pending, dropped when the workspace or its permissions change, and never
//! holding the workers that open and save documents or the thread that
//! edits.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::ai::ToolCall;
use ide_core::ai::tools::{ToolError, ToolErrorKind, ToolHost, ToolOutput, ToolStart};
use ide_core::ai_tools::{AgentTools, ToolSession};
use ide_core::config::ConfigPaths;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeEvent, IdeOptions};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(build: impl FnOnce(&std::path::Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn needle() {}\n").unwrap();
    build(&root);
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let root = ide.workspace().unwrap().root().to_path_buf();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn start(
    s: &mut ToolSession<'_>,
    id: u64,
    name: &str,
    args: Value,
) -> Result<ToolStart, ToolError> {
    let tools = ide_core::capabilities::builtin_tool_registry();
    let (def, input) = tools.parse(&ToolCall {
        id: format!("c{id}"),
        name: name.into(),
        arguments: args,
    })?;
    s.start_tool(id, &input, &def.limits, None)
}

fn finish(s: &mut ToolSession<'_>, id: u64) -> Result<ToolOutput, ToolError> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        s.ide.wait_for_background(Duration::from_millis(20));
        if let Some(result) = s.poll_tool(id) {
            return result;
        }
        assert!(Instant::now() < deadline, "the scan never finished");
    }
}

fn run(s: &mut ToolSession<'_>, id: u64, name: &str, args: Value) -> Result<ToolOutput, ToolError> {
    match start(s, id, name, args)? {
        ToolStart::Pending => finish(s, id),
        ToolStart::Done(output) => Ok(output),
    }
}

const LIST: &str = "sorite__list_files__v1";
const SEARCH: &str = "sorite__search_text__v1";

#[test]
fn listing_and_search_are_scans_bounded_by_depth_lines_and_output() {
    let f = fixture(|root| {
        // A deep tree of empty folders, past the depth limit.
        let mut deep = root.join("deep");
        for n in 0..40 {
            deep = deep.join(format!("d{n}"));
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("unreachable.rs"), "needle").unwrap();
        // One very long line with a match in the middle.
        let long = format!("{}needle{}\n", "a".repeat(100_000), "b".repeat(100_000));
        fs::write(root.join("src/long.rs"), long).unwrap();
    });
    let mut f = f;
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    assert!(matches!(
        start(&mut s, 1, LIST, json!({})),
        Ok(ToolStart::Pending)
    ));
    let listed = finish(&mut s, 1).unwrap();
    assert!(listed.content.contains("src/lib.rs"), "{}", listed.content);
    assert!(
        !listed.content.contains("unreachable"),
        "past the depth limit"
    );
    assert!(listed.truncated, "the depth limit is reported");

    let found = run(&mut s, 2, SEARCH, json!({"query": "needle"})).unwrap();
    let long_hit = found
        .content
        .lines()
        .find(|l| l.starts_with("src/long.rs:1:"))
        .expect("the long line matches");
    assert!(long_hit.chars().count() < 260, "the preview is capped");
    assert!(found.content.contains("src/lib.rs:1:"));
    assert!(found.content.len() <= 64 * 1024);
}

#[test]
fn a_search_says_that_it_left_large_files_out() {
    let mut f = fixture(|root| {
        fs::write(root.join("ledger.md"), "needle\n".repeat(40_000)).unwrap();
    });
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    for query in ["needle", "absent"] {
        let found = run(&mut s, 1, SEARCH, json!({"query": query})).unwrap();
        assert!(
            found
                .content
                .contains("(files larger than 256 KiB, not searched: 1)"),
            "{}",
            found.content
        );
        assert!(!found.content.contains("ledger.md"));
    }
}

/// P4H-008, seen through the development adapter: near the limit for all
/// files, each file that no longer fitted was passed over and called
/// larger than 256 KiB.
#[test]
fn a_search_that_reaches_its_limit_stops_and_blames_no_file() {
    let mut f = fixture(|root| {
        fs::create_dir(root.join("many")).unwrap();
        let text = "x\n".repeat(100_000);
        for n in 0..180 {
            fs::write(root.join(format!("many/f{n:03}.txt")), &text).unwrap();
        }
    });
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    let found = run(&mut s, 1, SEARCH, json!({"query": "absent"})).unwrap();
    assert!(
        found.content.contains("byte limit") && !found.content.contains("larger than"),
        "{}",
        found.content
    );
}

/// P4H-009: more text than one search may read, and the word in the file
/// that comes last.
#[test]
fn a_large_workspace_is_searched_by_folder_or_with_the_text_index() {
    let mut f = fixture(|root| {
        fs::create_dir(root.join("many")).unwrap();
        fs::create_dir(root.join("zz")).unwrap();
        let text = "x\n".repeat(100_000);
        for n in 0..180 {
            fs::write(root.join(format!("many/f{n:03}.txt")), &text).unwrap();
        }
        fs::write(root.join("zz/last.txt"), "the_last_word\n").unwrap();
        // The index trusts only files that were not written just now.
        let past = std::time::SystemTime::now() - Duration::from_secs(3600);
        for folder in ["many", "zz"] {
            for entry in fs::read_dir(root.join(folder)).unwrap() {
                let file = fs::OpenOptions::new()
                    .write(true)
                    .open(entry.unwrap().path())
                    .unwrap();
                file.set_modified(past).unwrap();
            }
        }
    });
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    let word = json!({"query": "the_last_word"});
    let all = run(&mut s, 1, SEARCH, word.clone()).unwrap();
    assert!(all.truncated, "{}", all.content);
    assert!(all.content.contains("before many/"), "{}", all.content);
    assert!(all.content.contains("`folder`"), "{}", all.content);

    let part = json!({"query": "the_last_word", "folder": "zz"});
    let below = run(&mut s, 2, SEARCH, part).unwrap();
    assert_eq!(below.content.trim_end(), "zz/last.txt:1: the_last_word");
    assert!(!below.truncated);
    for folder in ["..", "../elsewhere", "/etc"] {
        let bad = json!({"query": "root", "folder": folder});
        assert!(run(&mut s, 3, SEARCH, bad).is_err(), "{folder}");
    }

    s.ide.set_text_index(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !s.ide.indexing_idle() {
        assert!(
            Instant::now() < deadline,
            "never indexed: {:?}",
            s.ide.indexing_status()
        );
        s.ide.wait_for_background(Duration::from_millis(20));
        s.ide.poll(Instant::now());
    }
    let all = run(&mut s, 4, SEARCH, word.clone()).unwrap();
    assert_eq!(all.content.trim_end(), "zz/last.txt:1: the_last_word");
    assert!(!all.truncated);

    // A file changed since it was indexed is read.
    fs::write(f.root.join("many/f000.txt"), "the_last_word again\n").unwrap();
    let all = run(&mut s, 5, SEARCH, word).unwrap();
    assert!(all.content.contains("many/f000.txt:1:"), "{}", all.content);
    assert!(all.content.contains("zz/last.txt:1:"), "{}", all.content);
}

#[test]
fn search_reads_open_documents_as_edited() {
    let mut f = fixture(|_| {});
    let lib = f.ide.open_file(&f.root.join("src/lib.rs")).unwrap();
    f.ide
        .edit(lib, EditCommand::Type("// unsaved_marker\n".into()));
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    let found = run(&mut s, 1, SEARCH, json!({"query": "unsaved_marker"})).unwrap();
    assert!(found.content.contains("src/lib.rs:1:"), "{}", found.content);
}

#[test]
fn a_busy_scan_pool_never_holds_opens_saves_or_editing() {
    let mut f = fixture(|root| {
        fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    });
    let lib = f.ide.open_file(&f.root.join("src/lib.rs")).unwrap();
    // A slow scan holds the only scan worker.
    f.ide.occupy_scans_for_test(Duration::from_millis(1500));
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    let started = Instant::now();
    assert!(matches!(
        start(&mut s, 1, SEARCH, json!({"query": "needle"})),
        Ok(ToolStart::Pending)
    ));
    // Opening and saving use the file-work pool, and editing never waits.
    s.ide
        .open_file_async(&s.ide.workspace().unwrap().root().join("src/main.rs"))
        .unwrap();
    s.ide.edit(lib, EditCommand::Type("x".into()));
    s.ide.save_async(lib).unwrap();
    let mut saved = false;
    let mut opened = false;
    while !(saved && opened) {
        for event in s.ide.wait_for_background(Duration::from_millis(20)) {
            saved |= event == IdeEvent::Saved(lib);
            opened |= matches!(event, IdeEvent::Navigate { .. });
        }
        assert!(
            started.elapsed() < Duration::from_millis(1200),
            "file work waited for the scan pool"
        );
    }
    assert!(s.poll_tool(1).is_none(), "the search is still queued");
    assert_eq!(s.ide.agent_scans_running(), 1);
    // Cancelling while pending: nothing is delivered later.
    s.cancel_tool(1);
    assert_eq!(s.ide.agent_scans_running(), 0);
    s.ide.wait_for_background(Duration::from_secs(5));
    s.ide.wait_for_background(Duration::from_millis(100));
    assert!(s.poll_tool(1).is_none());
}

#[test]
fn revoking_sharing_or_switching_folders_makes_a_pending_scan_stale() {
    let mut f = fixture(|_| {});
    let other = tempfile::tempdir().unwrap();
    f.ide.occupy_scans_for_test(Duration::from_millis(300));
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    assert!(matches!(
        start(&mut s, 1, LIST, json!({})),
        Ok(ToolStart::Pending)
    ));
    s.ide.set_workspace_sharing(false).unwrap();
    let err = finish(&mut s, 1).unwrap_err();
    assert_eq!(err.kind, ToolErrorKind::Stale, "{err:?}");
    s.ide.set_workspace_sharing(true).unwrap();

    assert!(matches!(
        start(&mut s, 2, LIST, json!({})),
        Ok(ToolStart::Pending)
    ));
    s.ide.open_workspace(other.path()).unwrap();
    let err = finish(&mut s, 2).unwrap_err();
    assert_eq!(err.kind, ToolErrorKind::Stale, "{err:?}");
    // Late worker results for those calls are discarded.
    s.ide.wait_for_background(Duration::from_secs(2));
    assert!(s.poll_tool(1).is_none() && s.poll_tool(2).is_none());
    assert_eq!(s.ide.agent_scans_running(), 0);
}

/// The index trusts only files that were not written just now.
fn age(folder: &std::path::Path) {
    let past = std::time::SystemTime::now() - Duration::from_secs(3600);
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let file = fs::OpenOptions::new().write(true).open(path).unwrap();
            file.set_modified(past).unwrap();
        }
    }
}

fn indexed(ide: &mut Ide) {
    ide.set_text_index(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ide.indexing_idle() {
        let status = ide.indexing_status();
        assert!(Instant::now() < deadline, "never indexed: {status:?}");
        ide.wait_for_background(Duration::from_millis(20));
        ide.poll(Instant::now());
    }
}

/// Pictures are left after their first bytes, with no allowance of their
/// own: these are far more than a search may read of text.
#[test]
fn files_that_are_no_text_leave_room_for_text() {
    let mut f = fixture(|root| {
        fs::create_dir_all(root.join("assets")).unwrap();
        for n in 0..500 {
            let head: &[u8] = if n % 2 == 0 {
                b"\x89PNG\0"
            } else {
                b"needle\0"
            };
            let file = fs::File::create(root.join(format!("assets/{n}.png"))).unwrap();
            (&file).write_all(head).unwrap();
            file.set_len(250 * 1024).unwrap();
        }
    });
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    let found = run(&mut s, 1, SEARCH, json!({"query": "needle"})).unwrap();
    assert_eq!(found.content.trim_end(), "src/lib.rs:1: pub fn needle() {}");
    assert!(!found.truncated, "{}", found.content);
}

/// Text in another encoding is not searched, and both ways of searching say
/// so; a character cut by the end of the first bytes is no other encoding.
#[test]
fn text_that_is_not_utf_8_is_named_with_and_without_the_index() {
    let mut f = fixture(|root| {
        fs::write(root.join("src/latin.txt"), b"caf\xe9 needle\n").unwrap();
        let mut late = vec![b'a'; 20_000];
        late.extend(b"\xe9 needle\n");
        fs::write(root.join("src/late.txt"), late).unwrap();
        let cut = format!("{}\u{e9} needle\n", "a\n".repeat(4095) + "a");
        assert!(!cut.is_char_boundary(8192));
        fs::write(root.join("src/cut.txt"), cut).unwrap();
        age(&root.join("src"));
    });
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    s.ide.set_text_index(false).unwrap();
    for id in 1..3 {
        let found = run(&mut s, id, SEARCH, json!({"query": "needle"})).unwrap();
        for part in [
            "src/cut.txt:4096:",
            "src/lib.rs:1:",
            "(files that are not UTF-8 text, not searched: 2)",
        ] {
            assert!(
                found.content.contains(part),
                "{id} {part}: {}",
                found.content
            );
        }
        indexed(s.ide);
    }
}

/// More files than one search opens: the index rules out what cannot match,
/// and the word in the last file is found. Without it the search says where
/// it stopped.
#[test]
fn files_the_index_rules_out_do_not_count() {
    let mut f = fixture(|root| {
        fs::create_dir(root.join("many")).unwrap();
        fs::create_dir(root.join("zz")).unwrap();
        for n in 0..5_100 {
            fs::write(root.join(format!("many/f{n:04}.txt")), "nothing\n").unwrap();
        }
        fs::write(root.join("zz/last.txt"), "the_last_word\n").unwrap();
        age(&root.join("many"));
        age(&root.join("zz"));
    });
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    s.ide.set_text_index(false).unwrap();
    let word = json!({"query": "the_last_word"});
    let all = run(&mut s, 1, SEARCH, word.clone()).unwrap();
    assert!(all.truncated, "{}", all.content);
    assert!(all.content.contains("before many/"), "{}", all.content);
    indexed(s.ide);
    let all = run(&mut s, 2, SEARCH, word.clone()).unwrap();
    assert_eq!(all.content.trim_end(), "zz/last.txt:1: the_last_word");
    assert!(!all.truncated);
    // Switched off again: nothing of the index is asked.
    s.ide.set_text_index(false).unwrap();
    assert!(run(&mut s, 3, SEARCH, word).unwrap().truncated);
}

/// The index answers nothing itself: what was edited and not saved, changed
/// on disk since, made to hold secrets or excluded is treated as without it.
#[test]
fn the_index_changes_no_answer() {
    let mut f = fixture(|root| {
        fs::write(root.join("src/changed.rs"), "// quiet\n").unwrap();
        fs::write(root.join("src/gone.rs"), "// needle\n").unwrap();
        fs::write(root.join(".env"), "needle=1\n").unwrap();
        fs::write(root.join("src/key.pem"), "needle\n").unwrap();
        fs::create_dir_all(root.join("node_modules/a")).unwrap();
        fs::write(root.join("node_modules/a/a.js"), "needle\n").unwrap();
        fs::write(root.join("src/typed.rs"), "// quiet\n").unwrap();
        age(&root.join("src"));
        age(root);
    });
    indexed(&mut f.ide);
    let typed = f.ide.open_file(&f.root.join("src/typed.rs")).unwrap();
    f.ide.edit(typed, EditCommand::Type("// needle\n".into()));
    fs::write(f.root.join("src/changed.rs"), "// needle too\n").unwrap();
    fs::remove_file(f.root.join("src/gone.rs")).unwrap();
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    let query = json!({"query": "needle"});
    let with = run(&mut s, 1, SEARCH, query.clone()).unwrap().content;
    s.ide.set_text_index(false).unwrap();
    let without = run(&mut s, 2, SEARCH, query).unwrap().content;
    assert_eq!(with, without);
    assert_eq!(
        with.trim_end().lines().collect::<Vec<_>>(),
        [
            "src/changed.rs:1: // needle too",
            "src/lib.rs:1: pub fn needle() {}",
            "src/typed.rs:1: // needle",
        ]
    );
}
