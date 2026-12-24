//! P4-034: AI workflows grounded in deterministic evidence.
//!
//! - Citation checks: files resolve (and their lines), names are found in
//!   the shared context or declared in the folders; fabricated, excluded,
//!   out-of-range and changed citations are flagged.
//! - A whole workflow run against a loopback provider: Review Changes
//!   with Evidence shares the changes and problems (the affected tests are
//!   listed as missing), the evidence list names each with its class, the
//!   answer's fabricated citations are flagged, and nothing is committed.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use ide_core::ai::host::AiHost;
use ide_core::ai_citations::{CitationKind, Verdict, context_words};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Tess Author",
            "-c",
            "user.email=tess@example.invalid",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

fn until(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
}

/// A loopback OpenAI-compatible provider answering `answer`, once per
/// request; the request bodies are kept.
fn serve(answer: &str) -> (String, std::sync::mpsc::Receiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let chunk = serde_json::json!({"choices": [{"index": 0, "delta": {"content": answer}}]});
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut data = Vec::new();
            let mut buf = [0u8; 8192];
            let body = loop {
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length {
                        break data[end + 4..end + 4 + length].to_vec();
                    }
                }
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break Vec::new(),
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            };
            let _ = tx.send(body);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                 data: {chunk}\n\n\
                 data: {{\"choices\":[{{\"index\":0,\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
                 data: [DONE]\n\n"
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    (url, rx)
}

const CART: &str = "\
pub struct Cart {
    items: Vec<u32>,
}

impl Cart {
    pub fn total(&self) -> u32 {
        self.items.iter().sum()
    }

    pub fn apply_discount(&mut self, percent: u32) {
        self.items.iter_mut().for_each(|i| *i -= *i * percent / 100);
    }
}
";

struct Fixture {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    ide: Ide,
}

fn fixture(settings: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    fs::create_dir_all(root.join("src/private")).unwrap();
    fs::write(root.join("src/cart.rs"), CART).unwrap();
    fs::write(root.join("src/private/keys.rs"), "pub fn secret() {}\n").unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    until(&mut ide, "indexing", |i| {
        i.indexing_status().is_some() && i.indexing_idle()
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

/// Check `answer` and wait for the worker and the name lookup.
fn checked(
    ide: &mut Ide,
    answer: &str,
    context: &std::collections::BTreeSet<String>,
    shared: &[(std::path::PathBuf, u64)],
) -> ide_core::ai_citations::CitationCheck {
    let mut check = ide.check_citations(answer, context, shared);
    until(ide, "the citation check", |i| {
        i.poll_citations(&mut check);
        !check.pending()
    });
    check
}

const SETTINGS: &str =
    "[ai]\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\nexclude = [\"src/private/**\"]\n";

#[test]
fn citations_resolve_or_are_flagged_against_the_folders() {
    let mut f = fixture(SETTINGS);
    let answer = "`total` (src/cart.rs:6) sums the items; `apply_discount` at src/cart.rs:10 \
                  mutates them. See also src/cart.rs:999, src/ghost.rs, src/private/keys.rs, \
                  `invented_helper` and `None`, e.g. here.";
    let context = context_words("pub fn total(&self) -> u32 { self.items.iter().sum() }");
    // A closed file is read on a worker, never while checking.
    let quick = f.ide.check_citations("src/cart.rs:6", &context, &[]);
    assert_eq!(quick.citations[0].verdict, Verdict::Checking);
    assert!(quick.pending());
    let check = checked(&mut f.ide, answer, &context, &[]);
    let found: Vec<(&str, CitationKind, &Verdict)> = check
        .citations
        .iter()
        .map(|c| (c.text.as_str(), c.kind, &c.verdict))
        .collect();
    let verdict = |text: &str| {
        found
            .iter()
            .find(|(t, _, _)| *t == text)
            .map(|(_, _, v)| (*v).clone())
            .unwrap_or_else(|| panic!("{text} not checked: {found:?}"))
    };
    assert_eq!(
        verdict("src/cart.rs:6"),
        Verdict::Verified("src/cart.rs, 13 lines".into())
    );
    assert!(
        matches!(verdict("src/cart.rs:999"), Verdict::Flagged(why) if why.contains("outside the file (13 lines)"))
    );
    assert!(
        matches!(verdict("src/ghost.rs"), Verdict::Flagged(why) if why.contains("no such file"))
    );
    assert!(
        matches!(verdict("src/private/keys.rs"), Verdict::Flagged(why) if why.contains("does not share"))
    );
    assert_eq!(verdict("total"), Verdict::InContext);
    assert_eq!(
        verdict("apply_discount"),
        Verdict::Verified("declared at src/cart.rs:10".into())
    );
    assert!(
        matches!(verdict("invented_helper"), Verdict::Flagged(why) if why.contains("not declared"))
    );
    assert!(
        !found
            .iter()
            .any(|(t, _, _)| *t == "None" || t.starts_with("e.g")),
        "literals and abbreviations are not citations: {found:?}"
    );
    assert_eq!(check.flagged(), 4);

    // A file edited after it was shared: its citation is not current.
    let doc = f.ide.open_file(&f.root.join("src/cart.rs")).unwrap();
    let revision = f.ide.document(doc).unwrap().revision().0;
    let shared = vec![(f.root.join("src/cart.rs"), revision)];
    let check = checked(&mut f.ide, "see src/cart.rs:6", &context, &shared);
    assert!(matches!(check.citations[0].verdict, Verdict::Verified(_)));
    f.ide
        .edit(doc, ide_core::text::EditCommand::Insert("// x\n".into()));
    let check = checked(&mut f.ide, "see src/cart.rs:6", &context, &shared);
    assert!(
        matches!(&check.citations[0].verdict, Verdict::Flagged(why) if why.contains("changed since it was shared")),
        "{:?}",
        check.citations
    );

    // A file cited without a line is only checked for existence; a path
    // leaving its folder is not a citation and is never read; closed files
    // are read for their lines within one budget per answer.
    fs::write(f.root.join("src/other.rs"), "fn other() {}\n").unwrap();
    let check = checked(
        &mut f.ide,
        "see src/private/../../outside.rs and src/other.rs",
        &context,
        &[],
    );
    assert_eq!(
        check
            .citations
            .iter()
            .map(|c| (c.text.as_str(), c.verdict.clone()))
            .collect::<Vec<_>>(),
        vec![(
            "src/other.rs",
            Verdict::Verified("src/other.rs exists".into())
        )]
    );
    let big = "x\n".repeat(100 * 1024);
    let mut cited = String::new();
    for i in 0..8 {
        fs::write(f.root.join(format!("src/big{i}.txt")), &big).unwrap();
        cited.push_str(&format!("src/big{i}.txt:2 "));
    }
    let check = checked(&mut f.ide, &cited, &context, &[]);
    let read = check
        .citations
        .iter()
        .filter(|c| matches!(c.verdict, Verdict::Verified(_)))
        .count();
    let limited = check
        .citations
        .iter()
        .filter(|c| matches!(&c.verdict, Verdict::Flagged(why) if why.contains("not checked")))
        .count();
    assert_eq!((read, limited), (5, 3), "{:?}", check.citations);
    fs::write(f.root.join("src/huge.txt"), "x\n".repeat(200 * 1024)).unwrap();
    let check = checked(&mut f.ide, "src/huge.txt:3", &context, &[]);
    assert!(
        matches!(&check.citations[0].verdict, Verdict::Flagged(why) if why.contains("over 256 KiB")),
        "{:?}",
        check.citations
    );

    // Bounded.
    let many: String = (0..100)
        .map(|i| format!("`name_{i}` src/f{i}.rs "))
        .collect();
    let check = checked(&mut f.ide, &many, &context, &[]);
    assert!(check.citations.len() <= 64, "{}", check.citations.len());
}

#[test]
fn review_with_evidence_lists_its_evidence_and_flags_fabricated_citations() {
    let answer = "Evidence\n- No problems are reported in src/cart.rs (observed).\n\
                  - No affected-tests answer was shared.\n\nCommentary\n\
                  - Hypothesis: `apply_discount` can underflow when percent > 100.\n\
                  - Hypothesis: `checkout_total` in src/checkout.rs:4 should round.\n";
    let (url, bodies) = serve(answer);
    let mut f = fixture(&format!(
        "[ai]\nenabled = true\nbase_url = \"{url}\"\nmodel = \"m\"\nexclude = [\"src/private/**\"]\n"
    ));
    git(&f.root, &["init", "-q"]);
    git(&f.root, &["add", "."]);
    git(&f.root, &["commit", "-q", "-m", "First"]);
    fs::write(
        f.root.join("src/cart.rs"),
        CART.replace("percent / 100", "percent / 100 + 0"),
    )
    .unwrap();
    f.ide.vcs_activate();
    let doc = f.ide.open_file(&f.root.join("src/cart.rs")).unwrap();
    let _ = f.ide.vcs_document_changes(doc);
    until(&mut f.ide, "the changes", |ide| {
        ide.ai_context(&ide_core::ai::host::ContextRequest::VcsChanges)
            .is_ok_and(|i| i.text.contains("+ 0"))
    });
    f.ide
        .execute_command("ai.reviewWithEvidence", Some(doc))
        .unwrap();
    let preview = f.ide.ai().preview().expect("a preview to approve");
    let id = preview.id;
    let listed: Vec<String> = preview
        .prepared
        .bundle
        .pieces
        .iter()
        .map(|p| p.provenance.describe())
        .collect();
    assert!(
        listed
            .iter()
            .any(|l| l.starts_with("vcs-changes") && l.ends_with("(observed)")),
        "{listed:?}"
    );
    assert!(
        preview
            .prepared
            .bundle
            .omitted
            .iter()
            .any(|o| o.what == "the affected tests" && o.reason.contains("Find Affected Tests")),
        "a missing evidence source is listed, not invented: {:?}",
        preview.prepared.bundle.omitted
    );
    assert!(preview.prepared.body.contains("Hypothesis:"));
    assert!(bodies.try_recv().is_err(), "nothing sent before approval");

    f.ide.with_ai(|ai, ide| ai.send(ide, id)).unwrap();
    until(&mut f.ide, "the answer", |ide| {
        ide.ai().chat.status == "Done"
    });
    let body = bodies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(String::from_utf8_lossy(&body).contains("class=\\\"observed\\\""));
    until(&mut f.ide, "the citation check", |ide| {
        ide.with_ai(|ai, ide| ai.poll_citations(ide));
        ide.ai()
            .chat
            .citations
            .as_ref()
            .is_some_and(|c| !c.pending())
    });
    let chat = &f.ide.ai().chat;
    assert_eq!(
        chat.evidence, listed,
        "the evidence list is what was shared"
    );
    let check = chat.citations.as_ref().unwrap();
    let flagged: Vec<&str> = check
        .citations
        .iter()
        .filter(|c| matches!(c.verdict, Verdict::Flagged(_)))
        .map(|c| c.text.as_str())
        .collect();
    assert_eq!(flagged, vec!["src/checkout.rs:4", "checkout_total"]);
    assert!(
        check
            .citations
            .iter()
            .any(|c| c.text == "apply_discount" && !matches!(c.verdict, Verdict::Flagged(_))),
        "{:?}",
        check.citations
    );
    // Nothing committed or changed by the workflow.
    let status = Command::new("git")
        .current_dir(&f.root)
        .args(["status", "--porcelain"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&status.stdout), " M src/cart.rs\n");
}

/// An edit or a re-indexed file while a cited name is looked up makes that
/// lookup out of date. The name is looked up again; it is not flagged as
/// if it might be invented (macOS, run 51609785938).
#[test]
fn a_cited_name_is_looked_up_again_when_the_folder_moves_during_the_check() {
    let mut f = fixture(SETTINGS);
    let doc = f.ide.open_file(&f.root.join("src/cart.rs")).unwrap();
    let mut check = f.ide.check_citations(
        "`apply_discount` and `invented_helper`",
        &context_words(""),
        &[],
    );
    f.ide.edit(
        doc,
        ide_core::text::EditCommand::Insert("// moved\n".into()),
    );
    until(&mut f.ide, "the citation check", |i| {
        i.poll_citations(&mut check);
        !check.pending()
    });
    assert_eq!(
        check.citations[0].verdict,
        Verdict::Verified("declared at src/cart.rs:11".into())
    );
    assert!(
        matches!(&check.citations[1].verdict, Verdict::Flagged(why) if why.contains("not declared")),
        "{:?}",
        check.citations[1]
    );

    // Bounded: a folder that keeps moving ends the check, and says why.
    let mut check = f
        .ide
        .check_citations("`apply_discount`", &context_words(""), &[]);
    until(&mut f.ide, "the check to give up", |i| {
        i.edit(doc, ide_core::text::EditCommand::Insert("\n".into()));
        i.poll_citations(&mut check);
        !check.pending()
    });
    assert!(
        matches!(&check.citations[0].verdict, Verdict::Flagged(why) if why.contains("changed during the check")),
        "{:?}",
        check.citations[0]
    );
}
