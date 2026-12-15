//! Phase 3 036: links in AI answers are decided by the core. Files only
//! inside an open root (any root, by label, when several are open) and
//! only where sharing would be allowed; symbols only from the current
//! outline at its revision. Nothing else becomes a link.

use std::fs;
use std::time::{Duration, Instant};

use ide_core::ai_links::{AnswerLink, MAX_LINKS};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

fn settle(ide: &mut Ide) {
    for _ in 0..50 {
        assert!(ide.wait_for_syntax(Duration::from_secs(10)));
        let _ = ide.poll(Instant::now());
        if !ide.has_pending_syntax() {
            break;
        }
    }
}

#[test]
fn only_shareable_files_and_outline_symbols_become_links() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("app");
    let web = base.join("web");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    fs::create_dir_all(web.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join(".env"), "TOKEN=x\n").unwrap();
    fs::write(root.join("target/out.rs"), "x\n").unwrap();
    fs::write(
        root.join("README.md"),
        "# Project\n\nText.\n\n## Install\n\nSteps.\n",
    )
    .unwrap();
    fs::write(web.join("src/client.ts"), "export {}\n").unwrap();
    fs::write(base.join("outside.rs"), "x\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();

    let answer = "See src/main.rs:1 and src/main.rs, not .env, target/out.rs, \
                  ../outside.rs, /etc/hosts, https://example.com/a.rs or src/missing.rs.";
    let links = ide.ai_answer_links(answer);
    assert_eq!(
        links,
        [
            AnswerLink::File {
                text: "src/main.rs:1".into(),
                path: root.join("src/main.rs"),
                line: Some(1)
            },
            AnswerLink::File {
                text: "src/main.rs".into(),
                path: root.join("src/main.rs"),
                line: None
            },
        ]
    );

    // Symbols: from the current outline only.
    let readme = ide.open_file(&root.join("README.md")).unwrap();
    ide.request_outline(readme).unwrap();
    settle(&mut ide);
    assert!(ide.outline(readme).is_some());
    let links = ide.ai_answer_links("Read `Install` and `Project`, not `Missing` or `two words`.");
    assert_eq!(
        links,
        [
            AnswerLink::Symbol {
                text: "Install".into(),
                path: root.join("README.md"),
                line: 5
            },
            AnswerLink::Symbol {
                text: "Project".into(),
                path: root.join("README.md"),
                line: 1
            },
        ]
    );
    // Sharing off: nothing in that folder becomes a link.
    ide.set_workspace_sharing(false).unwrap();
    assert!(ide.ai_answer_links("src/main.rs `Install`").is_empty());
    ide.set_workspace_sharing(true).unwrap();

    // Several roots: a file in another root by its label.
    let before = ide.roots_generation();
    ide.add_roots(vec![web.clone()]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while ide.roots_generation() == before {
        assert!(Instant::now() < deadline);
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
    let links = ide.ai_answer_links("Change web/src/client.ts:1 too.");
    assert_eq!(
        links,
        [AnswerLink::File {
            text: "web/src/client.ts:1".into(),
            path: web.join("src/client.ts"),
            line: Some(1)
        }]
    );

    // Bounded.
    let many: String = (1..100).map(|i| format!("src/main.rs:{i} ")).collect();
    assert_eq!(ide.ai_answer_links(&many).len(), MAX_LINKS);
}
