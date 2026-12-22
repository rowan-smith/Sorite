//! Inspection descriptions a language provider contributes (P4-016).
//!
//! Sorite writes no analyser of its own: findings come from compilers,
//! analysers and linters (through language servers or their own output).
//! A provider describes the *families* of findings it knows: which
//! diagnostic sources or code prefixes they arrive with, what kind of
//! tool reports them, how certain they are, which category they belong to
//! and where each rule is documented. The host turns these into the
//! inspection registry; a rule is named `source/code` everywhere.

/// What kind of tool reports a family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// The compiler itself (rustc, the C# compiler, javac, tsc).
    Compiler,
    /// A semantic analyser built on the compiler (Clippy, Roslyn
    /// analysers, Pyright, clang-tidy).
    Analyser,
    /// A linter matching rules on syntax or tokens (Ruff, ESLint).
    Linter,
    /// One of Sorite's own inspectors (embedded SQL, regular
    /// expressions).
    Sorite,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Compiler => "Compiler",
            Self::Analyser => "Analyser",
            Self::Linter => "Linter",
            Self::Sorite => "Sorite",
        }
    }
}

/// How far a finding can be relied on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Certainty {
    /// Established by the compiler or an analyser from the program's
    /// meaning.
    Confirmed,
    /// A pattern match or guess that can be wrong (style rules matched
    /// on text, rules the tool itself calls heuristic).
    Heuristic,
}

impl Certainty {
    pub fn label(self) -> &'static str {
        match self {
            Self::Confirmed => "Confirmed",
            Self::Heuristic => "Heuristic",
        }
    }
}

/// A family of findings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectionFamily {
    /// Diagnostic sources it arrives with, compared without case
    /// (`clippy`, `Pyright`).
    pub sources: &'static [&'static str],
    /// Rule-code prefixes (`CA`, `IDE`), compared with case; empty: any
    /// code. With `sources` empty they identify the family whatever the
    /// source; with both, a finding needs a listed source and prefix.
    pub code_prefixes: &'static [&'static str],
    pub kind: SourceKind,
    pub certainty: Certainty,
    /// A short category (`Correctness`, `Style`, `Code quality`).
    pub category: &'static str,
    /// One or two sentences on what the family reports.
    pub explanation: &'static str,
    /// The rule's documentation, with `{code}` replaced by the rule code
    /// (lowercased when `docs_lowercase`); `None` when there is no stable
    /// address.
    pub docs: Option<&'static str>,
    pub docs_lowercase: bool,
    /// How the language suppresses one finding in the source; `None`:
    /// Sorite offers no in-source suppression (a settings suppression is
    /// still possible).
    pub suppress: Option<SuppressForm>,
    /// File extensions where the in-source form is not offered (a line
    /// comment inside JSX would be text).
    pub suppress_skip_extensions: &'static [&'static str],
}

/// An in-source suppression the language or tool defines, with `{code}`
/// replaced by the rule code (P4-016). Sorite inserts it as a reviewed
/// edit only where the line's start or end is plain code (never inside a
/// string or comment), and never guesses where a construct begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuppressForm {
    /// Appended to the finding's line (`  # noqa: {code}`).
    LineEnd(&'static str),
    /// A line of its own before the finding's line, at its indentation
    /// (`// eslint-disable-next-line {code}`).
    LineBefore(&'static str),
    /// Lines before and after the finding's line
    /// (`#pragma warning disable {code}` / `restore`).
    Around(&'static str, &'static str),
    /// An attribute on the line before; only offered when the finding's
    /// line starts a statement or item (the previous code line ends with
    /// `;`, `{` or `}`, or is itself an attribute), as Rust's lint
    /// attributes need.
    AttributeBefore(&'static str),
}

impl SuppressForm {
    /// The text with the rule code filled in; `None` when the code could
    /// break the comment or attribute (only plain identifiers are used).
    pub fn render(text: &str, code: &str) -> Option<String> {
        let plain = !code.is_empty()
            && code.len() <= 100
            && code.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/' | '@')
            });
        if !plain && text.contains("{code}") {
            return None;
        }
        Some(text.replace("{code}", code))
    }
}

impl InspectionFamily {
    /// Whether a finding with `source` and `code` belongs to the family.
    /// A code prefix match needs the next character to be a digit, so
    /// `CA1822` matches `CA` but `CACHE` does not.
    pub fn matches(&self, source: Option<&str>, code: Option<&str>) -> bool {
        if self.sources.is_empty() && self.code_prefixes.is_empty() {
            return false;
        }
        let by_source = self.sources.is_empty()
            || source.is_some_and(|s| self.sources.iter().any(|f| f.eq_ignore_ascii_case(s)));
        let by_code = self.code_prefixes.is_empty()
            || code.is_some_and(|code| {
                self.code_prefixes.iter().any(|p| {
                    code.strip_prefix(p)
                        .and_then(|rest| rest.chars().next())
                        .is_some_and(|c| c.is_ascii_digit())
                })
            });
        by_source && by_code
    }

    /// The documentation address of `code`, if the family has one.
    pub fn docs_for(&self, code: &str) -> Option<String> {
        let code = code.trim();
        // Codes are short identifiers; anything else is not put in a URL.
        if code.is_empty()
            || code.len() > 100
            || !code
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/'))
        {
            return None;
        }
        // Tools that qualify codes (`clippy::needless_return`) are
        // documented by the bare name.
        let code = code.rsplit("::").next().unwrap_or(code);
        let code = if self.docs_lowercase {
            code.to_ascii_lowercase()
        } else {
            code.to_owned()
        };
        self.docs.map(|t| t.replace("{code}", &code))
    }
}

/// Families of every provider, matched in order: the first match names
/// the family of a finding.
pub fn family_of<'a>(
    families: impl IntoIterator<Item = &'a InspectionFamily>,
    source: Option<&str>,
    code: Option<&str>,
) -> Option<&'a InspectionFamily> {
    families.into_iter().find(|f| f.matches(source, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CA: InspectionFamily = InspectionFamily {
        sources: &[],
        code_prefixes: &["CA"],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Code quality",
        explanation: "x",
        docs: Some(
            "https://learn.microsoft.com/dotnet/fundamentals/code-analysis/quality-rules/{code}",
        ),
        docs_lowercase: true,
        suppress: None,
        suppress_skip_extensions: &[],
    };
    const CLIPPY: InspectionFamily = InspectionFamily {
        sources: &["clippy"],
        code_prefixes: &[],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Lints",
        explanation: "x",
        docs: Some("https://rust-lang.github.io/rust-clippy/master/index.html#{code}"),
        docs_lowercase: false,
        suppress: None,
        suppress_skip_extensions: &[],
    };

    #[test]
    fn families_match_by_code_prefix_or_source() {
        assert!(CA.matches(Some("csharp"), Some("CA1822")));
        assert!(!CA.matches(Some("csharp"), Some("CACHE")));
        assert!(!CA.matches(None, Some("CS0029")));
        assert!(CLIPPY.matches(Some("Clippy"), Some("needless_return")));
        assert!(!CLIPPY.matches(Some("rustc"), None));
        let rustc_errors = InspectionFamily {
            sources: &["rustc"],
            code_prefixes: &["E"],
            ..CLIPPY
        };
        assert!(rustc_errors.matches(Some("rustc"), Some("E0308")));
        assert!(!rustc_errors.matches(Some("rustc"), Some("unused_variables")));
        assert!(
            !rustc_errors.matches(Some("Ruff"), Some("E501")),
            "both are needed"
        );
        assert_eq!(
            CLIPPY.docs_for("clippy::needless_return").as_deref(),
            Some("https://rust-lang.github.io/rust-clippy/master/index.html#needless_return")
        );
        let all = [CA, CLIPPY];
        assert_eq!(
            family_of(&all, Some("clippy"), Some("x")).map(|f| f.category),
            Some("Lints")
        );
        assert!(family_of(&all, Some("eslint"), Some("no-undef")).is_none());
    }

    #[test]
    fn docs_addresses_only_take_plain_codes() {
        assert_eq!(
            CA.docs_for("CA1822").as_deref(),
            Some(
                "https://learn.microsoft.com/dotnet/fundamentals/code-analysis/quality-rules/ca1822"
            )
        );
        assert_eq!(
            CLIPPY.docs_for("needless_return").as_deref(),
            Some("https://rust-lang.github.io/rust-clippy/master/index.html#needless_return")
        );
        assert_eq!(CLIPPY.docs_for("a b"), None);
        assert_eq!(CLIPPY.docs_for("x?y=1"), None);
    }
}
