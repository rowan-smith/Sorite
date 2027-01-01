//! P4E-048 (ADR 0073, `sorite.decorations` 3): notes, tints and marks on
//! whole lines. The bundled Error Lens is off by default and dead while
//! off; what it shows follows the problems of the document; what any
//! provider returns is bounded and made harmless before it is drawn.

use std::fs;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::decorations::{
    Facts, LineDecoration, LineForm, LineProvider, MAX_NOTE_CHARS, ScanContext, Tone,
};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions, text::Selection};

const LENS: &str = "sorite.error-lens";
const RECIPE: &str = "FROM alpine:3.20\nMAINTAINER ana\nRUN echo ok\n";

struct Fixture {
    _dir: tempfile::TempDir,
    ide: Ide,
    doc: DocumentId,
}

fn fixture(settings: &str, lines: Option<Arc<dyn LineProvider>>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    for (path, text) in [
        ("work/Dockerfile", RECIPE),
        ("config/settings.toml", settings),
    ] {
        fs::create_dir_all(base.join(path).parent().unwrap()).unwrap();
        fs::write(base.join(path), text).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    if let Some(provider) = lines {
        options.line_providers = vec![provider];
    }
    let mut ide = Ide::new(options);
    // On from the start; the tests look at this extension's work alone.
    ide.set_extension_enabled("sorite.todo-highlights", false)
        .unwrap();
    ide.open_workspace(&base.join("work")).unwrap();
    let doc = ide.open_file(&base.join("work/Dockerfile")).unwrap();
    let mut f = Fixture {
        _dir: dir,
        ide,
        doc,
    };
    f.until(|ide, doc| !ide.document(doc).unwrap().diagnostics.is_empty());
    f
}

impl Fixture {
    fn until(&mut self, done: impl Fn(&Ide, DocumentId) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(&self.ide, self.doc) {
            assert!(Instant::now() < deadline, "not in time");
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn on(&self, lines: Range<usize>) -> Vec<LineDecoration> {
        self.ide.line_decorations(self.doc, lines)
    }

    fn notes(&self) -> Vec<(usize, String)> {
        let found = self.on(0..100).into_iter();
        found
            .filter_map(|d| match d.form {
                LineForm::Note { text, .. } => Some((d.line, text)),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn error_lens_is_bundled_off_and_dead_while_off() {
    let mut f = fixture("", None);
    assert!(!f.ide.extensions().get(LENS).unwrap().is_enabled());
    assert!(f.ide.decoration_providers().is_empty());
    assert!(f.on(0..100).is_empty());

    f.ide.set_extension_enabled(LENS, true).unwrap();
    assert_eq!(f.ide.decoration_providers(), ["sorite.error-lens/problems"]);
    let notes = f.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].0, 1);
    assert!(notes[0].1.contains("MAINTAINER"), "{notes:?}");
    assert!(f.on(2..100).is_empty(), "only the lines asked for");
    assert!(
        f.ide.decoration_caches().is_empty(),
        "nothing is kept between frames"
    );

    f.ide.set_extension_enabled(LENS, false).unwrap();
    assert!(f.ide.decoration_providers().is_empty());
    assert!(f.on(0..100).is_empty());
}

#[test]
fn notes_follow_edits_and_go_with_their_problem() {
    let mut f = fixture(&format!("enabled_extensions = [\"{LENS}\"]\n"), None);
    assert_eq!(f.notes()[0].0, 1);
    f.ide.set_selection(f.doc, Selection::caret(0));
    f.ide
        .edit(f.doc, EditCommand::Insert("# a comment\n".into()));
    // Before the analyser has read the new text, and after.
    assert!(f.notes().iter().all(|(line, _)| *line == 2));
    f.until(|ide, doc| !ide.line_decorations(doc, 2..3).is_empty());
    assert_eq!(f.notes()[0].0, 2);

    let text = f.ide.document(f.doc).unwrap().text.slice_to_string(0..56);
    let at = text.find("MAINTAINER ana\n").unwrap();
    f.ide
        .set_selection(f.doc, Selection::new(at, at + "MAINTAINER ana\n".len()));
    f.ide.edit(f.doc, EditCommand::Backspace);
    f.until(|ide, doc| ide.document(doc).unwrap().diagnostics.is_empty());
    assert!(f.on(0..100).is_empty());
}

/// Returns everything it should not.
#[derive(Debug)]
struct Unruly;

impl LineProvider for Unruly {
    fn id(&self) -> &str {
        "sorite.error-lens/problems"
    }

    fn decorate(&self, _: &ScanContext, facts: &Facts, out: &mut Vec<LineDecoration>) {
        let note = |line, text: String| LineDecoration {
            line,
            form: LineForm::Note {
                text,
                tone: Tone::Error,
                about: None,
            },
        };
        let here = facts.problems[0].line;
        out.push(note(here, format!("a\nb\u{202e}c\t{}", "x".repeat(5000))));
        out.push(note(here, "a second one".into()));
        out.push(note(here + 1, " \n ".into()));
        out.push(note(here + 50_000, "elsewhere".into()));
        out.push(LineDecoration {
            line: here,
            form: LineForm::Tint(Tone::Error),
        });
        out.push(LineDecoration {
            line: here,
            form: LineForm::Tint(Tone::Hint),
        });
    }
}

#[test]
fn what_a_provider_returns_is_bounded_and_harmless() {
    let f = fixture(
        &format!("enabled_extensions = [\"{LENS}\"]\n"),
        Some(Arc::new(Unruly)),
    );
    let found = f.on(0..100);
    assert_eq!(found.len(), 2, "one of each form on a line: {found:?}");
    assert!(found.iter().all(|d| d.line == 1));
    let LineForm::Note { text, .. } = &found[0].form else {
        panic!("{found:?}");
    };
    assert!(text.starts_with("a bc x"), "{text}");
    assert_eq!(text.chars().count(), MAX_NOTE_CHARS);
    assert_eq!(found[1].form, LineForm::Tint(Tone::Error));
}

/// A problem at the very end of the text is on its last line.
#[test]
fn a_problem_at_the_end_of_the_text_is_on_the_last_line() {
    let mut f = fixture(&format!("enabled_extensions = [\"{LENS}\"]\n"), None);
    let end = f.ide.document(f.doc).unwrap().text.len_chars();
    f.ide.set_selection(f.doc, Selection::new(0, end));
    f.ide.edit(
        f.doc,
        EditCommand::Insert("FROM alpine:3.20\nMAINTAINER a".into()),
    );
    f.until(|ide, doc| !ide.line_decorations(doc, 1..2).is_empty());
    assert!(f.on(0..1).is_empty() && f.on(2..90).is_empty());
}

/// The cost of a screen in a file with thousands of problems (P4E-048):
/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_a_screen_of_problems_costs() {
    for on in [false, true] {
        let settings = if on {
            format!("enabled_extensions = [\"{LENS}\"]\n")
        } else {
            String::new()
        };
        let mut f = fixture(&settings, None);
        let many = "MAINTAINER ana\n".repeat(20_000);
        f.ide.set_selection(f.doc, Selection::caret(17));
        f.ide.edit(f.doc, EditCommand::Insert(many));
        f.until(|ide, doc| ide.document(doc).unwrap().diagnostics.len() > 1);
        let count = f.ide.document(f.doc).unwrap().diagnostics.len();
        let mut times: Vec<f64> = (0..2000)
            .map(|i| {
                let t = Instant::now();
                std::hint::black_box(f.on(i..i + 64));
                t.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "on={on} problems={count} 64 lines: median {:.1} us, p99 {:.1} us",
            times[1000], times[1980]
        );
    }
}
