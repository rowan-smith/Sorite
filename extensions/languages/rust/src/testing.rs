//! Rust tests (Phase 3 026): libtest through Cargo.
//!
//! **Ids.** A test's id is its crate root (the target's source file,
//! project-relative, such as `crates/app/src/lib.rs` or `tests/api.rs`),
//! `::`, then libtest's own name (`tests::adds`). The crate root alone is
//! the target's suite; `{root}::{module path}` is a module's suite. Static
//! discovery derives the module path from the file's place under the
//! crate root and its inline `mod` blocks; a run learns the crate root of
//! each test binary from Cargo's JSON artifact messages and the `Running`
//! line before the binary's output, so all three agree.
//!
//! Doc tests are not listed (they are not libtest functions of a target).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ide_language_api::prelude::*;
use ide_language_api::testing::{CodeSyntax, CoverageSetup, TestFile, TestRef, code_only};
use serde_json::Value;

const RUST: CodeSyntax = CodeSyntax {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested: true,
    quotes: &['"'],
    triple_quotes: false,
    rust: true,
};

/// The Rust files of a project that belong to a library, binary or
/// integration test target, each with its crate root as context.
pub(crate) fn test_files(snapshot: &WorkspaceSnapshot) -> Vec<TestFile> {
    let files: BTreeSet<&str> = snapshot.files().map(|e| e.path.as_str()).collect();
    let manifest_dirs: BTreeSet<&str> = snapshot
        .files()
        .filter(|e| e.file_name() == "Cargo.toml")
        .map(|e| e.folder())
        .collect();
    let mut out = Vec::new();
    for file in files.iter().filter(|f| f.ends_with(".rs")) {
        // The innermost package folder above the file.
        let Some(package) = manifest_dirs
            .iter()
            .filter(|d| d.is_empty() || file.starts_with(&format!("{d}/")))
            .max_by_key(|d| d.len())
        else {
            continue;
        };
        let join = |rest: &str| {
            if package.is_empty() {
                rest.to_owned()
            } else {
                format!("{package}/{rest}")
            }
        };
        let inside = if package.is_empty() {
            *file
        } else {
            &file[package.len() + 1..]
        };
        let root = if let Some(rest) = inside.strip_prefix("src/") {
            if let Some(bin) = rest.strip_prefix("bin/") {
                // `src/bin/x.rs` is its own root; `src/bin/x/main.rs` roots `src/bin/x/`.
                match bin.split_once('/') {
                    None => Some(join(inside)),
                    Some((name, _)) => Some(join(&format!("src/bin/{name}/main.rs")))
                        .filter(|r| files.contains(r.as_str())),
                }
            } else if files.contains(join("src/lib.rs").as_str()) && inside != "src/main.rs" {
                Some(join("src/lib.rs"))
            } else if files.contains(join("src/main.rs").as_str()) {
                Some(join("src/main.rs"))
            } else {
                None
            }
        } else if let Some(rest) = inside.strip_prefix("tests/") {
            match rest.split_once('/') {
                None => Some(join(inside)),
                Some((name, _)) => Some(join(&format!("tests/{name}/main.rs")))
                    .filter(|r| files.contains(r.as_str())),
            }
        } else {
            None
        };
        if let Some(root) = root {
            out.push(TestFile {
                path: (*file).to_owned(),
                context: root,
            });
        }
    }
    out
}

/// The module path of `file` under the crate whose root is `root`.
fn module_path(root: &str, file: &str) -> Vec<String> {
    if file == root {
        return Vec::new();
    }
    let base = root.rsplit_once('/').map_or("", |(d, _)| d);
    let rest = file
        .strip_prefix(base)
        .map(|r| r.trim_start_matches('/'))
        .unwrap_or(file);
    let rest = rest.strip_suffix(".rs").unwrap_or(rest);
    let mut parts: Vec<String> = rest.split('/').map(str::to_owned).collect();
    if parts.last().is_some_and(|p| p == "mod") {
        parts.pop();
    }
    parts
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The tests `text` declares, as items under the crate root `root`.
pub(crate) fn discover(file: &str, root: &str, text: &str) -> Vec<TestItem> {
    let code = code_only(text, &RUST, false);
    let base = module_path(root, file);
    let mut found: Vec<(Vec<String>, String, u32)> = Vec::new();
    // Inline modules: (name, brace depth inside it, line).
    let mut modules: Vec<(String, usize, u32)> = Vec::new();
    let mut inline_lines: BTreeMap<Vec<String>, u32> = BTreeMap::new();
    let mut depth = 0usize;
    let mut pending_test = false;
    let mut expect: Option<&str> = None;
    let mut module_candidate: Option<(String, u32)> = None;
    for (number, line) in code.lines().enumerate() {
        let line_no = number as u32 + 1;
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '#' {
                // `#[…]` or `#![…]`: read to the matching bracket.
                let mut j = i + 1;
                if chars.get(j) == Some(&'!') {
                    j += 1;
                }
                if chars.get(j) == Some(&'[') {
                    let mut level = 0;
                    let mut end = j;
                    for (k, ch) in chars.iter().enumerate().skip(j) {
                        match ch {
                            '[' => level += 1,
                            ']' => {
                                level -= 1;
                                if level == 0 {
                                    end = k;
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    let attr: String = chars[j + 1..end.max(j + 1)].iter().collect();
                    let path = attr
                        .split(['(', '=', ' '])
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    if path.rsplit("::").next() == Some("test") {
                        pending_test = true;
                    }
                    i = end + 1;
                    continue;
                }
            }
            if is_ident(c) {
                let start = i;
                while i < chars.len() && is_ident(chars[i]) {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                match expect.take() {
                    Some("mod") => module_candidate = Some((word, line_no)),
                    Some("fn") => {
                        if pending_test {
                            let path: Vec<String> = base
                                .iter()
                                .cloned()
                                .chain(modules.iter().map(|m| m.0.clone()))
                                .collect();
                            found.push((path, word, line_no));
                        }
                        pending_test = false;
                    }
                    _ => match word.as_str() {
                        "mod" => expect = Some("mod"),
                        "fn" => expect = Some("fn"),
                        _ => {}
                    },
                }
                continue;
            }
            match c {
                '{' => {
                    depth += 1;
                    if let Some((name, at)) = module_candidate.take() {
                        modules.push((name, depth, at));
                        let path: Vec<String> = base
                            .iter()
                            .cloned()
                            .chain(modules.iter().map(|m| m.0.clone()))
                            .collect();
                        inline_lines.insert(path, at);
                    }
                }
                '}' => {
                    if modules.last().is_some_and(|m| m.1 == depth) {
                        modules.pop();
                    }
                    depth = depth.saturating_sub(1);
                }
                ';' => {
                    module_candidate = None;
                    // `#[test]` applies to the next item; a `;` ends one.
                    if expect.is_none() {
                        pending_test = false;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    let mut items = Vec::new();
    let mut suites = BTreeSet::new();
    let suite_id = |path: &[String]| {
        if path.is_empty() {
            root.to_owned()
        } else {
            format!("{root}::{}", path.join("::"))
        }
    };
    for (path, name, line) in found {
        for n in 0..=path.len() {
            let prefix = &path[..n];
            if suites.insert(prefix.to_vec()) {
                let parent = (n > 0).then(|| suite_id(&path[..n - 1]));
                let label = prefix.last().cloned().unwrap_or_else(|| root.to_owned());
                let mut suite = TestItem::suite(suite_id(prefix), label, parent);
                // A module declared inline here, or the file of the module.
                if let Some(at) = inline_lines.get(prefix) {
                    suite = suite.at(file, *at);
                } else if prefix == base.as_slice() {
                    suite.file = Some(file.to_owned());
                }
                items.push(suite);
            }
        }
        let id = if path.is_empty() {
            format!("{root}::{name}")
        } else {
            format!("{root}::{}::{name}", path.join("::"))
        };
        items.push(TestItem::test(id, name, Some(suite_id(&path))).at(file, line));
    }
    items
}

/// A crate root's package folder (project-relative) and Cargo target flag.
fn target_of(root: &str) -> Option<(String, Vec<String>)> {
    let check = |s: &str| !s.is_empty() && !s.starts_with('-') && !s.contains("..");
    if !check(root) || !root.ends_with(".rs") {
        return None;
    }
    let (package, rest) = match root
        .find("src/")
        .filter(|i| *i == 0 || root.as_bytes()[i - 1] == b'/')
    {
        Some(i) => (&root[..i], &root[i..]),
        None => {
            let i = root
                .find("tests/")
                .filter(|i| *i == 0 || root.as_bytes()[i - 1] == b'/')?;
            (&root[..i], &root[i..])
        }
    };
    let package = package.trim_end_matches('/').to_owned();
    let flags = match rest {
        "src/lib.rs" => vec!["--lib".to_owned()],
        "src/main.rs" => vec!["--bins".to_owned()],
        _ => {
            let name = rest
                .strip_prefix("src/bin/")
                .map(|r| ("--bin", r))
                .or_else(|| rest.strip_prefix("tests/").map(|r| ("--test", r)))?;
            let target = name
                .1
                .strip_suffix("/main.rs")
                .or_else(|| name.1.strip_suffix(".rs"))
                .filter(|t| !t.contains('/'))?;
            vec![name.0.to_owned(), target.to_owned()]
        }
    };
    Some((package, flags))
}

/// Split an id into its crate root and libtest name (empty for the root).
fn split_id(id: &str) -> Option<(&str, &str)> {
    let end = id.find(".rs")? + 3;
    let root = &id[..end];
    let name = id[end..].strip_prefix("::").unwrap_or(&id[end..]);
    Some((root, name))
}

/// The LCOV report `cargo llvm-cov` writes in the run folder.
pub(crate) const COVERAGE_REPORT: &str = "lcov.info";

/// A coverage run: `cargo llvm-cov` (the ecosystem's coverage tool, built
/// on rustc's own instrumentation) writes LCOV in the host's folder.
pub(crate) fn coverage(folder: &Path) -> CoverageSetup {
    CoverageSetup {
        reports: vec![folder.join(COVERAGE_REPORT)],
        requires: "cargo-llvm-cov (`cargo install cargo-llvm-cov`) and the llvm-tools component (`rustup component add llvm-tools`)".into(),
        ..Default::default()
    }
}

/// Cargo arguments to list or run tests. Everything named comes from an
/// id and is checked; nothing becomes an option.
pub(crate) fn args(
    project: &ProjectDescriptor,
    request: &TestRequest,
) -> Result<Vec<String>, ProviderError> {
    let invalid = || ProviderError::Invalid("not a test of this project".into());
    if let TestRequest::Coverage {
        selection, folder, ..
    } = request
    {
        // `cargo llvm-cov` takes `cargo test`'s arguments; it has no JSON
        // messages, and the test output is the same.
        let run = args(project, &TestRequest::Run(selection.clone()))?;
        let mut out = vec![
            "llvm-cov".to_owned(),
            "--lcov".to_owned(),
            "--output-path".to_owned(),
            folder.join(COVERAGE_REPORT).to_string_lossy().into_owned(),
        ];
        let split = run.iter().position(|a| a == "--").unwrap_or(run.len());
        out.extend(
            run[1..split]
                .iter()
                .filter(|a| *a != "--message-format=json")
                .cloned(),
        );
        out.extend(run[split..].iter().cloned());
        return Ok(out);
    }
    let all = || {
        vec![
            "test".to_owned(),
            "--workspace".to_owned(),
            "--lib".to_owned(),
            "--bins".to_owned(),
            "--tests".to_owned(),
            "--no-fail-fast".to_owned(),
            "--message-format=json".to_owned(),
        ]
    };
    let (mut args, filters, exact) = match request {
        TestRequest::List => (all(), Vec::new(), false),
        TestRequest::Run(TestSelection::All) => (all(), Vec::new(), false),
        TestRequest::Coverage { .. } | TestRequest::CoverageReport { .. } => {
            return Err(ProviderError::Invalid(
                "Rust coverage is one step: `cargo llvm-cov`".into(),
            ));
        }
        TestRequest::Run(TestSelection::Items(refs)) => {
            let mut by_package: BTreeMap<String, BTreeSet<Vec<String>>> = BTreeMap::new();
            let mut filters = Vec::new();
            let mut whole_target = false;
            let mut exact = true;
            for TestRef { id, kind } in refs {
                let (root, name) = split_id(id).ok_or_else(invalid)?;
                let (package, flags) = target_of(root).ok_or_else(invalid)?;
                if !project.root.join(root).is_file() {
                    return Err(invalid());
                }
                by_package.entry(package).or_default().insert(flags);
                if name.is_empty() {
                    whole_target = true;
                } else {
                    if *kind == TestKind::Suite {
                        exact = false;
                    }
                    if name.starts_with('-') {
                        return Err(invalid());
                    }
                    filters.push(name.to_owned());
                }
            }
            if whole_target {
                // A whole target runs unfiltered; filters would narrow it.
                filters.clear();
            }
            let mut args = vec!["test".to_owned()];
            if by_package.len() == 1 {
                let (package, targets) = by_package.into_iter().next().expect("one");
                let manifest = if package.is_empty() {
                    "Cargo.toml".to_owned()
                } else {
                    format!("{package}/Cargo.toml")
                };
                args.extend(["--manifest-path".to_owned(), manifest]);
                for flags in targets {
                    args.extend(flags);
                }
            } else {
                // Several packages: every test target, narrowed by the
                // filters; results are still told apart by binary.
                args.extend(all().into_iter().skip(1).take(4));
            }
            args.extend([
                "--no-fail-fast".to_owned(),
                "--message-format=json".to_owned(),
            ]);
            let exact = exact && !filters.is_empty();
            (args, filters, exact)
        }
    };
    args.push("--".to_owned());
    if matches!(request, TestRequest::List) {
        args.extend([
            "--list".to_owned(),
            "--format".to_owned(),
            "terse".to_owned(),
        ]);
    } else {
        if exact {
            args.push("--exact".to_owned());
        }
        args.extend(filters);
    }
    Ok(args)
}

/// The build before debugging, as a task id of [`crate::providers`]'s
/// tasks provider: `tests-build:<crate root>`.
pub(crate) fn debug_plan(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<TestDebug, ProviderError> {
    let TestSelection::Items(refs) = selection else {
        return Err(ProviderError::Invalid(
            "debug one test or one target at a time".into(),
        ));
    };
    let [TestRef { id, kind }] = refs.as_slice() else {
        return Err(ProviderError::Invalid(
            "debug one test or one target at a time".into(),
        ));
    };
    let (root, name) =
        split_id(id).ok_or_else(|| ProviderError::Invalid("not a Rust test".into()))?;
    target_of(root).ok_or_else(|| ProviderError::Invalid("not a test target".into()))?;
    if !project.root.join(root).is_file() {
        return Err(ProviderError::Invalid("not a test of this project".into()));
    }
    let mut args = Vec::new();
    if !name.is_empty() {
        args.push(name.to_owned());
        if *kind == TestKind::Test {
            args.push("--exact".to_owned());
        }
    }
    args.extend(["--nocapture".to_owned(), "--test-threads=1".to_owned()]);
    Ok(TestDebug::AfterBuild {
        task: format!("tests-build:{root}"),
        target: root.to_owned(),
        args,
    })
}

/// `cargo test --no-run` for the target of a `tests-build:` task.
pub(crate) fn build_args(root: &str) -> Option<Vec<String>> {
    let (package, flags) = target_of(root)?;
    let manifest = if package.is_empty() {
        "Cargo.toml".to_owned()
    } else {
        format!("{package}/Cargo.toml")
    };
    let mut args = vec![
        "test".to_owned(),
        "--no-run".to_owned(),
        "--manifest-path".to_owned(),
        manifest,
    ];
    args.extend(flags);
    args.push("--message-format=json".to_owned());
    Some(args)
}

/// What a test listing or run's parser adds to Cargo's: which binary's
/// output is being read, so names get their crate root.
#[derive(Debug, Default)]
pub(crate) struct Binaries {
    pub(crate) root: PathBuf,
    /// Test executable file name → crate root, project-relative.
    by_executable: BTreeMap<String, String>,
    pub(crate) current: Option<String>,
    pub(crate) listing: bool,
    suites: BTreeSet<String>,
}

impl Binaries {
    pub(crate) fn new(root: &Path, listing: bool) -> Self {
        Self {
            root: root.to_path_buf(),
            listing,
            ..Self::default()
        }
    }

    /// A `compiler-artifact` message: a test executable is remembered by
    /// its file name and reported with its crate root as the target.
    pub(crate) fn artifact(&mut self, value: &Value) -> Option<ParsedItem> {
        let test = value
            .get("profile")
            .and_then(|p| p.get("test"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let (Some(executable), Some(src)) = (
            value.get("executable").and_then(Value::as_str),
            value
                .get("target")
                .and_then(|t| t.get("src_path"))
                .and_then(Value::as_str),
        ) else {
            return None;
        };
        if !test {
            return None;
        }
        let name = Path::new(executable).file_name()?;
        let relative = Path::new(src).strip_prefix(&self.root).ok()?;
        let root = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        self.by_executable
            .insert(name.to_string_lossy().into_owned(), root.clone());
        Some(ParsedItem::Artifact(BuildArtifact {
            fresh: false,
            target: root,
            kind: "test".into(),
            executable: PathBuf::from(executable),
            test: true,
        }))
    }

    /// `     Running unittests src/lib.rs (target/debug/deps/app-0d1f…)`.
    /// `Doc-tests` ends attribution.
    pub(crate) fn line(&mut self, line: &str) -> bool {
        let trimmed = line.trim_start();
        if trimmed.starts_with("Doc-tests ") {
            self.current = None;
            return true;
        }
        let Some(rest) = trimmed.strip_prefix("Running ") else {
            return false;
        };
        let Some(inner) = rest.rsplit_once('(').and_then(|(_, r)| r.strip_suffix(')')) else {
            return false;
        };
        let name = inner.rsplit(['/', '\\']).next().unwrap_or(inner);
        self.current = self.by_executable.get(name).cloned();
        true
    }

    /// The id of libtest's `name` in the current binary.
    pub(crate) fn id(&self, name: &str) -> Option<String> {
        self.current.as_ref().map(|root| format!("{root}::{name}"))
    }

    /// A `name: test` line of `--list --format terse`.
    pub(crate) fn listed(&mut self, line: &str, out: &mut Vec<ParsedItem>) -> bool {
        let Some(name) = line.strip_suffix(": test") else {
            return false;
        };
        let Some(root) = self.current.clone() else {
            return true;
        };
        let parts: Vec<&str> = name.split("::").collect();
        let suite = |n: usize| {
            if n == 0 {
                root.clone()
            } else {
                format!("{root}::{}", parts[..n].join("::"))
            }
        };
        for n in 0..parts.len() {
            let id = suite(n);
            if self.suites.insert(id.clone()) {
                let label = if n == 0 {
                    root.clone()
                } else {
                    parts[n - 1].to_owned()
                };
                out.push(ParsedItem::Discovered(TestItem::suite(
                    id,
                    label,
                    (n > 0).then(|| suite(n - 1)),
                )));
            }
        }
        out.push(ParsedItem::Discovered(TestItem::test(
            format!("{root}::{name}"),
            parts.last().copied().unwrap_or(name),
            Some(suite(parts.len() - 1)),
        )));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(files: &[&str]) -> WorkspaceSnapshot {
        WorkspaceSnapshot::from_paths(Path::new("/w"), files)
    }

    #[test]
    fn files_get_their_crate_roots() {
        let files = test_files(&snapshot(&[
            "Cargo.toml",
            "src/lib.rs",
            "src/main.rs",
            "src/a/b.rs",
            "src/bin/tool.rs",
            "tests/api.rs",
            "tests/big/main.rs",
            "tests/big/helpers.rs",
            "crates/core/Cargo.toml",
            "crates/core/src/lib.rs",
            "examples/demo.rs",
            "build.rs",
        ]));
        let got: Vec<(String, String)> = files.into_iter().map(|f| (f.path, f.context)).collect();
        let want = [
            ("crates/core/src/lib.rs", "crates/core/src/lib.rs"),
            ("src/a/b.rs", "src/lib.rs"),
            ("src/bin/tool.rs", "src/bin/tool.rs"),
            ("src/lib.rs", "src/lib.rs"),
            ("src/main.rs", "src/main.rs"),
            ("tests/api.rs", "tests/api.rs"),
            ("tests/big/helpers.rs", "tests/big/main.rs"),
            ("tests/big/main.rs", "tests/big/main.rs"),
        ];
        assert_eq!(
            got,
            want.map(|(a, b)| (a.to_owned(), b.to_owned())).to_vec()
        );
    }

    #[test]
    fn tests_modules_and_ids() {
        let text = r##"
pub fn add(a: i32, b: i32) -> i32 { a + b }

#[cfg(test)]
mod tests {
    use super::*;
    // #[test] fn commented() {}
    const S: &str = "#[test] fn in_string() {}";

    #[test]
    fn adds() { assert_eq!(add(1, 2), 3); }

    #[tokio::test(flavor = "multi_thread")]
    async fn async_one() {}

    mod inner {
        #[test]
        #[ignore = "slow"]
        fn deep() {}
    }

    fn helper() {}
}
"##;
        let items = discover("src/a/b.rs", "src/lib.rs", text);
        let ids: Vec<(&str, TestKind, Option<u32>)> = items
            .iter()
            .map(|i| (i.id.as_str(), i.kind, i.line))
            .collect();
        assert_eq!(
            ids,
            [
                ("src/lib.rs", TestKind::Suite, None),
                ("src/lib.rs::a", TestKind::Suite, None),
                ("src/lib.rs::a::b", TestKind::Suite, None),
                ("src/lib.rs::a::b::tests", TestKind::Suite, Some(5)),
                ("src/lib.rs::a::b::tests::adds", TestKind::Test, Some(11)),
                (
                    "src/lib.rs::a::b::tests::async_one",
                    TestKind::Test,
                    Some(14)
                ),
                ("src/lib.rs::a::b::tests::inner", TestKind::Suite, Some(16)),
                (
                    "src/lib.rs::a::b::tests::inner::deep",
                    TestKind::Test,
                    Some(19)
                ),
            ]
        );
        assert_eq!(items[4].parent.as_deref(), Some("src/lib.rs::a::b::tests"));
        // An integration test file is its own crate root.
        let items = discover("tests/api.rs", "tests/api.rs", "#[test]\nfn works() {}\n");
        assert_eq!(items[1].id, "tests/api.rs::works");
    }

    #[test]
    fn arguments_come_from_checked_ids() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("crates/core/src")).unwrap();
        std::fs::create_dir_all(dir.path().join("tests")).unwrap();
        std::fs::write(dir.path().join("crates/core/src/lib.rs"), "").unwrap();
        std::fs::write(dir.path().join("tests/api.rs"), "").unwrap();
        let project = ProjectDescriptor {
            id: "p".into(),
            provider: ProviderId::parse("sorite.rust/project").unwrap(),
            root: dir.path().to_path_buf(),
            language: LanguageId::new("rust"),
            targets: Vec::new(),
            model: Default::default(),
            toolchain: None,
        };
        let run =
            |refs: Vec<TestRef>| args(&project, &TestRequest::Run(TestSelection::Items(refs)));
        assert_eq!(
            run(vec![TestRef::test("crates/core/src/lib.rs::tests::adds")]).unwrap(),
            [
                "test",
                "--manifest-path",
                "crates/core/Cargo.toml",
                "--lib",
                "--no-fail-fast",
                "--message-format=json",
                "--",
                "--exact",
                "tests::adds"
            ]
        );
        assert_eq!(
            run(vec![TestRef::suite("tests/api.rs")]).unwrap(),
            [
                "test",
                "--manifest-path",
                "Cargo.toml",
                "--test",
                "api",
                "--no-fail-fast",
                "--message-format=json",
                "--"
            ]
        );
        // A module runs by prefix, without `--exact`.
        assert!(
            !run(vec![TestRef::suite("crates/core/src/lib.rs::tests")])
                .unwrap()
                .contains(&"--exact".to_owned())
        );
        // Nothing that is not a file of the project, and no options.
        assert!(run(vec![TestRef::test("src/gone.rs::x")]).is_err());
        assert!(run(vec![TestRef::test("tests/api.rs::--nocapture")]).is_err());
        assert!(run(vec![TestRef::test("../x.rs::y")]).is_err());
        let list = args(&project, &TestRequest::List).unwrap();
        assert!(list.ends_with(&[
            "--".into(),
            "--list".into(),
            "--format".into(),
            "terse".into()
        ]));
    }

    #[test]
    fn binaries_name_results_and_listings() {
        let mut b = Binaries::new(Path::new("/w"), true);
        let _ = b.artifact(&serde_json::json!({
            "executable": "/w/target/debug/deps/app-1a2b",
            "profile": {"test": true},
            "target": {"src_path": "/w/src/lib.rs", "name": "app"},
        }));
        assert!(b.line("     Running unittests src/lib.rs (target/debug/deps/app-1a2b)"));
        assert_eq!(
            b.id("tests::adds").as_deref(),
            Some("src/lib.rs::tests::adds")
        );
        let mut out = Vec::new();
        assert!(b.listed("tests::adds: test", &mut out));
        assert!(b.listed("tests::subs: test", &mut out));
        let ids: Vec<String> = out
            .iter()
            .map(|i| match i {
                ParsedItem::Discovered(t) => t.id.clone(),
                _ => String::new(),
            })
            .collect();
        assert_eq!(
            ids,
            [
                "src/lib.rs",
                "src/lib.rs::tests",
                "src/lib.rs::tests::adds",
                "src/lib.rs::tests::subs"
            ]
        );
        assert!(b.line("   Doc-tests app"));
        assert_eq!(b.id("x"), None);
    }
}
