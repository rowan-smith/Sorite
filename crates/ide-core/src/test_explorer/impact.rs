//! Affected tests for a change (P4-024).
//!
//! Given changed files, suggest the tests likely to be affected, each
//! with the basis it was found on, from the most to the least trusted:
//!
//! 1. **Changed:** the test's own file changed.
//! 2. **Build:** a build file of the test's project, or of a project it
//!    depends on, changed (the project graph).
//! 3. **Reference:** a test file of the changed file's project, or of a
//!    project that depends on it, names something the changed file
//!    declares (or its module name). Names are matched as whole words,
//!    not resolved: a test is chosen by the nearest test above the
//!    mention, and a mention above every test (an import) chooses the
//!    whole file.
//! 4. **Naming:** a test file named after the changed file
//!    (`cart.rs` and `cart_test.rs`, `Cart.cs` and `CartTests.cs`).
//!
//! Per-test coverage would come first, but no tests provider records it
//! yet. The answer is **never complete**: a test that reaches the change
//! through reflection, configuration, data files or a name the change
//! does not declare is missed, and the report says so. The work runs on
//! a worker thread and reads only test files, each within the static
//! discovery bounds.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use ide_languages::declarations::{DeclarationLimits, declarations};
use ide_languages::syntax::GrammarId;
use ide_languages::testing::{MAX_TEST_SOURCE, TestKind, TestRef};

/// Changed files considered; more and the answer is cut (and says so).
pub const MAX_AFFECTED_CHANGES: usize = 500;
/// Tests one answer lists.
pub const MAX_AFFECTED_TESTS: usize = 5_000;
/// Names taken from one changed file.
const MAX_NAMES: usize = 200;
/// Names collected for one change through the reference graph.
const MAX_TOTAL_NAMES: usize = 4_000;
/// Steps through source files that mention the change.
pub const MAX_HOPS: usize = 1;
/// Source files listed per project.
const MAX_SOURCE_FILES: usize = 20_000;
/// Bytes of test files read for one answer.
const MAX_READ: usize = 64 * 1024 * 1024;
/// Names too common to tell anything (matched case-sensitively).
const COMMON: &[&str] = &[
    "new", "main", "test", "tests", "init", "self", "this", "default", "get", "set", "run",
    "value", "data", "name", "type", "from", "into", "list", "item", "error", "result", "option",
    "string", "len", "size", "str", "int", "bool", "none", "args", "config", "setup", "update",
    "mod", "lib", "index", "utils", "util", "common", "helpers", "__init__", "conftest",
];

/// Why a test is suggested, most trusted first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImpactBasis {
    Changed,
    Build,
    Reference,
    Naming,
}

impl ImpactBasis {
    pub fn label(self) -> &'static str {
        match self {
            ImpactBasis::Changed => "test changed",
            ImpactBasis::Build => "build file changed",
            ImpactBasis::Reference => "names the change",
            ImpactBasis::Naming => "named after the change",
        }
    }
}

/// One suggested test (or suite, when a whole file is chosen).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffectedTest {
    pub project: String,
    pub id: String,
    pub label: String,
    pub kind: TestKind,
    pub basis: ImpactBasis,
    /// What it was found by, for the person: "mentions `Cart`".
    pub reason: String,
}

/// The suggestion for a set of changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AffectedTests {
    /// The changed files considered.
    pub changes: Vec<PathBuf>,
    pub tests: Vec<AffectedTest>,
    /// Changed files no suggestion came from.
    pub unmatched: Vec<PathBuf>,
    /// A bound cut the answer short.
    pub truncated: bool,
}

impl AffectedTests {
    /// The suggestions of one project, as a run selection.
    pub fn selection(&self, project: &str) -> Vec<TestRef> {
        let mut seen = BTreeSet::new();
        self.tests
            .iter()
            .filter(|t| t.project == project && seen.insert(t.id.clone()))
            .map(|t| TestRef {
                id: t.id.clone(),
                kind: t.kind,
            })
            .collect()
    }

    /// Projects with suggestions, in order.
    pub fn projects(&self) -> Vec<String> {
        let set: BTreeSet<&str> = self.tests.iter().map(|t| t.project.as_str()).collect();
        set.into_iter().map(str::to_owned).collect()
    }
}

/// Where a request for affected tests stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AffectedState {
    Computing,
    Ready(Arc<AffectedTests>),
    Failed(String),
}

/// One item of a test file, for choosing the test around a mention.
#[derive(Debug, Clone)]
pub(super) struct FileItem {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) kind: TestKind,
    pub(super) line: Option<u32>,
    pub(super) top: bool,
}

/// A project as the worker sees it.
#[derive(Debug, Clone)]
pub(super) struct ProjectInput {
    pub(super) id: String,
    pub(super) root: PathBuf,
    /// Test files (project-relative) and their items.
    pub(super) files: BTreeMap<String, Vec<FileItem>>,
    /// Projects that depend on this one, directly or not.
    pub(super) dependents: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct ImpactInput {
    pub(super) changes: Vec<PathBuf>,
    pub(super) projects: Vec<ProjectInput>,
    /// Extension -> grammar with a declaration query.
    pub(super) grammars: HashMap<String, GrammarId>,
    /// Unsaved text of changed files that are open.
    pub(super) texts: HashMap<PathBuf, String>,
    /// Bounds for listing a project's source files.
    pub(super) limits: ide_languages::provider::SnapshotLimits,
}

/// A running computation.
pub(super) struct AffectedJob {
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) result: Receiver<AffectedTests>,
}

impl std::fmt::Debug for AffectedJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AffectedJob").finish_non_exhaustive()
    }
}

impl AffectedJob {
    pub(super) fn start(input: ImpactInput, waker: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let flag = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("affected-tests".into())
            .spawn(move || {
                let out = affected(&input, &flag);
                if !flag.load(Ordering::Relaxed) && tx.send(out).is_ok() {
                    waker();
                }
            })
            .ok()?;
        Some(Self { cancel, result: rx })
    }
}

impl Drop for AffectedJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Build and project files: a change runs every test of the project and
/// of the projects that depend on it.
fn is_build_file(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "Cargo.toml",
        "Cargo.lock",
        "pyproject.toml",
        "setup.py",
        "setup.cfg",
        "requirements.txt",
        "package.json",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "tsconfig.json",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "settings.gradle",
        "settings.gradle.kts",
        "CMakeLists.txt",
        "CMakePresets.json",
        "Directory.Build.props",
        "Directory.Packages.props",
        "global.json",
        "conftest.py",
    ];
    NAMES.contains(&name)
        || [".csproj", ".fsproj", ".vbproj", ".sln", ".slnx", ".cmake"]
            .iter()
            .any(|e| name.ends_with(e))
}

fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    Some(
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// Byte offsets of whole-word occurrences of `name` in `text`.
fn mentions<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).filter_map(move |(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        (!before.is_some_and(word) && !after.is_some_and(word)).then_some(at)
    })
}

struct Collector {
    tests: BTreeMap<(String, String), AffectedTest>,
    truncated: bool,
}

impl Collector {
    fn add(&mut self, project: &str, item: &FileItem, basis: ImpactBasis, reason: &str) {
        let key = (project.to_owned(), item.id.clone());
        if let Some(t) = self.tests.get_mut(&key) {
            if basis < t.basis {
                t.basis = basis;
                t.reason = reason.to_owned();
            }
            return;
        }
        if self.tests.len() >= MAX_AFFECTED_TESTS {
            self.truncated = true;
            return;
        }
        self.tests.insert(
            key,
            AffectedTest {
                project: project.to_owned(),
                id: item.id.clone(),
                label: item.label.clone(),
                kind: item.kind,
                basis,
                reason: reason.to_owned(),
            },
        );
    }

    fn file(&mut self, project: &str, items: &[FileItem], basis: ImpactBasis, reason: &str) {
        for item in items.iter().filter(|i| i.top) {
            self.add(project, item, basis, reason);
        }
    }
}

/// The suggestion for `input` (on the worker).
pub(super) fn affected(input: &ImpactInput, cancel: &AtomicBool) -> AffectedTests {
    let mut out = AffectedTests {
        truncated: input.changes.len() > MAX_AFFECTED_CHANGES,
        ..AffectedTests::default()
    };
    let mut c = Collector {
        tests: BTreeMap::new(),
        truncated: false,
    };
    let by_id: HashMap<&str, &ProjectInput> =
        input.projects.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut read_cache: HashMap<PathBuf, Option<Arc<str>>> = HashMap::new();
    let mut read_bytes = 0usize;
    let mut sources: HashMap<String, Arc<Vec<String>>> = HashMap::new();
    for change in input.changes.iter().take(MAX_AFFECTED_CHANGES) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        out.changes.push(change.clone());
        let before = c.tests.len();
        // The innermost project holding the file.
        let Some(project) = input
            .projects
            .iter()
            .filter(|p| change.starts_with(&p.root))
            .max_by_key(|p| p.root.components().count())
        else {
            out.unmatched.push(change.clone());
            continue;
        };
        let Some(rel) = relative(&project.root, change) else {
            out.unmatched.push(change.clone());
            continue;
        };
        let name = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
        let scope: Vec<&ProjectInput> = std::iter::once(project)
            .chain(
                project
                    .dependents
                    .iter()
                    .filter_map(|d| by_id.get(d.as_str()).copied()),
            )
            .collect();
        if let Some(items) = project.files.get(&rel) {
            c.file(
                &project.id,
                items,
                ImpactBasis::Changed,
                &format!("`{name}` changed"),
            );
        }
        if is_build_file(&name) {
            let reason = format!(
                "`{name}` of {} changed",
                crate::roots::local_project_id(&project.id)
            );
            for p in &scope {
                for items in p.files.values() {
                    c.file(&p.id, items, ImpactBasis::Build, &reason);
                }
            }
            continue;
        }
        // Names the change declares, and its module name.
        let stem = name.split('.').next().unwrap_or(&name).to_owned();
        let text = match input.texts.get(change) {
            Some(t) => Some(Arc::from(t.as_str())),
            None => read(&mut read_cache, &mut read_bytes, change),
        };
        let mut names: Vec<(String, String)> = Vec::new();
        let mut known: BTreeSet<String> = BTreeSet::new();
        for n in text
            .as_deref()
            .map(|t| declared(input, &name, t))
            .unwrap_or_default()
            .into_iter()
            .chain([stem.clone()])
        {
            if usable(&n) && known.insert(n.clone()) {
                names.push((n.clone(), format!("mentions `{n}`")));
            }
        }
        // The reference graph, by name: source files that mention the
        // change's names add their own, up to MAX_HOPS steps away.
        let mut frontier: Vec<String> = names.iter().map(|(n, _)| n.clone()).collect();
        let mut visited: BTreeSet<PathBuf> = BTreeSet::from([change.clone()]);
        for _ in 0..MAX_HOPS {
            if frontier.is_empty() || cancel.load(Ordering::Relaxed) {
                break;
            }
            let wanted: BTreeSet<&str> = frontier.iter().map(String::as_str).collect();
            let mut next = Vec::new();
            for p in &scope {
                let listing = sources
                    .entry(p.id.clone())
                    .or_insert_with(|| source_files(input, p, cancel))
                    .clone();
                for rel in listing.iter() {
                    let path = p.root.join(rel);
                    if visited.contains(&path) || p.files.contains_key(rel) {
                        continue;
                    }
                    let Some(text) = read(&mut read_cache, &mut read_bytes, &path) else {
                        continue;
                    };
                    if !words(&text).iter().any(|w| wanted.contains(w)) {
                        continue;
                    }
                    visited.insert(path);
                    let via = rel.rsplit('/').next().unwrap_or(rel);
                    let via_stem = via.split('.').next().unwrap_or(via).to_owned();
                    for n in declared(input, via, &text).into_iter().chain([via_stem]) {
                        if known.len() >= MAX_TOTAL_NAMES {
                            c.truncated = true;
                            break;
                        }
                        if usable(&n) && known.insert(n.clone()) {
                            names.push((
                                n.clone(),
                                format!("mentions `{n}` of `{via}`, which uses `{name}`"),
                            ));
                            next.push(n);
                        }
                    }
                }
            }
            frontier = next;
        }
        if read_bytes > MAX_READ {
            c.truncated = true;
        }
        for p in &scope {
            for (file, items) in &p.files {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let path = p.root.join(file);
                if &path == change {
                    continue;
                }
                // Naming conventions.
                let test_stem = file.rsplit('/').next().unwrap_or(file);
                let test_stem = test_stem.split('.').next().unwrap_or(test_stem);
                if crate::semantics::tested_name(test_stem)
                    .is_some_and(|base| base.eq_ignore_ascii_case(&stem))
                {
                    c.file(
                        &p.id,
                        items,
                        ImpactBasis::Naming,
                        &format!("named after `{name}`"),
                    );
                }
                if names.is_empty() {
                    continue;
                }
                let Some(text) = read(&mut read_cache, &mut read_bytes, &path) else {
                    continue;
                };
                let present = words(&text);
                let found: Vec<&(String, String)> = names
                    .iter()
                    .filter(|(n, _)| present.contains(n.as_str()))
                    .collect();
                choose_by_mentions(&mut c, &p.id, items, &text, &found);
            }
        }
        if c.tests.len() == before {
            out.unmatched.push(change.clone());
        }
    }
    out.truncated |= c.truncated;
    let mut tests: Vec<AffectedTest> = c.tests.into_values().collect();
    tests.sort_by(|a, b| (a.basis, &a.project, &a.id).cmp(&(b.basis, &b.project, &b.id)));
    out.tests = tests;
    out
}

/// Whether a name tells anything: three characters or more, and not one
/// of the [`COMMON`] names.
fn usable(n: &str) -> bool {
    n.chars().count() >= 3 && !COMMON.contains(&n)
}

/// The identifiers in `text`.
fn words(text: &str) -> std::collections::HashSet<&str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect()
}

/// The names a source file declares, by its grammar (none without one).
fn declared(input: &ImpactInput, file_name: &str, text: &str) -> Vec<String> {
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase());
    let Some(grammar) = ext.as_deref().and_then(|e| input.grammars.get(e)) else {
        return Vec::new();
    };
    let Ok(found) = declarations(*grammar, text, &DeclarationLimits::default()) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for d in found.items {
        if out.len() >= MAX_NAMES {
            break;
        }
        if !out.contains(&d.name) {
            out.push(d.name);
        }
    }
    out
}

/// A file's text within the bounds, read once per answer.
fn read(
    cache: &mut HashMap<PathBuf, Option<Arc<str>>>,
    bytes_read: &mut usize,
    path: &Path,
) -> Option<Arc<str>> {
    cache
        .entry(path.to_path_buf())
        .or_insert_with(|| {
            if *bytes_read > MAX_READ {
                return None;
            }
            let (bytes, _) = crate::fsio::read_bounded(path, MAX_TEST_SOURCE).ok()?;
            *bytes_read += bytes.len();
            String::from_utf8(bytes).ok().map(Arc::from)
        })
        .clone()
}

/// Source files of a project with a declaration grammar, project-relative
/// (listed once per answer, within the snapshot bounds).
fn source_files(input: &ImpactInput, p: &ProjectInput, cancel: &AtomicBool) -> Arc<Vec<String>> {
    let token = ide_languages::provider::CancelToken::new();
    if cancel.load(Ordering::Relaxed) {
        token.cancel();
    }
    let Ok(snapshot) =
        ide_languages::provider::WorkspaceSnapshot::scan(&p.root, &input.limits, &token)
    else {
        return Arc::new(Vec::new());
    };
    Arc::new(
        snapshot
            .entries
            .into_iter()
            .filter(|e| !e.is_dir)
            .filter(|e| {
                e.path
                    .rsplit_once('.')
                    .is_some_and(|(_, x)| input.grammars.contains_key(&x.to_ascii_lowercase()))
            })
            .map(|e| e.path)
            .take(MAX_SOURCE_FILES)
            .collect(),
    )
}

/// Tests of a file around each mention of one of `names`: the nearest
/// test above it, or the whole file for a mention above every test.
fn choose_by_mentions(
    c: &mut Collector,
    project: &str,
    items: &[FileItem],
    text: &str,
    names: &[&(String, String)],
) {
    let mut tests: Vec<&FileItem> = items
        .iter()
        .filter(|i| i.kind == TestKind::Test && i.line.is_some())
        .collect();
    tests.sort_by_key(|i| i.line);
    let first_test = tests.first().and_then(|t| t.line);
    for (name, reason) in names {
        let reason = reason.as_str();
        let mut whole = false;
        for at in mentions(text, name) {
            let line = text[..at].bytes().filter(|b| *b == b'\n').count() as u32 + 1;
            match tests
                .iter()
                .rev()
                .find(|t| t.line.is_some_and(|l| l <= line))
            {
                Some(test) if first_test.is_some_and(|f| line >= f) => {
                    c.add(project, test, ImpactBasis::Reference, reason)
                }
                _ => whole = true,
            }
            if whole {
                break;
            }
        }
        if whole {
            c.file(project, items, ImpactBasis::Reference, reason);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: TestKind, line: u32, top: bool) -> FileItem {
        FileItem {
            id: id.into(),
            label: id.into(),
            kind,
            line: Some(line),
            top,
        }
    }

    #[test]
    fn words_match_whole() {
        let text = "Cart cart CartItem my_Cart Cart.add(Cart)";
        let found: Vec<usize> = mentions(text, "Cart").collect();
        assert_eq!(found, vec![0, 27, 36]);
    }

    #[test]
    fn bases_follow_the_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let other = dir.path().join("web");
        std::fs::create_dir_all(root.join("tests")).unwrap();
        std::fs::create_dir_all(other.join("tests")).unwrap();
        std::fs::write(
            root.join("cart.py"),
            "class Cart:\n    pass\n\ndef total():\n    pass\n",
        )
        .unwrap();
        std::fs::write(
            root.join("tests/test_orders.py"),
            "import os\n\ndef test_a():\n    total()\n\ndef test_b():\n    pass\n",
        )
        .unwrap();
        std::fs::write(root.join("tests/test_cart.py"), "def test_c():\n    pass\n").unwrap();
        std::fs::write(
            other.join("tests/test_web.py"),
            "from app.cart import Cart\n\ndef test_w():\n    pass\n",
        )
        .unwrap();
        let orders = vec![
            item("orders", TestKind::Suite, 1, true),
            item("orders::a", TestKind::Test, 3, false),
            item("orders::b", TestKind::Test, 6, false),
        ];
        let cart = vec![item("cart_tests", TestKind::Suite, 1, true)];
        let web = vec![item("web", TestKind::Suite, 1, true)];
        let input = ImpactInput {
            changes: vec![
                root.join("cart.py"),
                root.join("pyproject.toml"),
                dir.path().join("x"),
            ],
            projects: vec![
                ProjectInput {
                    id: "app".into(),
                    root: root.clone(),
                    files: BTreeMap::from([
                        ("tests/test_orders.py".into(), orders),
                        ("tests/test_cart.py".into(), cart),
                    ]),
                    dependents: vec!["web".into()],
                },
                ProjectInput {
                    id: "web".into(),
                    root: other.clone(),
                    files: BTreeMap::from([("tests/test_web.py".into(), web)]),
                    dependents: vec![],
                },
            ],
            grammars: HashMap::from([("py".to_owned(), GrammarId::Python)]),
            texts: HashMap::new(),
            limits: Default::default(),
        };
        let out = affected(&input, &AtomicBool::new(false));
        let got: Vec<(&str, &str, ImpactBasis)> = out
            .tests
            .iter()
            .map(|t| (t.project.as_str(), t.id.as_str(), t.basis))
            .collect();
        // The build file changed: every test file of app and of web,
        // which depends on it, at the build basis (more trusted).
        assert!(
            got.contains(&("app", "orders", ImpactBasis::Build)),
            "{got:?}"
        );
        assert!(got.contains(&("web", "web", ImpactBasis::Build)), "{got:?}");
        // From the source change alone: the test calling `total`, the
        // file named after `cart`, the dependent importing `Cart`.
        assert!(
            got.contains(&("app", "orders::a", ImpactBasis::Reference)),
            "{got:?}"
        );
        assert!(!got.iter().any(|g| g.1 == "orders::b"), "{got:?}");
        assert_eq!(out.unmatched, vec![dir.path().join("x")]);
        let only_source = ImpactInput {
            changes: vec![root.join("cart.py")],
            ..input
        };
        let out = affected(&only_source, &AtomicBool::new(false));
        let got: Vec<(&str, &str, ImpactBasis)> = out
            .tests
            .iter()
            .map(|t| (t.project.as_str(), t.id.as_str(), t.basis))
            .collect();
        assert_eq!(
            got,
            vec![
                ("app", "orders::a", ImpactBasis::Reference),
                ("web", "web", ImpactBasis::Reference),
                ("app", "cart_tests", ImpactBasis::Naming),
            ]
        );
        assert_eq!(out.tests[1].reason, "mentions `Cart`");
        assert_eq!(out.selection("app").len(), 2);
    }
}
