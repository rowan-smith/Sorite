//! P4E-008: links, documentation comments, decision records and what the
//! history says of them, on a project whose history is known.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documentation_checks::changelog::Kind;
use ide_core::documentation_checks::records::State;
use ide_core::documentation_checks::{CHECK, Checked, Doing, EXTENSION, FILE, Past, VIEW};
use ide_core::{Ide, IdeOptions};

/// `day` orders the revisions: they would all be of one second.
fn git(dir: &Path, day: u32, args: &[&str]) {
    let date = format!("2026-12-{day:02}T10:00:00Z");
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=Ann"])
        .args(["-c", "user.email=ann@example.invalid"])
        .args(["-c", "init.defaultBranch=main"])
        .args(["-c", "commit.gpgSign=false", "-c", "tag.gpgSign=false"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn at(root: &Path, name: &str) -> PathBuf {
    name.split('/').fold(root.to_path_buf(), |p, n| p.join(n))
}

fn write(root: &Path, name: &str, text: &str) {
    let path = at(root, name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

const FIRST: &str = "\
/// The total of `basket`.
pub fn total(basket: &[u32]) -> u32 {
    basket.iter().sum()
}

/// The cheapest.
pub fn cheapest(basket: &[u32]) -> Option<u32> {
    basket.iter().min().copied()
}

/// How many.
pub fn count(basket: &[u32]) -> usize {
    basket.len()
}

pub struct Basket;
fn hidden() {}
";

fn second() -> String {
    FIRST
        // Another signature, and the same documentation.
        .replace(
            "total(basket: &[u32])",
            "total(basket: &[u32], rebate: u32)",
        )
        // Another signature with new words.
        .replace(
            "/// The cheapest.\npub fn cheapest(basket: &[u32])",
            "/// The cheapest from `least` on.\npub fn cheapest(basket: &[u32], least: u32)",
        )
        // Another layout only.
        .replace("count(basket: &[u32])", "count(\n    basket: &[u32],\n)")
}

const PAGE: &str = "\
# Shop

[order](src/order.rs) [record](docs/adr/0001-use-rust.md#context) [web](https://example.invalid)
[gone](docs/gone.md) [no such heading](#nothing) [of a site](/img/a.png)

![](img/none.png)
";

const RECORD: &str = "# 0001: Use Rust\n\n- Status: Accepted\n- Date: 2026-12-01\n\n## Context\n\n## Decision\n\n## Consequences\n";

const INDEX: &str = "# Decisions\n\n| ADR | Decision | Status |\n|---|---|---|\n| [0001](./0001-use-rust.md) | Use Rust | Accepted |\n";

struct Fixture {
    ide: Ide,
    root: PathBuf,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = ide_core::workspace::canonicalize(dir.path())
            .unwrap()
            .join("shop");
        fs::create_dir_all(&root).unwrap();
        git(&root, 1, &["init", "-q"]);
        write(&root, "src/order.rs", FIRST);
        write(&root, "README.md", PAGE);
        write(&root, "docs/adr/0001-use-rust.md", RECORD);
        write(&root, "docs/adr/index.md", INDEX);
        // None of these is checked.
        write(&root, "vendor/README.md", "[gone](gone.md)\n");
        write(&root, "tests/order.rs", "pub fn helps() {}\n");
        write(&root, "src/made.rs", "// @generated\npub fn made() {}\n");
        git(&root, 1, &["add", "."]);
        git(&root, 1, &["commit", "-q", "-m", "feat: sell things"]);
        git(&root, 1, &["tag", "v1"]);
        write(&root, "src/order.rs", &second());
        git(
            &root,
            2,
            &["commit", "-q", "-am", "feat(order)!: give rebates"],
        );
        git(
            &root,
            3,
            &["commit", "-q", "--allow-empty", "-m", "Say more"],
        );
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
        ide.open_workspace(&root).unwrap();
        Self { ide, root, dir }
    }

    fn on() -> Self {
        let mut f = Self::new();
        f.ide.set_extension_enabled(EXTENSION, true).unwrap();
        f
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            self.ide.poll(Instant::now());
            if done(&mut self.ide) {
                return;
            }
            assert!(Instant::now() < end, "no {what}");
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn check(&mut self) -> (Checked, Past) {
        self.ide.check_documentation().unwrap();
        self.until("end", |ide| ide.checking_documentation() == Doing::Nothing);
        assert_eq!(self.ide.documentation_check_failure(), None);
        let (checked, past, _) = self.ide.documentation_check().unwrap();
        ((**checked).clone(), (**past.unwrap()).clone())
    }

    fn name(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.root).unwrap();
        path.to_string_lossy().replace('\\', "/")
    }
}

#[test]
fn links_comments_and_records_are_compared_with_what_is_there() {
    let mut f = Fixture::on();
    let (checked, _) = f.check();
    let broken: Vec<_> = (checked.broken.iter())
        .map(|l| (f.name(&l.path), l.line, l.dest.as_str()))
        .collect();
    let page = || "README.md".to_owned();
    assert_eq!(
        broken,
        [
            (page(), 3, "docs/gone.md"),
            (page(), 3, "#nothing"),
            (page(), 5, "img/none.png"),
        ]
    );
    assert_eq!((checked.pages, checked.links, checked.web), (3, 8, 1));
    assert_eq!(checked.from_top, 1, "a site decides where it is");

    let [code] = &checked.code[..] else {
        panic!("{:#?}", checked.code);
    };
    assert_eq!(f.name(&code.path), "src/order.rs");
    assert_eq!((code.public, code.documented), (4, 3));
    assert_eq!(code.missing[0].title, "Basket");
    assert!(checked.parameters.is_empty());

    let [record] = &checked.records[..] else {
        panic!("{:#?}", checked.records);
    };
    assert_eq!((record.number, record.state), (1, State::Accepted));
    assert_eq!(record.title, "Use Rust");
}

#[test]
fn a_signature_that_changed_after_its_documentation_is_found() {
    let mut f = Fixture::on();
    let (_, past) = f.check();
    // Neither the one with new words nor the one with a new layout.
    let [one] = &past.outdated[..] else {
        panic!("{:#?}", past.outdated);
    };
    assert_eq!((one.title.as_str(), one.line), ("total", 1));
    assert_eq!(one.before, "total(basket: &[u32]) -> u32");
    assert_eq!(one.now, "total(basket: &[u32], rebate: u32) -> u32");
    assert!(one.parameters);
    assert_eq!(one.documented.subject, "feat: sell things");
    let changed = one.changed.as_ref().unwrap();
    assert_eq!(changed.subject, "feat(order)!: give rebates");
    assert_eq!((past.compared, past.left), (1, 0));
    assert!(past.unknown.is_empty(), "{:?}", past.unknown);

    // With new words it is right again, saved or not.
    let doc = f.ide.open_file(&at(&f.root, "src/order.rs")).unwrap();
    f.ide
        .edit(doc, ide_core::text::EditCommand::Type("/// New.\n".into()));
    assert!(f.check().1.outdated.is_empty());

    // And a signature that is only being typed counts.
    write(
        &f.root,
        "src/late.rs",
        "/// Early.\npub fn late(a: u8) {}\n",
    );
    git(&f.root, 4, &["add", "src/late.rs"]);
    git(&f.root, 4, &["commit", "-q", "-m", "late"]);
    let doc = f.ide.open_file(&at(&f.root, "src/late.rs")).unwrap();
    let text = f.ide.document(doc).unwrap().text.text();
    let n = text.find("a: u8").unwrap();
    f.ide
        .set_selection(doc, ide_core::text::Selection::caret(n));
    f.ide
        .edit(doc, ide_core::text::EditCommand::Type("b: u8, ".into()));
    let (_, past) = f.check();
    let one = &past.outdated[0];
    assert_eq!(one.now, "late(b: u8, a: u8)");
    assert!(one.changed.is_none(), "in no revision yet");
}

#[test]
fn releases_have_what_their_tags_reach() {
    let mut f = Fixture::on();
    let (_, past) = f.check();
    let [of] = &past.releases[..] else {
        panic!("{:#?}", past.releases);
    };
    assert_eq!(
        (of.repository.as_path(), of.more),
        (f.root.as_path(), false)
    );
    let said: Vec<_> = (of.releases.iter())
        .map(|r| {
            let of = r.entries.iter().map(|e| (e.kind, e.text.as_str()));
            (r.name.as_deref(), of.collect::<Vec<_>>())
        })
        .collect();
    assert_eq!(
        said,
        [
            (
                None,
                vec![(Kind::Other, "Say more"), (Kind::Added, "give rebates")]
            ),
            (Some("v1"), vec![(Kind::Added, "sell things")]),
        ]
    );
    assert!(of.releases[0].entries[1].breaking);
}

#[test]
fn a_record_is_made_with_its_line_in_the_list_and_can_be_undone() {
    let mut f = Fixture::on();
    f.check();
    let folder = at(&f.root, "docs/adr");
    assert_eq!(f.ide.record_folders(), std::slice::from_ref(&folder));
    assert!(f.ide.draft_record(&folder, " ", None, "x").is_err());
    let outside = f.dir.path().join("other");
    assert!(f.ide.draft_record(&outside, "A", None, "x").is_err());

    let old = at(&f.root, "docs/adr/0001-use-rust.md");
    let day = "2027-01-02";
    let draft = (f.ide)
        .draft_record(&folder, "Use Rust 2024", Some(&old), day)
        .unwrap();
    assert_eq!(f.name(&draft.path), "docs/adr/0002-use-rust-2024.md");
    let others: Vec<_> = draft.others.iter().map(|p| f.name(p)).collect();
    assert_eq!(others, ["docs/adr/0001-use-rust.md", "docs/adr/index.md"]);
    let doc = f.ide.create_record(&draft).unwrap().unwrap();
    let text = |ide: &Ide, path: &Path| {
        let found = ide.editor_documents().find(|d| d.path == path);
        found.map(|d| d.text.text())
    };
    let made = f.ide.document(doc).unwrap().text.text();
    assert_eq!(made, draft.text);
    assert!(made.starts_with("# 0002: Use Rust 2024\n\n- Status: Proposed\n- Date: 2027-01-02\n"));
    let now = text(&f.ide, &old).unwrap();
    assert!(now.contains("- Status: Superseded by [0002](./0002-use-rust-2024.md)\n"));
    let index = text(&f.ide, &at(&f.root, "docs/adr/index.md")).unwrap();
    assert!(
        index.ends_with("| [0002](./0002-use-rust-2024.md) | Use Rust 2024 | Proposed |\n"),
        "{index}"
    );
    // Nothing was written.
    assert_eq!(fs::read_to_string(&old).unwrap(), RECORD);
    assert!(!draft.path.exists());
}

#[test]
fn a_project_says_what_is_not_checked_and_where_its_records_are() {
    let mut f = Fixture::on();
    write(&f.root, "why/1-a.md", "# A\n\nStatus: Rejected\n");
    write(
        &f.root,
        FILE,
        "exclude = [\"README.md\"]\nrecords = [\"why\"]\n",
    );
    let (checked, _) = f.check();
    assert!(checked.broken.is_empty() && checked.wrong.is_empty());
    let states: Vec<State> = checked.records.iter().map(|r| r.state).collect();
    assert_eq!(states, [State::Accepted, State::Rejected]);
    write(&f.root, FILE, "colour = 1\n");
    let (checked, _) = f.check();
    assert!(checked.wrong[0].1.contains("unknown field"));
    assert_eq!(checked.broken.len(), 3);
}

#[test]
fn without_history_the_files_are_checked_all_the_same() {
    let mut f = Fixture::new();
    fs::remove_dir_all(f.root.join(".git")).unwrap();
    let config = f.dir.path().join("other");
    f.ide = Ide::new(IdeOptions::new(ConfigPaths::at(config)));
    f.ide.open_workspace(&f.root).unwrap();
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    let (checked, past) = f.check();
    assert_eq!(checked.broken.len(), 3);
    assert!(past.outdated.is_empty() && past.releases.is_empty());
    assert_eq!(past.unknown.len(), 1);
}

#[test]
fn off_means_gone() {
    let mut f = Fixture::new();
    let known = |ide: &Ide| ide.commands().iter().any(|c| c.id == CHECK);
    let shown = |ide: &Ide| ide.presentation().views().iter().any(|v| v.id == VIEW);
    assert!(!f.ide.documentation_checks_on() && !known(&f.ide) && !shown(&f.ide));
    assert!(f.ide.check_documentation().is_err());
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert!(known(&f.ide) && shown(&f.ide));
    assert!(f.ide.documentation_check().is_none(), "nobody asked");
    f.check();
    f.ide.check_documentation().unwrap();
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.documentation_check().is_none() && !known(&f.ide) && !shown(&f.ide));
    assert_eq!(f.ide.checking_documentation(), Doing::Nothing);
}
