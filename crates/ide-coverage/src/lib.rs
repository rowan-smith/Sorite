//! Code coverage reports (Phase 3 027).
//!
//! Every ecosystem's coverage tool can write one of three standard
//! formats, and this crate reads them into one model:
//!
//! - **LCOV** tracefiles (`lcov.info`): `cargo llvm-cov`, coverage.py,
//!   Jest and Vitest, `gcovr --lcov`.
//! - **Cobertura XML**: coverlet (.NET), coverage.py, `gcovr --cobertura`.
//! - **JaCoCo XML**: JaCoCo (Java).
//!
//! Reports come from tools running workspace code, or from a file the
//! user imports, so they are untrusted input: every size is bounded, XML
//! documents may not define entities, and a report that cannot be read
//! is refused with a reason rather than half-read silently. What was
//! dropped because of a bound is counted.
//!
//! Paths stay as the report wrote them. Resolving them to workspace files
//! (and refusing files outside it) is the host's job.

use std::collections::BTreeMap;
use std::fmt;

mod lcov;
pub mod line_tests;
mod xml;

/// Largest report read, in bytes.
pub const MAX_REPORT_BYTES: usize = 64 * 1024 * 1024;
/// Most source files one report keeps; more are dropped and counted.
pub const MAX_FILES: usize = 20_000;
/// Most line records kept over a whole report; more are dropped and
/// counted.
pub const MAX_LINE_RECORDS: usize = 5_000_000;
/// Highest line number accepted.
pub const MAX_LINE: u32 = 10_000_000;
/// Most functions kept per file.
pub const MAX_FUNCTIONS: usize = 50_000;
/// Longest path or function name kept, in bytes.
pub const MAX_NAME: usize = 4_096;
/// Most XML nodes parsed.
const MAX_XML_NODES: u32 = 20_000_000;

/// The format a report was written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Lcov,
    Cobertura,
    Jacoco,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Lcov => "LCOV",
            Format::Cobertura => "Cobertura XML",
            Format::Jacoco => "JaCoCo XML",
        }
    }
}

/// One line's record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineHits {
    /// Times the line ran (JaCoCo: instructions covered, so only zero or
    /// not zero is meaningful; see [`Report::exact_counts`]).
    pub hits: u64,
    /// Branches on the line, as (covered, total), when the tool reports
    /// them.
    pub branches: Option<(u32, u32)>,
}

/// A function or method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    /// One-based line it starts on, when known.
    pub line: Option<u32>,
    pub hits: u64,
}

/// One source file's coverage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileCoverage {
    /// As the report wrote it: absolute, or relative to one of
    /// [`Report::sources`] or to a source root (JaCoCo:
    /// `package/File.java`).
    pub path: String,
    /// By one-based line number.
    pub lines: BTreeMap<u32, LineHits>,
    pub functions: Vec<Function>,
}

/// Covered and total counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ratio {
    pub covered: u64,
    pub total: u64,
}

impl Ratio {
    pub fn add(&mut self, other: Ratio) {
        self.covered += other.covered;
        self.total += other.total;
    }

    /// Covered share in percent, `None` when there is nothing to cover.
    pub fn percent(self) -> Option<f64> {
        (self.total > 0).then(|| self.covered as f64 * 100.0 / self.total as f64)
    }
}

/// Line, branch and function totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub lines: Ratio,
    pub branches: Ratio,
    pub functions: Ratio,
}

impl Totals {
    pub fn add(&mut self, other: Totals) {
        self.lines.add(other.lines);
        self.branches.add(other.branches);
        self.functions.add(other.functions);
    }
}

impl FileCoverage {
    pub fn totals(&self) -> Totals {
        let mut t = Totals::default();
        for line in self.lines.values() {
            t.lines.total += 1;
            if line.hits > 0 {
                t.lines.covered += 1;
            }
            if let Some((covered, total)) = line.branches {
                t.branches.covered += u64::from(covered);
                t.branches.total += u64::from(total);
            }
        }
        for f in &self.functions {
            t.functions.total += 1;
            if f.hits > 0 {
                t.functions.covered += 1;
            }
        }
        t
    }
}

/// A whole report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub format: Format,
    /// Files in report order, each path once.
    pub files: Vec<FileCoverage>,
    /// Folders relative paths start from (Cobertura `<source>`).
    pub sources: Vec<String>,
    /// Hit counts are execution counts. False for JaCoCo, whose line
    /// counts are instructions: only covered or not is meaningful.
    pub exact_counts: bool,
    /// Files not kept because of [`MAX_FILES`].
    pub dropped_files: usize,
    /// Line records and functions not kept because of the bounds, and
    /// records that could not be read.
    pub dropped_records: usize,
}

impl Report {
    pub fn totals(&self) -> Totals {
        let mut t = Totals::default();
        for f in &self.files {
            t.add(f.totals());
        }
        t
    }
}

/// Why a report was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverageError {
    TooLarge {
        bytes: usize,
    },
    NotText,
    /// None of the formats this crate reads.
    Unrecognised,
    /// The format was recognised, but the report is broken.
    Malformed {
        format: Format,
        reason: String,
    },
}

impl fmt::Display for CoverageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoverageError::TooLarge { bytes } => write!(
                f,
                "the report is {} MiB; at most {} MiB is read",
                bytes / (1024 * 1024),
                MAX_REPORT_BYTES / (1024 * 1024)
            ),
            CoverageError::NotText => write!(f, "the report is not UTF-8 text"),
            CoverageError::Unrecognised => write!(
                f,
                "not a coverage report in a format Sorite reads (LCOV, Cobertura XML or JaCoCo XML)"
            ),
            CoverageError::Malformed { format, reason } => {
                write!(f, "the {} report cannot be read: {reason}", format.label())
            }
        }
    }
}

impl std::error::Error for CoverageError {}

/// Read a report, telling its format from its content.
pub fn parse(bytes: &[u8]) -> Result<Report, CoverageError> {
    if bytes.len() > MAX_REPORT_BYTES {
        return Err(CoverageError::TooLarge { bytes: bytes.len() });
    }
    let text = std::str::from_utf8(bytes).map_err(|_| CoverageError::NotText)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match sniff(text).ok_or(CoverageError::Unrecognised)? {
        Format::Lcov => lcov::parse(text),
        Format::Cobertura | Format::Jacoco => xml::parse(text),
    }
}

/// The format of a report's text, from its first records.
pub fn sniff(text: &str) -> Option<Format> {
    let head: String = text.chars().take(4096).collect();
    let trimmed = head.trim_start();
    if trimmed.starts_with('<') {
        if head.contains("<report") && (head.contains("JACOCO") || head.contains("<sessioninfo")) {
            return Some(Format::Jacoco);
        }
        if head.contains("<coverage") {
            return Some(Format::Cobertura);
        }
        if head.contains("<report") {
            return Some(Format::Jacoco);
        }
        return None;
    }
    let lcov = trimmed.lines().take(8).any(|l| {
        let l = l.trim();
        l.starts_with("SF:") || l.starts_with("TN:")
    });
    lcov.then_some(Format::Lcov)
}

/// Builds a report, merging records for the same file.
struct Builder {
    format: Format,
    files: Vec<FileCoverage>,
    index: BTreeMap<String, usize>,
    records: usize,
    report: Report,
}

impl Builder {
    fn new(format: Format) -> Self {
        Self {
            format,
            files: Vec::new(),
            index: BTreeMap::new(),
            records: 0,
            report: Report {
                format,
                files: Vec::new(),
                sources: Vec::new(),
                exact_counts: format != Format::Jacoco,
                dropped_files: 0,
                dropped_records: 0,
            },
        }
    }

    fn malformed(&self, reason: impl Into<String>) -> CoverageError {
        CoverageError::Malformed {
            format: self.format,
            reason: reason.into(),
        }
    }

    /// The file `path`, merged with earlier records of it; `None` when the
    /// file bound is reached (the file is counted as dropped once).
    fn file(&mut self, path: &str) -> Option<usize> {
        let path = bounded(path);
        if let Some(&i) = self.index.get(&path) {
            return Some(i);
        }
        if self.files.len() >= MAX_FILES {
            self.report.dropped_files += 1;
            // Remember it, so later records of it are not counted again.
            self.index.insert(path, usize::MAX);
            return None;
        }
        self.index.insert(path.clone(), self.files.len());
        self.files.push(FileCoverage {
            path,
            ..Default::default()
        });
        Some(self.files.len() - 1)
    }

    fn line(&mut self, file: usize, line: u32, hits: u64, branches: Option<(u32, u32)>) {
        if file == usize::MAX {
            return;
        }
        if line == 0 || line > MAX_LINE {
            self.report.dropped_records += 1;
            return;
        }
        let lines = &mut self.files[file].lines;
        if let Some(existing) = lines.get_mut(&line) {
            // The same line from another test binary or class: runs add
            // up; branches are the same branches, so the best count wins.
            existing.hits = existing.hits.saturating_add(hits);
            existing.branches = match (existing.branches, branches) {
                (Some((c1, t1)), Some((c2, t2))) => Some((c1.max(c2), t1.max(t2))),
                (a, b) => a.or(b),
            };
            return;
        }
        if self.records >= MAX_LINE_RECORDS {
            self.report.dropped_records += 1;
            return;
        }
        self.records += 1;
        lines.insert(line, LineHits { hits, branches });
    }

    /// Add branch counts to a line (LCOV gives them apart from `DA`).
    fn branches(&mut self, file: usize, line: u32, covered: u32, total: u32) {
        if file == usize::MAX || line == 0 || line > MAX_LINE {
            return;
        }
        match self.files[file].lines.get_mut(&line) {
            Some(l) => {
                // Another record of the same file (another test binary)
                // names the same branches: the best count wins.
                let (c, t) = l.branches.unwrap_or((0, 0));
                l.branches = Some((c.max(covered), t.max(total)));
            }
            None => {
                if self.records >= MAX_LINE_RECORDS {
                    self.report.dropped_records += 1;
                    return;
                }
                self.records += 1;
                // A branch on a line without a line record: the line ran
                // if any branch was taken.
                self.files[file].lines.insert(
                    line,
                    LineHits {
                        hits: u64::from(covered > 0),
                        branches: Some((covered, total)),
                    },
                );
            }
        }
    }

    fn function(&mut self, file: usize, name: &str, line: Option<u32>, hits: u64) {
        if file == usize::MAX {
            return;
        }
        let functions = &mut self.files[file].functions;
        if let Some(f) = functions.iter_mut().find(|f| f.name == name) {
            f.hits = f.hits.saturating_add(hits);
            if f.line.is_none() {
                f.line = line.filter(|l| *l > 0 && *l <= MAX_LINE);
            }
            return;
        }
        if functions.len() >= MAX_FUNCTIONS {
            self.report.dropped_records += 1;
            return;
        }
        functions.push(Function {
            name: bounded(name),
            line: line.filter(|l| *l > 0 && *l <= MAX_LINE),
            hits,
        });
    }

    fn finish(mut self) -> Report {
        self.report.files = self.files;
        self.report
    }
}

fn bounded(text: &str) -> String {
    if text.len() <= MAX_NAME {
        return text.to_owned();
    }
    let mut end = MAX_NAME;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}
