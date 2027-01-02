//! What the Code Health window shows of a project (P4E-004). No window.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::code_health::{EXTENSION, FILE, Health};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::code_health::{CodeHealthModel, Go, List, notes, summary};

fn function(name: &str, decisions: u32) -> String {
    let ifs: String = (1..decisions)
        .map(|n| format!("    if n == {n} {{ return {name}_{n}(); }}\n"))
        .collect();
    format!("pub fn {name}(n: u32) -> u32 {{\n{ifs}    0\n}}\n")
}

/// Code that is long enough to count when it is there twice.
fn rebate() -> String {
    let lines: String = (0..20)
        .map(|n| format!("    let step{n} = basket.part({n}) + rebate(step_{n}, {n});\n"))
        .collect();
    format!("fn rebate_of(basket: &Basket) {{\n{lines}}}\n")
}

struct Fixture {
    ide: Ide,
    root: PathBuf,
    model: CodeHealthModel,
    _dir: tempfile::TempDir,
}

fn write(root: &Path, name: &str, text: &str) {
    let path = name.split('/').fold(root.to_path_buf(), |p, n| p.join(n));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = root.join("shop");
        write(
            &root,
            "src/old.rs",
            &(function("old", 16) + &function("older", 30)),
        );
        write(&root, "src/cart.rs", &rebate());
        write(&root, "src/gift.rs", &format!("struct Gift;\n{}", rebate()));
        write(&root, "src/plain.rs", "pub fn plain() {}\n");
        let config = ConfigPaths::at(dir.path().join("config"));
        let mut ide = Ide::new(IdeOptions::new(config));
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        let model = CodeHealthModel::default();
        Self {
            ide,
            root,
            model,
            _dir: dir,
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Ide) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done(&self.ide) {
            assert!(Instant::now() < end, "no {what}");
            self.ide.wait_for_background(Duration::from_millis(5));
            self.ide.poll(Instant::now());
        }
    }

    fn measure(&mut self) -> Health {
        self.ide.measure_code_health().unwrap();
        self.until("measures", |ide| !ide.measuring_code_health());
        (**self.ide.code_health().unwrap().0).clone()
    }

    fn said(&mut self) -> Vec<String> {
        self.model.view(&self.ide);
        (self.model.lines().iter())
            .map(|l| format!("{}{}", "  ".repeat(l.level - 1), l.said()))
            .collect()
    }

    fn open(&mut self, n: usize) {
        let line = self.model.lines()[n].clone();
        self.model.toggle(&line);
    }
}

#[test]
fn files_open_to_what_is_in_them() {
    let mut f = Fixture::new();
    assert!(f.said().is_empty());
    f.measure();
    let all = [
        "src/old.rs, many decisions  src",
        "src/cart.rs, copied code  src",
        "src/gift.rs, copied code  src",
    ];
    assert_eq!(f.said(), all);
    f.open(1);
    f.open(0);
    f.said();
    f.open(4);
    let open = [
        "src/old.rs, many decisions  src",
        "  older, 30 decisions, 32 lines",
        "  old, 16 decisions, 18 lines",
        "src/cart.rs, copied code  src",
        "  22 lines copied, also in 1 place",
        "    src/cart.rs, lines 1 to 22",
        "    src/gift.rs, lines 2 to 23",
        "src/gift.rs, copied code  src",
    ];
    assert_eq!(f.said(), open);
    let place = f.model.lines()[6].go.clone().unwrap();
    assert_eq!(place, (f.root.join("src").join("gift.rs"), 2));
    f.model.filter = " CART".into();
    assert_eq!(f.said().len(), 4);

    f.model.list = List::Functions;
    assert!(f.said().is_empty(), "the filter stays");
    f.model.filter.clear();
    let functions = [
        "older in src/old.rs, 30 decisions, 32 lines  old.rs",
        "old in src/old.rs, 16 decisions, 18 lines  old.rs",
    ];
    assert_eq!(f.said(), functions);
    f.model.list = List::Copies;
    assert_eq!(f.said(), ["22 lines, 2 places: cart.rs, gift.rs"]);
    f.open(0);
    assert_eq!(f.said().len(), 3);

    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.said().is_empty());
}

#[test]
fn a_figure_says_where_it_is_from_or_that_there_is_none() {
    let mut f = Fixture::new();
    let health = f.measure();
    f.said();
    let said = |f: &Fixture, health: &Health| -> Vec<String> {
        (f.model.figures(&f.ide, health).iter())
            .map(|x| format!("{}: {}, {}", x.name, x.value, x.from))
            .collect()
    };
    let none = [
        "Files to look at: 3, of 4 measured",
        "Many decisions: 2 functions, with 15 or more",
        "Copied code: 1 piece, the same in two places or more",
        "Tests ran: Not recorded, Run tests with coverage",
        "Seem unused: Not looked for, Look for them",
    ];
    assert_eq!(said(&f, &health), none);
    let go = f.model.figures(&f.ide, &health)[4].go;
    assert_eq!(go, Go::LookForUnused);

    let lines: String = (1..=20)
        .map(|n| format!("DA:{n},{}\n", u8::from(n < 4)))
        .collect();
    let report = f.root.join("lcov.info");
    fs::write(&report, format!("SF:src/old.rs\n{lines}end_of_record\n")).unwrap();
    f.ide.import_coverage(&report).unwrap();
    f.until("coverage", |ide| ide.code_health_coverage().is_some());
    let now = said(&f, &health);
    assert!(now[3].starts_with("Tests ran: 15 % of lines, "), "{now:?}");
    assert_eq!(
        f.said()[0],
        "src/old.rs, many decisions, little coverage  src"
    );
    f.open(0);
    assert_eq!(f.said()[3], "  Tests ran 3 of 20 lines, 15 %");
}

#[test]
fn what_limits_the_list_is_said_and_it_can_be_passed_on() {
    let mut f = Fixture::new();
    write(&f.root, FILE, "decisions = 1\n");
    let health = f.measure();
    f.said();
    let notes = notes(&health);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].contains("decisions is not between") && notes[0].ends_with("are used."));
    assert!(notes[1].starts_with("How often files change is not known."));
    let summary = summary(&health);
    assert!(summary.starts_with("Measured 20"), "{summary}");
    assert!(
        summary.ends_with(": 4 files with 5 functions."),
        "{summary}"
    );

    let text = f.model.markdown(&health, None);
    let row = "| `src/old.rs` | older takes 30 decisions and 1 more function |\n";
    assert!(text.contains(row) && text.contains(&notes[1]), "{text}");
    let row = "| `src/cart.rs` | 1 piece of copied code, the longest of 22 lines |\n";
    assert!(text.contains(row), "{text}");
    let csv = f.model.csv(&health);
    assert_eq!(csv.lines().nth(1), Some("src/old.rs,1,30,older,2,,,0,"));
    assert_eq!(csv.lines().nth(2), Some("src/cart.rs,1,,,0,,,1,"));
}
