//! Gitignore Generator (P4E-029): templates for what a folder holds, what
//! their rules would hide, the change for review, and testing paths.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::ignore_files::{EXTENSION, Effect, GENERATE, TEST};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

struct Work {
    _dir: tempfile::TempDir,
    ide: Ide,
    root: PathBuf,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir.parent().unwrap())
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

impl Work {
    /// A folder with `files`, of which `tracked` are in a repository.
    fn new(files: &[(&str, &str)], tracked: Option<&[&str]>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("work");
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        if let Some(tracked) = tracked {
            git(&root, &["init", "-q"]);
            for path in tracked {
                git(&root, &["add", "-f", path]);
            }
        }
        fs::create_dir_all(base.join("config")).unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        ide.request_file_list().unwrap();
        let mut work = Self {
            _dir: dir,
            ide,
            root,
        };
        work.until("the files", Ide::file_list_ready);
        work
    }

    fn until(&mut self, what: &str, ready: impl Fn(&Ide) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !ready(&self.ide) {
            assert!(Instant::now() < end, "{what} did not come");
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn effect(&mut self) -> Effect {
        self.until("the effect", |ide| ide.ignore_effect().is_some());
        (**self.ide.ignore_effect().unwrap()).clone()
    }

    /// Accept the change for the file of `dir`. It is then an edit in the
    /// editor, like any other.
    fn apply(&mut self, dir: &str, ids: &[&str]) {
        let dir = self.root.join(dir);
        let proposal = self.ide.propose_ignore_file(&dir, ids).unwrap();
        self.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    }

    fn save(&mut self) {
        let open: Vec<_> = self.ide.documents().map(|d| d.id).collect();
        for doc in open {
            self.ide.save(doc).unwrap();
        }
    }
}

#[test]
fn the_files_say_which_templates_and_places() {
    let mut w = Work::new(
        &[
            ("Cargo.toml", ""),
            ("web/package.json", "{}"),
            ("web/src/a.ts", ""),
            ("docs/a.md", ""),
        ],
        Some(&[]),
    );
    let root = w.root.clone();
    let asked: Vec<_> = w
        .ide
        .ignore_suggestions(&root)
        .iter()
        .map(|(t, by)| (t.id, by.clone()))
        .collect();
    assert_eq!(
        asked,
        [
            ("rust", "Cargo.toml".to_owned()),
            ("node", "web/package.json".to_owned())
        ]
    );
    let below = w.ide.ignore_suggestions(&root.join("web"));
    assert_eq!((below.len(), below[0].1.as_str()), (1, "package.json"));
    let places: Vec<_> = w
        .ide
        .ignore_places()
        .iter()
        .map(|p| (p.label.clone(), p.exists))
        .collect();
    assert_eq!(
        places,
        [
            (".gitignore".to_owned(), false),
            ("web/.gitignore".to_owned(), false)
        ]
    );
    // A file of its own where the project is.
    w.ide.request_file_list().unwrap();
    w.ide
        .propose_ignore_file(&root.join("web"), &["node"])
        .unwrap();
    assert!(!root.join("web/.gitignore").exists(), "only proposed");
    w.apply("web", &["node"]);
    w.save();
    let text = fs::read_to_string(root.join("web/.gitignore")).unwrap();
    assert!(text.starts_with("# Node.js\nnode_modules/\n"));
}

#[test]
fn what_rules_would_hide_is_said_before_they_are_added() {
    let mut w = Work::new(
        &[
            ("App.csproj", ""),
            ("scripts/bin/run.sh", ""),
            ("scripts/bin/old.sh", ""),
            ("tools/obj/teapot.obj", ""),
            ("src/main.cs", ""),
        ],
        Some(&["scripts/bin/old.sh", "src/main.cs"]),
    );
    let root = w.root.clone();
    let before = git(&root, &["status", "--porcelain", "-uall"]);
    let added = w.ide.draft_ignore_file(&root, &["dotnet"]).unwrap();
    assert_eq!(added.added, 4);
    let effect = w.effect();
    assert_eq!(
        effect.hidden,
        ["scripts/bin/run.sh", "tools/obj/teapot.obj"]
    );
    assert_eq!(effect.tracked, ["scripts/bin/old.sh"]);
    assert_eq!((effect.hidden_count, effect.tracked_count), (2, 1));
    // Nothing was written, staged or untracked to find that out.
    assert_eq!(git(&root, &["status", "--porcelain", "-uall"]), before);

    // Git says the same of them afterwards.
    w.apply("", &["dotnet"]);
    w.save();
    let after = git(&root, &["status", "--porcelain", "-uall"]);
    let gone: Vec<_> = before
        .lines()
        .filter(|l| !after.lines().any(|a| a == *l))
        .map(|l| l[3..].to_owned())
        .collect();
    assert_eq!(gone, effect.hidden);
    assert!(after.contains("A  scripts/bin/old.sh"), "still tracked");

    // Another choice has another answer, and none is kept for the first.
    w.ide.draft_ignore_file(&root, &["macos"]).unwrap();
    assert!(w.ide.ignore_effect().is_none());
    assert_eq!(w.effect().hidden_count, 0);
    w.ide.clear_ignore_draft();
    assert!(w.ide.ignore_effect().is_none() && !w.ide.ignore_effect_coming());
}

#[test]
fn a_files_own_lines_and_line_ends_stay() {
    let own = "# mine\r\n*.log\r\n!keep.log\r\ntarget/";
    let mut w = Work::new(&[("Cargo.toml", ""), (".gitignore", own)], Some(&[]));
    let root = w.root.clone();
    let nothing = w.ide.propose_ignore_file(&root, &["rust"]);
    assert!(nothing.unwrap_err().contains("already"));
    w.apply("", &["rust", "macos"]);
    w.save();
    let text = fs::read_to_string(root.join(".gitignore")).unwrap();
    assert_eq!(
        text,
        format!("{own}\r\n\r\n# macOS\r\n.DS_Store\r\n._*\r\n")
    );
}

#[test]
fn an_open_file_is_added_to_as_it_is_and_undone_at_once() {
    let mut w = Work::new(&[("Cargo.toml", ""), (".gitignore", "*.log\n")], Some(&[]));
    let root = w.root.clone();
    let doc = w.ide.open_file(&root.join(".gitignore")).unwrap();
    w.ide.edit(doc, EditCommand::Insert("target/\n".into()));
    let added = w.ide.draft_ignore_file(&root, &["rust"]).unwrap();
    assert_eq!((added.added, added.present[0].line), (0, 1));
    w.ide.undo(doc);
    w.apply("", &["rust"]);
    let text = |w: &Work| w.ide.document(doc).unwrap().text.text().to_string();
    assert_eq!(text(&w), "*.log\n\n# Rust\ntarget/\n");
    w.ide.undo(doc);
    assert_eq!(text(&w), "*.log\n");
}

#[test]
fn paths_are_tested_with_the_rules_as_they_are_edited() {
    let mut w = Work::new(
        &[
            (".gitignore", "*.log\n"),
            ("sub/.gitignore", "!keep.log\n"),
            ("old.log", ""),
            ("plain.txt", ""),
        ],
        Some(&["old.log"]),
    );
    let root = w.root.clone();
    let ask = "a.log\nsub/keep.log\nold.log\n\nplain.txt\n./out/\n";
    let found = w.ide.test_ignore_rules(&root, ask).unwrap();
    let said: Vec<_> = found
        .iter()
        .map(|v| {
            let s = v.status.as_ref().unwrap();
            (v.path.as_str(), v.missing, s.ignored_by_rule, s.tracked)
        })
        .collect();
    assert_eq!(
        said,
        [
            ("a.log", true, true, false),
            ("sub/keep.log", true, false, false),
            ("old.log", false, true, true),
            ("plain.txt", false, false, false),
            ("./out/", true, false, false),
        ]
    );
    let why = found[1].why.as_ref().unwrap();
    assert!(why.negated && why.source == root.join("sub/.gitignore") && why.line == 1);

    // Typed and not saved: the answer is of what is typed.
    let doc = w.ide.open_file(&root.join(".gitignore")).unwrap();
    w.ide.edit(doc, EditCommand::Insert("out/\n".into()));
    let found = w.ide.test_ignore_rules(&root, "out/\nout").unwrap();
    assert!(found[0].status.as_ref().unwrap().ignored_by_rule);
    // `out/` is for folders, and there is none that says so.
    assert!(!found[1].status.as_ref().unwrap().ignored_by_rule);
    for path in ["../x", "/etc/passwd", "a/../../b"] {
        assert!(w.ide.test_ignore_rules(&root, path).is_err(), "{path}");
    }
}

#[test]
fn outside_a_repository_it_does_not_guess() {
    let mut w = Work::new(&[("Cargo.toml", ""), ("target/a.txt", "")], None);
    let root = w.root.clone();
    assert_eq!(w.ide.draft_ignore_file(&root, &["rust"]).unwrap().added, 1);
    assert!(w.ide.ignore_effect().is_none() && !w.ide.ignore_effect_coming());
    let found = w.ide.test_ignore_rules(&root, "target/a.txt").unwrap();
    assert!(found[0].status.is_none() && found[0].why.is_none());
}

#[test]
fn off_it_has_no_commands_and_keeps_nothing() {
    let mut w = Work::new(&[("Cargo.toml", "")], Some(&[]));
    let root = w.root.clone();
    let there = |w: &Work| {
        [GENERATE, TEST]
            .iter()
            .filter(|id| w.ide.commands().get(id).is_some())
            .count()
    };
    assert_eq!(there(&w), 2);
    w.ide.draft_ignore_file(&root, &["rust"]).unwrap();
    w.effect();
    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert_eq!(there(&w), 0);
    assert!(w.ide.ignore_effect().is_none());
}

/// Run by hand: `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn how_long_it_takes_in_a_large_folder() {
    let names: Vec<_> = (0..20_000)
        .map(|n| format!("p{}/d{}/f{n}.cs", n % 200, n % 17))
        .collect();
    let mut files: Vec<_> = names.iter().map(|n| (n.as_str(), "")).collect();
    files.push(("App.csproj", ""));
    let mut w = Work::new(&files, Some(&["."]));
    let root = w.root.clone();
    let start = Instant::now();
    let places = w.ide.ignore_places().len();
    eprintln!("places ({places}): {:?}", start.elapsed());
    let start = Instant::now();
    w.ide.ignore_suggestions(&root);
    eprintln!("suggestions: {:?}", start.elapsed());
    let start = Instant::now();
    w.ide.draft_ignore_file(&root, &["dotnet", "node"]).unwrap();
    eprintln!("draft: {:?}", start.elapsed());
    let files = w.effect().files;
    eprintln!(
        "effect on {files} files, away from the window: {:?}",
        start.elapsed()
    );
}
