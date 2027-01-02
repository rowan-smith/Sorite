//! Git history, revision details, annotation and the commit graph against
//! real repositories: a merge graph read in pages (lanes continue across
//! pages), filters, a renamed file's history, a detached HEAD, blame of the
//! working copy with unsaved contents and of an older revision, and a
//! large history read a page at a time.

mod common;

use std::path::{Path, PathBuf};

use common::{ctx, git, repo, temp, write};
use ide_vcs::{
    AnnotateTarget, Capability, Change, HistoryFilter, HistoryPage, HistoryQuery, HistoryScope,
    Repository, VcsError, VcsProvider,
};
use ide_vcs_git::{GitProvider, GlobalExcludes};

fn setup() -> (tempfile::TempDir, PathBuf, GitProvider) {
    let (t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    (t, ws, GitProvider::discovered(GlobalExcludes::None))
}

fn probe(ws: &Path) -> Repository {
    ide_vcs_git::probe(ws).remove(0)
}

fn commit(ws: &Path, file: &str, text: &str, message: &str) {
    write(&ws.join(file), text);
    git(ws, &["add", "."]);
    git(ws, &["commit", "-q", "-m", message]);
}

fn query(scope: HistoryScope, limit: usize) -> HistoryQuery {
    HistoryQuery {
        scope,
        filter: HistoryFilter::default(),
        cursor: None,
        limit,
    }
}

/// Every page of `q`, joined.
fn all_pages(p: &GitProvider, repo: &Repository, mut q: HistoryQuery) -> (HistoryPage, usize) {
    let mut all = HistoryPage {
        graph: Some(Vec::new()),
        ..HistoryPage::default()
    };
    let mut pages = 0;
    loop {
        let page = p.history(repo, &q, &ctx(&repo.root)).unwrap();
        pages += 1;
        all.revisions.extend(page.revisions);
        match (all.graph.as_mut(), page.graph) {
            (Some(rows), Some(more)) => rows.extend(more),
            _ => all.graph = None,
        }
        match page.next {
            Some(next) => q.cursor = Some(next),
            None => return (all, pages),
        }
    }
}

#[test]
fn a_merge_graph_reads_the_same_in_pages() {
    let (_t, ws, p) = setup();
    assert!(p.offer().has(Capability::History) && p.offer().has(Capability::Annotation));
    commit(&ws, "a.txt", "1\n", "main one");
    git(&ws, &["switch", "-q", "-c", "feature"]);
    commit(&ws, "f.txt", "f1\n", "feature one");
    commit(&ws, "f.txt", "f2\n", "feature two");
    git(&ws, &["switch", "-q", "main"]);
    commit(&ws, "a.txt", "2\n", "main two");
    git(
        &ws,
        &["merge", "-q", "--no-ff", "-m", "merge feature", "feature"],
    );
    git(&ws, &["tag", "v1"]);
    let repo = probe(&ws);

    let (whole, _) = all_pages(&p, &repo, query(HistoryScope::Repository, 100));
    let subjects: Vec<&str> = whole.revisions.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects.len(), 6, "{subjects:?}");
    assert_eq!(subjects[0], "merge feature");
    assert_eq!(subjects[5], "init");
    let merge = &whole.revisions[0];
    assert_eq!(merge.parents.len(), 2);
    let names: Vec<(&str, bool)> = merge
        .refs
        .iter()
        .map(|r| (r.name.as_str(), r.current))
        .collect();
    assert!(names.contains(&("main", true)) && names.contains(&("v1", false)));
    let graph = whole.graph.clone().expect("a graph for the repository");
    assert_eq!(graph[0].down.len(), 2, "the merge opens two lanes");
    assert!(
        graph.iter().any(|r| r.column == 1),
        "the branch has its own lane"
    );
    assert!(graph.last().unwrap().down.is_empty());

    // Two at a time: same revisions, same lanes.
    let (paged, pages) = all_pages(&p, &repo, query(HistoryScope::Repository, 2));
    assert_eq!(pages, 3);
    assert_eq!(paged.revisions, whole.revisions);
    assert_eq!(paged.graph, whole.graph);

    // Details of the merge: changes against the first parent.
    let detail = p.revision(&repo, &merge.id, &ctx(&ws)).unwrap();
    assert_eq!(detail.message, "merge feature");
    assert_eq!(detail.compared_with, merge.parents[0]);
    assert_eq!(detail.changes.len(), 1);
    assert_eq!(detail.changes[0].path, ws.join("f.txt"));
    assert_eq!(detail.changes[0].change, Change::Added);
    // The first revision is compared with nothing.
    let root = p
        .revision(&repo, &whole.revisions[5].id, &ctx(&ws))
        .unwrap();
    assert_eq!(root.compared_with, ide_vcs::history::EMPTY_REVISION);
    assert_eq!(root.changes[0].change, Change::Added);
    // Option-like and unknown revisions are refused.
    for bad in ["--all", "nope", ":index"] {
        assert!(matches!(
            p.revision(&repo, bad, &ctx(&ws)),
            Err(VcsError::Refused(_))
        ));
    }
}

#[test]
fn filters_narrow_the_list_without_a_graph() {
    let (_t, ws, p) = setup();
    commit(&ws, "a.txt", "1\n", "Fix the parser");
    commit(&ws, "a.txt", "2\n", "add tests");
    commit(&ws, "a.txt", "3\n", "fix again: [*] literal");
    git(&ws, &["switch", "-q", "-c", "side"]);
    commit(&ws, "s.txt", "s\n", "side work");
    git(&ws, &["switch", "-q", "main"]);
    let repo = probe(&ws);
    let mut q = query(HistoryScope::Repository, 50);
    q.filter.text = "fix".into();
    let page = p.history(&repo, &q, &ctx(&ws)).unwrap();
    let subjects: Vec<&str> = page.revisions.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, ["fix again: [*] literal", "Fix the parser"]);
    assert!(page.graph.is_none());
    // Literal, not a pattern.
    q.filter.text = "[*]".into();
    assert_eq!(p.history(&repo, &q, &ctx(&ws)).unwrap().revisions.len(), 1);
    q.filter.text = String::new();
    q.filter.author = "nobody".into();
    assert!(
        p.history(&repo, &q, &ctx(&ws))
            .unwrap()
            .revisions
            .is_empty()
    );
    // Only the current branch, unless all are asked for.
    q.filter.author = String::new();
    let current = p.history(&repo, &q, &ctx(&ws)).unwrap();
    assert!(!current.revisions.iter().any(|r| r.subject == "side work"));
    q.filter.all = true;
    let all = p.history(&repo, &q, &ctx(&ws)).unwrap();
    assert_eq!(all.revisions[0].subject, "side work");
    // Control characters in a filter are refused.
    q.filter.text = "a\nb".into();
    assert!(p.history(&repo, &q, &ctx(&ws)).is_err());
    // A forged cursor is refused.
    q.filter.text = String::new();
    q.cursor = Some("x".into());
    assert!(p.history(&repo, &q, &ctx(&ws)).is_err());
}

#[test]
fn a_renamed_file_keeps_its_history() {
    let (_t, ws, p) = setup();
    commit(&ws, "old.txt", "one\ntwo\n", "create");
    commit(&ws, "old.txt", "one\ntwo\nthree\n", "grow");
    std::fs::create_dir_all(ws.join("dir")).unwrap();
    git(&ws, &["mv", "old.txt", "dir/new.txt"]);
    git(&ws, &["commit", "-q", "-m", "move"]);
    commit(&ws, "dir/new.txt", "one\nTWO\nthree\n", "shout");
    let repo = probe(&ws);
    let scope = HistoryScope::Path {
        path: ws.join("dir").join("new.txt"),
        is_dir: false,
    };
    // One at a time: the old name survives the page boundary.
    let (all, pages) = all_pages(&p, &repo, query(scope, 1));
    assert_eq!(pages, 4);
    let rows: Vec<(&str, PathBuf)> = all
        .revisions
        .iter()
        .map(|r| (r.subject.as_str(), r.path.clone().unwrap()))
        .collect();
    let new = ws.join("dir").join("new.txt");
    let old = ws.join("old.txt");
    assert_eq!(
        rows,
        [
            ("shout", new.clone()),
            ("move", new.clone()),
            ("grow", old.clone()),
            ("create", old.clone())
        ]
    );
    assert!(all.graph.is_none());
    let moved = p.revision(&repo, &all.revisions[1].id, &ctx(&ws)).unwrap();
    assert_eq!(
        moved.changes[0].change,
        Change::Renamed { from: old.clone() }
    );
    // A folder's history.
    let dir = HistoryScope::Path {
        path: ws.join("dir"),
        is_dir: true,
    };
    let page = p.history(&repo, &query(dir, 10), &ctx(&ws)).unwrap();
    let subjects: Vec<&str> = page.revisions.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, ["shout", "move"]);
}

#[test]
fn blame_covers_unsaved_edits_older_revisions_and_detached_heads() {
    let (_t, ws, p) = setup();
    commit(&ws, "a.txt", "one\ntwo\n", "first");
    commit(&ws, "a.txt", "one\ntwo\nthree\n", "second");
    let repo = probe(&ws);
    let path = ws.join("a.txt");
    // On disk: every line committed.
    let a = p
        .annotate(&repo, &path, &AnnotateTarget::Working(None), &ctx(&ws))
        .unwrap();
    let subject = |i: usize| a.lines[i].map(|r| a.revisions[r as usize].subject.clone());
    assert_eq!(
        (subject(0), subject(2)),
        (Some("first".into()), Some("second".into()))
    );
    // With the editor's unsaved text: the new line is not committed.
    let buffer = "one\nNEW\ntwo\nthree\n".to_string();
    let b = p
        .annotate(
            &repo,
            &path,
            &AnnotateTarget::Working(Some(buffer)),
            &ctx(&ws),
        )
        .unwrap();
    assert_eq!(b.lines.len(), 4);
    assert!(b.lines[0].is_some() && b.lines[1].is_none() && b.lines[3].is_some());
    // An older revision.
    let first = git(&ws, &["rev-parse", "HEAD~1"]).trim().to_owned();
    let old = p
        .annotate(
            &repo,
            &path,
            &AnnotateTarget::Revision(first.clone()),
            &ctx(&ws),
        )
        .unwrap();
    assert_eq!(old.lines.len(), 2);
    assert_eq!(old.revisions[0].id, first);
    // A file never committed: nothing to annotate, every line uncommitted.
    write(&ws.join("new.txt"), "x\ny\n");
    let n = p
        .annotate(
            &repo,
            &ws.join("new.txt"),
            &AnnotateTarget::Working(None),
            &ctx(&ws),
        )
        .unwrap();
    assert_eq!(n.lines, vec![None, None]);
    // Detached HEAD: history starts there and says so.
    git(&ws, &["switch", "-q", "--detach", "HEAD~1"]);
    let repo = probe(&ws);
    let page = p
        .history(&repo, &query(HistoryScope::Repository, 10), &ctx(&ws))
        .unwrap();
    assert_eq!(page.revisions[0].subject, "first");
    assert!(
        page.revisions[0]
            .refs
            .iter()
            .any(|r| r.kind.id == "git.head" && r.current)
    );
}

#[test]
fn each_repository_answers_for_itself_and_unborn_ones_are_empty() {
    let (_t, ws, p) = setup();
    let inner = ws.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    git(&inner, &["init", "-q"]);
    let inner_repo = probe(&inner);
    let page = p
        .history(&inner_repo, &query(HistoryScope::Repository, 10), &ctx(&ws))
        .unwrap();
    assert!(page.revisions.is_empty() && page.next.is_none());
    commit(&inner, "i.txt", "i\n", "inner only");
    let inner_page = p
        .history(&inner_repo, &query(HistoryScope::Repository, 10), &ctx(&ws))
        .unwrap();
    assert_eq!(inner_page.revisions.len(), 1);
    let outer = p
        .history(&probe(&ws), &query(HistoryScope::Repository, 10), &ctx(&ws))
        .unwrap();
    assert!(!outer.revisions.iter().any(|r| r.subject == "inner only"));
}

#[test]
fn a_large_history_is_read_a_page_at_a_time() {
    let (_t, ws, p) = setup();
    // 2,000 commits through fast-import (quick, no working tree writes).
    let mut stream = String::new();
    let head = git(&ws, &["rev-parse", "HEAD"]).trim().to_owned();
    for i in 0..2_000 {
        let message = format!("commit {i}");
        stream.push_str(&format!(
            "commit refs/heads/main\ncommitter t <t@example.invalid> {} +0000\ndata {}\n{}\n",
            1_700_000_000 + i,
            message.len(),
            message
        ));
        if i == 0 {
            stream.push_str(&format!("from {head}\n"));
        }
        let body = format!("{i}\n");
        stream.push_str(&format!(
            "M 644 inline big.txt\ndata {}\n{}\n",
            body.len(),
            body
        ));
    }
    let file = ws.join("..").join("stream");
    std::fs::write(&file, stream).unwrap();
    let file = file.to_string_lossy().into_owned();
    std::process::Command::new("sh")
        .current_dir(&ws)
        .args(["-c", &format!("git fast-import --quiet < '{file}'")])
        .status()
        .unwrap();
    git(&ws, &["reset", "-q", "--hard", "main"]);
    let repo = probe(&ws);
    let first = p
        .history(
            &repo,
            &query(HistoryScope::Repository, 1_000_000),
            &ctx(&ws),
        )
        .unwrap();
    assert_eq!(
        first.revisions.len(),
        ide_vcs::history::MAX_PAGE,
        "a page is bounded whatever is asked"
    );
    let (all, pages) = all_pages(&p, &repo, query(HistoryScope::Repository, 200));
    assert_eq!(all.revisions.len(), 2_001);
    assert_eq!(pages, 11);
    let graph = all.graph.unwrap();
    assert!(graph.iter().all(|r| r.column == 0));
    let mut ids: Vec<&str> = all.revisions.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 2_001);
}

/// Contract 1.1: the history of a range of lines follows the lines as
/// lines above them are added, lists only the revisions that changed
/// them, pages, and refuses an invalid range.
#[test]
fn a_line_range_history_follows_the_lines() {
    let (_t, ws, p) = setup();
    assert!(p.offer().has(Capability::LineHistory));
    commit(
        &ws,
        "s.rs",
        "fn a() {\n    1\n}\nfn b() {\n    1\n}\n",
        "add a and b",
    );
    commit(
        &ws,
        "s.rs",
        "fn a() {\n    2\n}\nfn b() {\n    1\n}\n",
        "change a",
    );
    commit(
        &ws,
        "s.rs",
        "fn a() {\n    2\n}\nfn b() {\n    2\n}\n",
        "change b",
    );
    commit(
        &ws,
        "s.rs",
        "// top\n\nfn a() {\n    3\n}\nfn b() {\n    2\n}\n",
        "change a again, with a header",
    );
    let repo = probe(&ws);
    let lines = |start, end| HistoryScope::Lines {
        path: ws.join("s.rs"),
        start,
        end,
        name: "a".into(),
    };
    let (page, pages) = all_pages(&p, &repo, query(lines(3, 5), 1));
    let subjects: Vec<&str> = page.revisions.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(
        subjects,
        ["change a again, with a header", "change a", "add a and b"]
    );
    assert_eq!(pages, 3);
    assert!(page.graph.is_none());
    let (page, _) = all_pages(&p, &repo, query(lines(6, 8), 50));
    let subjects: Vec<&str> = page.revisions.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, ["change b", "add a and b"]);
    for (start, end) in [(0, 2), (5, 4), (1, 1 + ide_vcs::history::MAX_HISTORY_LINES)] {
        let err = p
            .history(&repo, &query(lines(start, end), 10), &ctx(&ws))
            .unwrap_err();
        assert!(matches!(err, VcsError::Refused(_)), "{err:?}");
    }
}

/// P4E-004: one question says how often every file changed, under the name
/// that it has now.
#[test]
fn files_are_counted_by_how_often_they_changed() {
    let (_t, ws, p) = setup();
    assert!(p.offer().has(Capability::ChangeCounts));
    let ask = |folder: &Path, since, max_revisions| ide_vcs::ChangeCountQuery {
        folder: folder.to_path_buf(),
        since,
        max_revisions,
        max_files: 3,
    };
    let first = p.change_counts(&probe(&ws), &ask(&ws, 0, 10), &ctx(&ws));
    let first = first.unwrap();
    assert_eq!(first.files, [(ws.join("README.md"), 1)]);
    assert_eq!((first.revisions, first.large, first.more), (1, 0, false));

    let text = |n: u32| format!("one\ntwo\nthree\nfour\nfive\n{n}\n");
    commit(&ws, "src/old name.rs", &text(1), "first");
    commit(&ws, "src/old name.rs", &text(2), "second");
    git(&ws, &["mv", "src/old name.rs", "src/new.rs"]);
    commit(&ws, "src/new.rs", &text(3), "moved and changed");
    commit(&ws, "src/old name.rs", "another file\n", "the name again");
    commit(&ws, "docs/a.md", "a\n", "words");
    for n in 0..4 {
        write(&ws.join(format!("src/{n}.rs")), "x\n");
    }
    commit(&ws, "src/new.rs", &text(4), "five at once");
    let repo = probe(&ws);
    let ask = |folder: &Path, since, max| {
        p.change_counts(&repo, &ask(folder, since, max), &ctx(&ws))
            .unwrap()
    };
    let all = ask(&ws, 0, 10);
    let at = |name: &str| name.split('/').fold(ws.clone(), |p, n| p.join(n));
    let expected = [
        ("README.md", 1),
        ("docs/a.md", 1),
        ("src/new.rs", 3),
        ("src/old name.rs", 1),
    ];
    assert_eq!(all.files, expected.map(|(n, c)| (at(n), c)));
    assert_eq!((all.revisions, all.large), (6, 1));
    assert!(!all.more && !all.cut && all.oldest.is_some());

    let docs = ask(&ws.join("docs"), 0, 10);
    assert_eq!(docs.files, [(at("docs/a.md"), 1)]);
    let newest = ask(&ws, 0, 2);
    assert!(newest.more);
    assert_eq!(newest.files, [(at("docs/a.md"), 1)]);
    let later = ask(&ws, all.oldest.unwrap() + 1_000_000, 10);
    assert_eq!((later.revisions, later.files.len()), (0, 0));

    // A copy without the older history says so.
    let url = format!("file://{}", ws.display());
    let copy = ws.parent().unwrap().join("copy");
    git(
        &ws,
        &[
            "clone",
            "-q",
            "--depth",
            "2",
            &url,
            &copy.display().to_string(),
        ],
    );
    let cut = p.change_counts(
        &probe(&copy),
        &ide_vcs::ChangeCountQuery {
            folder: copy.clone(),
            since: 0,
            max_revisions: 10,
            max_files: 3,
        },
        &ctx(&copy),
    );
    assert!(cut.unwrap().cut);
}
