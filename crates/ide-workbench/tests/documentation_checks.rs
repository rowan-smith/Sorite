//! What the window of Sorite Documentation shows of a project (P4E-008).
//! No window.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documentation_checks::{Doing, EXTENSION};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::documentation_checks::{
    DocumentationModel, List, NewRecord, about, notes, summary,
};

fn write(root: &Path, name: &str, text: &str) {
    let path = name.split('/').fold(root.to_path_buf(), |p, n| p.join(n));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

struct Fixture {
    ide: Ide,
    root: PathBuf,
    model: DocumentationModel,
    _dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = root.join("shop");
        write(
            &root,
            "README.md",
            "# Shop\n\n[gone](gone.md) [top](/top.md) [web](https://example.invalid)\n",
        );
        write(
            &root,
            "src/order.ts",
            "/**\n * Adds.\n * @param basket what\n * @param gone what\n */\nexport function total(basket: number[], rebate: number) {}\nexport function count() {}\n",
        );
        write(&root, "src/gift.ts", "export class Gift {}\n");
        write(&root, "lib/tea.ts", "export const brew = () => 1;\n");
        write(&root, "adr/0001-a.md", "# 0001: A\n\n- Status: Accepted\n");
        write(&root, "adr/0002-b.md", "# 0002: B\n\n- Status: Proposed\n");
        write(&root, "adr/0002-c.md", "# 0002: C\n");
        let config = ConfigPaths::at(dir.path().join("config"));
        let mut ide = Ide::new(IdeOptions::new(config));
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        ide.check_documentation().unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        while ide.checking_documentation() != Doing::Nothing {
            assert!(Instant::now() < end);
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(5));
        }
        Self {
            ide,
            root,
            model: DocumentationModel::default(),
            _dir: dir,
        }
    }

    fn said(&mut self, list: List) -> Vec<String> {
        self.model.list = list;
        self.model.view(&self.ide);
        let line = |l: &ide_workbench::model::documentation_checks::Line| {
            format!("{}{}: {}", " ".repeat(l.level - 1), l.name, l.more)
        };
        self.model.lines().iter().map(line).collect()
    }
}

#[test]
fn each_figure_leads_to_its_findings() {
    let mut f = Fixture::new();
    let (checked, past, _) = f.ide.documentation_check().unwrap();
    let (checked, past) = (checked.clone(), past.cloned().unwrap());
    let figures = f.model.figures(&f.ide, &checked, Some(&past));
    let said: Vec<String> = (figures.iter())
        .map(|f| format!("{}: {}, {}", f.name, f.value, f.from))
        .collect();
    assert_eq!(
        said,
        [
            "Broken links: 1, of 3 in 4 pages",
            "Documented: 25 %, 1 of 4 that others can use",
            "Do not fit: 1 description, other parameters than the function",
            "Signature changed: 0 functions, after their documentation",
            "Decisions: 3 records, 1 proposed",
            "Changes: Not known, no history",
        ]
    );
    assert_eq!(f.said(List::Links), ["gone.md: in README.md:3"]);
    assert_eq!(
        about(List::Links, &checked, None).unwrap(),
        "1 link to the web is not tried. 1 link begins with / and no file is there. A site \
         decides where that is."
    );
    assert_eq!(
        f.said(List::Parameters),
        ["total: describes gone, not there; does not describe rebate  order.ts"]
    );
    assert_eq!(
        f.said(List::Records),
        [
            "2  B: number is there twice, Proposed",
            "2  C: number is there twice, Without a state",
            "1  A: Accepted"
        ]
    );
    assert_eq!(f.said(List::Outdated), [""; 0]);
    assert!(summary(&checked).ends_with(": 4 pages and 3 files of code."));
    assert_eq!(
        notes(&checked, Some(&past)),
        ["Nothing here is under version control."]
    );
}

#[test]
fn what_lacks_documentation_opens_by_folder_and_file() {
    let mut f = Fixture::new();
    assert_eq!(
        f.said(List::Missing),
        ["src: 2 of 3 without", "lib: 1 of 1 without"]
    );
    let line = f.model.lines()[0].clone();
    f.model.toggle(&line);
    f.said(List::Missing);
    let line = f.model.lines()[2].clone();
    f.model.toggle(&line);
    assert_eq!(
        f.said(List::Missing),
        [
            "src: 2 of 3 without",
            " gift.ts: 1 of 1 without",
            " order.ts: 1 of 2 without",
            "  count: function, line 7",
            "lib: 1 of 1 without",
        ]
    );
    let go = f.model.lines()[3].go.clone();
    assert_eq!(go, Some((f.root.join("src").join("order.ts"), 7)));
    f.model.filter = "LIB".into();
    assert_eq!(f.said(List::Missing), ["lib: 1 of 1 without"]);

    let (checked, past, _) = f.ide.documentation_check().unwrap();
    let text = f.model.markdown(checked, past.map(|p| &**p));
    assert!(text.contains("1 of 4 declarations that others can use have documentation, 25 %."));
    assert!(
        text.contains("| `README.md:3` | No file or folder `gone.md` (relative to this file) |")
    );
    assert!(text.contains("| `lib/tea.ts:1` | `brew` |"), "{text}");

    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.said(List::Missing).is_empty());
}

#[test]
fn a_new_record_shows_what_it_will_be() {
    let f = Fixture::new();
    let mut new = NewRecord::new(&f.ide);
    assert_eq!(new.names, ["adr"]);
    assert_eq!(new.instead, ["None", "2  B", "1  A"]);
    assert!(new.draft().is_none() && new.why.is_none());
    new.title = "Use tea".into();
    new.instead_of = 2;
    new.refresh(&f.ide);
    assert_eq!(
        new.said().unwrap(),
        "Makes 0003-use-tea.md. Also changes 0001-a.md."
    );
    let text = &new.draft().unwrap().text;
    assert!(text.starts_with("# 0003: Use tea\n"), "{text}");
}
