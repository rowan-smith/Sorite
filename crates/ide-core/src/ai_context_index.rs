//! Index-backed context sources for P4-033 (repository-aware AI).
//!
//! Three sources over state the core already holds, each read-only:
//!
//! - `sorite.context.declaration`: the lines of a declaration the symbol
//!   index found. The file is read through [`Ide::file_context`] (the same
//!   checks as an attached file), and the declaration must still be where
//!   the index put it, or nothing is shared.
//! - `sorite.context.affected_tests`: the latest affected-tests answer
//!   (P4-024), as computed. Nothing is recomputed for it.
//! - `sorite.context.frameworks`: the framework facts of the last scan
//!   (P4-020/021), with the basis of each.
//!
//! Every item is labelled `derived` by its source kind
//! ([`ide_ai::context::SourceKind::class`]): what the index, the impact
//! heuristic or framework conventions chose may be wrong. Paths are named
//! only where [`Ide::shared_display`] allows; others are counted.

use std::fmt::Write as _;

use ide_ai::host::{ContextItem, ContextRequest, HostError};

use crate::Ide;
use crate::ai_context_sources::clip;
use crate::ai_host::wrong_source;

/// Lines of one declaration shared, at most (its doc comment included).
pub(crate) const MAX_DECLARATION_LINES: usize = 80;
/// Comment and attribute lines kept above a declaration.
const MAX_LEADING_LINES: usize = 12;
/// Affected tests listed.
const MAX_AFFECTED: usize = 200;
/// Framework facts listed.
const MAX_FACTS: usize = 300;
/// Framework findings listed.
const MAX_FRAMEWORK_FINDINGS: usize = 50;

fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn indent(line: &str) -> usize {
    line.chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

fn is_leading(line: &str) -> bool {
    let t = line.trim_start();
    ["///", "//", "/*", "*", "#", "@", "--", "'''", "\"\"\""]
        .iter()
        .any(|p| t.starts_with(p))
}

/// The 1-based inclusive line range of the declaration at 1-based `line`
/// of `lines`: its leading comments and attributes, then the lines until
/// the code returns to the declaration's own indentation (a closing
/// bracket there is kept), at most [`MAX_DECLARATION_LINES`] in all. A
/// text heuristic shared by every language: it never interprets syntax,
/// and the item is labelled derived.
pub(crate) fn declaration_span(lines: &[&str], line: usize) -> Option<(usize, usize)> {
    let at = line.checked_sub(1).filter(|&i| i < lines.len())?;
    let mut start = at;
    while start > 0
        && at - (start - 1) <= MAX_LEADING_LINES
        && !lines[start - 1].trim().is_empty()
        && is_leading(lines[start - 1])
    {
        start -= 1;
    }
    let base = indent(lines[at]);
    let first = lines[at].trim_end();
    let mut end = at;
    let one_line = first.ends_with(';') && !first.contains('{');
    if !one_line {
        let mut i = at + 1;
        while i < lines.len() && i - start < MAX_DECLARATION_LINES {
            let text = lines[i];
            if text.trim().is_empty() {
                i += 1;
                continue;
            }
            if indent(text) <= base {
                let t = text.trim_start();
                if t.starts_with(['}', ')', ']']) || t == "end" || t.starts_with("end ") {
                    end = i;
                }
                break;
            }
            end = i;
            i += 1;
        }
    }
    Some((start + 1, end + 1))
}

impl Ide {
    /// Context source `sorite.context.declaration`.
    pub(crate) fn declaration_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Declaration { path, line, name } = request else {
            return Err(wrong_source());
        };
        let file = self.file_context(path)?;
        let lines: Vec<&str> = file.text.lines().collect();
        let at = *line as usize;
        let found = lines
            .get(at.wrapping_sub(1))
            .is_some_and(|l| !name.is_empty() && l.contains(name.as_str()));
        if !found {
            return Err(HostError::Unavailable(format!(
                "the index is out of date: `{}` is no longer on line {line}",
                clip(name, 80)
            )));
        }
        let (start, end) = declaration_span(&lines, at)
            .ok_or_else(|| HostError::Unavailable("the line is outside the file".into()))?;
        let mut text = lines[start - 1..end].join("\n");
        text.push('\n');
        Ok(ContextItem {
            lines: Some((start as u32, end as u32)),
            text,
            ..file
        })
    }

    /// Context source `sorite.context.affected_tests`.
    pub(crate) fn affected_tests_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::AffectedTests = request else {
            return Err(wrong_source());
        };
        if self.roots().is_empty() {
            return Err(HostError::NoWorkspace);
        }
        use crate::test_explorer::AffectedState;
        let answer = match self.affected_tests() {
            Some(AffectedState::Ready(answer)) => answer,
            Some(AffectedState::Computing) => {
                return Err(HostError::Unavailable(
                    "the affected tests are still being worked out".into(),
                ));
            }
            Some(AffectedState::Failed(e)) => {
                return Err(HostError::Unavailable(format!(
                    "finding the affected tests failed: {}",
                    clip(&e, 200)
                )));
            }
            None => {
                return Err(HostError::Unavailable(
                    "no affected tests were found yet (Test: Find Affected Tests)".into(),
                ));
            }
        };
        let mut withheld = 0usize;
        let mut text = String::from(
            "affected tests: a suggestion from names and references, not a proof; \
             a test not listed may still be affected\n",
        );
        text.push_str("changes considered:\n");
        for path in &answer.changes {
            match self.shared_display(path) {
                Some(shown) => {
                    let _ = writeln!(text, "  {shown}");
                }
                None => withheld += 1,
            }
        }
        if withheld > 0 {
            let _ = writeln!(text, "  ({withheld} files that are not shared)");
        }
        text.push_str("suggested tests:\n");
        for t in answer.tests.iter().take(MAX_AFFECTED) {
            let _ = writeln!(
                text,
                "  {} [{}] {}: {}",
                clip(&t.label, 160),
                clip(&t.project, 120),
                t.basis.label(),
                clip(&t.reason, 200)
            );
        }
        if answer.tests.is_empty() {
            text.push_str("  (none)\n");
        }
        if answer.tests.len() > MAX_AFFECTED || answer.truncated {
            text.push_str("  (cut short by a bound: more tests may be affected)\n");
        }
        let unmatched = answer
            .unmatched
            .iter()
            .filter(|p| self.shared_display(p).is_some())
            .count();
        if unmatched > 0 {
            let _ = writeln!(text, "{unmatched} changed file(s) led to no test");
        }
        Ok(ContextItem {
            file_name: Some("affected tests".into()),
            path: None,
            language: String::new(),
            revision: fingerprint(&text),
            text,
            lines: None,
        })
    }

    /// Context source `sorite.context.frameworks`.
    pub(crate) fn frameworks_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Frameworks { project } = request else {
            return Err(wrong_source());
        };
        if self.roots().is_empty() {
            return Err(HostError::NoWorkspace);
        }
        use crate::frameworks::{LinkTarget, ReportState};
        let report = self
            .framework_report()
            .filter(|r| project.as_ref().is_none_or(|p| p == &r.project))
            .ok_or_else(|| {
                HostError::Unavailable(
                    "no framework scan of that project yet (Project: Show Frameworks)".into(),
                )
            })?;
        match &report.state {
            ReportState::Running => {
                return Err(HostError::Unavailable(
                    "the framework scan is still running".into(),
                ));
            }
            ReportState::Failed(e) => {
                return Err(HostError::Unavailable(format!(
                    "the framework scan failed: {}",
                    clip(e, 200)
                )));
            }
            ReportState::Done => {}
        }
        let mut text = format!(
            "framework facts of {} ({} files read){}\n",
            clip(&report.project, 120),
            report.files_read,
            report
                .truncated
                .as_deref()
                .map_or(String::new(), |t| format!("; cut short: {}", clip(t, 200)))
        );
        text.push_str("frameworks:\n");
        for f in &report.frameworks {
            let _ = writeln!(
                text,
                "  {} {}{}",
                f.name,
                f.version.as_deref().unwrap_or("(version not stated)"),
                if f.version.is_some() && f.version_supported() == Some(false) {
                    " (a version this module does not know)"
                } else {
                    ""
                }
            );
        }
        let mut withheld = 0usize;
        let mut listed = 0usize;
        let mut kind = None;
        for fact in &report.facts {
            let Some(shown) = self.shared_display(&fact.place.path) else {
                withheld += 1;
                continue;
            };
            if listed == MAX_FACTS {
                text.push_str("  (more facts not listed)\n");
                break;
            }
            if kind != Some(fact.kind) {
                let _ = writeln!(text, "{}:", fact.kind.label().to_lowercase());
                kind = Some(fact.kind);
            }
            let link = match &fact.link {
                Some(LinkTarget::Resolved(p)) => {
                    self.shared_display(&p.path).map_or(String::new(), |s| {
                        format!(" -> {} ({s}:{})", clip(&p.name, 120), p.line + 1)
                    })
                }
                Some(LinkTarget::Ambiguous(places)) => {
                    format!(" -> {} candidates", places.len())
                }
                Some(LinkTarget::Unresolved(name)) => {
                    format!(" -> {} (not found in the project)", clip(name, 120))
                }
                None => String::new(),
            };
            let _ = writeln!(
                text,
                "  {} {} [{}, {}] {shown}:{}{link}",
                clip(&fact.name, 160),
                clip(&fact.detail, 200),
                fact.framework,
                fact.basis.label(),
                fact.place.line + 1
            );
            listed += 1;
        }
        if withheld > 0 {
            let _ = writeln!(text, "({withheld} facts in files that are not shared)");
        }
        if !report.findings.is_empty() {
            text.push_str("findings:\n");
            for f in report.findings.iter().take(MAX_FRAMEWORK_FINDINGS) {
                let _ = writeln!(
                    text,
                    "  {} [{}]: {}",
                    f.rule,
                    f.basis.label(),
                    clip(&f.message, 300)
                );
            }
        }
        Ok(ContextItem {
            file_name: Some(format!("frameworks of {}", clip(&report.project, 80))),
            path: None,
            language: String::new(),
            revision: fingerprint(&text),
            text,
            lines: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::declaration_span;

    fn span(text: &str, line: usize) -> Option<(usize, usize)> {
        let lines: Vec<&str> = text.lines().collect();
        declaration_span(&lines, line)
    }

    #[test]
    fn braces_end_where_the_indentation_returns() {
        let rust = "use x;\n\n/// Adds.\n#[inline]\npub fn add(a: i32) -> i32 {\n    a + 1\n}\n\nfn other() {}\n";
        assert_eq!(span(rust, 5), Some((3, 7)));
        assert_eq!(span(rust, 9), Some((9, 9)));
    }

    #[test]
    fn indentation_languages_end_at_the_next_outer_line() {
        let py = "class Cart:\n    def total(self):\n        return 1\n\n    def empty(self):\n        pass\n";
        assert_eq!(span(py, 2), Some((2, 3)));
        assert_eq!(span(py, 1), Some((1, 6)));
    }

    #[test]
    fn spans_are_bounded_and_lines_outside_the_file_are_refused() {
        let mut long = String::from("fn big() {\n");
        for _ in 0..500 {
            long.push_str("    x();\n");
        }
        long.push_str("}\n");
        let (start, end) = span(&long, 1).unwrap();
        assert_eq!(start, 1);
        assert!(end - start < super::MAX_DECLARATION_LINES);
        assert_eq!(span("a\n", 3), None);
        assert_eq!(span("a\n", 0), None);
        assert_eq!(span("int x;\nint y;\n", 1), Some((1, 1)));
    }
}
