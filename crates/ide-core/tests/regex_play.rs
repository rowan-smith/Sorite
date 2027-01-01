//! The Regex Playground (P4E-009) in the core: a pattern is taken from a
//! string as the program has it, tried in the background, and goes back as
//! the string writes it; everything ends with the extension.

use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::regex_play::{EXTENSION, Flags, OPEN, Question, Saved, VIEW};
use ide_core::{Ide, IdeOptions};

fn start() -> (tempfile::TempDir, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    (dir, ide)
}

fn open(dir: &tempfile::TempDir, ide: &mut Ide, name: &str, text: &str) -> DocumentId {
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    let doc = ide.open_file(&path).unwrap();
    assert!(ide.wait_for_syntax(Duration::from_secs(20)));
    doc
}

fn until(ide: &mut Ide, done: impl Fn(&mut Ide) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < end, "no answer");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn question(pattern: &str, text: &str) -> Question {
    Question {
        pattern: pattern.into(),
        flags: Flags::default(),
        text: text.into(),
        replacement: None,
        by_line: false,
    }
}

/// Take the pattern at the first `|` of the text, which is left out.
fn take(
    dir: &tempfile::TempDir,
    ide: &mut Ide,
    name: &str,
    text: &str,
) -> Result<DocumentId, String> {
    let at = text.find('|').unwrap();
    let at = text[..at].chars().count();
    let doc = open(dir, ide, name, &text.replacen('|', "", 1));
    let before = ide.regex_taken();
    ide.take_regex(doc, at)?;
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if let Some(why) = ide.regex_missed() {
            return Err(why.into());
        }
        if ide.regex_taken() > before {
            return Ok(doc);
        }
        assert!(Instant::now() < end, "nothing was said");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The text of `doc` with the change that puts `pattern` back.
fn put(ide: &mut Ide, doc: DocumentId, pattern: &str) -> Result<String, String> {
    let proposal = ide.regex_proposal(pattern)?;
    ide.apply_proposal(&proposal, &|_, _| true)
        .map_err(|e| format!("{e:?}"))?;
    Ok(ide.document(doc).unwrap().text.text())
}

#[test]
fn a_pattern_is_taken_and_put_back_as_each_language_writes_it() {
    let (dir, mut ide) = start();
    // File, text with the caret, the pattern, a new one, the text then.
    let cases = [
        (
            "a.rs",
            "fn f() { R::new(r\"\\d|+\"); }\n",
            r"\d+",
            r"\d{2}",
            "fn f() { R::new(r\"\\d{2}\"); }\n",
        ),
        (
            "b.rs",
            "fn f() { R::new(\"a|\\\\.b\"); }\n",
            r"a\.b",
            "a\\.\"b",
            "fn f() { R::new(\"a\\\\.\\\"b\"); }\n",
        ),
        (
            "c.py",
            "import re\nre.compile(r'é|\\w')\n",
            r"é\w",
            r"é\w+",
            "import re\nre.compile(r'é\\w+')\n",
        ),
        (
            "D.java",
            "class D { Object p = Pattern.compile(\"\\\\s|x\"); }\n",
            r"\sx",
            r"\s\d",
            "class D { Object p = Pattern.compile(\"\\\\s\\\\d\"); }\n",
        ),
        (
            "E.cs",
            "class E { object p = new Regex(@\"\\b|q\"); }\n",
            r"\bq",
            r"\bq\b",
            "class E { object p = new Regex(@\"\\bq\\b\"); }\n",
        ),
        (
            "f.js",
            "const p = /a\\/|b/gi;\n",
            r"a\/b",
            "a/b+",
            "const p = /a\\/b+/gi;\n",
        ),
        (
            "g.ts",
            "const p = new RegExp('\\\\d|');\n",
            r"\d",
            r"\D",
            "const p = new RegExp('\\\\D');\n",
        ),
    ];
    for (name, text, pattern, new, after) in cases {
        let doc = take(&dir, &mut ide, name, text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let source = ide.regex_source().unwrap().clone();
        assert_eq!(source.pattern, pattern, "{name}");
        assert_eq!(source.flags.ignore_case, name == "f.js", "{name}");
        assert_eq!(source.is_same_engine(), name.ends_with(".rs"), "{name}");
        assert!(ide.regex_proposal(pattern).is_err(), "{name}: no change");
        assert_eq!(put(&mut ide, doc, new).unwrap(), after, "{name}");
        // What was taken is not what stands there now.
        let why = ide.regex_proposal("x").unwrap_err();
        assert!(why.contains("changed"), "{name}: {why}");
    }
}

#[test]
fn only_a_string_or_a_regular_expression_is_offered() {
    let (dir, mut ide) = start();
    let text = "// \"a\"\nfn f(x: u8) { g(\"b\"); }\n";
    let doc = open(&dir, &mut ide, "a.rs", text);
    let at = |what: &str| text.find(what).unwrap();
    assert!(ide.may_be_regex(doc, at("b\"")));
    assert!(!ide.may_be_regex(doc, at("x: u8")));
    assert!(!ide.may_be_regex(doc, at("a\"")), "a comment");
    for (name, text) in [
        ("b.rs", "fn |f() {}\n"),
        ("c.py", "x = f'{a}|b'\n"),
        ("d.js", "const a = b / |c / d;\n"),
    ] {
        let said = take(&dir, &mut ide, name, text);
        assert!(said.is_err(), "{name}: {:?}", ide.regex_source());
    }
    let plain = open(&dir, &mut ide, "e.txt", "\"a\"\n");
    assert!(ide.take_regex(plain, 1).is_err());
    assert!(!ide.may_be_regex(plain, 1));
}

#[test]
fn the_last_question_counts() {
    let (_dir, mut ide) = start();
    // Minutes of work, were it not stopped.
    let long = "ab ".repeat(20_000);
    for n in 0..20 {
        ide.ask_regex(question(&format!("(a|b|ab)*c{{{n}}}$"), &long));
    }
    ide.ask_regex(question("b+", "abba"));
    until(&mut ide, |ide| ide.regex_answer().is_some());
    let answer = ide.regex_answer().unwrap().clone();
    assert_eq!(answer.as_ref().as_ref().unwrap().found[0].range, 1..3);
    assert_eq!(ide.regex_question().unwrap().pattern, "b+");

    ide.ask_regex(question("a(", "x"));
    until(&mut ide, |ide| ide.regex_answer().is_some());
    assert!(ide.regex_answer().unwrap().is_err());
    ide.clear_regex();
    assert!(ide.regex_answer().is_none() && ide.regex_question().is_none());
}

#[test]
fn nothing_is_left_when_the_extension_goes() {
    let (dir, mut ide) = start();
    take(&dir, &mut ide, "a.rs", "fn f() { g(\"|a\"); }\n").unwrap();
    assert!(ide.presentation().view(VIEW).is_some());
    assert!(ide.commands().iter().any(|c| c.id == OPEN));
    ide.ask_regex(question("a", "a"));
    ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(ide.presentation().view(VIEW).is_none());
    assert!(!ide.commands().iter().any(|c| c.id == OPEN));
    assert!(ide.regex_source().is_none() && ide.regex_question().is_none());
    ide.ask_regex(question("a", "a"));
    assert!(ide.regex_question().is_none());
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert!(ide.presentation().view(VIEW).is_some());
}

#[test]
fn a_pattern_and_its_cases_are_saved_and_read() {
    let (dir, mut ide) = start();
    let mut saved = Saved {
        pattern: "^\\d+\n$".into(),
        replacement: Some(String::new()),
        text: "a\nb".into(),
        matches: vec!["1".into(), String::new()],
        does_not_match: vec!["\"x\"".into()],
        ..Saved::default()
    };
    saved.set_flags(Flags {
        extended: true,
        ..Flags::default()
    });
    assert_eq!(saved.flags, "xu");
    let doc = ide.save_regex(saved.clone()).unwrap();
    let read = ide.saved_regex(doc).unwrap();
    assert_eq!(read.read_flags(), saved.read_flags());
    assert_eq!((&read.pattern, &read.text), (&saved.pattern, &saved.text));
    assert_eq!(read.matches, saved.matches);
    assert_eq!(read.does_not_match, saved.does_not_match);
    assert_eq!(read.replacement, saved.replacement);
    assert!(ide.save_regex(Saved::default()).is_err());

    for (i, (text, why)) in [
        ("a = 1\n", "no saved pattern"),
        ("sorite_regex = 2\npattern = 'a'\nflags = ''\n", "format 2"),
        ("sorite_regex = 1\npattern = 'a'\nflags = 'q'\n", "flag"),
        (
            "sorite_regex = 1\npattern = 'a'\nflags = ''\nmatches = [\"a\\nb\"]\n",
            "more than one line",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let doc = open(&dir, &mut ide, &format!("{i}.toml"), text);
        let said = ide.saved_regex(doc).unwrap_err();
        assert!(said.contains(why), "{said}");
    }
}
