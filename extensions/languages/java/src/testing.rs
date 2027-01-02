//! Java tests (Phase 3 026): JUnit 4 and 5 through Maven Surefire or
//! Gradle's `test` task.
//!
//! **Ids.** A test's id is its module folder (project-relative, `.` for
//! the root module), `::`, then the class's binary name and the method
//! (`app::shop.app.MainTest.adds`; nested classes joined with `$`, as the
//! reports name them). The module alone is its suite and
//! `{module}::{class}` a class's suite. Parametrised and repeated cases
//! share their method's id; the core keeps the worst result.
//!
//! The reports do not say which module wrote them: each module's report
//! folder is read for that module. Listing comes from the source: neither
//! build lists tests without running a build first. Debugging needs the
//! JVM started suspended under the build, which is not supported yet.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ide_language_api::build_definition::{
    AgentTests, BuildDefinition, BuildVariables, definition_plan,
};
use ide_language_api::prelude::*;
use ide_language_api::support::read_small_file;
use ide_language_api::testing::{CodeSyntax, CoverageSetup, TestFile, TestRef, code_only};

use crate::dependencies::parse_pom;
use crate::providers::BuildKind;
use crate::tasks::{
    JavaParser, MAX_REPORT, MAX_REPORTS, gradle_args, gradle_path, maven_args, parse_junit, program,
};

const JAVA: CodeSyntax = CodeSyntax {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested: false,
    quotes: &['"', '\''],
    // Text blocks.
    triple_quotes: true,
    rust: false,
};

/// Annotations that make a method a test (JUnit 4 and Jupiter).
const TEST_ANNOTATIONS: &[&str] = &[
    "Test",
    "ParameterizedTest",
    "RepeatedTest",
    "TestFactory",
    "TestTemplate",
];

/// Longest `-Dtest` value or `--tests` list before a selection is
/// widened to its classes.
const MAX_FILTER: usize = 8 * 1024;

/// The project's modules: (folder, test source folder).
fn modules(project: &ProjectDescriptor) -> Vec<(String, String)> {
    project
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Test)
        .filter_map(|t| t.package.clone())
        .filter(|p| !p.starts_with('/') && !p.split('/').any(|s| s == ".."))
        .map(|p| {
            let root = if p == "." || p.is_empty() {
                "src/test/java".to_owned()
            } else {
                format!("{p}/src/test/java")
            };
            (p, root)
        })
        .collect()
}

/// The Java files under each module's test sources, with the module as
/// context.
pub(crate) fn test_files(
    project: &ProjectDescriptor,
    snapshot: &WorkspaceSnapshot,
) -> Vec<TestFile> {
    if BuildKind::of(&project.root) == BuildKind::Standalone {
        return Vec::new();
    }
    let modules = modules(project);
    snapshot
        .files()
        .filter(|e| e.path.ends_with(".java"))
        .filter_map(|e| {
            let (module, _) = modules
                .iter()
                .filter(|(_, root)| e.path.starts_with(&format!("{root}/")))
                .max_by_key(|(_, root)| root.len())?;
            Some(TestFile {
                path: e.path.clone(),
                context: module.clone(),
            })
        })
        .collect()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The tests `text` declares, as items of `module`.
pub(crate) fn discover(file: &str, module: &str, text: &str) -> Vec<TestItem> {
    let code = code_only(text, &JAVA, false);
    let mut package = String::new();
    let mut classes: Vec<(String, usize)> = Vec::new();
    let mut class_lines: BTreeMap<String, (String, u32)> = BTreeMap::new();
    let mut found: Vec<(String, String, u32)> = Vec::new();
    let mut depth = 0usize;
    let mut expect: Option<&str> = None;
    let mut candidate: Option<(&str, String, u32)> = None;
    let mut pending_test = false;
    let mut last_ident: Option<String> = None;
    let mut generic_level = 0usize;
    let class_name = |package: &str, classes: &[(String, usize)]| {
        let names: Vec<&str> = classes.iter().map(|c| c.0.as_str()).collect();
        let binary = names.join("$");
        if package.is_empty() {
            binary
        } else {
            format!("{package}.{binary}")
        }
    };
    for (number, line) in code.lines().enumerate() {
        let line_no = number as u32 + 1;
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            if c == '@' {
                // An annotation: its name, then its arguments, if any.
                i += 1;
                let start = i;
                while i < chars.len() && (is_ident(chars[i]) || chars[i] == '.') {
                    i += 1;
                }
                let name: String = chars[start..i].iter().collect();
                let simple = name.rsplit('.').next().unwrap_or(&name);
                if TEST_ANNOTATIONS.contains(&simple) {
                    pending_test = true;
                }
                // `@interface` declares an annotation type.
                if name == "interface" {
                    expect = Some("class");
                }
                let mut j = i;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if chars.get(j) == Some(&'(') {
                    let mut level = 0;
                    i = j;
                    while i < chars.len() {
                        match chars[i] {
                            '(' => level += 1,
                            ')' => {
                                level -= 1;
                                if level == 0 {
                                    i += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                }
                continue;
            }
            if is_ident(c) {
                let start = i;
                while i < chars.len() && is_ident(chars[i]) {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                match expect.take() {
                    Some("package") => {
                        // `package a.b.c;`: the rest up to `;`.
                        let mut name = word;
                        while i < chars.len() && chars[i] != ';' {
                            if !chars[i].is_whitespace() {
                                name.push(chars[i]);
                            }
                            i += 1;
                        }
                        package = name;
                    }
                    Some(kind) => candidate = Some((kind, word, line_no)),
                    None => match word.as_str() {
                        "package" if depth == 0 && classes.is_empty() => expect = Some("package"),
                        "class" | "interface" | "enum" | "record" => expect = Some("class"),
                        _ => {
                            if generic_level == 0 {
                                last_ident = Some(word);
                            }
                        }
                    },
                }
                continue;
            }
            match c {
                '<' => generic_level += 1,
                '>' => generic_level = generic_level.saturating_sub(1),
                '(' => {
                    if pending_test
                        && !classes.is_empty()
                        && candidate.is_none()
                        && let Some(method) = last_ident.take()
                    {
                        found.push((class_name(&package, &classes), method, line_no));
                    }
                    if candidate.is_none() {
                        pending_test = false;
                    }
                    let mut level = 0;
                    while i < chars.len() {
                        match chars[i] {
                            '(' => level += 1,
                            ')' => {
                                level -= 1;
                                if level == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                }
                '{' => {
                    depth += 1;
                    generic_level = 0;
                    if let Some((_, name, at)) = candidate.take() {
                        classes.push((name, depth));
                        let id = class_name(&package, &classes);
                        let label = classes.last().map(|c| c.0.clone()).unwrap_or_default();
                        class_lines.entry(id).or_insert((label, at));
                    }
                    pending_test = false;
                }
                '}' => {
                    if classes.last().is_some_and(|c| c.1 == depth) {
                        classes.pop();
                    }
                    depth = depth.saturating_sub(1);
                    generic_level = 0;
                }
                ';' => {
                    pending_test = false;
                    generic_level = 0;
                    if candidate.as_ref().is_some_and(|c| c.0 != "class") {
                        candidate = None;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    let mut items = Vec::new();
    if found.is_empty() {
        return items;
    }
    let label = if module == "." { "tests" } else { module };
    items.push(TestItem::suite(module, label, None));
    let mut suites = BTreeSet::new();
    for (class, method, line) in found {
        let suite = format!("{module}::{class}");
        if suites.insert(class.clone()) {
            let (label, at) = class_lines
                .get(&class)
                .cloned()
                .unwrap_or_else(|| (class.clone(), line));
            items.push(TestItem::suite(&suite, label, Some(module.to_owned())).at(file, at));
        }
        items.push(
            TestItem::test(format!("{suite}.{method}"), method, Some(suite.clone())).at(file, line),
        );
    }
    items
}

/// Split an id into its module and class (and method), checked.
fn split_id(id: &str) -> Option<(&str, &str)> {
    let (module, name) = id.split_once("::").unwrap_or((id, ""));
    let module_ok = !module.is_empty()
        && !module.starts_with('/')
        && !module.starts_with('-')
        && !module.contains(['\\', ':', ','])
        && !module.split('/').any(|p| p == ".." || p.is_empty());
    let name_ok = name.chars().all(|c| is_ident(c) || c == '.') && !name.starts_with('.');
    (module_ok && name_ok).then_some((module, name))
}

/// The selected classes and methods per module: `None` for a whole
/// module. Methods are `(class, Some(method))`, classes `(class, None)`.
type Selected = BTreeMap<String, Option<BTreeSet<(String, Option<String>)>>>;

fn selected(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<Selected, ProviderError> {
    let invalid = || ProviderError::Invalid("not a test of this project".into());
    let known: BTreeSet<String> = modules(project).into_iter().map(|m| m.0).collect();
    let mut out = Selected::new();
    match selection {
        TestSelection::All => {
            for module in known {
                out.insert(module, None);
            }
        }
        TestSelection::Items(refs) => {
            for TestRef { id, kind } in refs {
                let (module, name) = split_id(id).ok_or_else(invalid)?;
                if !known.contains(module) {
                    return Err(invalid());
                }
                let entry = out
                    .entry(module.to_owned())
                    .or_insert_with(|| Some(BTreeSet::new()));
                if name.is_empty() {
                    *entry = None;
                } else if let Some(names) = entry {
                    match kind {
                        TestKind::Suite => names.insert((name.to_owned(), None)),
                        TestKind::Test => {
                            let (class, method) = name.rsplit_once('.').ok_or_else(invalid)?;
                            names.insert((class.to_owned(), Some(method.to_owned())))
                        }
                    };
                }
            }
        }
    }
    Ok(out)
}

/// Surefire's `-Dtest` value: `a.B#m1+m2,a.C`.
fn surefire_filter(names: &BTreeSet<(String, Option<String>)>) -> String {
    let mut by_class: BTreeMap<&str, Option<Vec<&str>>> = BTreeMap::new();
    for (class, method) in names {
        let entry = by_class.entry(class).or_insert_with(|| Some(Vec::new()));
        match (method, entry.as_mut()) {
            (None, _) => *entry = None,
            (Some(m), Some(list)) => list.push(m),
            (Some(_), None) => {}
        }
    }
    by_class
        .into_iter()
        .map(|(class, methods)| match methods {
            Some(methods) if !methods.is_empty() => format!("{class}#{}", methods.join("+")),
            _ => class.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Methods become their classes when the filter would not fit a command
/// line.
fn fit(names: BTreeSet<(String, Option<String>)>) -> Option<BTreeSet<(String, Option<String>)>> {
    if surefire_filter(&names).len() <= MAX_FILTER {
        return Some(names);
    }
    let classes: BTreeSet<(String, Option<String>)> =
        names.into_iter().map(|(class, _)| (class, None)).collect();
    (surefire_filter(&classes).len() <= MAX_FILTER).then_some(classes)
}

fn report_dir(project: &ProjectDescriptor, module: &str, kind: BuildKind) -> PathBuf {
    let base = if module == "." {
        project.root.clone()
    } else {
        project.root.join(module)
    };
    match kind {
        BuildKind::Gradle => base.join("build/test-results/test"),
        _ => base.join("target/surefire-reports"),
    }
}

/// The JaCoCo release the coverage runs use (Maven goals and Gradle's
/// plugin), pinned so a run does not depend on the newest release.
const JACOCO: &str = "0.8.16";
/// The init script Gradle coverage runs apply, in the host's folder.
const GRADLE_INIT: &str = "sorite-coverage.gradle";

/// A coverage run with JaCoCo: Maven through the plugin's goals (no change
/// to the POM), Gradle through an init script the host writes, which
/// applies the `jacoco` plugin to every Java project and writes each
/// XML report into the host's folder.
pub(crate) fn coverage(
    project: &ProjectDescriptor,
    folder: &Path,
) -> Result<CoverageSetup, ProviderError> {
    let requires =
        "Maven or Gradle with network access to fetch JaCoCo, or JaCoCo in the local repository"
            .to_owned();
    match BuildKind::of(&project.root) {
        BuildKind::Maven => {
            let mut reports: Vec<PathBuf> = modules(project)
                .into_iter()
                .map(|(m, _)| {
                    let base = if m == "." {
                        project.root.clone()
                    } else {
                        project.root.join(m)
                    };
                    base.join("target/site/jacoco/jacoco.xml")
                })
                .take(ide_language_api::testing::MAX_COVERAGE_REPORTS)
                .collect();
            if reports.is_empty() {
                reports.push(project.root.join("target/site/jacoco/jacoco.xml"));
            }
            Ok(CoverageSetup {
                reports,
                requires,
                ..Default::default()
            })
        }
        BuildKind::Gradle => {
            let out = folder
                .to_string_lossy()
                .replace('\\', "/")
                .replace('\'', "\\'");
            // Everything goes through the project (`p`): in an init
            // script a bare `apply` targets the Gradle object and fails.
            let script = format!(
                "allprojects {{ p ->\n    p.plugins.withId('java') {{\n        p.apply plugin: 'jacoco'\n        p.jacoco {{ toolVersion = '{JACOCO}' }}\n        p.tasks.withType(Test).configureEach {{ finalizedBy 'jacocoTestReport' }}\n        p.tasks.named('jacocoTestReport') {{\n            reports {{\n                xml.required = true\n                xml.outputLocation = p.file('{out}/jacoco' + p.path.replace(':', '-') + '.xml')\n            }}\n        }}\n    }}\n}}\n"
            );
            Ok(CoverageSetup {
                files: vec![(GRADLE_INIT.to_owned(), script)],
                reports: vec![folder.to_path_buf()],
                requires,
                ..Default::default()
            })
        }
        BuildKind::Standalone => Err(ProviderError::Invalid(
            "coverage runs through Maven or Gradle; this folder has neither".into(),
        )),
    }
}

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &TestRequest,
) -> Result<TaskPlan, ProviderError> {
    let (selection, coverage) = match request {
        TestRequest::Run(selection) => (selection, None),
        TestRequest::Coverage {
            selection, folder, ..
        } => (selection, Some(folder.as_path())),
        TestRequest::CoverageReport { .. } => {
            return Err(ProviderError::Invalid(
                "Java coverage is one step: JaCoCo reports after the tests".into(),
            ));
        }
        TestRequest::List => {
            return Err(ProviderError::Invalid(
                "Java test listing comes from the source; Maven and Gradle list tests only by running them"
                    .into(),
            ));
        }
    };
    let kind = BuildKind::of(&project.root);
    let selected = selected(project, selection)?;
    if selected.is_empty() {
        return Err(ProviderError::Invalid("this project has no tests".into()));
    }
    let all_modules = modules(project).len();
    let whole = matches!(selection, TestSelection::All);
    let (program, args) = match kind {
        BuildKind::Maven => {
            let mut args = match coverage {
                // JaCoCo's agent around the tests, then its XML report in
                // each module's `target/site/jacoco`. Failing tests must
                // not stop the build before the report.
                Some(_) => {
                    let mut args = maven_args(&[
                        &format!("org.jacoco:jacoco-maven-plugin:{JACOCO}:prepare-agent"),
                        "test",
                        &format!("org.jacoco:jacoco-maven-plugin:{JACOCO}:report"),
                    ]);
                    args.push("-Dmaven.test.failure.ignore=true".to_owned());
                    args
                }
                None => maven_args(&["test"]),
            };
            if !whole && selected.len() < all_modules.max(1) && !selected.contains_key(".") {
                let list: Vec<&str> = selected.keys().map(String::as_str).collect();
                args.extend(["-pl".to_owned(), list.join(","), "-am".to_owned()]);
            }
            let mut filter = BTreeSet::new();
            let mut narrowed = !whole;
            for names in selected.values() {
                match names {
                    Some(names) => filter.extend(names.iter().cloned()),
                    None => narrowed = false,
                }
            }
            if narrowed && let Some(filter) = fit(filter) {
                args.push(format!("-Dtest={}", surefire_filter(&filter)));
            }
            // Modules built only for `-am`, or with none of the named
            // tests, are not failures.
            args.extend([
                "-Dsurefire.failIfNoSpecifiedTests=false".to_owned(),
                "-DfailIfNoTests=false".to_owned(),
            ]);
            (program(&project.root, "mvnw", "mvn"), args)
        }
        BuildKind::Gradle => {
            let mut tasks = Vec::new();
            for (module, names) in &selected {
                tasks.push(format!("{}:test", gradle_path(module)));
                if let Some(names) = names.clone().and_then(fit) {
                    for (class, method) in names {
                        tasks.push("--tests".to_owned());
                        tasks.push(match method {
                            Some(method) => format!("{class}.{method}"),
                            None => class,
                        });
                    }
                }
            }
            // A filter a module has no tests for is not a failure.
            if !whole {
                tasks.push("--continue".to_owned());
            }
            if let Some(folder) = coverage {
                tasks.push("--init-script".to_owned());
                tasks.push(folder.join(GRADLE_INIT).to_string_lossy().into_owned());
            }
            (
                program(&project.root, "gradlew", "gradle"),
                gradle_args(&tasks),
            )
        }
        BuildKind::Standalone => {
            return Err(ProviderError::Invalid(
                "tests run through Maven or Gradle; this folder has neither".into(),
            ));
        }
    };
    let reports: Vec<(String, PathBuf)> = selected
        .keys()
        .map(|m| (m.clone(), report_dir(project, m, kind)))
        .collect();
    Ok(TaskPlan {
        prepare: Vec::new(),
        invocation: Invocation {
            program,
            args,
            cwd: project.root.clone(),
            env: BTreeMap::new(),
        },
        parser: Box::new(TestsParser {
            inner: JavaParser::new(project.root.clone()),
            before: existing_reports(&reports),
            reports,
        }),
    })
}

/// The largest build file read.
const MAX_BUILD_FILE: u64 = 4 * 1024 * 1024;

/// The tests as an agent may run them (ADR 0118): offline.
/// Build files, plugins of the build (`buildSrc`, `.mvn`) and the person's
/// own init scripts all run while it builds.
pub(crate) fn agent_plan(
    project: &ProjectDescriptor,
    request: Option<&TestRequest>,
    variables: &BuildVariables<'_>,
) -> Result<AgentTests, ProviderError> {
    let kind = BuildKind::of(&project.root);
    let (tool, offline) = match kind {
        BuildKind::Maven => (program(&project.root, "mvnw", "mvn"), "-o"),
        BuildKind::Gradle => (program(&project.root, "gradlew", "gradle"), "--offline"),
        BuildKind::Standalone => {
            return Err(ProviderError::Invalid(
                "tests run through Maven or Gradle; this folder has neither".into(),
            ));
        }
    };
    let mut plan = match request {
        Some(request) => plan(project, request)?,
        None => definition_plan(tool, &project.root, BTreeMap::new()),
    };
    if !plan.invocation.args.is_empty() {
        plan.invocation.args.insert(0, offline.to_owned());
    }
    let root = &project.root;
    let home = variables.home();
    let mut definition = BuildDefinition::default();
    if plan.invocation.program.components().count() > 1 {
        wrapper_installed(root, kind, variables)?;
    }
    if kind == BuildKind::Gradle {
        gradle_files(root, &mut definition)?;
        let gradle = variables
            .get("GRADLE_USER_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".gradle")));
        if let Some(gradle) = gradle {
            definition.add_existing(
                &gradle,
                &["gradle.properties", "init.gradle", "init.gradle.kts"],
            )?;
            if gradle.join("init.d").is_dir() {
                definition.add_below(&gradle.join("init.d"), &|_, _| false, &|_| true)?;
            }
        }
    } else {
        maven_files(root, &mut definition)?;
        if root.join(".mvn").is_dir() {
            definition.add_below(&root.join(".mvn"), &|_, _| false, &|_| true)?;
        }
        if let Some(home) = &home {
            definition.add_existing(
                &home.join(".m2"),
                &["settings.xml", "extensions.xml", "toolchains.xml"],
            )?;
        }
    }
    definition.add_program("build tool", &plan.invocation.program, root, variables);
    let java = variables
        .get("JAVA_HOME")
        .map_or_else(|| PathBuf::from("java"), |h| Path::new(&h).join("bin/java"));
    definition.add_program("java", &java, root, variables);
    Ok(AgentTests {
        plan,
        builds: true,
        definition,
    })
}

fn is_gradle_file(name: &str) -> bool {
    name.ends_with(".gradle")
        || name.ends_with(".gradle.kts")
        || name.ends_with(".versions.toml")
        || name.ends_with(".lockfile")
        || matches!(
            name,
            "gradle.properties"
                | "gradle-wrapper.properties"
                | "gradle-wrapper.jar"
                | "gradlew"
                | "gradlew.bat"
        )
}

/// A text in a build script, with the code right before it.
struct Quoted {
    before: String,
    text: String,
}

/// The texts of a Groovy or Kotlin build script, past its comments.
fn quoted(script: &str) -> Vec<Quoted> {
    let chars: Vec<char> = script.chars().collect();
    let starts = |at: usize, with: &str| {
        with.chars()
            .enumerate()
            .all(|(n, c)| chars.get(at + n) == Some(&c))
    };
    let mut out = Vec::new();
    let mut before = String::new();
    let mut at = 0;
    while at < chars.len() {
        if starts(at, "//") {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
        } else if starts(at, "/*") {
            at += 2;
            while at < chars.len() && !starts(at, "*/") {
                at += 1;
            }
            at += 2;
        } else if matches!(chars[at], '"' | '\'') {
            let quote = chars[at];
            let triple: String = std::iter::repeat_n(quote, 3).collect();
            let end = if starts(at, &triple) {
                triple
            } else {
                quote.to_string()
            };
            at += end.len();
            let start = at;
            while at < chars.len() && !starts(at, &end) && (end.len() == 3 || chars[at] != '\n') {
                at += if chars[at] == '\\' { 2 } else { 1 };
            }
            let text = chars[start.min(chars.len())..at.min(chars.len())].iter();
            out.push(Quoted {
                before: before.clone(),
                text: text.collect(),
            });
            before.push_str("\"\"");
            at += end.len();
        } else {
            before.push(chars[at]);
            at += 1;
        }
        // Enough for the call around a text.
        if before.len() > 400 {
            let cut = before.char_indices().rev().nth(200).map_or(0, |(i, _)| i);
            before.drain(..cut);
        }
    }
    out
}

impl Quoted {
    /// The call or assignment the text belongs to.
    fn call(&self) -> &str {
        let before = self.before.trim_end().trim_end_matches('(').trim_end();
        before
            .rsplit([';', '{', '}', ')', '\n'])
            .next()
            .unwrap_or(before)
    }

    /// The text is a script that runs (`apply from: "x"`).
    fn applied(&self) -> bool {
        self.call()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "from")
            && self.call().contains("apply")
    }

    /// The text is the folder of a build whose plugins are used.
    fn build(&self) -> bool {
        self.call().contains("includeBuild")
    }
}

/// `$rootDir/../shared.gradle` without the variable; `None` when another
/// one stands in it.
fn script_path(text: &str) -> Option<&str> {
    const FOLDERS: [&str; 12] = [
        "rootDir",
        "projectDir",
        "settingsDir",
        "rootProject.projectDir",
        "rootProject.rootDir",
        "project.rootDir",
        "project.projectDir",
        "settings.rootDir",
        "settings.settingsDir",
        "rootDir.path",
        "projectDir.path",
        "layout.projectDirectory",
    ];
    let rest = FOLDERS
        .iter()
        .find_map(|name| {
            text.strip_prefix(&format!("${{{name}}}/"))
                .or_else(|| text.strip_prefix(&format!("${name}/")))
        })
        .unwrap_or(text);
    (!rest.contains('$')).then_some(rest)
}

/// The build files of `root`, builds whose plugins it uses with their
/// sources, and what a build file names outside `root`.
fn gradle_files(root: &Path, definition: &mut BuildDefinition) -> Result<(), ProviderError> {
    definition.add_below(root, &|_, _| false, &is_gradle_file)?;
    // Their sources are compiled into the build.
    let output = |above: &Path, name: &str| {
        name == "build"
            && (above.ends_with("buildSrc")
                || ["build.gradle", "build.gradle.kts"]
                    .iter()
                    .any(|f| above.join(f).is_file()))
    };
    for own in ["buildSrc", "build-logic"] {
        if root.join(own).is_dir() {
            definition.add_below(&root.join(own), &output, &|_| true)?;
        }
    }
    let mut seen = BTreeSet::new();
    let mut folders = BTreeSet::new();
    // Scripts, whatever their names end with.
    let mut applied = BTreeSet::new();
    loop {
        let new: Vec<PathBuf> = definition
            .files
            .iter()
            .filter(|f| {
                (applied.contains(*f) || f.extension().is_some_and(|e| e == "gradle" || e == "kts"))
                    && !seen.contains(*f)
            })
            .cloned()
            .collect();
        if new.is_empty() {
            return Ok(());
        }
        for file in new {
            let text = read_small_file(&file, MAX_BUILD_FILE).ok_or_else(|| unreadable(&file))?;
            let above = file.parent().unwrap_or(root).to_path_buf();
            let included = file
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("settings.gradle"));
            for found in quoted(&text) {
                let (script, build) = (found.applied(), found.build());
                let Some(path) = script_path(&found.text) else {
                    if (script || build) && !found.text.starts_with("http") {
                        return Err(ProviderError::Invalid(format!(
                            "{} names `{}`, which Sorite cannot work out, so it cannot tell what the build runs",
                            file.display(),
                            found.text
                        )));
                    }
                    continue;
                };
                if path.is_empty() || path.contains(['*', '\0', '\n']) || path.starts_with("http") {
                    continue;
                }
                for base in [&above, &root.to_path_buf()] {
                    let path = tidy(&base.join(path));
                    if path.is_file() && (script || !path.starts_with(root)) {
                        if script {
                            applied.insert(path.clone());
                        }
                        definition.add(path)?;
                    } else if path.is_dir()
                        && (build || !path.starts_with(root))
                        && !root.starts_with(&path)
                        && folders.insert(path.clone())
                    {
                        // An included build's sources can be plugins.
                        definition.add_below(&path, &output, &|name| {
                            build || included && !path.starts_with(root) || is_gradle_file(name)
                        })?;
                    }
                }
            }
            seen.insert(file);
        }
    }
}

/// The values properties of the models can have.
type Properties = std::collections::BTreeMap<String, BTreeSet<String>>;

/// What `path` can be; `None` when a property is not known.
fn maven_path(path: &str, properties: &Properties) -> Option<BTreeSet<String>> {
    let mut all = BTreeSet::from([path.to_owned()]);
    // A value can name another property.
    for _ in 0..8 {
        if all.iter().all(|p| !p.contains("${")) {
            return Some(all);
        }
        let mut next = BTreeSet::new();
        for path in &all {
            let Some((start, rest)) = path.split_once("${") else {
                next.insert(path.clone());
                continue;
            };
            let (name, end) = rest.split_once('}')?;
            if matches!(name, "basedir" | "project.basedir") {
                next.insert(format!("{start}.{end}"));
                continue;
            }
            for value in properties.get(name)? {
                next.insert(format!("{start}{value}{end}"));
            }
        }
        if next.len() > 100 {
            return None;
        }
        all = next;
    }
    None
}

/// The models of `root`, their parents and the modules outside it.
fn maven_files(root: &Path, definition: &mut BuildDefinition) -> Result<(), ProviderError> {
    definition.add_below(root, &|_, _| false, &|name| {
        name == "pom.xml" || name.ends_with(".pom") || name == "mvnw" || name == "mvnw.cmd"
    })?;
    definition.add_above(
        root,
        &[
            "pom.xml",
            // Maven takes the nearest `.mvn` above for its own.
            ".mvn/extensions.xml",
            ".mvn/maven.config",
            ".mvn/jvm.config",
        ],
    )?;
    let mut seen = BTreeSet::new();
    let mut properties = Properties::new();
    loop {
        let new: Vec<PathBuf> = definition
            .files
            .iter()
            .filter(|f| {
                f.extension().is_some_and(|e| e == "xml" || e == "pom") && !seen.contains(*f)
            })
            .cloned()
            .collect();
        if new.is_empty() {
            break;
        }
        for file in new {
            let text = read_small_file(&file, MAX_BUILD_FILE).ok_or_else(|| unreadable(&file))?;
            let doc = parse_pom(&text).map_err(|_| unreadable(&file))?;
            for group in doc
                .descendants()
                .filter(|n| n.tag_name().name() == "properties")
            {
                for property in group.children().filter(|n| n.is_element()) {
                    properties
                        .entry(property.tag_name().name().to_owned())
                        .or_default()
                        .insert(property.text().unwrap_or_default().trim().to_owned());
                }
            }
            maven_model(&file, &doc, root, definition, None)?;
            seen.insert(file);
        }
    }
    // Paths with a property, now that all of them are known. What they lead
    // to is read in turn.
    let known = definition.files.len();
    for file in &seen {
        let text = read_small_file(file, MAX_BUILD_FILE).ok_or_else(|| unreadable(file))?;
        let doc = parse_pom(&text).map_err(|_| unreadable(file))?;
        maven_model(file, &doc, root, definition, Some(&properties))?;
    }
    if definition.files.len() > known {
        return maven_files(root, definition);
    }
    Ok(())
}

/// The other models `doc` names. `properties`: only the ones whose path has
/// a property in it, and then all of them must be worked out.
fn maven_model(
    file: &Path,
    doc: &roxmltree::Document<'_>,
    root: &Path,
    definition: &mut BuildDefinition,
    properties: Option<&Properties>,
) -> Result<(), ProviderError> {
    let above = file.parent().unwrap_or(root).to_path_buf();
    for node in doc.descendants().filter(|n| n.is_element()) {
        let path = match node.tag_name().name() {
            // Without a path it is the folder above; an empty one means
            // that it comes from a repository.
            "parent" => match node
                .children()
                .find(|n| n.tag_name().name() == "relativePath")
            {
                None => "../pom.xml",
                Some(path) => path.text().unwrap_or_default().trim(),
            },
            "module" | "subproject" => node.text().unwrap_or_default().trim(),
            _ => continue,
        };
        if path.is_empty() || path.contains("${") != properties.is_some() {
            continue;
        }
        let paths = match properties {
            None => BTreeSet::from([path.to_owned()]),
            Some(properties) => maven_path(path, properties).ok_or_else(|| {
                ProviderError::Invalid(format!(
                    "{} names `{path}`, which Sorite cannot work out, so it cannot tell what the build runs",
                    file.display()
                ))
            })?,
        };
        for path in paths {
            let path = tidy(&above.join(path.replace('\\', "/")));
            let path = if path.is_dir() {
                path.join("pom.xml")
            } else {
                path
            };
            if path.is_file() {
                definition.add(path)?;
            } else if !path.exists() {
                definition.absent.insert(path);
            }
        }
    }
    Ok(())
}

fn unreadable(file: &Path) -> ProviderError {
    ProviderError::Invalid(format!(
        "{} decides how the project is built and cannot be read",
        file.display()
    ))
}

/// `path` with `..` worked out by name.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// A wrapper downloads its build tool when it is missing, whatever it is
/// told about being offline.
fn wrapper_installed(
    root: &Path,
    kind: BuildKind,
    variables: &BuildVariables<'_>,
) -> Result<(), ProviderError> {
    let (settings, own, folder) = if kind == BuildKind::Gradle {
        (
            "gradle/wrapper/gradle-wrapper.properties",
            "GRADLE_USER_HOME",
            ".gradle",
        )
    } else {
        (
            ".mvn/wrapper/maven-wrapper.properties",
            "MAVEN_USER_HOME",
            ".m2",
        )
    };
    let missing = || {
        ProviderError::Invalid(format!(
            "the project's wrapper ({settings}) would download its build tool; run it once yourself first"
        ))
    };
    let text = read_small_file(&root.join(settings), 64 * 1024).ok_or_else(missing)?;
    let url = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("distributionUrl"))
        .map(|l| l.trim_start_matches([' ', '=', ':']).trim())
        .ok_or_else(missing)?;
    let name = url
        .rsplit(['/', '\\'])
        .next()
        .and_then(|n| n.strip_suffix(".zip").or_else(|| n.strip_suffix(".tar.gz")))
        .filter(|n| !n.is_empty() && !n.contains(".."))
        .ok_or_else(missing)?;
    let base = variables
        .get(own)
        .map(PathBuf::from)
        .or_else(|| variables.home().map(|h| h.join(folder)))
        .ok_or_else(missing)?
        .join("wrapper/dists");
    // `<name>/<digest of the address>/<unpacked tool>`; Maven's own script
    // leaves `-bin` out.
    let installed = [name, name.trim_end_matches("-bin")].iter().any(|name| {
        std::fs::read_dir(base.join(name))
            .into_iter()
            .flatten()
            .flatten()
            .any(|digest| {
                std::fs::read_dir(digest.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|e| {
                        e.path().is_dir() && (e.path().join("bin").is_dir())
                            || (e.file_name() == "bin" && e.path().is_dir())
                    })
            })
    });
    installed.then_some(()).ok_or_else(missing)
}

pub(crate) fn debug_plan(
    _project: &ProjectDescriptor,
    _selection: &TestSelection,
) -> Result<TestDebug, ProviderError> {
    Err(ProviderError::Invalid(
        "debugging Java tests is not supported yet: Maven and Gradle start the test JVM \
         themselves, and Sorite does not attach to it"
            .into(),
    ))
}

/// A report's `class.method(args)[n]` as the method's id in `module`.
fn report_id(module: &str, name: &str) -> String {
    let base = match name.find(['(', '[']) {
        Some(at) => &name[..at],
        None => name,
    };
    format!("{module}::{}", base.trim_end())
}

/// Which case a report's `class.method(args)[n]` is: its number, and with
/// some versions of Surefire its values (`cases(int)[2] 5`).
fn report_case(name: &str) -> Option<String> {
    let (_, case) = name.split_once('[')?;
    let (number, values) = case.split_once(']')?;
    Some(format!("{number} {}", values.trim()).trim_end().to_owned())
}

/// Compiler problems from the build, then each module's fresh reports.
#[derive(Debug)]
pub(crate) struct TestsParser {
    inner: JavaParser,
    reports: Vec<(String, PathBuf)>,
    /// The reports already there when the run was planned, with their
    /// time and size: a report is this run's when it is new or changed.
    before: BTreeMap<PathBuf, (SystemTime, u64)>,
}

fn report_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "xml")
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("TEST-"))
        })
        .take(MAX_REPORTS * 4)
        .collect();
    files.sort();
    files
}

fn existing_reports(reports: &[(String, PathBuf)]) -> BTreeMap<PathBuf, (SystemTime, u64)> {
    reports
        .iter()
        .flat_map(|(_, dir)| report_files(dir))
        .filter_map(|file| {
            let meta = std::fs::symlink_metadata(&file).ok()?;
            Some((file, (meta.modified().ok()?, meta.len())))
        })
        .collect()
}

impl OutputParser for TestsParser {
    fn line(&mut self, stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        self.inner.line(stream, line, out);
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        self.inner.finish(out);
        let mut read = 0;
        for (module, dir) in std::mem::take(&mut self.reports) {
            for file in report_files(&dir) {
                if read >= MAX_REPORTS {
                    out.push(ParsedItem::Malformed(format!(
                        "only the first {MAX_REPORTS} test reports were read"
                    )));
                    return;
                }
                let Ok(meta) = std::fs::symlink_metadata(&file) else {
                    continue;
                };
                // Reports from before this run are not this run's.
                let now = meta.modified().ok().map(|m| (m, meta.len()));
                if !meta.is_file() || now.is_none() || self.before.get(&file) == now.as_ref() {
                    continue;
                }
                read += 1;
                if meta.len() > MAX_REPORT {
                    out.push(ParsedItem::Malformed(format!(
                        "{} is too large",
                        file.display()
                    )));
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&file) else {
                    continue;
                };
                match parse_junit(&text, |frame| self.inner.frame(frame)) {
                    Ok(results) => out.extend(results.into_iter().map(|mut r| {
                        r.case = report_case(&r.name);
                        r.name = report_id(&module, &r.name);
                        ParsedItem::Test(r)
                    })),
                    Err(err) => {
                        out.push(ParsedItem::Malformed(format!("{}: {err}", file.display())))
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JUNIT: &str = r#"package shop.app;

import org.junit.jupiter.api.*;
import org.junit.jupiter.params.ParameterizedTest;

// @Test void commented() {}
class MainTest {
    @Test
    void adds() { assertEquals(4, 2 + 2); }

    @Test @Disabled("later")
    void later() {}

    @ParameterizedTest
    @ValueSource(ints = {1, 2})
    void cases(int x) { String s = "@Test void nope()"; }

    void helper(java.util.List<String> xs) {}

    @Nested
    class Inner {
        @org.junit.jupiter.api.Test
        public void deep() throws Exception {}
    }
}
"#;

    #[test]
    fn discovers_junit_methods_and_nested_classes() {
        let items = discover("app/src/test/java/shop/app/MainTest.java", "app", JUNIT);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "app",
                "app::shop.app.MainTest",
                "app::shop.app.MainTest.adds",
                "app::shop.app.MainTest.later",
                "app::shop.app.MainTest.cases",
                "app::shop.app.MainTest$Inner",
                "app::shop.app.MainTest$Inner.deep",
            ]
        );
        assert_eq!(items[2].line, Some(9));
        assert_eq!(items[1].line, Some(7));
        let junit4 = "import org.junit.Test;\npublic class OldTest {\n  @Test(expected = IllegalStateException.class)\n  public void throwsIt() {}\n}\n";
        let ids: Vec<String> = discover("src/test/java/OldTest.java", ".", junit4)
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(ids, [".", ".::OldTest", ".::OldTest.throwsIt"]);
    }

    #[test]
    fn filters_and_report_names() {
        let names: BTreeSet<(String, Option<String>)> = [
            ("a.B".to_owned(), Some("m1".to_owned())),
            ("a.B".to_owned(), Some("m2".to_owned())),
            ("a.C".to_owned(), None),
            ("a.D$E".to_owned(), Some("x".to_owned())),
        ]
        .into();
        assert_eq!(surefire_filter(&names), "a.B#m1+m2,a.C,a.D$E#x");
        let many: BTreeSet<(String, Option<String>)> = (0..3000)
            .map(|n| (format!("a.Class{}", n % 2), Some(format!("method{n}"))))
            .collect();
        assert_eq!(fit(many).unwrap().len(), 2);
        assert_eq!(
            report_id("app", "shop.MainTest.cases(int)[1]"),
            "app::shop.MainTest.cases"
        );
        let case = |name| report_case(name);
        assert_eq!(case("a.T.cases(int)[1]").as_deref(), Some("1"));
        assert_eq!(case("a.T.cases[2] 5, x").as_deref(), Some("2 5, x"));
        assert_eq!(case("a.T.plain"), None);
        assert_eq!(
            report_id(".", "shop.MainTest$Inner.deep"),
            ".::shop.MainTest$Inner.deep"
        );
        assert!(split_id("../x::a.B").is_none());
        assert!(split_id("app::a B").is_none());
        assert!(split_id("app,core::a").is_none());
        assert_eq!(split_id("app::a.B.m"), Some(("app", "a.B.m")));
    }

    /// The files below the outer folder that decide a build of `w`.
    fn build_files(
        files: &[(&str, &str)],
        find: impl Fn(&Path, &mut BuildDefinition) -> Result<(), ProviderError>,
    ) -> BTreeSet<String> {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        for (rel, text) in files {
            let path = base.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mut definition = BuildDefinition::default();
        find(&base.join("w"), &mut definition).unwrap();
        definition
            .files
            .iter()
            .filter_map(|f| f.strip_prefix(&base).ok())
            .map(|f| f.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn build_files_elsewhere_and_in_folders_called_build_count() {
        let found = build_files(
            &[
                (
                    "w/settings.gradle.kts",
                    "includeBuild(\"../plugins\")\ninclude(\"app\")\n",
                ),
                (
                    "w/build.gradle",
                    "apply from: \"$rootDir/../shared.gradle\"\napply from: 'build/own.gradle'\n",
                ),
                ("w/build/own.gradle", ""),
                ("w/buildSrc/src/main/java/P.java", ""),
                ("w/buildSrc/build/classes/P.class", ""),
                ("shared.gradle", "apply from: '../more.gradle'"),
                ("plugins/build.gradle.kts", ""),
                ("plugins/src/main/kotlin/Q.kt", ""),
                ("plugins/build/libs/q.jar", ""),
                ("other/build.gradle", ""),
            ],
            gradle_files,
        );
        for file in [
            "w/build/own.gradle",
            "w/buildSrc/src/main/java/P.java",
            "shared.gradle",
            "plugins/build.gradle.kts",
            "plugins/src/main/kotlin/Q.kt",
        ] {
            assert!(found.contains(file), "{file}: {found:?}");
        }
        for file in [
            "w/buildSrc/build/classes/P.class",
            "plugins/build/libs/q.jar",
            "other/build.gradle",
        ] {
            assert!(!found.contains(file), "{file}: {found:?}");
        }

        let found = build_files(
            &[
                (
                    "w/pom.xml",
                    "<project><parent><relativePath>../parent</relativePath></parent><modules><module>build</module><module>../side</module></modules></project>",
                ),
                ("w/build/pom.xml", "<project><parent/></project>"),
                (
                    "parent/pom.xml",
                    "<project><parent><relativePath>../root/base.xml</relativePath></parent></project>",
                ),
                ("root/base.xml", "<project/>"),
                ("side/pom.xml", "<project/>"),
            ],
            maven_files,
        );
        for file in [
            "w/build/pom.xml",
            "parent/pom.xml",
            "root/base.xml",
            "side/pom.xml",
        ] {
            assert!(found.contains(file), "{file}: {found:?}");
        }
    }
    #[test]
    fn gradle_builds_and_scripts_inside_the_project_count_by_how_they_are_used() {
        let found = build_files(
            &[
                (
                    "w/settings.gradle.kts",
                    "pluginManagement { includeBuild(\"conventions\") }\ninclude(\"app\")\n",
                ),
                (
                    "w/settings.gradle",
                    "includeBuild 'tools/plugins'\ninclude 'app'\n",
                ),
                ("w/conventions/src/main/kotlin/Q.kt", ""),
                ("w/tools/plugins/src/main/java/P.java", ""),
                (
                    "w/app/build.gradle",
                    "/* don't */ apply from: \"${project.rootDir}/gradle/x.groovy\" // it's\n",
                ),
                ("w/app/src/main/java/App.java", ""),
                ("w/gradle/x.groovy", "apply(from = \"../../y.txt\")"),
                ("y.txt", ""),
            ],
            gradle_files,
        );
        for file in [
            "w/conventions/src/main/kotlin/Q.kt",
            "w/tools/plugins/src/main/java/P.java",
            "w/gradle/x.groovy",
            "y.txt",
        ] {
            assert!(found.contains(file), "{file}: {found:?}");
        }
        // The program's own sources are no part of the build's definition.
        assert!(!found.contains("w/app/src/main/java/App.java"), "{found:?}");
    }

    #[test]
    fn a_path_that_cannot_be_worked_out_refuses_the_run() {
        let refused = |files: &[(&str, &str)], gradle: bool| {
            let dir = tempfile::tempdir().unwrap();
            for (rel, text) in files {
                std::fs::write(dir.path().join(rel), text).unwrap();
            }
            let mut definition = BuildDefinition::default();
            let found = if gradle {
                gradle_files(dir.path(), &mut definition)
            } else {
                maven_files(dir.path(), &mut definition)
            };
            found.is_err_and(|e| e.to_string().contains("cannot work out"))
        };
        assert!(refused(
            &[("build.gradle", "apply from: \"${sharedDir}/x.gradle\"")],
            true
        ));
        // Another text with a variable is nothing to follow.
        assert!(!refused(
            &[(
                "build.gradle",
                "version = \"$major.1\"\napply from: 'https://example.invalid/x.gradle'"
            )],
            true
        ));
        let module = "<project><modules><module>${where}/a</module></modules></project>";
        assert!(refused(&[("pom.xml", module)], false));
    }

    #[test]
    fn maven_paths_with_properties_and_settings_above_count() {
        let found = build_files(
            &[
                (".mvn/extensions.xml", "<extensions/>"),
                (
                    "w/pom.xml",
                    "<project><properties><where>${up}/side</where><up>..</up></properties><modules><module>${where}/a</module></modules></project>",
                ),
                (
                    "side/a/pom.xml",
                    "<project><modules><module>b</module></modules></project>",
                ),
                ("side/a/b/pom.xml", "<project/>"),
            ],
            maven_files,
        );
        for file in [".mvn/extensions.xml", "side/a/pom.xml", "side/a/b/pom.xml"] {
            assert!(found.contains(file), "{file}: {found:?}");
        }
    }
}
