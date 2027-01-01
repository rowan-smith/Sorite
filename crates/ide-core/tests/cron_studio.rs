//! Cron Studio (P4E-062) through the core: schedules are found where the
//! file says whose they are, go back as a reviewed change, and nothing is
//! left when the extension is off.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::decorations::{LineForm, Tone};
use ide_core::documents::DocumentId;
use ide_core::extensions::settings::{SettingData, SettingLayer};
use ide_core::schedules::cron::Dialect;
use ide_core::schedules::{EXTENSION, Found, OPEN, VIEW};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const WORKFLOW: &str = "name: Nightly\non:\n  push:\n  schedule:\n    - cron: '30 4 * * 1-5'\n    - cron: \"0 0 * * 7\"\n      timezone: Europe/Berlin\njobs: {}\n";
const CRON_JOB: &str = "apiVersion: v1\nkind: Service\nmetadata:\n  name: web\nspec:\n  schedule: 1 2 3 4 5\n---\napiVersion: batch/v1\nkind: CronJob\nmetadata:\n  name: backup\nspec:\n  timeZone: Etc/UTC\n  schedule: 15 */6 * * *\n";
const PIPELINE: &str = "schedules:\n- cron: '0 3 1-7 * Mon'\n  displayName: Monthly\n  branches:\n    include: [main]\n";
const CRONTAB: &str = "# m h dom mon dow command\nSHELL=/bin/sh\n\n*/5 * * * * /usr/bin/true a=b\nCRON_TZ=Europe/Paris\n  @daily   backup --all\n0 0 * *\n61 * * * * wrong\n";

struct Work {
    _dir: tempfile::TempDir,
    ide: Ide,
    root: PathBuf,
}

impl Work {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("work");
        fs::create_dir_all(base.join("config")).unwrap();
        fs::create_dir_all(&root).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        Self {
            _dir: dir,
            ide,
            root,
        }
    }

    fn open(&mut self, name: &str) -> DocumentId {
        let doc = self.ide.open_file(&self.root.join(name)).unwrap();
        self.read(doc);
        doc
    }

    /// Wait until the schedules of the text as it is now are known.
    fn read(&mut self, doc: DocumentId) {
        let begin = Instant::now();
        while self.ide.schedules(doc).is_none() {
            assert!(
                begin.elapsed() < Duration::from_secs(30),
                "the file is not read"
            );
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn found(&self, doc: DocumentId) -> Vec<Found> {
        self.ide.schedules(doc).unwrap().to_vec()
    }

    fn caret(&mut self, doc: DocumentId, line: usize) {
        let at = self.ide.document(doc).unwrap().text.line_to_char(line);
        self.ide.set_selection(doc, Selection::caret(at));
    }
}

/// What is known of a schedule: text, dialect, zone, job and line.
type Known<'a> = (&'a str, Option<Dialect>, Option<&'a str>, &'a str, usize);

fn told(found: &[Found]) -> Vec<Known<'_>> {
    found
        .iter()
        .map(|f| (&*f.text, f.dialect, f.zone.as_deref(), &*f.job, f.line))
        .collect()
}

#[test]
fn schedules_are_found_where_the_file_says_whose_they_are() {
    let mut w = Work::new(&[
        (".github/workflows/nightly.yml", WORKFLOW),
        ("other/nightly.yml", WORKFLOW),
        ("job.yaml", CRON_JOB),
        ("azure-pipelines.yml", PIPELINE),
        ("crontab", CRONTAB),
        ("notes.txt", CRONTAB),
        (
            "chart.yaml",
            &CRON_JOB.replace("15 */6 * * *", "\"{{ .Values.schedule }}\""),
        ),
    ]);
    let doc = w.open(".github/workflows/nightly.yml");
    let github = Some(Dialect::GitHub);
    assert_eq!(
        told(&w.found(doc)),
        [
            ("30 4 * * 1-5", github, None, "Nightly", 4),
            ("0 0 * * 7", github, Some("Europe/Berlin"), "Nightly", 5),
        ]
    );
    let doc = w.open("job.yaml");
    assert_eq!(
        told(&w.found(doc)),
        [(
            "15 */6 * * *",
            Some(Dialect::Kubernetes),
            Some("Etc/UTC"),
            "backup",
            13
        )]
    );
    let doc = w.open("azure-pipelines.yml");
    assert_eq!(
        told(&w.found(doc)),
        [("0 3 1-7 * Mon", Some(Dialect::Azure), None, "Monthly", 1)]
    );
    let doc = w.open("crontab");
    let linux = Some(Dialect::Crontab);
    assert_eq!(
        told(&w.found(doc)),
        [
            ("*/5 * * * *", linux, None, "/usr/bin/true a=b", 3),
            ("@daily", linux, Some("Europe/Paris"), "backup --all", 5),
            ("61 * * * *", linux, Some("Europe/Paris"), "wrong", 7),
        ]
    );
    for name in ["other/nightly.yml", "notes.txt", "chart.yaml"] {
        let doc = w.open(name);
        assert!(w.found(doc).is_empty(), "{name}");
    }
}

#[test]
fn each_line_says_what_its_schedule_does() {
    let mut w = Work::new(&[(".github/workflows/a.yml", WORKFLOW)]);
    let doc = w.open(".github/workflows/a.yml");
    let notes = |ide: &Ide| -> Vec<_> {
        let notes = ide.line_decorations(doc, 0..20).into_iter();
        notes
            .map(|note| match note.form {
                LineForm::Note { text, tone, .. } => (note.line, text, tone),
                other => panic!("{other:?}"),
            })
            .collect()
    };
    assert_eq!(
        notes(&w.ide),
        [
            (4, "At 04:30, on Monday to Friday.".to_owned(), Tone::Hint),
            (
                5,
                "The day of week is 0 to 6 in GitHub Actions. Sunday is 0.".to_owned(),
                Tone::Warning
            ),
        ]
    );
    // An edit moves them at the next look.
    w.caret(doc, 0);
    w.ide.edit(doc, EditCommand::Insert("# a\n".into()));
    assert!(notes(&w.ide).is_empty());
    w.read(doc);
    assert_eq!(notes(&w.ide)[0].0, 5);
    let off = SettingData::Bool(false);
    w.ide
        .set_extension_setting(EXTENSION, "notes", SettingLayer::User, off)
        .unwrap();
    assert!(notes(&w.ide).is_empty());
}

#[test]
fn a_changed_schedule_goes_back_for_review() {
    let mut w = Work::new(&[("job.yaml", CRON_JOB), ("crontab", CRONTAB)]);
    let doc = w.open("job.yaml");
    w.caret(doc, 2);
    assert!(!w.ide.has_schedule(doc));
    assert!(w.ide.take_schedule(doc).is_err());
    w.caret(doc, 13);
    assert!(w.ide.has_schedule(doc));
    w.ide.take_schedule(doc).unwrap();
    assert_eq!(w.ide.schedules_taken(), 1);
    let refused = |ide: &Ide, text| ide.schedule_proposal(text, Dialect::Quartz).unwrap_err();
    assert!(refused(&w.ide, "15 */6 * * *").contains("as the file has it"));
    assert!(
        refused(&w.ide, "0 0 12 * * ?").contains("5 fields"),
        "by the rules of its file"
    );
    // A star would name an alias in YAML: it is quoted.
    let change = w
        .ide
        .schedule_proposal("*/10 * * * *", Dialect::Quartz)
        .unwrap();
    w.ide.apply_proposal(&change, &|_, _| true).unwrap();
    assert!(
        w.ide
            .document(doc)
            .unwrap()
            .text
            .text()
            .ends_with("  schedule: \"*/10 * * * *\"\n")
    );
    assert!(refused(&w.ide, "0 1 * * *").contains("changed since"));
    w.read(doc);
    assert_eq!(w.found(doc)[0].text, "*/10 * * * *");
    w.ide.choose_schedule(doc, 0);
    let change = w
        .ide
        .schedule_proposal("0 1 * * *", Dialect::Quartz)
        .unwrap();
    w.ide.apply_proposal(&change, &|_, _| true).unwrap();
    assert!(
        w.ide
            .document(doc)
            .unwrap()
            .text
            .text()
            .ends_with("  schedule: \"0 1 * * *\"\n")
    );

    let doc = w.open("crontab");
    w.caret(doc, 5);
    w.ide.take_schedule(doc).unwrap();
    let change = w
        .ide
        .schedule_proposal("30 2 * * sun", Dialect::Quartz)
        .unwrap();
    w.ide.apply_proposal(&change, &|_, _| true).unwrap();
    let text = w.ide.document(doc).unwrap().text.text();
    assert!(text.contains("\n  30 2 * * sun   backup --all\n"), "{text}");
}

#[test]
fn a_selected_text_is_taken_without_a_guess() {
    let mut w = Work::new(&[("Job.java", "/* ä */ cron(\"0 0 12 ? * MON\");\n")]);
    let doc = w.open("Job.java");
    w.ide.set_selection(doc, Selection::new(14, 28));
    assert!(w.ide.has_schedule(doc));
    w.ide.take_schedule(doc).unwrap();
    let source = w.ide.schedule_source().unwrap();
    assert_eq!(
        (&*source.found.text, source.found.dialect),
        ("0 0 12 ? * MON", None)
    );
    let change = w
        .ide
        .schedule_proposal("0 0 8 ? * TUE", Dialect::Quartz)
        .unwrap();
    w.ide.apply_proposal(&change, &|_, _| true).unwrap();
    assert_eq!(
        w.ide.document(doc).unwrap().text.text(),
        "/* ä */ cron(\"0 0 8 ? * TUE\");\n"
    );
}

#[test]
fn nothing_is_left_when_it_is_off() {
    let mut w = Work::new(&[("crontab", CRONTAB)]);
    let doc = w.open("crontab");
    w.caret(doc, 3);
    w.ide.take_schedule(doc).unwrap();
    assert!(w.ide.presentation().view(VIEW).is_some());
    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    w.ide.poll(Instant::now());
    assert!(w.ide.presentation().view(VIEW).is_none());
    assert!(w.ide.commands().get(OPEN).is_none());
    assert!(w.ide.schedules(doc).is_none() && w.ide.schedule_source().is_none());
    assert!(w.ide.line_decorations(doc, 0..9).is_empty());
    assert!(w.ide.take_schedule(doc).is_err());
}

#[test]
#[ignore = "a measurement"]
fn what_it_costs() {
    let jobs = CRON_JOB.repeat(2000);
    let mut w = Work::new(&[("jobs.yaml", &jobs), ("crontab", &CRONTAB.repeat(5000))]);
    for name in ["jobs.yaml", "crontab"] {
        let doc = w.open(name);
        let begin = Instant::now();
        let notes = w.ide.line_decorations(doc, 0..64).len();
        println!(
            "{name}: {} found, {notes} notes of 64 lines {:?}",
            w.found(doc).len(),
            begin.elapsed()
        );
    }
    let begin = Instant::now();
    for _ in 0..1000 {
        w.ide.poll(Instant::now());
    }
    println!("a look without a change: {:?}", begin.elapsed() / 1000);
}
