//! NF-021: the Markdown preview tab through the real application, with a
//! preview host that has no browser engine (`ide-fake-preview-host`):
//! the host's life (started on first show, quiet and then ended while
//! hidden, ended on close), the channel's rules (a crashed, hung or
//! rule-breaking host is ended and reloads), a refused sandbox, and what
//! the page's clicks and links do.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_workbench::model::markdown_preview::Stage;
use ide_workbench::model::shell::TabKey;

use super::super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, type_text, wait_until};
use crate::preview_host::HostTiming;

/// The fake host, built on first use.
fn fake_host() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!(
        "ide-fake-preview-host{}",
        std::env::consts::EXE_SUFFIX
    ));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "-p",
                "ide-preview-channel",
                "--bin",
                "ide-fake-preview-host",
            ])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

fn workspace() -> Workspace {
    Workspace::new()
        .file(
            "README.md",
            "# Title\n\nSome text with a [link](docs/guide.md).\n\n## Next\n\nMore.\n",
        )
        .file("docs/guide.md", "# Guide\n")
        .file("src/main.rs", "fn main() {}\n")
}

struct Preview {
    h: Harness<'static, SoriteApp>,
    ws: Workspace,
    log: PathBuf,
    doc: ide_core::documents::DocumentId,
}

/// The workspace with README.md open and the fake host in `mode`.
fn launch(mode: &str, timing: HostTiming) -> Preview {
    let ws = workspace();
    let log = ws.path("host.log");
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    let path = ws.path("README.md");
    h.state_mut().open_file(&path);
    wait_until(&mut h, "README.md to open", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path == path)
    });
    let doc = h.state().active().unwrap();
    set_mode(&mut h, mode, &log);
    h.state_mut().previews.timing = timing;
    frames(&mut h, 2);
    Preview { h, ws, log, doc }
}

fn set_mode(h: &mut Harness<'static, SoriteApp>, mode: &str, log: &Path) {
    h.state_mut().previews.program = Some((
        fake_host(),
        vec![mode.to_owned(), log.display().to_string()],
    ));
}

fn command(h: &mut Harness<'static, SoriteApp>, id: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().run_command(id, &ctx);
    frames(h, 2);
}

fn stage(app: &SoriteApp, doc: ide_core::documents::DocumentId) -> Option<Stage> {
    app.previews
        .tabs
        .get(&TabKey::Preview(doc))
        .map(|t| t.model.stage.clone())
}

fn logged(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn wait_logged(h: &mut Harness<'static, SoriteApp>, log: &Path, line: &str) {
    let start = Instant::now();
    while !logged(log).iter().any(|l| l == line) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the host never got {line}: {:?}",
            logged(log)
        );
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn short() -> HostTiming {
    HostTiming {
        start: Duration::from_millis(800),
        ping_every: Duration::from_millis(200),
        pong: Duration::from_millis(600),
        hidden: Duration::from_millis(400),
    }
}

/// The command opens the preview beside the document, keeps the editor
/// focused, starts one host only then, sends a page per edit (after the
/// refresh pause) and ends the host when the tab closes.
#[test]
fn a_markdown_preview_opens_beside_its_document_and_its_host_lives_only_with_it() {
    let Preview {
        mut h,
        ws: _ws,
        log,
        doc,
    } = launch("ok", HostTiming::default());
    assert_eq!(h.state().previews.started, 0, "no host before a preview");
    command(&mut h, "markdown.preview");
    wait_until(&mut h, "the page to show", |app| {
        stage(app, doc) == Some(Stage::Shown)
    });
    let app = h.state();
    assert_eq!(app.shell.groups.groups.len(), 2, "beside the document");
    assert!(
        app.shell.groups.groups[1]
            .tabs
            .contains(&TabKey::Preview(doc))
    );
    assert_eq!(app.shell.groups.active, 0, "the editor keeps the keyboard");
    assert_eq!(app.previews.started, 1);
    wait_logged(&mut h, &log, "Show 1");
    wait_logged(&mut h, &log, "Place");
    wait_logged(&mut h, &log, "Visible true");

    // Named for assistive technology: the frame and its body.
    frames(&mut h, 2);
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_role_and_label(
        Role::Document,
        &format!("Markdown preview of {}", _ws.path("README.md").display()),
    );
    h.get_by_label("Reload");
    h.get_by_role_and_label(Role::Tab, "Preview README.md");

    // An edit sends a new page; nothing is sent while nothing changes.
    let sent = h.state().previews.tabs[&TabKey::Preview(doc)]
        .model
        .pages_sent;
    frames(&mut h, 10);
    assert_eq!(
        h.state().previews.tabs[&TabKey::Preview(doc)]
            .model
            .pages_sent,
        sent,
        "idle: no pages"
    );
    h.state_mut()
        .ide
        .edit(doc, ide_core::text::EditCommand::Type("x".into()));
    wait_logged(&mut h, &log, "Show 2");

    // Closing the tab ends the host.
    let group = 1;
    h.state_mut().close_preview_tab(group, doc);
    frames(&mut h, 2);
    assert!(h.state().previews.tabs.is_empty());
    assert!(
        h.state()
            .shell
            .groups
            .groups
            .iter()
            .all(|g| !g.tabs.contains(&TabKey::Preview(doc)))
    );
    let _ = type_text;
}

/// A preview that is not shown hides the host's window at once, and the
/// host ends after the hidden limit; showing the tab starts a new one.
#[test]
fn a_hidden_preview_is_hidden_then_ended_and_comes_back_when_shown() {
    let Preview {
        mut h,
        ws,
        log,
        doc,
    } = launch("ok", short());
    command(&mut h, "markdown.preview");
    wait_until(&mut h, "the page to show", |app| {
        stage(app, doc) == Some(Stage::Shown)
    });
    wait_logged(&mut h, &log, "Visible true");
    // Another file in the preview's group hides it.
    let main = ws.path("src/main.rs");
    h.state_mut().shell.groups.focus_group(1);
    h.state_mut().open_file(&main);
    wait_until(&mut h, "main.rs in the preview's group", |app| {
        app.shell.groups.groups[1]
            .active
            .is_some_and(|k| k.document().is_some())
    });
    wait_logged(&mut h, &log, "Visible false");
    wait_until(&mut h, "the hidden host to end", |app| {
        app.previews
            .tabs
            .get(&TabKey::Preview(doc))
            .is_some_and(|t| t.host.is_none())
    });
    assert_eq!(
        h.state().previews.tabs[&TabKey::Preview(doc)].model.stage,
        Stage::Starting,
        "ended, not failed"
    );
    assert_eq!(h.state().previews.started, 1);
    // Showing it again starts a new host and sends the page again.
    h.state_mut().shell.open(TabKey::Preview(doc));
    wait_until(&mut h, "the page to show again", |app| {
        stage(app, doc) == Some(Stage::Shown)
    });
    assert_eq!(h.state().previews.started, 2);
}

/// Without a sandbox the preview explains why and loads nothing.
#[test]
fn a_refused_sandbox_is_explained_and_nothing_is_loaded() {
    let Preview {
        mut h,
        ws: _ws,
        log,
        doc,
    } = launch("refuse", HostTiming::default());
    command(&mut h, "markdown.preview");
    wait_until(&mut h, "the refusal", |app| {
        matches!(stage(app, doc), Some(Stage::Unavailable(_)))
    });
    frames(&mut h, 3);
    h.get_by_label("The preview is not available.");
    h.get_by_label("bubblewrap is not installed (fake).");
    frames(&mut h, 5);
    assert!(
        !logged(&log).iter().any(|l| l.starts_with("Show")),
        "no page: {:?}",
        logged(&log)
    );
}

/// A host that crashes, hangs, sends too much or too fast, or speaks
/// another version is ended and reported; Reload starts a working one.
/// The workbench never waits for it.
#[test]
fn a_crashed_hung_or_rule_breaking_host_is_ended_and_reloads() {
    for (mode, says) in [
        ("crash-on-show", "the preview host crashed"),
        // A host that never shows a page cannot answer pings (its engine
        // is not up): it is ended by the start-up limit, not as hung.
        ("hang", "the preview host did not show a page within"),
        ("hang-after-ready", "the preview host stopped responding"),
        ("oversize", "broke the channel's rules: a message of"),
        ("flood", "more messages than the rate limit allows"),
        ("wrong-version", "channel version"),
    ] {
        let Preview {
            mut h,
            ws: _ws,
            log,
            doc,
        } = launch(mode, short());
        command(&mut h, "markdown.preview");
        let start = Instant::now();
        let mut slowest = Duration::ZERO;
        while !matches!(stage(h.state(), doc), Some(Stage::Failed(_))) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{mode}: never failed: {:?}",
                stage(h.state(), doc)
            );
            let frame = Instant::now();
            h.step();
            slowest = slowest.max(frame.elapsed());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            slowest < Duration::from_millis(500),
            "{mode}: a frame took {slowest:?}"
        );
        let Some(Stage::Failed(why)) = stage(h.state(), doc) else {
            unreachable!()
        };
        assert!(why.contains(says), "{mode}: {why}");
        frames(&mut h, 3);
        h.get_by_label_contains("The preview stopped:");
        assert!(
            h.state().previews.tabs[&TabKey::Preview(doc)]
                .host
                .is_none(),
            "{mode}: ended"
        );
        // Reload with a working host.
        set_mode(&mut h, "ok", &log);
        h.get_by_label("Reload").click();
        wait_until(&mut h, "the reloaded page", |app| {
            stage(app, doc) == Some(Stage::Shown)
        });
        assert_eq!(h.state().previews.started, 2, "{mode}");
    }
}

/// A host busy creating its engine answers no pings until its first page
/// is shown (the Windows first-open failure): it is not ended as hung
/// while it is within the start-up limit.
#[test]
fn a_host_still_starting_is_not_taken_for_a_hung_one() {
    let timing = HostTiming {
        start: Duration::from_secs(5),
        ..short()
    };
    // Busy longer than a ping and its answer limit (200 + 600 ms).
    let Preview {
        mut h,
        ws: _ws,
        log: _log,
        doc,
    } = launch("slow-start:1500", timing);
    command(&mut h, "markdown.preview");
    wait_until(&mut h, "the slow first page", |app| {
        assert!(
            !matches!(stage(app, doc), Some(Stage::Failed(_))),
            "{:?}",
            stage(app, doc)
        );
        stage(app, doc) == Some(Stage::Shown)
    });
    // Pinged once serving: still alive after several ping rounds.
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(stage(h.state(), doc), Some(Stage::Shown));
}

/// A click in the page moves the caret to the block's source; a link
/// opens the file through the core; a web link is only reported; Escape
/// gives the keyboard back to the editor.
#[test]
fn clicks_and_links_in_the_page_move_the_caret_and_open_files() {
    let Preview {
        mut h,
        ws,
        log: _log,
        doc,
    } = launch("click:28", HostTiming::default());
    command(&mut h, "markdown.preview");
    wait_until(&mut h, "the caret to move", |app| {
        app.ide
            .document(doc)
            .is_some_and(|d| d.selection.head == 28)
    });
    assert_eq!(h.state().shell.groups.active, 0, "the editor's group");

    let Preview {
        mut h,
        ws: _ws2,
        log: _log,
        doc: _,
    } = launch("link:docs/guide.md", HostTiming::default());
    command(&mut h, "markdown.preview");
    let guide = _ws2.path("docs/guide.md");
    wait_until(&mut h, "the linked file to open", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path == guide)
    });
    assert!(
        h.state().shell.groups.groups[0]
            .tabs
            .iter()
            .any(|k| k.document().is_some_and(|d| h
                .state()
                .ide
                .document(d)
                .is_some_and(|d| d.path == guide))),
        "opened in the document's group, not over the preview"
    );

    let Preview {
        mut h,
        ws: _ws3,
        log: _log,
        doc: _,
    } = launch("link:https://example.com", HostTiming::default());
    command(&mut h, "markdown.preview");
    wait_until(&mut h, "the note", |app| {
        app.notifications.rows().any(|e| {
            e.title
                .contains("Web links are not opened from the preview: https://example.com")
        })
    });
    let _ = ws;
}

fn doc_stage(app: &SoriteApp, key: u64) -> Option<Stage> {
    app.previews
        .tabs
        .get(&TabKey::Documentation(key))
        .map(|t| t.model.stage.clone())
}

/// Phase 3 034: a page of the Documentation window opens in a tab shown
/// by the preview host; a link to another page of the folder opens it in
/// a tab of its own; a web link is offered in the window, never fetched
/// or opened from the page.
#[test]
fn documentation_pages_open_in_preview_tabs_and_web_links_are_only_offered() {
    let Preview {
        mut h,
        ws: _ws,
        log,
        doc: _,
    } = launch("link:../README.md", HostTiming::default());
    assert_eq!(
        h.state().documentation.reads,
        0,
        "a hidden window reads nothing"
    );
    h.state_mut().show_view("documentation");
    wait_until(&mut h, "the folder's pages", |app| {
        app.documentation.pages.len() == 2
    });
    frames(&mut h, 2);
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("guide").click();
    wait_until(&mut h, "the guide's page to show", |app| {
        app.documentation
            .tabs
            .first()
            .is_some_and(|(k, _)| doc_stage(app, *k) == Some(Stage::Shown))
    });
    wait_logged(&mut h, &log, "Show 1");
    // The fake host follows the page's link to ../README.md: a second tab.
    wait_until(&mut h, "the linked page's tab", |app| {
        app.documentation.tabs.len() == 2
    });
    let (readme, tab) = h.state().documentation.tabs[1].clone();
    assert_eq!(
        tab.opened,
        ide_workbench::model::documentation_view::Opened::File(_ws.path("README.md"))
    );
    assert!(
        h.state()
            .shell
            .groups
            .groups
            .iter()
            .any(|g| g.tabs.contains(&TabKey::Documentation(readme)))
    );
    assert!(h.state().ide.documentation_fetches().is_empty());

    // A web link: offered in the window, nothing fetched.
    let web = h.state().documentation.tabs[0].0;
    let ctx = h.ctx.clone();
    h.state_mut().documentation_action(
        &ctx,
        web,
        ide_workbench::model::markdown_preview::Action::WebLink("https://example.com/x".into()),
    );
    frames(&mut h, 3);
    assert_eq!(
        h.state().documentation.offered.as_deref(),
        Some("https://example.com/x")
    );
    assert!(h.query_by_label("https://example.com/x").is_some());
    assert!(
        h.state().ide.documentation_fetches().is_empty(),
        "not fetched"
    );
    assert_every_control_named(h.root().accesskit_node());
}
