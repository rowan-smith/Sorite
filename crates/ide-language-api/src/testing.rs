//! Test discovery and runs (Phase 3 026, proposed ADR 0076).
//!
//! A tests provider is a [`crate::provider::LanguageProvider`] with the
//! [`crate::provider::ProviderRole::Tests`] role. It describes; the host
//! runs. Three ways to learn about tests, from cheapest to most complete:
//!
//! 1. **Static discovery** ([`crate::provider::LanguageProvider::discover_tests`]):
//!    a pure function of one file's text, run without trust. It finds what
//!    the source says (`#[test]`, `def test_…`, `@Test`, `TEST(…)`), and
//!    may miss generated or parameterised cases.
//! 2. **Listing** ([`TestRequest::List`]): the test tool lists its tests.
//!    It runs workspace code (build scripts, test modules), so it needs
//!    workspace execution trust, like any task.
//! 3. **Results** of a run ([`TestRequest::Run`]): every result names the
//!    test it belongs to by the same id.
//!
//! **One id per test.** A [`TestItem::id`] is the provider's stable id
//! for the test within its project, and the provider makes static
//! discovery, listing and run results agree on it. The host never
//! derives an id or an outcome itself: a test's state comes only from a
//! result the tool printed, never from an exit status.

use std::path::PathBuf;

/// Most items one project's tree holds; more are dropped and counted.
pub const MAX_TEST_ITEMS: usize = 20_000;
/// Longest test id or label kept, in bytes.
pub const MAX_TEST_ID: usize = 1_024;
/// Largest source file scanned statically, in bytes.
pub const MAX_TEST_SOURCE: usize = 1024 * 1024;
/// Most files one project offers for static discovery.
pub const MAX_TEST_FILES: usize = 4_096;

/// A suite (a file, module, class or namespace) or a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TestKind {
    Suite,
    Test,
}

/// One node of a project's test tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestItem {
    /// Stable within the project; equal to the result names of a run.
    pub id: String,
    /// What the tree shows (a function name, a `describe` title).
    pub label: String,
    pub kind: TestKind,
    /// The suite above it, by id; `None` at the top of the project.
    pub parent: Option<String>,
    /// Project-relative, `/`-separated.
    pub file: Option<String>,
    /// One-based.
    pub line: Option<u32>,
}

impl TestItem {
    pub fn suite(id: impl Into<String>, label: impl Into<String>, parent: Option<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: TestKind::Suite,
            parent,
            file: None,
            line: None,
        }
    }

    pub fn test(id: impl Into<String>, label: impl Into<String>, parent: Option<String>) -> Self {
        Self {
            kind: TestKind::Test,
            ..Self::suite(id, label, parent)
        }
    }

    pub fn at(mut self, file: &str, line: u32) -> Self {
        self.file = Some(file.to_owned());
        self.line = Some(line);
        self
    }
}

/// A file that may hold tests, as [`crate::provider::LanguageProvider::test_files`]
/// lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestFile {
    /// Project-relative, `/`-separated.
    pub path: String,
    /// What the provider needs to know about the file beyond its text
    /// (for Rust, the crate root it belongs to), passed back in
    /// [`TestSource::context`]. Opaque to the host; at most
    /// [`MAX_TEST_ID`] bytes.
    pub context: String,
}

/// A file's text for static discovery: the open document's text when it
/// is open (unsaved edits included), else the file on disk.
#[derive(Debug, Clone, Copy)]
pub struct TestSource<'a> {
    /// Project-relative, `/`-separated.
    pub path: &'a str,
    pub text: &'a str,
    /// [`TestFile::context`].
    pub context: &'a str,
}

/// A suite or test named in a selection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TestRef {
    pub id: String,
    pub kind: TestKind,
}

impl TestRef {
    pub fn test(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: TestKind::Test,
        }
    }

    pub fn suite(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: TestKind::Suite,
        }
    }
}

/// Which tests a run covers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TestSelection {
    All,
    /// Suites and tests. A suite covers everything below it.
    Items(Vec<TestRef>),
}

/// What a test task does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TestRequest {
    /// The tool lists its tests; the parser reports
    /// [`crate::task::ParsedItem::Discovered`].
    List,
    /// Run the selection; the parser reports
    /// [`crate::task::ParsedItem::Test`] with ids as names.
    Run(TestSelection),
    /// Run the selection with the ecosystem's coverage tool (contract
    /// 3.4), reporting results as [`TestRequest::Run`] does. `folder` is
    /// the host's empty, private folder for this run: the tool writes its
    /// data and reports there where it can (see [`CoverageSetup`]).
    Coverage {
        selection: TestSelection,
        folder: PathBuf,
        /// Note which test ran each line, in [`CoverageSetup::line_tests`]
        /// (contract 3.62). Providers that name no such file never see it.
        by_test: bool,
    },
    /// Turn the data a coverage run left in `folder` into a report, when
    /// [`CoverageSetup::report_step`] asks for it. Runs after the tests,
    /// whatever their outcome; its parser reports nothing the host needs.
    CoverageReport { folder: PathBuf },
}

/// Most files a provider asks the host to write for a coverage run.
pub const MAX_COVERAGE_FILES: usize = 4;
/// Largest such file, in bytes.
pub const MAX_COVERAGE_FILE: usize = 64 * 1024;
/// Most report locations a provider names.
pub const MAX_COVERAGE_REPORTS: usize = 16;

/// How a project's coverage run is set up (contract 3.4), as
/// [`crate::provider::LanguageProvider::coverage`] describes it for the
/// host's run folder. The provider uses the ecosystem's own coverage tool;
/// the host reads the standard report it leaves (LCOV, Cobertura XML or
/// JaCoCo XML), so no language knowledge enters the host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoverageSetup {
    /// Files the host writes into the run folder before the run, by plain
    /// file name (a build tool's init script). At most
    /// [`MAX_COVERAGE_FILES`], each at most [`MAX_COVERAGE_FILE`] bytes.
    pub files: Vec<(String, String)>,
    /// Where the reports appear, absolute: a file, or a folder searched a
    /// few levels deep for report files. Only files written after the run
    /// started count, so an old report is never shown as new. At most
    /// [`MAX_COVERAGE_REPORTS`].
    pub reports: Vec<PathBuf>,
    /// The host runs [`TestRequest::CoverageReport`] after the tests.
    pub report_step: bool,
    /// The plain name of the file in the run folder that says which tests
    /// ran each line, as `ide_coverage::line_tests` describes it, when the run
    /// was asked for it (contract 3.62).
    pub line_tests: Option<String>,
    /// What must be installed for coverage to work, shown when no report
    /// appears (`cargo-llvm-cov and the llvm-tools component`).
    pub requires: String,
}

/// How the tests of a selection are debugged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestDebug {
    /// Launch `program` with `args` under the language's debug provider
    /// (a test runner script, a test executable known in advance).
    Program { program: PathBuf, args: Vec<String> },
    /// Run a module of the selected interpreter as the program (`python
    /// -m pytest …`), for debug providers that support modules.
    Module { module: String, args: Vec<String> },
    /// Build first with the provider task `task`, then debug the test
    /// executable named `target` that the build reports, with `args`.
    AfterBuild {
        task: String,
        target: String,
        args: Vec<String>,
    },
}

/// Comment and string rules for [`code_only`].
#[derive(Debug, Clone, Copy)]
pub struct CodeSyntax {
    pub line_comments: &'static [&'static str],
    pub block_comment: Option<(&'static str, &'static str)>,
    /// Block comments nest (Rust).
    pub nested: bool,
    /// String quotes; a backslash escapes inside them.
    pub quotes: &'static [char],
    /// `"""` and `\'\'\'` strings (Python).
    pub triple_quotes: bool,
    /// Rust raw strings (`r#"…"#`) and lifetimes (`'a`, not a quote).
    pub rust: bool,
}

/// `text` with comments (and, unless `keep_strings`, the contents of
/// strings) replaced by spaces, line breaks kept, so that static test
/// discovery finds declarations by line without mistaking a commented-out
/// test for a real one. A lexer of comments and strings, not a parser.
pub fn code_only(text: &str, syntax: &CodeSyntax, keep_strings: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let blank = |out: &mut String, c: char| out.push(if c == '\n' { '\n' } else { ' ' });
    let at = |i: usize, s: &str| {
        s.chars()
            .enumerate()
            .all(|(k, c)| chars.get(i + k) == Some(&c))
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(prefix) = syntax.line_comments.iter().find(|p| at(i, p)) {
            let _ = prefix;
            while i < chars.len() && chars[i] != '\n' {
                blank(&mut out, chars[i]);
                i += 1;
            }
            continue;
        }
        if let Some((open, close)) = syntax.block_comment
            && at(i, open)
        {
            let mut depth = 0usize;
            while i < chars.len() {
                if at(i, open) && (depth == 0 || syntax.nested) {
                    depth += 1;
                    for _ in 0..open.chars().count() {
                        blank(&mut out, chars[i]);
                        i += 1;
                    }
                } else if at(i, close) {
                    depth -= 1;
                    for _ in 0..close.chars().count() {
                        blank(&mut out, chars[i]);
                        i += 1;
                    }
                    if depth == 0 {
                        break;
                    }
                } else {
                    blank(&mut out, chars[i]);
                    i += 1;
                }
            }
            continue;
        }
        // Rust raw strings: r"…", r#"…"#, br#"…"#.
        if syntax.rust && (c == 'r' || (c == 'b' && chars.get(i + 1) == Some(&'r'))) {
            let start = if c == 'b' { i + 2 } else { i + 1 };
            let previous_ident = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
            let hashes = chars[start..].iter().take_while(|c| **c == '#').count();
            if !previous_ident && chars.get(start + hashes) == Some(&'"') {
                let close: String = std::iter::once('"')
                    .chain(std::iter::repeat_n('#', hashes))
                    .collect();
                let body = start + hashes + 1;
                out.extend(&chars[i..body]);
                i = body;
                while i < chars.len() && !at(i, &close) {
                    if keep_strings {
                        out.push(chars[i]);
                    } else {
                        blank(&mut out, chars[i]);
                    }
                    i += 1;
                }
                for _ in 0..close.chars().count() {
                    if i < chars.len() {
                        out.push(chars[i]);
                        i += 1;
                    }
                }
                continue;
            }
        }
        if syntax.rust && c == '\'' {
            // A character literal ('x', '\n', '\u{1F600}') or a lifetime.
            let literal = match chars.get(i + 1) {
                Some('\\') => chars[i + 2..]
                    .iter()
                    .take(12)
                    .position(|c| *c == '\'')
                    .map(|p| i + 3 + p),
                Some(_) if chars.get(i + 2) == Some(&'\'') => Some(i + 3),
                _ => None,
            };
            match literal {
                Some(end) => {
                    out.push('\'');
                    for &k in &chars[i + 1..end - 1] {
                        blank(&mut out, k);
                    }
                    out.push('\'');
                    i = end;
                }
                None => {
                    out.push(c);
                    i += 1;
                }
            }
            continue;
        }
        if syntax.triple_quotes && (at(i, "\"\"\"") || at(i, "\'\'\'")) {
            let close: String = std::iter::repeat_n(c, 3).collect();
            out.push_str(&close);
            i += 3;
            while i < chars.len() && !at(i, &close) {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    for _ in 0..2 {
                        if keep_strings {
                            out.push(chars[i])
                        } else {
                            blank(&mut out, chars[i])
                        }
                        i += 1;
                    }
                    continue;
                }
                if keep_strings {
                    out.push(chars[i])
                } else {
                    blank(&mut out, chars[i])
                }
                i += 1;
            }
            if i < chars.len() {
                out.push_str(&close);
                i += 3;
            }
            continue;
        }
        if syntax.quotes.contains(&c) {
            out.push(c);
            i += 1;
            while i < chars.len() && chars[i] != c {
                // Template literals and Python strings may not span lines
                // the same way; a line break ends a plain string.
                if chars[i] == '\n' && c != '`' {
                    break;
                }
                if chars[i] == '\\' && i + 1 < chars.len() {
                    for _ in 0..2 {
                        if keep_strings {
                            out.push(chars[i])
                        } else {
                            blank(&mut out, chars[i])
                        }
                        i += 1;
                    }
                    continue;
                }
                if keep_strings {
                    out.push(chars[i])
                } else {
                    blank(&mut out, chars[i])
                }
                i += 1;
            }
            if i < chars.len() && chars[i] == c {
                out.push(c);
                i += 1;
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The string literal starting at byte `start` of `line` (at its quote):
/// its text, unescaped for `\\`, `\"` and `\'` only, and the byte after it.
pub fn string_at(line: &str, start: usize) -> Option<(String, usize)> {
    let quote = line[start..].chars().next()?;
    if !matches!(quote, '"' | '\'' | '`') {
        return None;
    }
    let mut text = String::new();
    let mut escaped = false;
    for (offset, c) in line[start + 1..].char_indices() {
        if escaped {
            text.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return Some((text, start + 1 + offset + 1));
        } else {
            text.push(c);
        }
    }
    None
}

/// Cut `text` to [`MAX_TEST_ID`] bytes at a character boundary.
pub fn bounded(text: &str) -> String {
    if text.len() <= MAX_TEST_ID {
        return text.to_owned();
    }
    let mut end = MAX_TEST_ID;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_cut_at_a_character_boundary() {
        let long = "é".repeat(MAX_TEST_ID);
        let cut = bounded(&long);
        assert!(cut.len() <= MAX_TEST_ID && cut.chars().all(|c| c == 'é'));
        assert_eq!(bounded("a::b"), "a::b");
        let item = TestItem::test("t", "t", Some("s".into())).at("src/lib.rs", 3);
        assert_eq!((item.kind, item.line), (TestKind::Test, Some(3)));
    }

    const C: CodeSyntax = CodeSyntax {
        line_comments: &["//"],
        block_comment: Some(("/*", "*/")),
        nested: false,
        quotes: &['"', '\''],
        triple_quotes: false,
        rust: false,
    };

    #[test]
    fn comments_and_strings_are_blanked_with_lines_kept() {
        let text = "a // TEST(x)\n/* TEST(y)\n */ b \"TEST(\\\"z)\" c";
        let code = code_only(text, &C, false);
        assert_eq!(code.lines().count(), 3);
        assert!(!code.contains("TEST"));
        assert!(code.contains('a') && code.contains('b') && code.contains('c'));
        let kept = code_only(text, &C, true);
        assert!(kept.contains("TEST(\\\"z)") && !kept.contains("TEST(x)"));
        assert_eq!(
            string_at(r#"it("a \"b\"", f)"#, 3),
            Some(("a \"b\"".into(), 12))
        );
    }

    #[test]
    fn rust_raw_strings_lifetimes_and_nested_comments() {
        let rust = CodeSyntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            nested: true,
            quotes: &['"'],
            triple_quotes: false,
            rust: true,
        };
        let text = "fn f<'a>() { let s = r#\"fn x\"#; let c = '{'; }\n/* /* fn y */ */ fn z";
        let code = code_only(text, &rust, false);
        assert!(code.contains("fn f<'a>()") && code.contains("fn z"));
        assert!(!code.contains("fn x") && !code.contains("fn y"));
        // The `'{'` character is blanked; only the body's brace is left.
        assert_eq!(code.matches('{').count(), 1);
        let python = CodeSyntax {
            line_comments: &["#"],
            block_comment: None,
            nested: false,
            quotes: &['"', '\''],
            triple_quotes: true,
            rust: false,
        };
        let code = code_only(
            "x = '''\ndef test_no():\n'''\ndef test_yes(): # def test_c",
            &python,
            false,
        );
        assert!(
            code.contains("def test_yes") && !code.contains("test_no") && !code.contains("test_c")
        );
    }
}
