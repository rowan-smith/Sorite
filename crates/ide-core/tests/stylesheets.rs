//! Style sheets of a folder (P4E-045): variables, classes and imports
//! across files, what nobody uses, and a rename that is reviewed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::stylesheets::{Class, EXTENSION, Kind, Known, Variable};
use ide_core::text::Selection;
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
            let mut events = self.ide.poll(Instant::now());
            events.extend(self.ide.wait_for_background(Duration::from_millis(5)));
            for event in events {
                if let IdeEvent::Notice(n) = event {
                    said.push(n.text().to_owned());
                }
            }
        }
        said
    }

    fn read(&mut self) -> Arc<Known> {
        self.ide.read_style_sheets().unwrap();
        self.wait(|ide| !ide.reading_style_sheets());
        assert_eq!(self.ide.style_sheets_failure(), None);
        Arc::clone(self.ide.style_sheets().unwrap())
    }

    fn rename(
        &mut self,
        name: &str,
        to: &str,
    ) -> Result<ide_core::transaction::EditProposal, String> {
        let known = Arc::clone(self.ide.style_sheets().unwrap());
        let n = known
            .all
            .variables
            .iter()
            .position(|v| v.name == name)
            .unwrap();
        self.ide.rename_style_variable(n, to)?;
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < end, "timed out");
            let mut events = self.ide.poll(Instant::now());
            events.extend(self.ide.wait_for_background(Duration::from_millis(5)));
            for event in events {
                if let IdeEvent::Notice(n) = event {
                    return Err(n.text().to_owned());
                }
            }
            if let Some(proposal) = self.ide.take_style_proposal() {
                return Ok(proposal);
            }
        }
    }
}

fn variable<'a>(known: &'a Known, name: &str) -> &'a Variable {
    let found = known.all.variables.iter().find(|v| v.name == name);
    found.unwrap_or_else(|| panic!("no {name}"))
}

fn class<'a>(known: &'a Known, name: &str) -> &'a Class {
    let found = known.all.classes.iter().find(|c| c.name == name);
    found.unwrap_or_else(|| panic!("no {name}"))
}

/// `file:line` of what is used.
fn users(known: &Known, v: &Variable) -> Vec<String> {
    let of = |u: &ide_core::stylesheets::Use| {
        format!(
            "{}:{} {}",
            known.all.files[u.at.file],
            u.at.line + 1,
            u.within
        )
    };
    v.uses.iter().map(|u| of(u).trim_end().to_owned()).collect()
}

const SITE: &[(&str, &str)] = &[
    (
        "css/tokens.css",
        ":root {\n  --blue: #3b82f6;\n  --brand: var(--blue);\n  --gap: 8px;\n  --old: 1;\n  --loop: var(--pool);\n  --pool: var(--loop);\n  --font-text: \"Inter\", sans-serif;\n}\n@media (prefers-color-scheme: dark) {\n  :root { --brand: #1d4ed8; }\n}\n",
    ),
    (
        "css/site.css",
        "@import './tokens.css';\n@import './gone.css';\n@import url(https://example.com/a.css);\n@layer base, parts;\n.card { color: var(--brand); margin: var(--gapp); padding: var(--own, 2px); }\n.btn-big, .btn-small { width: var(--width); }\n.lost { top: 0 }\n.named { top: 0 }\n",
    ),
    (
        "index.html",
        "<link rel=\"stylesheet\" href=\"css/site.css\">\n<p class=\"card\" style=\"--width: 3px\">\n",
    ),
    (
        "app.js",
        "const size = pick();\nel.className = `btn-${size}`;\nel.style.color = 'var(--brand)';\nconst named = 1;\n",
    ),
    ("node_modules/x/x.css", ".no { --no: 1 }"),
    ("dist/site.min.css", ".no { --no: 1 }"),
];

#[test]
fn variables_lead_to_their_values_and_uses() {
    let mut f = fixture(SITE);
    let known = f.read();
    assert!(
        !known
            .all
            .files
            .iter()
            .any(|f| f.contains("node_modules") || f.contains("min"))
    );
    let brand = variable(&known, "--brand");
    assert_eq!(brand.definitions.len(), 2);
    assert_eq!(
        (brand.kind, brand.worth.as_deref()),
        (Kind::Colour, Some("#3b82f6"))
    );
    assert_eq!(users(&known, brand), ["css/site.css:5 color", "app.js:3"]);
    assert_eq!(variable(&known, "--gap").kind, Kind::Size);
    assert_eq!(variable(&known, "--font-text").kind, Kind::Font);
    assert!(!variable(&known, "--old").is_used());
    // A value that is given by a page is a value; a mistake is told.
    assert!(!variable(&known, "--width").missing);
    assert!(variable(&known, "--gapp").missing);
    assert!(!variable(&known, "--own").missing);
    assert!(variable(&known, "--loop").circle && variable(&known, "--pool").circle);
    assert!(!brand.circle);
    // --gapp, --loop, --pool and gone.css.
    assert_eq!(known.all.problems(), 4);
}

#[test]
fn classes_lead_to_where_they_are_named() {
    let mut f = fixture(SITE);
    let known = f.read();
    let card = class(&known, "card");
    assert_eq!(known.all.files[card.uses[0].0.file], "index.html");
    assert_eq!((card.uses[0].0.line, card.uses[0].0.character), (1, 10));
    // A name that is made when the program runs can be both.
    for name in ["btn-big", "btn-small"] {
        let class = class(&known, name);
        assert!(class.uses.is_empty() && class.maybe.len() == 1);
        assert!(!known.all.is_unused(class));
    }
    assert!(known.all.is_unused(class(&known, "lost")));
    // The word is there, so nobody says that it is unused.
    assert_eq!(class(&known, "named").words.len(), 1);
    let site = known
        .all
        .sheets
        .iter()
        .find(|s| known.all.files[s.file] == "css/site.css");
    let site = site.unwrap();
    assert_eq!(known.all.files[site.loaded[0].file], "index.html");
    let imports: Vec<_> = site
        .imports
        .iter()
        .map(|i| (i.to.is_some(), i.missing))
        .collect();
    assert_eq!(imports, [(true, false), (false, true), (false, false)]);
    let layers: Vec<&str> = known.all.layers.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(layers, ["base", "parts"]);
}

#[test]
fn preprocessors_modules_and_tailwind_are_understood() {
    let mut f = fixture(&[
        ("scss/_palette.scss", "$tea: green !default;\n$ink: #111;\n"),
        (
            "scss/main.scss",
            "@use 'palette' as p;\n$ink: #222;\n@mixin box($size) { width: $size; }\n.menu { color: p.$tea; top: p.$ink; left: $ink; &-item { top: $nowhere; } }\n",
        ),
        ("ui/Card.module.css", ".big-one { top: 0 } .off { top: 0 }"),
        (
            "ui/Card.tsx",
            "import s from './Card.module.css';\nexport const C = () => <p className={s.bigOne + ' off menu-item'}/>;",
        ),
        (
            "app.css",
            "@theme { --color-tea: green; --radius-card: 4px; }",
        ),
        ("a.html", "<p class=\"md:bg-tea/50 rounded-card x\">"),
        (
            "B.vue",
            "<template><p class=\"own\"/></template>\n<style scoped>\n.own { top: 0 }\n.card { top: 0 }\n</style>\n",
        ),
        ("C.vue", "<template><p class=\"card\"/></template>"),
    ]);
    let known = f.read();
    let tea = variable(&known, "$tea");
    assert_eq!(users(&known, tea), ["scss/main.scss:4 color"]);
    let inks: Vec<_> = known
        .all
        .variables
        .iter()
        .filter(|v| v.name == "$ink")
        .collect();
    let used: Vec<_> = inks.iter().map(|v| users(&known, v)).collect();
    assert_eq!(used, [["scss/main.scss:4 top"], ["scss/main.scss:4 left"]]);
    // What a mixin takes and what is nowhere is not guessed at.
    assert!(
        !known
            .all
            .variables
            .iter()
            .any(|v| v.name == "$size" || v.name == "$nowhere")
    );
    assert_eq!(class(&known, "menu-item").uses.len(), 1);
    assert_eq!(class(&known, "big-one").uses.len(), 1);
    // A name of a module is not used by its plain name.
    assert!(class(&known, "off").uses.is_empty());
    let names = |v: &Variable| v.utilities.iter().map(|u| u.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(variable(&known, "--color-tea")), ["md:bg-tea/50"]);
    assert_eq!(names(variable(&known, "--radius-card")), ["rounded-card"]);
    // Scoped styles hold for their component only.
    assert_eq!(class(&known, "own").uses.len(), 1);
    let card = class(&known, "card");
    assert!(card.uses.is_empty());
    assert_eq!((card.rules[0].at.line, card.rules[0].at.character), (3, 0));
}

#[test]
fn a_rename_is_everywhere_and_reviewed() {
    let mut f = fixture(SITE);
    f.read();
    let proposal = f.rename("--brand", "accent").unwrap();
    assert_eq!(proposal.title, "Rename --brand to --accent");
    assert_eq!(proposal.changes.len(), 3);
    // Nothing is changed before the person says so.
    let read = |f: &Fixture, n: &str| std::fs::read_to_string(f.root.join(n)).unwrap();
    assert!(read(&f, "css/site.css").contains("--brand"));
    f.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    let text = |f: &Fixture, name: &str| {
        let path = f.root.join(name);
        let doc = f.ide.documents().find(|d| d.path == path);
        doc.map(|d| d.text.text()).unwrap()
    };
    assert!(text(&f, "css/tokens.css").contains("--accent: var(--blue);"));
    assert!(text(&f, "css/tokens.css").contains(":root { --accent: #1d4ed8; }"));
    assert!(text(&f, "css/site.css").contains("color: var(--accent);"));
    assert!(text(&f, "app.js").contains("'var(--accent)'"));
    // What was read is older than the files now.
    assert!(f.ide.style_sheets_outdated());
    assert!(
        f.rename("--gap", "--space")
            .unwrap_err()
            .contains("Read them again")
    );
    f.read();
    assert!(
        f.rename("--gap", "--blue")
            .unwrap_err()
            .contains("there already")
    );
    assert!(f.rename("--gap", "a b").unwrap_err().contains("letters"));
    // A file that changed on the disk stops it.
    let mut f = fixture(SITE);
    f.read();
    std::fs::write(f.root.join("css/tokens.css"), "/* new */").unwrap();
    let why = f.rename("--old", "--new").unwrap_err();
    assert!(why.contains("changed") || why.contains("Read"), "{why}");
}

#[test]
fn a_rename_keeps_to_its_sheet_and_to_what_is_sure() {
    let mut f = fixture(&[
        (
            "a.less",
            "@w: 1px;\r\n@é: 2;\r\n.a { width: @w; height: ~\"@{w}\"; }\r\n",
        ),
        ("b.less", "@w: 2px; .b { width: @w }"),
        ("c.scss", "$size: 1; @mixin box($size) { width: $size; }"),
    ]);
    f.read();
    let proposal = f.rename("@w", "@wide").unwrap();
    assert_eq!(proposal.changes.len(), 1);
    f.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    let doc = f
        .ide
        .documents()
        .find(|d| d.path.ends_with("a.less"))
        .unwrap();
    let text = doc.text.text().replace('\r', "");
    assert_eq!(
        text,
        "@wide: 1px;\n@é: 2;\n.a { width: @wide; height: ~\"@{wide}\"; }\n"
    );
    f.read();
    assert!(f.rename("$size", "$s").unwrap_err().contains("argument"));
}

#[test]
fn the_caret_asks_and_off_means_gone() {
    let mut f = fixture(SITE);
    let path = f.root.join("css/site.css");
    let doc = f.ide.open_file(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let ask = |f: &mut Fixture, what: &str| {
        let at = text.find(what).unwrap() + 2;
        f.ide.set_selection(doc, Selection::caret(at));
        f.ide.ask_style_sheets(doc).unwrap();
        let said = f.wait(|ide| !ide.reading_style_sheets());
        (f.ide.take_wanted_style(), said)
    };
    let (wanted, _) = ask(&mut f, "--brand");
    let wanted = wanted.unwrap();
    assert_eq!(
        (wanted.name.as_str(), wanted.variables.len()),
        ("--brand", 1)
    );
    let (wanted, _) = ask(&mut f, ".card");
    assert_eq!(wanted.unwrap().classes.len(), 1);
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.style_sheets().is_none());
    assert!(f.ide.read_style_sheets().is_err());
    assert!(f.ide.ask_style_sheets(doc).is_err());
}

/// A sheet that was made small is one line. Its places are right, also
/// after characters that are more than one byte, and are found in time.
#[test]
fn a_sheet_in_one_line_is_read_and_renamed() {
    let rules = ".é{content:'😀';color:var(--brand)}".repeat(20_000);
    let sheet = format!(":root{{--brand:#fff}}{rules}");
    let mut f = fixture(&[("min.css", &sheet)]);
    let known = f.read();
    let uses = &variable(&known, "--brand").uses;
    assert_eq!(uses.len(), 20_000);
    let last = &uses[19_999].at;
    let begin = sheet.rfind("--brand").unwrap();
    assert_eq!(last.bytes.start, begin);
    let units = sheet[..begin].encode_utf16().count();
    assert_eq!((last.line, last.character as usize), (0, units));
    let proposal = f.rename("--brand", "ink").unwrap();
    assert_eq!(proposal.changes[0].edits.len(), 20_001);
}
