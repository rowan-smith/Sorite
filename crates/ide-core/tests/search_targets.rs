//! P4-018: search scopes from the project model on a multi-root
//! workspace, results kept current as files change, private history and
//! saved sets, and replace with per-match inclusion, case preservation,
//! regular-expression captures, one undo step and refusal after an
//! external change.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::project_model::{ProjectFacts, ReferenceKind, SourceSet, SourceSetKind};
use ide_core::languages::provider::{
    CancelToken, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId, ProviderRole,
    RootMarker, WorkspaceSnapshot,
};
use ide_core::search::{
    ReplaceOptions, SearchFreshness, SearchLimits, SearchQuery, SearchResults, SearchState,
    preserve_case,
};
use ide_core::search_targets::SearchTarget;
use ide_core::workspace_session::SearchSet;
use ide_core::{Ide, IdeOptions, ProjectsState};

/// Projects from `*.sproj` files: `main` source folders and `references`
/// (one per line, `key=value`).
#[derive(Debug)]
struct Projects(ProviderId);

impl LanguageProvider for Projects {
    fn id(&self) -> &ProviderId {
        &self.0
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn manifest_files(&self) -> &[RootMarker] {
        &[RootMarker::Suffix(".sproj")]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        let mut out = Vec::new();
        for e in snapshot
            .files()
            .filter(|e| e.file_name().ends_with(".sproj"))
        {
            let root = snapshot.absolute(e.folder());
            let text = fs::read_to_string(snapshot.absolute(&e.path)).unwrap_or_default();
            let mut facts = ProjectFacts::default();
            for line in text.lines() {
                match line.split_once('=') {
                    Some(("main", dir)) => facts.source_sets.push(SourceSet {
                        kind: SourceSetKind::Main,
                        path: root.join(dir),
                        target: None,
                    }),
                    Some(("references", dir)) => {
                        facts.add_reference(ReferenceKind::Project, root.join(dir));
                    }
                    Some(("exclude", dir)) => facts.exclusions.push(root.join(dir)),
                    _ => {}
                }
            }
            out.push(ProjectDescriptor {
                id: format!("{}#{}", self.0, e.file_name()),
                provider: self.0.clone(),
                root,
                language: LanguageId::new("slang"),
                targets: Vec::new(),
                toolchain: None,
                model: facts,
            });
        }
        Ok(out)
    }
}

const MANIFEST: &str = "manifest_version = 2\nid = \"test.slang\"\nname = \"slang\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
     [[contributes.languages]]\nid = \"slang\"\nname = \"slang\"\nextensions = [\"s\"]\n\
     providers = { project = \"test.slang/p\" }\n";

const APP: &str = "work:test.slang/p#app.sproj";
const LIB: &str = "work:test.slang/p#lib.sproj";

struct Fixture {
    _dir: tempfile::TempDir,
    /// The first root (`work`: app, lib, other) and the second (`extra`).
    work: PathBuf,
    extra: PathBuf,
    config: PathBuf,
    ide: Ide,
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

/// app references lib; other is a third project nobody references; the
/// second root has its own project. app vendors a dependency folder.
fn fixture() -> Fixture {
    fixture_with(|_| {})
}

/// The fixture, with `before` run on the first root before Sorite opens it.
fn fixture_with(before: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let work = base.join("work");
    let extra = base.join("extra");
    for (path, text) in [
        (
            "app/app.sproj",
            "main=src\nreferences=../lib\nexclude=src/skip\n",
        ),
        ("app/src/main.s", "needle in app\nNeedle twice needle\n"),
        ("app/src/skip/old.s", "needle in an excluded folder\n"),
        (
            "app/node_modules/dep/dep.s",
            "needle in a vendored dependency\n",
        ),
        ("lib/lib.sproj", "main=src\n"),
        ("lib/src/lib.s", "needle in lib\n"),
        ("other/other.sproj", "main=src\n"),
        ("other/src/other.s", "needle in other\n"),
    ] {
        write(&work.join(path), text);
    }
    write(&extra.join("x.sproj"), "main=.\n");
    write(&extra.join("x.s"), "needle in the second root\n");
    before(&work);
    let config = base.join("config");
    let ide = ide_at(&work, &extra, &config);
    Fixture {
        _dir: dir,
        work,
        extra,
        config,
        ide,
    }
}

fn ide_at(work: &Path, extra: &Path, config: &Path) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(config));
    options.watch.native = false;
    options.watch.poll_interval = Duration::from_millis(50);
    options.watch.debounce = Duration::from_millis(10);
    options.extra_extensions = vec![MANIFEST.to_owned()];
    options.providers = vec![
        Arc::new(Projects(ProviderId::parse("test.slang/p").unwrap())) as Arc<dyn LanguageProvider>,
    ];
    let mut ide = Ide::new(options);
    ide.open_workspace(work).unwrap();
    ide.add_roots(vec![extra.to_path_buf()]).unwrap();
    wait(&mut ide, "the second root", |ide| ide.roots().len() == 2);
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ids: Vec<String> = ide
        .project_model()
        .projects
        .iter()
        .map(|p| p.id().to_owned())
        .collect();
    assert_eq!(ids.len(), 4, "{ids:?}");
    ide
}

fn done(ide: &mut Ide) -> SearchResults {
    let mut out = None;
    wait(ide, "the search", |ide| match ide.search_state() {
        SearchState::Done(r) => {
            out = Some(r.clone());
            true
        }
        SearchState::Failed(e) => panic!("{e}"),
        _ => false,
    });
    out.unwrap()
}

/// Files with hits, relative to the parent of both roots.
fn files(results: &SearchResults, base: &Path) -> Vec<String> {
    let mut files: Vec<String> = results
        .hits
        .iter()
        .map(|h| {
            h.path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    files.sort();
    files
}

fn search(f: &mut Fixture, target: SearchTarget) -> Vec<String> {
    let base = f.work.parent().unwrap().to_path_buf();
    f.ide
        .search_in(
            &SearchQuery::literal("needle"),
            &target,
            SearchLimits::default(),
        )
        .unwrap();
    files(&done(&mut f.ide), &base)
}

#[test]
fn scopes_come_from_the_project_model_and_cover_only_their_files() {
    let mut f = fixture();
    assert_eq!(
        search(&mut f, SearchTarget::Workspace),
        [
            "extra/x.s",
            "work/app/src/main.s",
            "work/app/src/skip/old.s",
            "work/lib/src/lib.s",
            "work/other/src/other.s",
        ],
        "the workspace: both roots, the ignore rules skip node_modules"
    );
    assert_eq!(
        search(&mut f, SearchTarget::Project { id: APP.into() }),
        ["work/app/src/main.s"],
        "a project: its source folder minus its exclusions"
    );
    assert_eq!(
        search(
            &mut f,
            SearchTarget::ProjectWithDependencies { id: APP.into() }
        ),
        ["work/app/src/main.s", "work/lib/src/lib.s"],
        "and the projects it references"
    );
    assert_eq!(
        search(&mut f, SearchTarget::Project { id: LIB.into() }),
        ["work/lib/src/lib.s"]
    );
    let main = f.work.join("app/src/main.s");
    assert_eq!(
        search(&mut f, SearchTarget::File { path: main.clone() }),
        ["work/app/src/main.s"]
    );
    // Only matches wholly inside the selection: line 1 from column 6.
    f.ide
        .search_in(
            &SearchQuery::literal("needle"),
            &SearchTarget::Selection {
                path: main.clone(),
                start: (1, 6),
                end: (1, 19),
            },
            SearchLimits::default(),
        )
        .unwrap();
    let hits = done(&mut f.ide).hits;
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!((hits[0].line, hits[0].columns.clone()), (1, 13..19));
    assert_eq!(hits[0].before.as_deref(), Some("needle in app"));
    assert_eq!(hits[0].after, None);

    // Open editors: searched as edited, nothing else.
    let x = f.ide.open_file(&f.extra.join("x.s")).unwrap();
    f.ide.edit(
        x,
        ide_core::text::EditCommand::Type("needle typed\n".into()),
    );
    f.ide
        .search_in(
            &SearchQuery::literal("needle"),
            &SearchTarget::OpenEditors,
            SearchLimits::default(),
        )
        .unwrap();
    let r = done(&mut f.ide);
    assert_eq!(r.hits.len(), 2);
    assert!(r.hits.iter().all(|h| h.path.ends_with("x.s")));
    assert_eq!(r.hits[0].preview, "needle typed");

    // Dependency sources: on request, the vendored folder the ignore rules
    // skip elsewhere.
    assert_eq!(
        search(&mut f, SearchTarget::DependencySources { id: APP.into() }),
        ["work/app/node_modules/dep/dep.s"]
    );
    assert!(
        f.ide
            .search_in(
                &SearchQuery::literal("needle"),
                &SearchTarget::DependencySources { id: LIB.into() },
                SearchLimits::default(),
            )
            .unwrap_err()
            .contains("No dependency sources")
    );
    assert!(
        f.ide
            .search_in(
                &SearchQuery::literal("needle"),
                &SearchTarget::Project { id: "nope".into() },
                SearchLimits::default(),
            )
            .is_err()
    );
}

#[test]
fn changed_files_come_from_version_control() {
    let mut f = fixture_with(|work| {
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(args)
                .current_dir(work)
                .status()
                .expect("this test needs git on PATH")
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q"]);
        git(&["add", "-A"]);
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "base",
        ]);
    });
    write(&f.work.join("lib/src/lib.s"), "needle changed\n");
    write(&f.work.join("other/src/new.s"), "needle untracked\n");
    let query = SearchQuery::literal("needle");
    // Status is read first; asking again once it is known.
    let mut tries = 0;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match f
            .ide
            .search_in(&query, &SearchTarget::ChangedFiles, SearchLimits::default())
        {
            Ok(()) => break,
            Err(e) => {
                tries += 1;
                assert!(Instant::now() < deadline, "{e}");
                f.ide.poll(Instant::now());
                f.ide.wait_for_background(Duration::from_millis(50));
            }
        }
    }
    let base = f.work.parent().unwrap().to_path_buf();
    let mut found = files(&done(&mut f.ide), &base);
    // Status may lag the second write: wait for both.
    while found.len() < 2 && Instant::now() < deadline {
        if !f.ide.vcs_discovering() {
            f.ide.vcs_refresh();
        }
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(50));
        if f.ide
            .search_in(&query, &SearchTarget::ChangedFiles, SearchLimits::default())
            .is_ok()
        {
            found = files(&done(&mut f.ide), &base);
        }
    }
    assert_eq!(
        found,
        ["work/lib/src/lib.s", "work/other/src/new.s"],
        "after {tries} early refusals"
    );
}

#[test]
fn results_follow_edits_and_file_changes() {
    let mut f = fixture();
    let query = SearchQuery::literal("needle");
    f.ide
        .search_in(
            &query,
            &SearchTarget::Project { id: APP.into() },
            SearchLimits::default(),
        )
        .unwrap();
    assert_eq!(done(&mut f.ide).hits.len(), 3);
    assert_eq!(f.ide.search_freshness(), SearchFreshness::Current);

    // An edit in an open file: only that file is read again.
    let main = f.work.join("app/src/main.s");
    let doc = f.ide.open_file(&main).unwrap();
    f.ide
        .edit(doc, ide_core::text::EditCommand::Type("needle\n".into()));
    assert_eq!(f.ide.search_freshness(), SearchFreshness::Changed(1));
    f.ide.refresh_search().unwrap();
    wait(&mut f.ide, "the refresh", |ide| !ide.search_refreshing());
    let SearchState::Done(r) = f.ide.search_state() else {
        panic!()
    };
    assert_eq!(r.hits.len(), 4);
    assert_eq!(r.hits[0].preview, "needle");
    assert_eq!(f.ide.search_freshness(), SearchFreshness::Current);

    // A new file on disk in the project is reported by the watcher and
    // joins the results; one outside the project does not.
    // (Folders someone looks at are checked: a file of each is open.)
    f.ide.open_file(&f.work.join("other/src/other.s")).unwrap();
    write(&f.work.join("app/src/added.s"), "needle added\n");
    write(&f.work.join("other/src/more.s"), "needle elsewhere\n");
    wait(
        &mut f.ide,
        "the watcher",
        |ide| matches!(ide.search_freshness(), SearchFreshness::Changed(n) if n >= 2),
    );
    f.ide.refresh_search().unwrap();
    wait(&mut f.ide, "the refresh", |ide| !ide.search_refreshing());
    let SearchState::Done(r) = f.ide.search_state() else {
        panic!()
    };
    let paths: HashSet<&Path> = r.hits.iter().map(|h| h.path.as_path()).collect();
    assert!(paths.contains(f.work.join("app/src/added.s").as_path()));
    assert!(!paths.contains(f.work.join("other/src/more.s").as_path()));
}

/// A folder that polling only starts to check (a file in it was opened)
/// has not changed: the results stay current. A later change counts.
#[test]
fn starting_to_check_a_folder_is_not_a_change() {
    let mut f = fixture();
    f.ide
        .search_in(
            &SearchQuery::literal("needle"),
            &SearchTarget::Workspace,
            SearchLimits::default(),
        )
        .unwrap();
    done(&mut f.ide);
    let folder = f.work.join("app/src/skip");
    f.ide.open_file(&folder.join("old.s")).unwrap();
    let polls = f.ide.watch_status().polls;
    // Its first check, and the batch that check started.
    wait(&mut f.ide, "the folder's first checks", |ide| {
        ide.watch_status().polls >= polls + 3
    });
    assert_eq!(f.ide.search_freshness(), SearchFreshness::Current);

    write(&folder.join("new.s"), "needle\n");
    wait(&mut f.ide, "the change", |ide| {
        matches!(ide.search_freshness(), SearchFreshness::Changed(_))
    });
}

#[test]
fn history_and_sets_are_private_bounded_and_kept_per_workspace() {
    let mut f = fixture();
    for pattern in ["alpha", "beta", "alpha"] {
        f.ide
            .search_in(
                &SearchQuery::literal(pattern),
                &SearchTarget::Workspace,
                SearchLimits::default(),
            )
            .unwrap();
        done(&mut f.ide);
    }
    let history = f.ide.search_history();
    let patterns: Vec<&str> = history.iter().map(|h| h.pattern.as_str()).collect();
    assert_eq!(patterns, ["alpha", "beta"], "newest first, no duplicates");
    // A long pattern is searched but not remembered.
    let long = "x".repeat(2000);
    f.ide
        .search_in(
            &SearchQuery::literal(long.as_str()),
            &SearchTarget::Workspace,
            SearchLimits::default(),
        )
        .unwrap();
    done(&mut f.ide);
    assert_eq!(f.ide.search_history().len(), 2);

    f.ide
        .save_search_set(SearchSet {
            name: "Sources".into(),
            include: vec!["*.s".into()],
            exclude: vec!["vendor".into()],
        })
        .unwrap();
    assert!(
        f.ide
            .save_search_set(SearchSet {
                name: String::new(),
                ..SearchSet::default()
            })
            .is_err()
    );
    f.ide.flush_session();
    // Kept in the configuration folder, never in the workspace.
    assert!(!f.work.join(".sorite").exists());
    let ide = &mut ide_at(&f.work, &f.extra, &f.config);
    assert_eq!(ide.search_history().len(), 2);
    assert_eq!(ide.search_sets()[0].name, "Sources");
    ide.clear_search_history();
    ide.delete_search_set("Sources");
    assert!(ide.search_history().is_empty());
    assert!(ide.search_sets().is_empty());
}

#[test]
fn replace_takes_chosen_hits_keeps_case_and_undoes_as_one_step() {
    let mut f = fixture();
    let query = SearchQuery {
        case_sensitive: false,
        ..SearchQuery::literal("needle")
    };
    f.ide
        .search_in(
            &query,
            &SearchTarget::ProjectWithDependencies { id: APP.into() },
            SearchLimits::default(),
        )
        .unwrap();
    let r = done(&mut f.ide);
    assert_eq!(r.hits.len(), 4);
    let main = f.work.join("app/src/main.s");
    let lib = f.work.join("lib/src/lib.s");
    // Leave out the last match of main.s.
    let options = ReplaceOptions {
        preserve_case: true,
        excluded: HashSet::from([(main.clone(), 1, 13)]),
    };
    let proposal = f
        .ide
        .proposal_from_search_with(&query, "pin", &options)
        .unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    let id = f
        .ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    assert!(f.ide.save_all().is_empty());
    wait(&mut f.ide, "saving", |ide| {
        fs::read_to_string(ide.workspace().unwrap().root().join("lib/src/lib.s"))
            .is_ok_and(|t| t.starts_with("pin"))
    });
    assert_eq!(
        fs::read_to_string(&main).unwrap(),
        "pin in app\nPin twice needle\n"
    );
    assert_eq!(fs::read_to_string(&lib).unwrap(), "pin in lib\n");
    // One step undoes every file.
    f.ide.undo_transaction(id).unwrap();
    for id in f.ide.documents().map(|d| d.id).collect::<Vec<_>>() {
        let text = f.ide.document(id).unwrap().text.text();
        assert!(!text.contains("pin") && !text.contains("Pin"), "{text}");
    }
}

#[test]
fn a_replace_after_an_external_change_is_refused_and_captures_expand() {
    let mut f = fixture();
    let query = SearchQuery {
        regex: true,
        ..SearchQuery::literal(r"needle in (\w+)")
    };
    f.ide
        .search_in(
            &query,
            &SearchTarget::Project { id: LIB.into() },
            SearchLimits::default(),
        )
        .unwrap();
    done(&mut f.ide);
    let proposal = f
        .ide
        .proposal_from_search_with(&query, "found in $1", &ReplaceOptions::default())
        .unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    assert_eq!(reviewed[0].edits[0].after, "found in lib");
    // Changed on disk after the review: nothing is applied.
    let lib = f.work.join("lib/src/lib.s");
    write(&lib, "someone else's text\n");
    assert!(
        f.ide
            .apply_reviewed(&proposal, &|_, _| true, &reviewed)
            .is_err()
    );
    assert_eq!(fs::read_to_string(&lib).unwrap(), "someone else's text\n");
}

#[test]
fn large_result_sets_stop_at_the_limit_and_cancel() {
    let mut f = fixture();
    let many = f.work.join("app/src/many");
    for i in 0..300 {
        write(&many.join(format!("f{i}.s")), &"needle\n".repeat(20));
    }
    let limits = SearchLimits {
        max_matches: 1000,
        ..SearchLimits::default()
    };
    f.ide
        .search_in(
            &SearchQuery::literal("needle"),
            &SearchTarget::Project { id: APP.into() },
            limits,
        )
        .unwrap();
    let r = done(&mut f.ide);
    assert_eq!(r.hits.len(), 1000);
    assert!(r.truncated.as_deref().unwrap().contains("1000 matches"));
    f.ide
        .search_in(
            &SearchQuery::literal("needle"),
            &SearchTarget::Workspace,
            SearchLimits::default(),
        )
        .unwrap();
    f.ide.cancel_search();
    assert_eq!(f.ide.search_state(), &SearchState::Idle);
}

#[test]
fn case_follows_the_replaced_text() {
    assert_eq!(preserve_case("NEEDLE", "pin"), "PIN");
    assert_eq!(preserve_case("needle", "Pin"), "pin");
    assert_eq!(preserve_case("Needle", "pin"), "Pin");
    assert_eq!(preserve_case("nEEdle", "pin"), "pin");
    assert_eq!(preserve_case("42", "pin"), "pin");
}
