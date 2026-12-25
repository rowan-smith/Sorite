//! Find in Files and Problems (NF-015) against a real core: results
//! stream from the background search over files and unsaved buffers,
//! group by file, narrow by scope and options, and are replaced only
//! through a reviewed proposal; a lost machine is named and nothing
//! blocks; problems from the fake language server group, filter and obey
//! inspection changes.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::inspections::Level;
use ide_core::languages::lsp::ServerConfig;
use ide_core::search::SearchState;
use ide_core::testing::TestTarget;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::problems::{
    Grouping, InspectionAction, Problems, Row as ProblemRow, apply, inspection_choices,
};
use ide_workbench::model::search::{Row, Search, Status, Toggle};

struct Rig {
    ide: Ide,
    root: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig(server: Option<ServerConfig>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/a.rs"), "fn old() {}\nfn main() { old(); }\n").unwrap();
    fs::write(root.join("src/b.rs"), "// Old and old\n").unwrap();
    fs::write(root.join("notes.md"), "old notes\n").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    if let Some(server) = server {
        options.server_overrides =
            vec![(ide_core::languages::LanguageId::new("rust"), Some(server))];
    }
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Rig {
        ide,
        root,
        _dir: dir,
    }
}

/// Poll until the search is no longer running.
fn finish(ide: &mut Ide) {
    let end = Instant::now() + Duration::from_secs(10);
    while matches!(ide.search_state(), SearchState::Running) {
        assert!(Instant::now() < end, "the search never finished");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn shown(search: &mut Search, ide: &Ide) -> Vec<String> {
    let hits = Search::hits(ide);
    let view = search.view(ide, &hits);
    view.groups
        .iter()
        .map(|g| format!("{} {}", g.shown, g.hits.len()))
        .collect()
}

#[test]
fn results_group_by_file_include_unsaved_text_and_replace_after_review() {
    let mut r = rig(None);
    // An unsaved buffer is searched as edited.
    let a = r.ide.open_file(&r.root.join("src/a.rs")).unwrap();
    r.ide.edit(a, EditCommand::Type("// old again\n".into()));
    let mut search = Search::default();
    search.fields.pattern = "old".into();
    search.run(&mut r.ide).unwrap();
    finish(&mut r.ide);
    let mut groups = shown(&mut search, &r.ide);
    groups.sort();
    assert_eq!(groups, ["notes.md 1", "src/a.rs 3", "src/b.rs 2"]);

    let hits = Search::hits(&r.ide);
    let view = search.view(&r.ide, &hits);
    assert!(
        matches!(view.status, Status::Done { matches: 6, .. }),
        "{:?}",
        view.status
    );
    assert!(!view.stale);
    assert_eq!(view.rows.len(), 3 + 6);

    // Keyboard: Down selects the first file, Left folds it, Enter on a
    // hit opens it at its line and column.
    search.move_selection(1, &view, &hits);
    search.expand_selected(false, &view, &hits);
    let view = search.view(&r.ide, &hits);
    assert_eq!(view.rows.len(), 3 + 6 - view.groups[0].hits.len());
    search.expand_selected(true, &view, &hits);
    let view = search.view(&r.ide, &hits);
    search.move_selection(1, &view, &hits);
    let row = search.selected_row(&view, &hits).unwrap();
    assert!(matches!(row, Row::Hit { .. }));
    let open = search.activate(row, &view, &hits).unwrap();
    let hit = &hits[match row {
        Row::Hit { hit, .. } => hit,
        Row::File { .. } => unreachable!(),
    }];
    assert_eq!((open.line, open.column), (hit.line, hit.columns.start));

    // Replace in one file, then everywhere: proposals, nothing written.
    search.fields.replacement = "new".into();
    let one = search
        .replace(&r.ide, Some(&r.root.join("src/b.rs")))
        .unwrap();
    assert_eq!(one.changes.len(), 1);
    assert_eq!(one.changes[0].edits.len(), 2);
    let all = search.replace(&r.ide, None).unwrap();
    assert_eq!(all.changes.len(), 3);
    assert_eq!(
        fs::read_to_string(r.root.join("src/b.rs")).unwrap(),
        "// Old and old\n"
    );

    // An edit after the search marks the results stale.
    drop(hits);
    r.ide.edit(a, EditCommand::Type("x".into()));
    let hits = Search::hits(&r.ide);
    let view = search.view(&r.ide, &hits);
    assert!(view.stale);
}

#[test]
fn options_and_scope_narrow_the_search_and_rerun_it() {
    let mut r = rig(None);
    let mut search = Search::default();
    search.fields.pattern = "Old".into();
    search.run(&mut r.ide).unwrap();
    finish(&mut r.ide);
    assert_eq!(shown(&mut search, &r.ide).len(), 3);

    // Match case reruns at once: only b.rs has "Old".
    search.toggle(&mut r.ide, Toggle::MatchCase).unwrap();
    finish(&mut r.ide);
    assert_eq!(shown(&mut search, &r.ide), ["src/b.rs 1"]);

    search.toggle(&mut r.ide, Toggle::MatchCase).unwrap();
    search.fields.include = "*.rs".into();
    search.fields.exclude = "b.rs".into();
    search.run(&mut r.ide).unwrap();
    finish(&mut r.ide);
    assert_eq!(shown(&mut search, &r.ide), ["src/a.rs 2"]);

    // A bad regular expression fails with the core's message.
    search.fields.regex = true;
    search.fields.pattern = "(".into();
    assert!(search.run(&mut r.ide).is_err());
}

#[test]
fn a_disconnected_root_is_named_and_the_view_never_blocks() {
    let mut r = rig(None);
    let id = r.ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut r.ide, id, "box");
    remote.set_latency(Duration::from_secs(2));
    let mut search = Search::default();
    search.fields.pattern = "old".into();
    search.run(&mut r.ide).unwrap();
    let mut slowest = Duration::ZERO;
    for _ in 0..50 {
        let t = Instant::now();
        r.ide.poll(Instant::now());
        let hits = Search::hits(&r.ide);
        let _ = search.view(&r.ide, &hits);
        slowest = slowest.max(t.elapsed());
    }
    assert!(slowest < Duration::from_millis(500), "{slowest:?}");
    let hits = Search::hits(&r.ide);
    assert!(search.view(&r.ide, &hits).disconnected.is_empty());

    remote.disconnect(&mut r.ide);
    let hits = Search::hits(&r.ide);
    let view = search.view(&r.ide, &hits);
    assert_eq!(view.disconnected, ["ws"]);
    remote.reconnect(&mut r.ide);
    let hits = Search::hits(&r.ide);
    assert!(search.view(&r.ide, &hits).disconnected.is_empty());
}

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

fn server() -> ServerConfig {
    ServerConfig {
        id: "fake-lsp".into(),
        command: fake_server(),
        args: Vec::new(),
        settings: None,
        inherit_env: Vec::new(),
        runtimes: Vec::new(),
        runtime_gap: None,
        env: Vec::new(),
        initialization_options: None,
        approved: None,
        client_commands: Vec::new(),
        startup: None,
        save_check: None,
        readiness: ide_core::languages::lsp::ServerReadiness::Running,
    }
}

fn wait(ide: &mut Ide, what: &str, done: impl Fn(&Ide) -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !done(ide) {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn open_with(r: &mut Rig, rel: &str, text: &str) -> DocumentId {
    let path = r.root.join(rel);
    fs::write(&path, text).unwrap();
    r.ide.open_file(&path).unwrap()
}

#[test]
fn problems_group_filter_and_follow_inspection_changes() {
    let mut r = rig(Some(server()));
    r.ide.set_workspace_trust(true).unwrap();
    open_with(&mut r, "src/a.rs", "fn a() { ERROR }\n// LINT\n");
    open_with(&mut r, "src/b.rs", "// LINT\n");
    wait(&mut r.ide, "both files' problems", |ide| {
        ide.problems()
            .iter()
            .map(|f| f.problems.len())
            .sum::<usize>()
            == 3
    });
    let mut problems = Problems::default();
    let view = problems.view(&r.ide);
    assert_eq!(view.all.text(), "1 error, 2 warnings, 0 other");
    // Most severe file first; one tree item per problem under its file.
    assert_eq!(view.groups[0].label, "src/a.rs");
    assert_eq!(view.rows.len(), 2 + 3);
    problems.grouping = Grouping::Project;
    let view = problems.view(&r.ide);
    assert_eq!(view.groups.len(), 1, "{:?}", view.groups);

    // Filters.
    problems.filter.warnings = false;
    let view = problems.view(&r.ide);
    assert_eq!(view.visible.total(), 1);
    problems.filter.warnings = true;
    problems.filter.text = "fake-lint".into();
    let view = problems.view(&r.ide);
    assert_eq!(view.visible.warnings, 2);
    assert_eq!(view.visible.errors, 0);

    // The keyboard reaches a problem and Enter asks to open it.
    problems.filter.text.clear();
    problems.grouping = Grouping::File;
    let view = problems.view(&r.ide);
    problems.move_selection(1, &view);
    problems.move_selection(1, &view);
    let row = problems.selected_row(&view).unwrap();
    assert!(matches!(row, ProblemRow::Problem { .. }));
    let open = problems.activate(row, &view).unwrap();
    assert_eq!(open.path, r.root.join("src/a.rs"));

    // Suppress the linter's rule in b.rs only, then turn it off.
    let choices = inspection_choices(Some("fake-lint"), Some("42"), "src/b.rs");
    apply(&mut r.ide, &choices[0].action).unwrap();
    let view = problems.view(&r.ide);
    assert_eq!(view.all.text(), "1 error, 1 warning, 0 other");
    apply(
        &mut r.ide,
        &InspectionAction::Level {
            rule: "fake-lint/42".into(),
            level: Some(Level::Off),
        },
    )
    .unwrap();
    let view = problems.view(&r.ide);
    assert_eq!(view.all.text(), "1 error, 0 warnings, 0 other");
    // Saved to the settings file for the next session.
    let settings = r.ide.settings().inspections.clone();
    assert_eq!(settings.rules.get("fake-lint/42"), Some(&Level::Off));
    assert!(r.ide.set_inspection_profile("missing").is_err());
}

/// A lookup that finishes after the AI view was built is taken by the next
/// refresh, although nothing else moved: the view does not stay at
/// "looking up" (the citations of an answer take the same path; found by a
/// slow Windows runner, run 51601082555).
#[test]
fn the_ai_view_takes_a_lookup_that_finishes_after_it_was_built() {
    use ide_core::ai_retrieval::ContextSuggestions;
    let mut r = rig(None);
    let end = Instant::now() + Duration::from_secs(10);
    let ask =
        |ide: &mut Ide| ide.with_ai(|ai, ide| ai.find_context(ide, "where is `old` declared?"));
    while !r.ide.file_list_ready() || ask(&mut r.ide).is_err() {
        assert!(
            Instant::now() < end,
            "the file list or symbol index never came"
        );
        let _ = r.ide.request_file_list();
        r.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut panel = ide_workbench::model::ai::Panel::default();
    // Repeated: a lookup may also finish while the view is being built.
    for _ in 0..20 {
        ask(&mut r.ide).unwrap();
        panel.refresh(&mut r.ide);
        let end = Instant::now() + Duration::from_secs(10);
        while matches!(
            r.ide.ai().chat.suggestions,
            Some(ContextSuggestions::Pending)
        ) {
            assert!(Instant::now() < end, "the view never took the lookup");
            std::thread::sleep(Duration::from_millis(2));
            panel.refresh(&mut r.ide);
        }
        // Nothing moved since: the view is kept, not built again.
        let builds = panel.builds;
        panel.refresh(&mut r.ide);
        assert_eq!(panel.builds, builds);
    }
}
