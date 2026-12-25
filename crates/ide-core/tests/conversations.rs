//! AW-005: the conversation store. Conversations are private history with
//! no authority; storage is bounded, chunked and append-only; damaged
//! files are isolated; the store exists only while the AI workbench is
//! active.

use std::fs;
use std::path::{Path, PathBuf};

use ide_core::ai_workbench::ActivationCause;
use ide_core::config::ConfigPaths;
use ide_core::conversation_store::{self, ConversationId, ExportFormat, TurnKind};
use ide_core::{Ide, IdeOptions};

const PROVIDER: &str = "[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\", \"big\"]\n\n[ai.routes]\nchat = \"local/small\"\n";

fn settings(config: &Path, ai: &str) {
    fs::create_dir_all(config).unwrap();
    fs::write(
        config.join("settings.toml"),
        format!("[ai]\n{ai}\n{PROVIDER}"),
    )
    .unwrap();
}

fn ide_at(config: &Path, root: Option<&Path>) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config)));
    if let Some(root) = root {
        ide.open_workspace(root).unwrap();
    }
    ide
}

fn active(config: &Path, root: Option<&Path>) -> Ide {
    let mut ide = ide_at(config, root);
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    ide
}

struct Env {
    _dir: tempfile::TempDir,
    config: PathBuf,
    root: PathBuf,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (config, root) = (base.join("config"), base.join("p"));
    fs::create_dir_all(&root).unwrap();
    settings(&config, "");
    Env {
        _dir: dir,
        config,
        root,
    }
}

fn store(e: &Env) -> PathBuf {
    e.config.join("conversations")
}

#[test]
fn nothing_exists_while_ai_is_off_or_unused() {
    let e = env();
    settings(&e.config, "enabled = false");
    let mut ide = ide_at(&e.config, Some(&e.root));
    assert!(ide.conversations_open().is_none());
    assert!(ide.conversation_start("hello").is_err());
    assert!(ide.conversation_list(false, true).is_empty());

    settings(&e.config, "");
    let mut ide = ide_at(&e.config, Some(&e.root));
    assert!(ide.conversations_open().is_none(), "not before first use");
    assert!(ide.conversation_start("hello").is_err());
    assert!(!store(&e).exists(), "no folder before first use");

    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    assert_eq!(ide.conversations_open(), Some(true), "persisted by default");
    let id = ide.conversation_start("hello").unwrap();
    ide.set_ai_enabled(false);
    assert!(ide.conversations_open().is_none(), "closed when AI is off");
    assert!(ide.conversation(&id).is_none());
    assert!(store(&e).join(id.as_str()).is_dir(), "files are kept");
}

#[test]
fn conversations_are_created_appended_paged_renamed_archived_and_deleted() {
    let e = env();
    let mut ide = active(&e.config, Some(&e.root));
    let id = ide
        .conversation_start("Why does the build fail?\nmore detail")
        .unwrap();
    let summary = ide.conversation(&id).unwrap();
    assert_eq!(summary.title, "Why does the build fail?");
    assert_eq!(summary.turns, 1);
    ide.conversation_append(&id, TurnKind::Answer, "Because of X.")
        .unwrap();
    ide.conversation_append(&id, TurnKind::RunSummary, "Ran 3 steps.")
        .unwrap();
    let page = ide.conversation_turns(&id, 1, 10).unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.turns.len(), 2);
    assert_eq!(page.turns[0].kind, TurnKind::Answer);

    // Survives a restart.
    drop(ide);
    let mut ide = active(&e.config, Some(&e.root));
    assert_eq!(ide.conversation_turns(&id, 0, 10).unwrap().turns.len(), 3);
    ide.conversation_rename(&id, "Build failure").unwrap();
    assert_eq!(ide.conversation(&id).unwrap().title, "Build failure");

    ide.conversation_archive(&id, true).unwrap();
    assert!(ide.conversation_list(false, false).is_empty());
    assert_eq!(ide.conversation_list(true, false).len(), 1);
    ide.conversation_archive(&id, false).unwrap();
    assert_eq!(ide.conversation_list(false, false).len(), 1);

    ide.conversation_delete(&id).unwrap();
    assert!(ide.conversation(&id).is_none());
    assert!(!store(&e).join(id.as_str()).exists());
    assert!(ide.conversation_turns(&id, 0, 1).is_err());
}

#[test]
fn turns_are_redacted_bounded_and_secrets_never_reach_disk_or_exports() {
    let e = env();
    let mut ide = active(&e.config, Some(&e.root));
    let secret = "sk-abcdefghijklmnopqrstuvwxyz012345";
    let id = ide
        .conversation_start(&format!("my key is {secret}"))
        .unwrap();
    ide.conversation_append(
        &id,
        TurnKind::Answer,
        &"z".repeat(conversation_store::MAX_TURN_BYTES + 100),
    )
    .unwrap();
    let page = ide.conversation_turns(&id, 0, 2).unwrap();
    assert!(!page.turns[0].text.contains(secret));
    assert!(page.turns[1].text.len() <= conversation_store::MAX_TURN_BYTES);
    ide.conversations_flush();
    assert!(walk(&store(&e)).len() >= 2, "a chunk and its record");
    for entry in walk(&store(&e)) {
        let bytes = fs::read(&entry).unwrap();
        assert!(
            !String::from_utf8_lossy(&bytes).contains(secret),
            "{} holds the secret",
            entry.display()
        );
    }
    ide.conversation_set_model(&id, Some("local/big")).unwrap();
    assert!(ide.conversation_set_model(&id, Some("other/x")).is_err());
    assert!(ide.conversation_set_model(&id, Some("nonsense")).is_err());

    let markdown = ide
        .conversation_export(&id, ExportFormat::Markdown)
        .unwrap();
    assert!(markdown.contains("## You") && markdown.contains("Model: local/big"));
    let json = ide.conversation_export(&id, ExportFormat::Json).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["turns"].as_array().unwrap().len(), 2);
    let redacted = ide
        .conversation_export(&id, ExportFormat::Redacted)
        .unwrap();
    assert!(!redacted.contains(secret));
    assert!(
        !redacted.contains("local/big"),
        "no model in a redacted export"
    );
    assert!(
        !redacted.contains(&e.root.display().to_string()),
        "no workspace in a redacted export"
    );
    // No authority is stored: nothing in the record names a grant or charter.
    for word in ["charter", "grant", "token"] {
        assert!(
            !json.to_lowercase().contains(&format!("\"{word}")),
            "{word}"
        );
    }
}

#[cfg(unix)]
#[test]
fn the_store_is_owner_only_on_unix() {
    use std::os::unix::fs::PermissionsExt;
    let e = env();
    let mut ide = active(&e.config, Some(&e.root));
    let id = ide.conversation_start("hello").unwrap();
    ide.conversations_flush();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&store(&e)), 0o700);
    assert_eq!(mode(&store(&e).join(id.as_str())), 0o700);
    for file in walk(&store(&e)) {
        assert_eq!(mode(&file), 0o600, "{}", file.display());
    }
}

/// The result of a search of the text, once it ended.
fn found(ide: &mut Ide, query: &str) -> ide_core::conversation_store::SearchResult {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let result = ide.conversation_search(query, true, false).unwrap();
        if !result.searching {
            return result;
        }
        assert!(std::time::Instant::now() < end, "{query} did not end");
        std::thread::sleep(std::time::Duration::from_millis(2));
        ide.poll(std::time::Instant::now());
    }
}

/// AW-013: the text is read by a thread. Titles are there at once, what was
/// found stays while a changed conversation is read again, and the session
/// is told when there is more.
#[test]
fn a_search_of_the_text_answers_at_once_and_tells_when_it_ended() {
    use ide_core::invalidations::Invalidation;
    let e = env();
    let mut ide = active(&e.config, Some(&e.root));
    let title = ide.conversation_start("Lexer notes").unwrap();
    let text = ide.conversation_start("Parser crash").unwrap();
    ide.conversation_append(&text, TurnKind::Answer, "the lexer overflows")
        .unwrap();
    let first = ide.conversation_search("lexer", true, false).unwrap();
    assert!(first.searching);
    assert_eq!(
        first.hits.iter().map(|h| &h.id).collect::<Vec<_>>(),
        [&title]
    );
    ide.take_invalidations();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        ide.poll(std::time::Instant::now());
        let told = ide.take_invalidations();
        if told.contains(&Invalidation::Conversations) {
            break;
        }
        assert!(std::time::Instant::now() < end, "never told");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let done = ide.conversation_search("lexer", true, false).unwrap();
    assert!(!done.searching && done.hits.len() == 2, "{done:?}");
    // A new message: read again, and nothing disappears meanwhile.
    ide.conversation_append(&title, TurnKind::Answer, "more")
        .unwrap();
    let again = ide.conversation_search("lexer", true, false).unwrap();
    assert!(again.searching && again.hits.len() == 2, "{again:?}");
    assert_eq!(found(&mut ide, "lexer").hits.len(), 2);
    ide.conversation_delete(&text).unwrap();
    assert_eq!(found(&mut ide, "lexer").hits.len(), 1);
}

#[test]
fn search_finds_titles_and_text_of_this_workspace() {
    let e = env();
    let mut ide = active(&e.config, Some(&e.root));
    let a = ide.conversation_start("Parser crash").unwrap();
    ide.conversation_append(&a, TurnKind::Answer, "the lexer overflows")
        .unwrap();
    let b = ide.conversation_start("Release notes").unwrap();
    let titles = ide.conversation_search("parser", false, false).unwrap();
    assert_eq!(titles.hits.iter().map(|h| &h.id).collect::<Vec<_>>(), [&a]);
    assert!(
        ide.conversation_search("lexer", false, false)
            .unwrap()
            .hits
            .is_empty(),
        "text only when asked"
    );
    let text = found(&mut ide, "LEXER");
    assert_eq!(text.hits.len(), 1);
    assert!(!text.partial);
    assert_eq!(found(&mut ide, "notes").hits[0].id, b);
}

#[test]
fn a_conversation_of_another_workspace_is_history_only() {
    let e = env();
    let other = e.root.parent().unwrap().join("q");
    fs::create_dir_all(&other).unwrap();
    let mut ide = active(&e.config, Some(&e.root));
    let id = ide.conversation_start("in p").unwrap();
    ide.conversation_note_run_start(&id).unwrap();
    let association = ide.conversation(&id).unwrap().association.unwrap();
    assert_eq!(association.roots, std::slice::from_ref(&e.root));
    drop(ide);

    let mut ide = active(&e.config, Some(&other));
    assert!(
        ide.conversation_list(false, false).is_empty(),
        "filtered to q"
    );
    let all = ide.conversation_list(false, true);
    assert_eq!(all.len(), 1, "visible with all workspaces");
    assert_eq!(ide.conversation_turns(&id, 0, 5).unwrap().turns.len(), 1);
    // Its association names p; nothing of p becomes reachable in q.
    assert!(ide.roots().iter().all(|r| r.root() != e.root));
    assert!(ide.agent_sessions().is_empty());
}

#[test]
fn the_legacy_history_moves_in_once() {
    let e = env();
    settings(&e.config, "keep_history = true");
    let mut history = ide_ai::conversation::Conversation::new(50, 256 * 1024);
    history.push("old question", "old answer");
    ide_core::config::save_ai_history(&ConfigPaths::at(&e.config), &history).unwrap();
    let ide = active(&e.config, None);
    let list = ide.conversation_list(false, true);
    assert_eq!(list.len(), 1);
    assert!(list[0].title.starts_with("Earlier chat: old question"));
    assert_eq!(list[0].turns, 2);
    drop(ide);
    let ide = active(&e.config, None);
    assert_eq!(ide.conversation_list(false, true).len(), 1, "idempotent");
    assert!(
        e.config.join("ai-history.json").exists(),
        "the old file is kept"
    );
}

#[test]
fn archived_conversations_go_after_ninety_days_and_others_stay() {
    let e = env();
    let mut ide = active(&e.config, None);
    let old = ide.conversation_start("archived").unwrap();
    let kept = ide.conversation_start("open").unwrap();
    ide.conversation_archive(&old, true).unwrap();
    let last = ide.conversation(&old).unwrap().last_activity;
    assert_eq!(
        ide.conversation_retention_at(last + conversation_store::ARCHIVE_RETENTION_SECS - 1),
        0
    );
    assert_eq!(
        ide.conversation_retention_at(last + conversation_store::ARCHIVE_RETENTION_SECS + 1),
        1
    );
    assert!(ide.conversation(&old).is_none());
    assert!(!store(&e).join(old.as_str()).exists());
    assert!(ide.conversation(&kept).is_some(), "not archived: kept");
}

#[test]
fn damaged_files_affect_only_their_conversation() {
    let e = env();
    let mut ide = active(&e.config, None);
    let good = ide.conversation_start("good").unwrap();
    let broken_meta = ide.conversation_start("broken meta").unwrap();
    let broken_chunk = ide.conversation_start("broken chunk").unwrap();
    let oversized = ide.conversation_start("oversized").unwrap();
    drop(ide);
    let dir = store(&e);
    fs::write(
        dir.join(broken_meta.as_str()).join("meta.json"),
        "{ not json",
    )
    .unwrap();
    fs::write(
        dir.join(broken_chunk.as_str()).join("0.jsonl"),
        "{\"kind\":",
    )
    .unwrap();
    fs::write(
        dir.join(oversized.as_str()).join("meta.json"),
        vec![b' '; 512 * 1024],
    )
    .unwrap();
    // Planted entries: a file and a badly named folder are ignored.
    fs::write(dir.join("abc"), "x").unwrap();
    fs::create_dir_all(dir.join("../escape")).unwrap();
    fs::create_dir_all(dir.join("Not-An-Id")).unwrap();

    let mut ide = active(&e.config, None);
    let ids: Vec<ConversationId> = ide
        .conversation_list(false, true)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(ids.contains(&good) && ids.contains(&broken_chunk));
    assert!(!ids.contains(&broken_meta) && !ids.contains(&oversized));
    assert_eq!(ide.conversation_problems().len(), 2);
    assert_eq!(ide.conversation_turns(&good, 0, 5).unwrap().turns.len(), 1);
    let err = ide.conversation_turns(&broken_chunk, 0, 5).unwrap_err();
    assert!(err.contains("damaged"), "{err}");
    // Deleting the damaged one still works.
    ide.conversation_delete(&broken_chunk).unwrap();
}

/// AW-013: messages are written away from the session's thread. One that
/// cannot be saved stays in the window, the person is told once, and it is
/// saved with the next message once that is possible.
#[test]
fn a_message_that_cannot_be_saved_is_kept_reported_and_saved_later() {
    let e = env();
    let mut ide = active(&e.config, None);
    let id = ide.conversation_start("first").unwrap();
    ide.conversations_flush();
    // Its folder is replaced by a file: nothing can be written there.
    let folder = store(&e).join(id.as_str());
    let aside = e.config.join("aside");
    fs::rename(&folder, &aside).unwrap();
    fs::write(&folder, "in the way").unwrap();
    let mut warnings = 0;
    for text in ["second", "third"] {
        ide.conversation_append(&id, TurnKind::Answer, text)
            .unwrap();
        ide.conversations_flush();
        for event in ide.poll(std::time::Instant::now()) {
            if let ide_core::IdeEvent::Notice(notice) = event {
                assert!(notice.text().contains("is not saved"), "{notice:?}");
                warnings += 1;
            }
        }
    }
    assert_eq!(warnings, 1, "said once");
    assert_eq!(ide.conversations_unsaved().len(), 1);
    assert_eq!(ide.conversation_turns(&id, 0, 5).unwrap().total, 3);
    assert_eq!(fs::read_to_string(&folder).unwrap(), "in the way");

    fs::remove_file(&folder).unwrap();
    fs::rename(&aside, &folder).unwrap();
    ide.conversation_append(&id, TurnKind::Prompt, "fourth")
        .unwrap();
    ide.conversations_flush();
    assert!(ide.conversations_unsaved().is_empty());
    drop(ide);
    let mut ide = active(&e.config, None);
    let texts: Vec<String> = ide
        .conversation_turns(&id, 0, 5)
        .unwrap()
        .turns
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert_eq!(texts, ["first", "second", "third", "fourth"]);
}

/// Turning AI off, or closing Sorite, right after a message keeps it, and
/// what was deleted does not come back.
#[test]
fn closing_right_after_a_message_keeps_it() {
    let e = env();
    let mut ide = active(&e.config, None);
    let id = ide.conversation_start("first").unwrap();
    let gone = ide.conversation_start("not this one").unwrap();
    for i in 0..300 {
        ide.conversation_append(&id, TurnKind::Answer, &format!("answer {i}"))
            .unwrap();
        ide.conversation_append(&gone, TurnKind::Answer, "more")
            .unwrap();
    }
    ide.conversation_delete(&gone).unwrap();
    ide.set_ai_enabled(false);
    ide.set_ai_enabled(true);
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    let page = ide.conversation_turns(&id, 200, 200).unwrap();
    assert_eq!(page.total, 301);
    assert_eq!(page.turns.last().unwrap().text, "answer 299");
    ide.conversation_append(&id, TurnKind::Answer, "last")
        .unwrap();
    drop(ide);
    let ide = active(&e.config, None);
    assert_eq!(ide.conversation(&id).unwrap().turns, 302);
    assert!(ide.conversation(&gone).is_none());
    assert!(!store(&e).join(gone.as_str()).exists());
}

#[test]
fn keep_history_off_keeps_conversations_in_memory_only() {
    let e = env();
    settings(&e.config, "keep_history = false");
    let mut ide = active(&e.config, None);
    assert_eq!(ide.conversations_open(), Some(false));
    let id = ide.conversation_start("private").unwrap();
    assert_eq!(ide.conversation_turns(&id, 0, 5).unwrap().total, 1);
    assert!(!store(&e).exists(), "nothing written");
    drop(ide);
    let ide = active(&e.config, None);
    assert!(ide.conversation_list(false, true).is_empty());
}

#[test]
fn a_ten_thousand_turn_conversation_opens_with_bounded_memory() {
    let e = env();
    let mut ide = active(&e.config, None);
    let long = ide.conversation_start("long").unwrap();
    let short = ide.conversation_start("short").unwrap();
    let text = "t".repeat(400);
    for _ in 1..10_000 {
        ide.conversation_append(&long, TurnKind::Answer, &text)
            .unwrap();
    }
    for _ in 1..300 {
        ide.conversation_append(&short, TurnKind::Answer, &text)
            .unwrap();
    }
    drop(ide);

    let measure = |id: &ConversationId| {
        let mut ide = active(&e.config, None);
        let started = std::time::Instant::now();
        let total = ide.conversation(id).unwrap().turns;
        let page = ide
            .conversation_turns(id, total.saturating_sub(50), 50)
            .unwrap();
        let took = started.elapsed();
        assert_eq!(page.turns.len(), 50);
        (ide.conversation_memory().0, took, total)
    };
    let (long_cache, long_took, long_turns) = measure(&long);
    let (short_cache, short_took, _) = measure(&short);
    eprintln!(
        "open + last page: {long_turns} turns {long_took:?} ({long_cache} cached bytes); \
         300 turns {short_took:?} ({short_cache} cached bytes)"
    );
    assert_eq!(long_turns, 10_000);
    assert!(long_cache <= conversation_store::CACHE_BYTES_PER_CONVERSATION);
    assert!(
        long_cache <= short_cache * 2,
        "the visible window, not the length, decides memory"
    );
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}
