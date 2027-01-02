//! Sorite Accessibility Lens in the core (P4E-046): findings of open files
//! beside those of others, a look at a folder, and changes that are
//! reviewed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::accessibility::{Audit, Change, EXTENSION, SOURCE, VIEW};
use ide_core::config::ConfigPaths;
use ide_core::documents::{DocumentId, Severity};
use ide_core::text::{EditCommand, Selection};
use ide_core::transaction::EditProposal;
use ide_core::{Ide, IdeEvent, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("site");
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

impl Fixture {
    fn wait(&mut self, done: impl Fn(&Ide) -> bool) -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(20);
        let mut said = Vec::new();
        while !done(&self.ide) {
            assert!(Instant::now() < end, "timed out");
            said.extend(self.step());
        }
        said
    }

    fn step(&mut self) -> Vec<String> {
        let mut events = self.ide.poll(Instant::now());
        events.extend(self.ide.wait_for_background(Duration::from_millis(5)));
        let said = events.into_iter().filter_map(|e| match e {
            IdeEvent::Notice(n) => Some(n.text().to_owned()),
            _ => None,
        });
        said.collect()
    }

    fn open(&mut self, name: &str) -> DocumentId {
        self.ide.open_file(&self.root.join(name)).unwrap()
    }

    /// Of a file that is open.
    fn text(&self, name: &str) -> String {
        let doc = self.ide.documents().find(|d| d.path.ends_with(name));
        doc.unwrap().text.text()
    }

    fn audit(&mut self) -> Arc<Audit> {
        self.ide.audit_accessibility().unwrap();
        self.wait(|ide| !ide.auditing_accessibility());
        assert_eq!(self.ide.accessibility_failure(), None);
        Arc::clone(self.ide.accessibility_audit().unwrap())
    }

    /// Ask for a change of the first finding of `rule` in the last look.
    fn change(&mut self, rule: &str, change: Change) -> Result<EditProposal, String> {
        let audit = Arc::clone(self.ide.accessibility_audit().unwrap());
        let (file, told) = audit.findings().find(|(_, t)| t.rule.id == rule).unwrap();
        let at = (told.line, told.character);
        (self.ide).change_accessibility(&file.path, told.rule, at, change)?;
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < end, "timed out");
            if let Some(said) = self.step().into_iter().next() {
                return Err(said);
            }
            if let Some(proposal) = self.ide.take_accessibility_proposal() {
                return Ok(proposal);
            }
        }
    }
}

/// `line rule` of what is among the problems of an open file.
fn shown(ide: &Ide, id: DocumentId) -> Vec<String> {
    let doc = ide.document(id).unwrap();
    let ours = (doc.diagnostics.iter()).filter(|d| d.source.as_deref() == Some(SOURCE));
    ours.map(|d| {
        let line = doc.text.char_to_line(d.range.start) + 1;
        let sign = match d.severity {
            Severity::Warning => "",
            _ => "?",
        };
        format!("{line}{sign} {}", d.code.as_deref().unwrap_or(""))
    })
    .collect()
}

fn told(audit: &Audit) -> Vec<String> {
    (audit.findings())
        .map(|(file, t)| {
            let sign = if t.sure { "" } else { "?" };
            let new = if t.new { " new" } else { "" };
            format!("{}:{}{sign} {}{new}", file.label, t.line + 1, t.rule.id)
        })
        .collect()
}

const PAGE: &str = "<!doctype html>\n<html lang=\"en\">\n<head><title>A</title></head>\n<body>\n  <img src=\"a.png\">\n  <p tabindex=\"2\">é</p>\n</body>\n</html>\n";

#[test]
fn open_files_say_what_is_wrong_while_they_are_written() {
    let mut f = fixture(&[
        ("index.html", PAGE),
        (
            "App.tsx",
            "export const App = () => (\n  <button><svg /></button>\n);\n",
        ),
        ("a.css", "a {}\n"),
    ]);
    let (page, app, other) = (f.open("index.html"), f.open("App.tsx"), f.open("a.css"));
    f.wait(|ide| !shown(ide, page).is_empty() && !shown(ide, app).is_empty());
    assert_eq!(shown(&f.ide, page), ["5 image-alt", "6? tab-order"]);
    assert_eq!(shown(&f.ide, app), ["2 button-name"]);
    assert!(shown(&f.ide, other).is_empty());

    // What is typed is looked at again.
    let at = PAGE.find(" src=").unwrap();
    f.ide.set_selection(page, Selection::caret(at));
    f.ide
        .edit(page, EditCommand::Insert(" alt=\"A cat\"".into()));
    f.wait(|ide| shown(ide, page) == ["6? tab-order"]);

    // The settings count, and the kind of finding is described.
    f.ide
        .suppress_inspection("Accessibility/tab-order", "")
        .unwrap();
    f.wait(|ide| shown(ide, page).is_empty());
    let info = (f.ide).inspection_info(Some(SOURCE), Some("image-alt"), None);
    assert_eq!(
        info.docs.as_deref(),
        Some("https://sorite.dev/guides/accessibility-lens#image-alt")
    );

    // Off: nothing of it is left.
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(shown(&f.ide, app).is_empty());
    assert!(f.ide.audit_accessibility().is_err());
    assert!(!f.ide.presentation().views().iter().any(|v| v.id == VIEW));
}

#[test]
fn a_fix_is_offered_at_the_caret() {
    let mut f = fixture(&[("index.html", PAGE)]);
    let id = f.open("index.html");
    f.wait(|ide| !shown(ide, id).is_empty());
    let at = PAGE.find("img").unwrap() + 1;
    f.ide.set_selection(id, Selection::caret(at));
    let (rule, line, _) = f.ide.accessibility_at_caret(id).unwrap();
    assert_eq!((rule.id, line), ("image-alt", 4));
    f.ide.request_code_actions(id).unwrap();
    f.wait(|ide| ide.code_actions().is_some());
    let actions = f.ide.code_actions().unwrap();
    assert_eq!(actions[0].title, "It Is Decoration: Write alt=\"\"");
    let chosen = f.ide.choose_code_action(0).unwrap();
    let [IdeEvent::Review(proposal)] = &chosen[..] else {
        panic!("{chosen:?}");
    };
    assert_eq!(proposal.explanation, "From Sorite Accessibility Lens");
    f.ide.apply_proposal(proposal, &|_, _| true).unwrap();
    f.wait(|ide| shown(ide, id) == ["6? tab-order"]);
}

#[test]
fn a_folder_is_looked_at_and_compared() {
    let mut f = fixture(&[
        ("index.html", PAGE),
        (
            "src/Card.vue",
            "<template><div>\n  <img src=\"b.png\">\n</div></template>\n",
        ),
        ("src/List.jsx", "export const L = () => <input />;\n"),
        ("node_modules/x/a.html", "<img>"),
        ("good.html", "<p>Good</p>\n"),
        ("legacy/old.html", "<img src=\"c.png\">\n"),
        (
            ".sorite/inspections.toml",
            "[[suppress]]\nrule = \"Accessibility/image-alt\"\npath = \"legacy/**\"\n",
        ),
    ]);
    let first = f.audit();
    assert_eq!(
        told(&first),
        [
            "index.html:5 image-alt",
            "index.html:6? tab-order",
            "src/Card.vue:2 image-alt",
            "src/List.jsx:1 field-label",
        ]
    );
    assert_eq!(first.hidden, 1);
    assert_eq!(first.looked.values().sum::<usize>(), 5);
    assert!(first.before.is_none());

    // A line above moves it: it is not new.
    let page = f.root.join("index.html");
    let moved = PAGE.replace("<body>", "<body>\n  <h1>A</h1>");
    std::fs::write(&page, moved.replace("  <img src=\"a.png\">\n", "")).unwrap();
    let card = f.root.join("src/Card.vue");
    std::fs::write(
        &card,
        "<template><div>\n  <img src=\"b.png\">\n  <a href=\"/\"></a>\n</div></template>\n",
    )
    .unwrap();
    let second = f.audit();
    assert!(told(&second).contains(&"src/Card.vue:3 link-name new".to_owned()));
    let before = second.before.as_ref().unwrap();
    assert_eq!(before.new, 1);
    assert_eq!(
        before.gone,
        [(
            "index.html".to_owned(),
            "image-alt",
            "<img src=\"a.png\">".to_owned()
        )]
    );

    let report = second.report("a day");
    assert!(report.contains("version 1 of its rules"));
    assert!(
        report.contains("- src/Card.vue:3: Nothing says where this link leads"),
        "{report}"
    );
    assert!(report.contains("no statement that a page is accessible"));
    let id = f.ide.open_accessibility_report("a day").unwrap();
    assert_eq!(f.ide.document(id).unwrap().text.text(), report);
}

#[test]
fn a_finding_is_fixed_or_allowed_from_the_look() {
    let mut f = fixture(&[
        ("index.html", PAGE),
        ("A.jsx", "export const A = ({ ok }) => ok && <input />;\n"),
    ]);
    f.audit();
    let fix = f.change("image-alt", Change::Fix(0)).unwrap();
    f.ide.apply_proposal(&fix, &|_, _| true).unwrap();
    let page = f.text("index.html");
    assert!(page.contains("<img alt=\"\" src=\"a.png\">"), "{page}");

    // The same place is not there any more.
    let why = f.change("image-alt", Change::Fix(0)).unwrap_err();
    assert!(why.contains("Look again"), "{why}");

    assert!(f.change("field-label", Change::Allow(" ".into())).is_err());
    let allow = f.change(
        "field-label",
        Change::Allow("The form around it names it".into()),
    );
    f.ide.apply_proposal(&allow.unwrap(), &|_, _| true).unwrap();
    let app = f.text("A.jsx");
    assert!(
        app.contains("<input /* a11y-ignore field-label: The form around it names it */ />"),
        "{app}"
    );
    let audit = f.audit();
    let allowed = audit.findings().find(|(_, t)| t.rule.id == "field-label");
    assert_eq!(
        allowed.unwrap().1.allowed.as_deref(),
        Some("The form around it names it")
    );
    let id = f.open("A.jsx");
    f.wait(|ide| !ide.has_pending_syntax());
    assert!(shown(&f.ide, id).is_empty());
}
