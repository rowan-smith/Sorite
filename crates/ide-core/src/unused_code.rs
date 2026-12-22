//! Unused code (P4-017): what the tools' unused-code findings can be
//! trusted for, and workspace declarations nothing refers to.
//!
//! - **Compiler findings.** The language modules name the rules that say
//!   something is unused ([`UnusedCode`]) and the constructs that make such
//!   a finding unsafe to trust: conditional compilation, reflection,
//!   dynamic imports, foreign exports. A finding in a file that uses one is
//!   shown as heuristic with the construct's reason, never as confirmed.
//! - **Unreferenced declarations.** An explicit scan (never automatic)
//!   reads each non-private declaration of the workspace with the syntax
//!   declaration queries (P4-006) and counts the occurrences of its name as
//!   a whole identifier in every searched file, comments, configuration and
//!   markup included. A declaration whose name appears nowhere but in its
//!   own declarations is reported as unreferenced; one used only from test
//!   files is reported as used only by tests. Counting names is
//!   conservative: any other use of the name, even a different symbol's,
//!   keeps a declaration off the list. Every result is heuristic, because
//!   code outside the workspace, reflection, interfaces and generated code
//!   can use it. Sorite writes no reachability analysis.
//!
//! Bounds: [`MAX_SCAN_FILES`] files of at most [`MAX_SCAN_FILE`] bytes,
//! [`MAX_CANDIDATES`] declarations, [`MAX_UNUSED_RESULTS`] results. The
//! scan runs on a worker; the owner thread only takes its answer.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use globset::{Glob, GlobSet, GlobSetBuilder};
use ide_languages::declarations::{
    Declaration, DeclarationKind, DeclarationLimits, Visibility, declarations,
};
use ide_languages::inspections::UnusedCode;

use crate::Ide;
use crate::invalidations::Invalidation;

/// Files a scan reads.
pub const MAX_SCAN_FILES: usize = 50_000;
/// Largest file read (larger files are skipped and counted).
pub const MAX_SCAN_FILE: u64 = 1024 * 1024;
/// Declarations a scan considers; past it the scan is truncated.
pub const MAX_CANDIDATES: usize = 20_000;
/// Results kept.
pub const MAX_UNUSED_RESULTS: usize = 2_000;
/// Files whose dynamic constructs are remembered.
const MAX_DYNAMIC_CACHE: usize = 4_096;
/// Largest file checked for dynamic constructs.
const MAX_DYNAMIC_FILE: u64 = 512 * 1024;

/// Names never reported: program entry points.
const ENTRY_POINTS: &[&str] = &["main", "Main", "__init__", "__main__"];

/// What an unused-code finding can be trusted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnusedTrust {
    /// The file uses none of the constructs its language names.
    Compiled,
    /// It does (the reason), or it could not be checked.
    Dynamic(&'static str),
}

const NOT_CHECKED: &str = "the file could not be checked for reflection or conditional compilation";

/// A file's modification time and the dynamic construct found in it.
type DynamicEntry = (Option<SystemTime>, Option<&'static str>);
/// The running scan's answer and its cancel flag.
type PendingScan = (Receiver<Result<ScanAnswer, String>>, Arc<AtomicBool>);

#[derive(Debug, Default)]
pub(crate) struct UnusedState {
    // Filled from `&self` lookups on the owner thread only.
    dynamic: Mutex<HashMap<PathBuf, DynamicEntry>>,
    scan: Option<Scan>,
}

#[derive(Debug)]
struct Scan {
    view: UnusedScan,
    job: Option<PendingScan>,
}

/// How a declaration is used, as far as the scan can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationUse {
    /// Its name appears nowhere but in its own declarations.
    Unreferenced,
    /// Its name appears elsewhere only in test files.
    TestsOnly,
}

impl DeclarationUse {
    pub fn rule(self) -> &'static str {
        match self {
            DeclarationUse::Unreferenced => "sorite/unreferenced-declaration",
            DeclarationUse::TestsOnly => "sorite/used-only-by-tests",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DeclarationUse::Unreferenced => "no reference in the workspace",
            DeclarationUse::TestsOnly => "used only by tests",
        }
    }
}

/// What every unreferenced-declaration finding says it cannot know.
pub const UNREFERENCED_CAVEAT: &str = "Heuristic: may be used outside the workspace, through an interface or trait, by reflection, by a framework or by generated code.";

/// One declaration the scan found unused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnusedDeclaration {
    pub path: PathBuf,
    /// Zero-based line and UTF-16 column of the name.
    pub line: u32,
    pub character: u32,
    pub name: String,
    pub kind: &'static str,
    pub container: Option<String>,
    pub usage: DeclarationUse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanState {
    Running,
    Done,
    Failed(String),
    Cancelled,
}

/// The scan, as frontends show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnusedScan {
    pub state: ScanState,
    pub findings: Vec<UnusedDeclaration>,
    /// Files read.
    pub files: usize,
    /// Files skipped (too large, not text).
    pub skipped: usize,
    /// Why the scan stopped early, if it did: its results are partial.
    pub truncated: Option<String>,
}

#[derive(Debug)]
struct ScanAnswer {
    findings: Vec<UnusedDeclaration>,
    files: usize,
    skipped: usize,
    truncated: Option<String>,
}

impl Ide {
    /// Every language's unused-code rules.
    fn unused_rules(&self) -> Vec<&'static UnusedCode> {
        let mut out: Vec<&'static UnusedCode> = Vec::new();
        for p in self.providers().iter() {
            if let Some(u) = p.unused_code()
                && !out.iter().any(|o| std::ptr::eq(*o, u))
            {
                out.push(u);
            }
        }
        out
    }

    /// For a finding that says something is unused, what it can be trusted
    /// for; `None` for any other finding. `text` is the document's text
    /// when it is open; a closed file is read (bounded) and remembered
    /// until it changes.
    pub fn unused_trust(
        &self,
        path: &Path,
        text: Option<&str>,
        source: Option<&str>,
        code: Option<&str>,
    ) -> Option<UnusedTrust> {
        let rules = self.unused_rules();
        let rule = rules.into_iter().find(|r| r.is_unused(source, code))?;
        let reason = match text {
            Some(text) => rule.dynamic_reason(text),
            None => self.dynamic_reason_of_file(path, rule),
        };
        Some(reason.map_or(UnusedTrust::Compiled, UnusedTrust::Dynamic))
    }

    fn dynamic_reason_of_file(&self, path: &Path, rule: &UnusedCode) -> Option<&'static str> {
        let meta = std::fs::metadata(path).ok();
        let stamp = meta.as_ref().and_then(|m| m.modified().ok());
        let mut cache = self
            .semantic
            .unused
            .dynamic
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((s, reason)) = cache.get(path)
            && *s == stamp
            && stamp.is_some()
        {
            return *reason;
        }
        let reason = match meta {
            Some(m) if m.len() <= MAX_DYNAMIC_FILE => match std::fs::read(path) {
                Ok(bytes) => rule.dynamic_reason(&String::from_utf8_lossy(&bytes)),
                Err(_) => Some(NOT_CHECKED),
            },
            _ => Some(NOT_CHECKED),
        };
        if cache.len() >= MAX_DYNAMIC_CACHE {
            cache.clear();
        }
        cache.insert(path.to_path_buf(), (stamp, reason));
        reason
    }

    /// Start a scan for declarations nothing in the workspace refers to.
    /// Replaces a finished scan; refused while one runs. Reads files only:
    /// nothing runs, so it needs no trust.
    pub fn start_unused_declaration_scan(&mut self) -> Result<(), String> {
        if self
            .semantic
            .unused
            .scan
            .as_ref()
            .is_some_and(|s| s.view.state == ScanState::Running)
        {
            return Err("a scan for unused declarations is already running".into());
        }
        if self.roots().is_empty() {
            return Err("Open a folder first".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let listing = self.file_listing_job(
            crate::search::SearchLimits {
                max_files: MAX_SCAN_FILES,
                max_file_bytes: MAX_SCAN_FILE,
                ..crate::search::SearchLimits::default()
            },
            Arc::clone(&cancel),
        )?;
        let grammars: HashMap<String, ide_languages::GrammarId> =
            crate::indexing::declarations::grammar_extensions(self.languages())
                .into_iter()
                .collect();
        let mut entry: HashSet<String> = ENTRY_POINTS.iter().map(|s| (*s).to_owned()).collect();
        let mut api = Vec::new();
        for root in self.roots() {
            let settings = self.unused_settings(root.root());
            entry.extend(settings.entry_points);
            let mut set = GlobSetBuilder::new();
            for g in &settings.public_api {
                if let Ok(glob) = Glob::new(g) {
                    set.add(glob);
                }
            }
            if let Ok(set) = set.build() {
                api.push((root.root().to_path_buf(), set));
            }
        }
        let open: HashMap<PathBuf, String> = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.text()))
            .collect();
        let job = ScanJob {
            grammars,
            entry,
            api,
            open,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("unused-declarations".into())
            .spawn(move || {
                let answer = match listing.run() {
                    crate::search::SearchOutput::Files(files, truncated, _) => {
                        Ok(job.run(&files, truncated, &stop))
                    }
                    crate::search::SearchOutput::Text(_) => Err("the listing failed".into()),
                };
                let _ = tx.send(answer);
                waker();
            })
            .map_err(|e| format!("could not start the scan: {e}"))?;
        self.semantic.unused.scan = Some(Scan {
            view: UnusedScan {
                state: ScanState::Running,
                findings: Vec::new(),
                files: 0,
                skipped: 0,
                truncated: None,
            },
            job: Some((rx, cancel)),
        });
        self.mark(Invalidation::Diagnostics { doc: None });
        Ok(())
    }

    /// Stop a running scan.
    pub fn cancel_unused_declaration_scan(&mut self) {
        if let Some(scan) = &mut self.semantic.unused.scan
            && let Some((_, cancel)) = scan.job.take()
        {
            cancel.store(true, Ordering::Relaxed);
            scan.view.state = ScanState::Cancelled;
            self.mark(Invalidation::Diagnostics { doc: None });
        }
    }

    /// The latest scan, if one was asked for.
    pub fn unused_declaration_scan(&self) -> Option<&UnusedScan> {
        self.semantic.unused.scan.as_ref().map(|s| &s.view)
    }

    /// Forget the scan's results.
    pub fn clear_unused_declaration_scan(&mut self) {
        self.cancel_unused_declaration_scan();
        if self.semantic.unused.scan.take().is_some() {
            self.mark(Invalidation::Diagnostics { doc: None });
        }
    }

    /// From [`Ide::poll`]: take a finished scan's answer.
    pub(crate) fn unused_declaration_tick(&mut self) {
        let Some(scan) = &mut self.semantic.unused.scan else {
            return;
        };
        let Some((rx, _)) = &scan.job else {
            return;
        };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the scan stopped".into()),
        };
        scan.job = None;
        match answer {
            Ok(a) => {
                scan.view = UnusedScan {
                    state: ScanState::Done,
                    findings: a.findings,
                    files: a.files,
                    skipped: a.skipped,
                    truncated: a.truncated,
                };
            }
            Err(e) => scan.view.state = ScanState::Failed(e),
        }
        self.mark(Invalidation::Diagnostics { doc: None });
    }
}

struct ScanJob {
    grammars: HashMap<String, ide_languages::GrammarId>,
    entry: HashSet<String>,
    /// Each folder's public-API globs.
    api: Vec<(PathBuf, GlobSet)>,
    /// Unsaved documents, read instead of their files.
    open: HashMap<PathBuf, String>,
}

/// A test file by the usual conventions of the supported ecosystems.
pub fn is_test_file(path: &Path) -> bool {
    let in_test_dir = path.components().any(|c| {
        matches!(
            c.as_os_str().to_str(),
            Some("tests" | "test" | "__tests__" | "spec" | "testing")
        ) || c
            .as_os_str()
            .to_str()
            .is_some_and(|s| s.ends_with(".Tests") || s.ends_with(".Test"))
    });
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    // `FooTest.java`, `FooTests.cs`: a capitalised suffix, so `Attest.cs`
    // and `contests.rs` are not tests.
    let stem = name.split('.').next().unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    in_test_dir
        || lower.starts_with("test_")
        || lower.contains("_test.")
        || lower.contains("_tests.")
        || lower.contains(".test.")
        || lower.contains(".spec.")
        || matches!(stem, "test" | "tests" | "Test" | "Tests" | "conftest")
        || (stem.len() > 4 && (stem.ends_with("Test") || stem.ends_with("Tests")))
}

/// Whether a declaration is one the scan reports on: visible beyond its
/// file or module, where the compiler does not report it. Without a
/// modifier, Rust items and JavaScript bindings that are not exported are
/// private (the compiler's to report), C# members are private but types
/// internal, Java members are package-private, and Python has no
/// visibility at all.
fn considered(d: &Declaration, grammar: ide_languages::GrammarId) -> bool {
    use ide_languages::GrammarId as G;
    let visible = match d.visibility {
        Some(Visibility::Public | Visibility::Restricted) => true,
        Some(Visibility::Private) => false,
        None => match grammar {
            G::Rust | G::JavaScript | G::TypeScript | G::Tsx => false,
            G::CSharp => matches!(
                d.kind,
                DeclarationKind::Class
                    | DeclarationKind::Struct
                    | DeclarationKind::Enum
                    | DeclarationKind::Interface
            ),
            _ => true,
        },
    };
    visible
        && matches!(
            d.kind,
            DeclarationKind::Class
                | DeclarationKind::Struct
                | DeclarationKind::Enum
                | DeclarationKind::Interface
                | DeclarationKind::Type
                | DeclarationKind::Function
                | DeclarationKind::Method
                | DeclarationKind::Constant
                | DeclarationKind::Macro
        )
        && d.name.chars().count() > 1
}

/// Whole identifiers of `text`.
fn identifiers(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .filter(|w| !w.is_empty())
}

impl ScanJob {
    fn text(&self, path: &Path) -> Result<String, ()> {
        if let Some(t) = self.open.get(path) {
            return Ok(t.clone());
        }
        let bytes = std::fs::read(path).map_err(|_| ())?;
        if bytes.len() as u64 > MAX_SCAN_FILE || bytes.contains(&0) {
            return Err(());
        }
        String::from_utf8(bytes).map_err(|_| ())
    }

    fn public_api(&self, path: &Path) -> bool {
        self.api
            .iter()
            .any(|(root, set)| path.strip_prefix(root).is_ok_and(|rel| set.is_match(rel)))
    }

    fn run(&self, files: &[PathBuf], listing: Option<String>, cancel: &AtomicBool) -> ScanAnswer {
        let mut truncated = listing;
        let mut skipped = 0;
        // Declarations by name, with whether each is in a test file.
        let mut candidates: Vec<(PathBuf, Declaration, bool)> = Vec::new();
        let limits = DeclarationLimits {
            max_bytes: MAX_SCAN_FILE as usize,
            ..DeclarationLimits::default()
        };
        // First pass: declarations.
        let mut texts_read = 0;
        for path in files {
            if cancel.load(Ordering::Relaxed) {
                truncated = Some("cancelled".into());
                break;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase);
            let Some(grammar) = ext.and_then(|e| self.grammars.get(&e).copied()) else {
                continue;
            };
            let test = is_test_file(path);
            if test || self.public_api(path) {
                continue;
            }
            let Ok(text) = self.text(path) else {
                skipped += 1;
                continue;
            };
            texts_read += 1;
            let Ok(found) = declarations(grammar, &text, &limits) else {
                skipped += 1;
                continue;
            };
            for d in found.items.into_iter().filter(|d| considered(d, grammar)) {
                if self.entry.contains(&d.name) {
                    continue;
                }
                if candidates.len() >= MAX_CANDIDATES {
                    truncated.get_or_insert_with(|| {
                        format!(
                            "more than {MAX_CANDIDATES} declarations; the rest were not checked"
                        )
                    });
                    break;
                }
                candidates.push((path.clone(), d, test));
            }
        }
        let names: HashSet<&str> = candidates.iter().map(|(_, d, _)| d.name.as_str()).collect();
        // Second pass: occurrences of those names, in and out of tests.
        let mut outside: HashMap<&str, usize> = HashMap::new();
        let mut in_tests: HashMap<&str, usize> = HashMap::new();
        let mut read = 0;
        for path in files {
            if cancel.load(Ordering::Relaxed) {
                truncated = Some("cancelled".into());
                break;
            }
            let Ok(text) = self.text(path) else {
                continue;
            };
            read += 1;
            let test = is_test_file(path);
            for word in identifiers(&text) {
                if let Some(name) = names.get(word) {
                    let map = if test { &mut in_tests } else { &mut outside };
                    *map.entry(name).or_default() += 1;
                }
            }
        }
        let _ = texts_read;
        // How many declarations each name has (each declares it once).
        let mut declared: HashMap<&str, usize> = HashMap::new();
        for (_, d, _) in &candidates {
            *declared.entry(d.name.as_str()).or_default() += 1;
        }
        let mut findings = Vec::new();
        if truncated.as_deref() != Some("cancelled") {
            for (path, d, _) in &candidates {
                let name = d.name.as_str();
                let own = declared.get(name).copied().unwrap_or(0);
                let used_outside = outside.get(name).copied().unwrap_or(0);
                let used_in_tests = in_tests.get(name).copied().unwrap_or(0);
                // Every occurrence outside tests is one of its declarations
                // (or the name is declared again by something the scan does
                // not consider, which is then an occurrence and keeps it).
                if used_outside > own {
                    continue;
                }
                let usage = if used_in_tests == 0 {
                    DeclarationUse::Unreferenced
                } else {
                    DeclarationUse::TestsOnly
                };
                if findings.len() >= MAX_UNUSED_RESULTS {
                    truncated.get_or_insert_with(|| {
                        format!("more than {MAX_UNUSED_RESULTS} results; the rest are not listed")
                    });
                    break;
                }
                findings.push(UnusedDeclaration {
                    path: path.clone(),
                    line: d.line,
                    character: d.character,
                    name: d.name.clone(),
                    kind: d.kind.label(),
                    container: d.container.clone(),
                    usage,
                });
            }
        }
        findings.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        ScanAnswer {
            findings,
            files: read,
            skipped,
            truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_files_follow_the_usual_conventions() {
        for t in [
            "src/tests/a.rs",
            "tests/it.rs",
            "app/test_models.py",
            "src/a.test.ts",
            "src/a.spec.js",
            "pkg/a_test.go",
            "src/FooTest.java",
            "Lib.Tests/UnitTest1.cs",
        ] {
            assert!(is_test_file(Path::new(t)), "{t}");
        }
        for f in [
            "src/lib.rs",
            "src/contest.rs",
            "src/contests.rs",
            "app/models.py",
            "src/Attest.cs",
        ] {
            assert!(!is_test_file(Path::new(f)), "{f}");
        }
    }

    #[test]
    fn identifiers_are_whole_words() {
        let words: Vec<&str> = identifiers("a.b_c(d$e) // f1").collect();
        assert_eq!(words, ["a", "b_c", "d$e", "f1"]);
    }
}
