//! .NET tests (Phase 3 026): xUnit, NUnit and MSTest through `dotnet
//! test` (VSTest) or a Microsoft.Testing.Platform test application.
//!
//! **Ids.** A test's id is its project file (project-relative, such as
//! `tests/Shop.Tests/Shop.Tests.csproj`), `::`, then the fully qualified
//! method name the test platform uses (`Shop.Tests.PricingTests.AddsVat`;
//! nested classes joined with `+`). The project file alone is the
//! project's suite and `{project}::{namespace}.{class}` a class's suite.
//! Parametrised cases (theories, `[TestCase]`, `[DataRow]`) share their
//! method's id; the core keeps the worst result of the cases.
//!
//! Results come from TRX files: each result's method is read from its
//! test definition (class and method name, never the display name, which
//! a test may set), and its project from the assembly the definition
//! names.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ide_language_api::build_definition::{
    AgentTests, BuildDefinition, BuildVariables, definition_plan,
};
use ide_language_api::prelude::*;
use ide_language_api::testing::{CodeSyntax, CoverageSetup, TestFile, TestRef, code_only};

use crate::msbuild_files;
use crate::providers::{
    MAX_TRX, MAX_TRX_FILES, dotnet_env, msbuild_diagnostic, mtp_test_runner, parse_xml,
    project_file, read_small, results_dir, stack_location,
};

const CSHARP: CodeSyntax = CodeSyntax {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested: false,
    quotes: &['"', '\''],
    triple_quotes: true,
    rust: false,
};

/// Attributes that make a method a test, without the `Attribute` suffix.
const TEST_ATTRIBUTES: &[&str] = &[
    "Fact",
    "Theory",
    "Test",
    "TestCase",
    "TestCaseSource",
    "TestMethod",
    "DataTestMethod",
];

/// Longest `--filter` expression before a selection is widened to its
/// classes (command lines are limited on Windows).
const MAX_FILTER: usize = 8 * 1024;

/// The test projects of a project: (project file, its folder).
fn test_projects(project: &ProjectDescriptor) -> Vec<(String, String)> {
    project
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Test)
        .filter_map(|t| t.package.as_deref())
        .filter(|p| !p.starts_with('/') && !p.starts_with("sln:"))
        .map(|p| {
            let folder = p.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
            (p.to_owned(), folder)
        })
        .collect()
}

/// The C# files of each test project (outside `bin` and `obj`), with
/// their project file as context.
pub(crate) fn test_files(
    project: &ProjectDescriptor,
    snapshot: &WorkspaceSnapshot,
) -> Vec<TestFile> {
    let projects = test_projects(project);
    let mut out = Vec::new();
    for entry in snapshot.files() {
        let file = entry.path.as_str();
        if !file.ends_with(".cs") {
            continue;
        }
        // The innermost test project folder holding the file.
        let Some((csproj, folder)) = projects
            .iter()
            .filter(|(_, d)| d.is_empty() || file.starts_with(&format!("{d}/")))
            .max_by_key(|(_, d)| d.len())
        else {
            continue;
        };
        let inside = if folder.is_empty() {
            file
        } else {
            &file[folder.len() + 1..]
        };
        if inside
            .split('/')
            .any(|part| part.eq_ignore_ascii_case("bin") || part.eq_ignore_ascii_case("obj"))
        {
            continue;
        }
        out.push(TestFile {
            path: file.to_owned(),
            context: csproj.clone(),
        });
    }
    out
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A test project's display name: its file name without `.csproj`.
fn project_name(csproj: &str) -> &str {
    let file = csproj.rsplit('/').next().unwrap_or(csproj);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// Whether an attribute list (`Fact, Trait("a", "b")`) holds a test
/// attribute.
fn has_test_attribute(list: &str) -> bool {
    let mut level = 0i32;
    let mut start = 0;
    let mut parts = Vec::new();
    for (i, c) in list.char_indices() {
        match c {
            '(' | '<' => level += 1,
            ')' | '>' => level -= 1,
            ',' if level == 0 => {
                parts.push(&list[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&list[start..]);
    parts.iter().any(|part| {
        let name = part.split(['(', ' ']).find(|s| !s.is_empty()).unwrap_or("");
        // `target: Name` (assembly attributes) and qualified names.
        let name = name.rsplit([':', '.']).next().unwrap_or(name);
        let name = name.strip_suffix("Attribute").unwrap_or(name);
        TEST_ATTRIBUTES.contains(&name)
    })
}

/// The tests `text` declares, as items of the project `csproj`.
pub(crate) fn discover(file: &str, csproj: &str, text: &str) -> Vec<TestItem> {
    let code = code_only(text, &CSHARP, false);
    // Namespaces and classes open at a brace depth: (name, depth, line).
    let mut namespaces: Vec<(String, usize)> = Vec::new();
    let mut file_namespace: Option<String> = None;
    let mut classes: Vec<(String, usize, u32)> = Vec::new();
    let mut depth = 0usize;
    let mut expect: Option<&str> = None;
    let mut candidate: Option<(&str, String, u32)> = None;
    let mut pending_test = false;
    let mut last_ident: Option<String> = None;
    let mut generic_level = 0usize;
    // What the previous significant character allows: an attribute
    // starts a declaration, after `;`, `{`, `}` or `]`.
    let mut at_declaration = true;
    let mut found: Vec<(String, String, u32)> = Vec::new();
    let mut class_lines: BTreeMap<String, (String, u32)> = BTreeMap::new();
    let qualified = |namespaces: &[(String, usize)],
                     file_namespace: &Option<String>,
                     classes: &[(String, usize, u32)]| {
        let mut ns: Vec<&str> = file_namespace.iter().map(String::as_str).collect();
        ns.extend(namespaces.iter().map(|n| n.0.as_str()));
        let class: Vec<&str> = classes.iter().map(|c| c.0.as_str()).collect();
        let class = class.join("+");
        if ns.is_empty() {
            class
        } else {
            format!("{}.{class}", ns.join("."))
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
            if c == '[' && at_declaration {
                // An attribute list: read to the matching bracket.
                let mut level = 0;
                let mut end = chars.len();
                for (k, ch) in chars.iter().enumerate().skip(i) {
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
                let list: String = chars[i + 1..end.min(chars.len())].iter().collect();
                if has_test_attribute(&list) {
                    pending_test = true;
                }
                i = end + 1;
                at_declaration = true;
                continue;
            }
            if is_ident(c) || c == '@' {
                let start = i;
                i += 1;
                while i < chars.len() && (is_ident(chars[i]) || chars[i] == '.') {
                    i += 1;
                }
                let word: String = chars[start..i]
                    .iter()
                    .collect::<String>()
                    .trim_start_matches('@')
                    .to_owned();
                at_declaration = false;
                match expect.take() {
                    // `record class` and `record struct`.
                    Some("class") if word == "class" || word == "struct" => expect = Some("class"),
                    Some(kind) => candidate = Some((kind, word, line_no)),
                    None => match word.as_str() {
                        "namespace" => expect = Some("namespace"),
                        "class" | "struct" | "record" => expect = Some("class"),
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
                        && let Some(method) = last_ident.take()
                    {
                        let class = qualified(&namespaces, &file_namespace, &classes);
                        found.push((class, method, line_no));
                    }
                    pending_test = false;
                    candidate = None;
                    // Skip to the matching parenthesis: parameters,
                    // arguments and their defaults.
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
                    match candidate.take() {
                        Some(("namespace", name, _)) => namespaces.push((name, depth)),
                        Some((_, name, at)) => {
                            classes.push((name, depth, at));
                            let id = qualified(&namespaces, &file_namespace, &classes);
                            let label = classes.last().map(|c| c.0.clone()).unwrap_or_default();
                            class_lines.entry(id).or_insert((label, at));
                        }
                        None => {}
                    }
                    pending_test = false;
                    at_declaration = true;
                }
                '}' => {
                    if classes.last().is_some_and(|c| c.1 == depth) {
                        classes.pop();
                    } else if namespaces.last().is_some_and(|n| n.1 == depth) {
                        namespaces.pop();
                    }
                    depth = depth.saturating_sub(1);
                    generic_level = 0;
                    at_declaration = true;
                }
                ';' => {
                    if let Some(("namespace", name, _)) = candidate.take() {
                        file_namespace = Some(name);
                    }
                    pending_test = false;
                    generic_level = 0;
                    at_declaration = true;
                }
                ']' | ':' | ',' | '=' => {
                    at_declaration = c == ']';
                }
                _ => at_declaration = false,
            }
            i += 1;
        }
    }
    let mut items = Vec::new();
    if found.is_empty() {
        return items;
    }
    items.push(TestItem::suite(csproj, project_name(csproj), None));
    let mut suites = BTreeSet::new();
    for (class, method, line) in found {
        let suite = format!("{csproj}::{class}");
        if suites.insert(class.clone()) {
            let (label, at) = class_lines
                .get(&class)
                .cloned()
                .unwrap_or_else(|| (class.clone(), line));
            items.push(TestItem::suite(&suite, label, Some(csproj.to_owned())).at(file, at));
        }
        items.push(
            TestItem::test(format!("{suite}.{method}"), method, Some(suite.clone())).at(file, line),
        );
    }
    items
}

/// Split an id into its project file and fully qualified name (empty for
/// the project).
fn split_id(id: &str) -> Option<(&str, &str)> {
    let (csproj, name) = match id.split_once("::") {
        Some((csproj, name)) => (csproj, name),
        None => (id, ""),
    };
    let lower = csproj.to_ascii_lowercase();
    let valid_name =
        name.chars().all(|c| is_ident(c) || c == '.' || c == '+') && !name.starts_with('.');
    (lower.ends_with(".csproj")
        && !csproj.starts_with('/')
        && !csproj.starts_with('-')
        && !csproj.split('/').any(|p| p == "..")
        && valid_name)
        .then_some((csproj, name))
}

/// A VSTest filter value with the filter language's special characters
/// escaped.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '\\' | '(' | ')' | '&' | '|' | '=' | '!' | '~') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The VSTest `--filter` for some names: exact for tests, by prefix for
/// classes. NUnit names a parametrised case with its arguments, so a
/// selected parametrised NUnit test reports no result (its class does).
fn vstest_filter(names: &[(String, TestKind)]) -> String {
    names
        .iter()
        .map(|(name, kind)| match kind {
            TestKind::Test => format!("FullyQualifiedName={}", escape(name)),
            TestKind::Suite => format!("FullyQualifiedName~{}.", escape(name)),
        })
        .collect::<Vec<_>>()
        .join("|")
}

/// The class of a method's fully qualified name.
fn class_of(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(class, _)| class)
}

/// Narrow `names` to fit a command line: tests become their classes.
fn fit(names: Vec<(String, TestKind)>) -> Option<Vec<(String, TestKind)>> {
    if vstest_filter(&names).len() <= MAX_FILTER {
        return Some(names);
    }
    let classes: BTreeSet<String> = names
        .iter()
        .map(|(n, k)| match k {
            TestKind::Test => class_of(n).to_owned(),
            TestKind::Suite => n.clone(),
        })
        .collect();
    let classes: Vec<(String, TestKind)> =
        classes.into_iter().map(|c| (c, TestKind::Suite)).collect();
    // `None`: the whole project(s) run.
    (vstest_filter(&classes).len() <= MAX_FILTER).then_some(classes)
}

/// The filter arguments of a Microsoft.Testing.Platform application.
fn mtp_filter(xunit: bool, names: &[(String, TestKind)]) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    if xunit {
        // xunit.v3's own filters take fully qualified names.
        names
            .iter()
            .flat_map(|(name, kind)| {
                let flag = match kind {
                    TestKind::Test => "--filter-method",
                    TestKind::Suite => "--filter-class",
                };
                [flag.to_owned(), name.clone()]
            })
            .collect()
    } else {
        // MSTest and NUnit accept the VSTest filter language.
        vec!["--filter".to_owned(), vstest_filter(names)]
    }
}

/// What a selection names, per project file: `None` for a whole project.
type Selected = BTreeMap<String, Option<Vec<(String, TestKind)>>>;

fn selected(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<Selected, ProviderError> {
    let invalid = || ProviderError::Invalid("not a test of this project".into());
    let known: BTreeSet<String> = test_projects(project).into_iter().map(|p| p.0).collect();
    let mut out: Selected = BTreeMap::new();
    match selection {
        TestSelection::All => {
            for csproj in known {
                out.insert(csproj, None);
            }
        }
        TestSelection::Items(refs) => {
            for TestRef { id, kind } in refs {
                let (csproj, name) = split_id(id).ok_or_else(invalid)?;
                if !known.contains(csproj) {
                    return Err(invalid());
                }
                let entry = out.entry(csproj.to_owned()).or_insert(Some(Vec::new()));
                if name.is_empty() {
                    *entry = None;
                } else if let Some(names) = entry {
                    names.push((name.to_owned(), *kind));
                }
            }
        }
    }
    if out.is_empty() {
        return Err(ProviderError::Invalid(
            "this project has no test projects".into(),
        ));
    }
    Ok(out)
}

/// The project's entry for `dotnet test` on several test projects: its
/// only solution, else its only project.
fn entry(project: &ProjectDescriptor) -> Option<String> {
    let solutions: Vec<&ProjectTarget> = project
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Solution)
        .collect();
    let entries: Vec<&ProjectTarget> = if solutions.is_empty() {
        project.targets.iter().collect()
    } else {
        solutions
    };
    match entries.as_slice() {
        [one] => one.package.clone().filter(|p| !p.starts_with('/')),
        _ => None,
    }
}

/// coverlet's VSTest data collector (the `coverlet.collector` package the
/// `dotnet new` test templates reference).
const COLLECT_COVERAGE: [&str; 2] = ["--collect", "XPlat Code Coverage"];

/// A coverage run: coverlet writes `<guid>/coverage.cobertura.xml` in the
/// host's folder, used as the results directory.
pub(crate) fn coverage(folder: &Path) -> CoverageSetup {
    CoverageSetup {
        reports: vec![folder.to_path_buf()],
        requires: "the coverlet.collector package in each test project (the `dotnet new` test templates reference it); Microsoft.Testing.Platform projects are not covered yet".into(),
        ..Default::default()
    }
}

/// The plan to run a selection of a project's tests.
pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &TestRequest,
) -> Result<TaskPlan, ProviderError> {
    let selection = match request {
        TestRequest::List => {
            return Err(ProviderError::Invalid(
                ".NET test listing comes from the source; the test tools list \
                 display names, not the fully qualified names results carry"
                    .into(),
            ));
        }
        TestRequest::Run(selection) => selection,
        TestRequest::Coverage { selection, .. } => selection,
        TestRequest::CoverageReport { .. } => {
            return Err(ProviderError::Invalid(
                ".NET coverage is one step: coverlet runs with the tests".into(),
            ));
        }
    };
    // Coverage: coverlet's data collector writes Cobertura XML into the
    // results directory, so the host's run folder is that directory.
    let coverage = match request {
        TestRequest::Coverage { folder, .. } => Some(folder.clone()),
        _ => None,
    };
    let selected = selected(project, selection)?;
    let projects: BTreeMap<String, String> = test_projects(project)
        .into_iter()
        .map(|(csproj, _)| (project_name(&csproj).to_ascii_lowercase(), csproj))
        .collect();
    let dir = coverage.clone().unwrap_or_else(results_dir);
    let runner = mtp_test_runner(&project.root);
    let (args, single) = if selected.len() == 1 {
        let (csproj, names) = selected.iter().next().expect("one");
        let file = project_file(project, csproj)
            .ok_or_else(|| ProviderError::Invalid(format!("{csproj} could not be read")))?;
        let names = match names {
            Some(names) => fit(names.clone()).unwrap_or_default(),
            None => Vec::new(),
        };
        let results = vec![
            "--results-directory".to_owned(),
            dir.to_string_lossy().into_owned(),
        ];
        if file.mtp && coverage.is_some() {
            return Err(ProviderError::Invalid(format!(
                "{csproj} runs on Microsoft.Testing.Platform; Sorite runs coverage through \
                 coverlet on VSTest test projects only"
            )));
        }
        let args = if file.mtp {
            let mut args = if runner {
                vec!["test".to_owned(), "--project".to_owned(), csproj.clone()]
            } else {
                vec![
                    "run".to_owned(),
                    "--project".to_owned(),
                    csproj.clone(),
                    "--".to_owned(),
                ]
            };
            if let Some(switch) = file.trx_switch {
                args.push(switch.to_owned());
                args.extend(results);
            }
            args.extend(mtp_filter(
                file.trx_switch == Some("--report-xunit-trx"),
                &names,
            ));
            args
        } else {
            let mut args = vec![
                "test".to_owned(),
                csproj.clone(),
                "--logger".to_owned(),
                "trx".to_owned(),
            ];
            args.extend(results);
            if !names.is_empty() {
                args.extend(["--filter".to_owned(), vstest_filter(&names)]);
            }
            if coverage.is_some() {
                args.extend(COLLECT_COVERAGE.map(str::to_owned));
            }
            args.push("-nologo".to_owned());
            args
        };
        (args, Some(csproj.clone()))
    } else {
        // Several test projects in one `dotnet test` run, through VSTest.
        let mtp: Vec<&str> = selected
            .keys()
            .filter(|c| project_file(project, c).is_some_and(|p| p.mtp))
            .map(String::as_str)
            .collect();
        if !mtp.is_empty() {
            return Err(ProviderError::Invalid(format!(
                "{} run on Microsoft.Testing.Platform; run one test project at a time",
                mtp.join(", ")
            )));
        }
        let entry = entry(project).ok_or_else(|| {
            ProviderError::Invalid(
                "several solutions or projects here; run one test project at a time".into(),
            )
        })?;
        let mut names = Vec::new();
        let mut whole = false;
        for listed in selected.values() {
            match listed {
                Some(listed) => names.extend(listed.iter().cloned()),
                None => whole = true,
            }
        }
        let names = if whole || matches!(selection, TestSelection::All) {
            Vec::new()
        } else {
            fit(names).unwrap_or_default()
        };
        let mut args = vec![
            "test".to_owned(),
            entry,
            "--logger".to_owned(),
            "trx".to_owned(),
            "--results-directory".to_owned(),
            dir.to_string_lossy().into_owned(),
        ];
        if !names.is_empty() {
            args.extend(["--filter".to_owned(), vstest_filter(&names)]);
        }
        if coverage.is_some() {
            args.extend(COLLECT_COVERAGE.map(str::to_owned));
        }
        args.push("-nologo".to_owned());
        (args, None)
    };
    Ok(TaskPlan {
        prepare: Vec::new(),
        invocation: Invocation {
            program: PathBuf::from("dotnet"),
            args,
            cwd: project.root.clone(),
            env: dotnet_env(),
        },
        parser: Box::new(TestsParser {
            results: Some(dir),
            projects,
            single,
            seen: BTreeSet::new(),
        }),
    })
}

/// The tests as an agent may run them (ADR 0118): nothing is
/// restored. MSBuild projects run code while they build; so do the files
/// restored packages add to them, which NuGet lists in `obj`.
pub(crate) fn agent_plan(
    project: &ProjectDescriptor,
    request: Option<&TestRequest>,
    variables: &BuildVariables<'_>,
) -> Result<AgentTests, ProviderError> {
    let mut plan = match request {
        Some(request) => plan(project, request)?,
        None => definition_plan("dotnet", &project.root, dotnet_env()),
    };
    // After the command, before what is passed on to the test program.
    if !plan.invocation.args.is_empty() {
        plan.invocation.args.insert(1, "--no-restore".to_owned());
    }
    let mut definition = BuildDefinition::default();
    let root = &project.root;
    build_files(root, variables, &mut definition)?;
    definition.add_program("dotnet", &plan.invocation.program, root, variables);
    Ok(AgentTests {
        plan,
        builds: true,
        definition,
    })
}

/// The files that decide what a build of the projects in `root` runs.
pub(crate) fn build_files(
    root: &Path,
    variables: &BuildVariables<'_>,
    definition: &mut BuildDefinition,
) -> Result<(), ProviderError> {
    definition.add_below(root, &msbuild_files::is_output, &|name| {
        let name = name.to_ascii_lowercase();
        [
            "proj",
            ".props",
            ".targets",
            ".sln",
            ".slnx",
            ".slnf",
            ".runsettings",
            ".rsp",
        ]
        .iter()
        .any(|end| name.ends_with(end))
            || matches!(
                name.as_str(),
                "nuget.config" | "global.json" | "packages.lock.json" | "dotnet-tools.json"
            )
    })?;
    definition.add_above(root, &msbuild_files::ABOVE)?;
    msbuild_files::follow(root, variables, definition)
}

/// Debugging: a Microsoft.Testing.Platform test application is a program,
/// so it is built and launched with its filter. VSTest runs tests in a
/// host process the debugger cannot be pointed at from here.
pub(crate) fn debug_plan(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<TestDebug, ProviderError> {
    let one = || ProviderError::Invalid("debug one test project at a time".into());
    let selected = selected(project, selection)?;
    let [(csproj, names)] = selected.iter().collect::<Vec<_>>()[..] else {
        return Err(one());
    };
    let file = project_file(project, csproj)
        .ok_or_else(|| ProviderError::Invalid(format!("{csproj} could not be read")))?;
    if !file.mtp {
        return Err(ProviderError::Invalid(format!(
            "{csproj} runs its tests through VSTest, which Sorite cannot debug yet; \
             Microsoft.Testing.Platform test applications (MSTest.Sdk, xunit.v3) can be debugged"
        )));
    }
    let names = names.clone().unwrap_or_default();
    Ok(TestDebug::AfterBuild {
        task: format!("build:{csproj}"),
        target: file.name.clone(),
        args: mtp_filter(file.trx_switch == Some("--report-xunit-trx"), &names),
    })
}

/// `hh:mm:ss.fffffff`, as TRX writes durations.
fn parse_duration(text: &str) -> Option<Duration> {
    let mut parts = text.split(':');
    let hours: u64 = parts.next()?.parse().ok()?;
    let minutes: u64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    Some(Duration::from_secs(hours * 3600 + minutes * 60) + Duration::from_secs_f64(seconds))
}

/// Results from a TRX file, named by id. `projects` maps an assembly name
/// (lower case) to its project file; `single` is the project of a run of
/// one project.
pub(crate) fn parse_trx_tests(
    text: &str,
    projects: &BTreeMap<String, String>,
    single: Option<&str>,
) -> Result<Vec<TestResult>, String> {
    let doc = parse_xml(text)?;
    // Test id → (fully qualified method, project file).
    let mut definitions: BTreeMap<&str, (String, Option<String>)> = BTreeMap::new();
    for node in doc.descendants().filter(|n| n.has_tag_name("UnitTest")) {
        let (Some(id), Some(method)) = (
            node.attribute("id"),
            node.children().find(|c| c.has_tag_name("TestMethod")),
        ) else {
            continue;
        };
        let (Some(class), Some(name)) = (method.attribute("className"), method.attribute("name"))
        else {
            continue;
        };
        // xUnit can write `Class, Assembly`; parametrised names carry
        // their arguments.
        let class = class.split(',').next().unwrap_or(class).trim();
        let name = name.split('(').next().unwrap_or(name).trim();
        let name = name.rsplit('.').next().unwrap_or(name);
        let assembly = node
            .attribute("storage")
            .or_else(|| method.attribute("codeBase"))
            .and_then(|s| {
                let file = s.rsplit(['/', '\\']).next()?;
                Some(
                    file.rsplit_once('.')
                        .map_or(file, |(stem, _)| stem)
                        .to_ascii_lowercase(),
                )
            });
        let csproj = assembly
            .and_then(|a| projects.get(&a).cloned())
            .or_else(|| single.map(str::to_owned));
        definitions.insert(id, (format!("{class}.{name}"), csproj));
    }
    let mut results = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.has_tag_name("UnitTestResult"))
    {
        let Some((method, csproj)) = node.attribute("testId").and_then(|id| definitions.get(id))
        else {
            continue;
        };
        let name = match csproj {
            Some(csproj) => format!("{csproj}::{method}"),
            None => method.clone(),
        };
        let outcome = match node.attribute("outcome").unwrap_or_default() {
            "Passed" => TestOutcome::Passed,
            "Failed" => TestOutcome::Failed,
            "NotExecuted" | "Inconclusive" | "Skipped" | "Pending" | "NotRunnable" => {
                TestOutcome::Skipped
            }
            // Error, Timeout, Aborted and anything newer: the test did
            // not run to an outcome.
            _ => TestOutcome::Errored,
        };
        let text_of = |tag: &str| {
            node.descendants()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
        };
        let mut message = text_of("Message");
        if outcome == TestOutcome::Skipped && message.is_none() {
            message = text_of("Text");
        }
        let trace = text_of("StackTrace");
        let failing = matches!(outcome, TestOutcome::Failed | TestOutcome::Errored);
        let location = trace
            .as_deref()
            .filter(|_| failing)
            .and_then(stack_location);
        let mut result = TestResult::new(name, outcome);
        // `Shop.Tests.Adds(x: 2, y: 3)`, and MSTest's `Adds (2,3)`. A name
        // that the author chose says nothing about cases.
        let plain = method.rsplit('.').next().unwrap_or(method);
        result.case = (node.attribute("testName"))
            .and_then(|n| n.split_once('('))
            .filter(|(n, _)| n.trim_end().rsplit('.').next() == Some(plain))
            .map(|(_, c)| c.strip_suffix(')').unwrap_or(c).to_owned());
        result.message = message;
        result.location = location;
        result.details = trace.filter(|_| failing);
        result.duration = node.attribute("duration").and_then(parse_duration);
        results.push(result);
    }
    Ok(results)
}

/// MSBuild's diagnostics while the run builds, then the run's TRX files.
#[derive(Debug)]
pub(crate) struct TestsParser {
    results: Option<PathBuf>,
    projects: BTreeMap<String, String>,
    single: Option<String>,
    seen: BTreeSet<String>,
}

impl OutputParser for TestsParser {
    fn line(&mut self, _stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if let Some(diagnostic) = msbuild_diagnostic(line)
            && self.seen.insert(line.trim().to_owned())
        {
            out.push(ParsedItem::Diagnostic(diagnostic));
        }
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        let Some(dir) = self.results.take() else {
            return;
        };
        if let Ok(read) = std::fs::read_dir(&dir) {
            let mut files: Vec<PathBuf> = read
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "trx"))
                .take(MAX_TRX_FILES)
                .collect();
            files.sort();
            for file in files {
                match read_small(&file, MAX_TRX) {
                    Some(text) => {
                        match parse_trx_tests(&text, &self.projects, self.single.as_deref()) {
                            Ok(results) => out.extend(results.into_iter().map(ParsedItem::Test)),
                            Err(err) => {
                                out.push(ParsedItem::Malformed(format!("test results: {err}")))
                            }
                        }
                    }
                    None => out.push(ParsedItem::Malformed(
                        "a test results file was too large to read".into(),
                    )),
                }
            }
        }
        remove_results(&dir);
    }
}

/// Only the folder this parser named, under the temporary folder.
fn remove_results(dir: &Path) {
    if dir.starts_with(std::env::temp_dir())
        && dir
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("sorite-trx-"))
    {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XUNIT: &str = r#"using Xunit;

namespace Shop.Tests;

// [Fact] in a comment is not a test
public class PricingTests
{
    [Fact]
    public void AddsVat() => Assert.Equal(12m, 12m);

    [Theory]
    [InlineData(1, 2)]
    [InlineData(3, 4)]
    public async Task Sums(int a, int b) { var s = "[Fact] void Nope()"; }

    public void Helper(int[] values) { var x = values[0]; }

    public class Nested
    {
        [Fact(DisplayName = "custom name")]
        public void Inner() { }
    }
}
"#;

    #[test]
    fn discovers_xunit_nunit_and_mstest_methods() {
        let items = discover("tests/T/PricingTests.cs", "tests/T/T.csproj", XUNIT);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "tests/T/T.csproj",
                "tests/T/T.csproj::Shop.Tests.PricingTests",
                "tests/T/T.csproj::Shop.Tests.PricingTests.AddsVat",
                "tests/T/T.csproj::Shop.Tests.PricingTests.Sums",
                "tests/T/T.csproj::Shop.Tests.PricingTests+Nested",
                "tests/T/T.csproj::Shop.Tests.PricingTests+Nested.Inner",
            ]
        );
        let adds = &items[2];
        assert_eq!((adds.line, adds.kind), (Some(9), TestKind::Test));
        assert_eq!(items[1].line, Some(6));
        assert_eq!(items[4].label, "Nested");

        let nunit = "namespace A.B {\n  [TestFixture]\n  public class C {\n    [Test]\n    public void One() {}\n    [TestCase(1)]\n    [TestCase(2)]\n    public void Two(int x) {}\n  }\n}\n";
        let ids: Vec<String> = discover("C.cs", "P.csproj", nunit)
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(
            ids,
            [
                "P.csproj",
                "P.csproj::A.B.C",
                "P.csproj::A.B.C.One",
                "P.csproj::A.B.C.Two"
            ]
        );

        let mstest = "using X;\nnamespace M;\n[TestClass]\npublic sealed class Calc\n{\n    [TestMethod, Timeout(100)]\n    public void Adds() { }\n    [DataTestMethod]\n    [DataRow(1)]\n    public void Rows(int x) { }\n}\n";
        let ids: Vec<String> = discover("C.cs", "P.csproj", mstest)
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(
            ids,
            [
                "P.csproj",
                "P.csproj::M.Calc",
                "P.csproj::M.Calc.Adds",
                "P.csproj::M.Calc.Rows"
            ]
        );
        assert!(discover("C.cs", "P.csproj", "class C { void M() {} }").is_empty());
    }

    #[test]
    fn filters_are_escaped_and_fit_the_command_line() {
        assert_eq!(
            vstest_filter(&[
                ("A.B.M".into(), TestKind::Test),
                ("A.C".into(), TestKind::Suite)
            ]),
            "FullyQualifiedName=A.B.M|FullyQualifiedName~A.C."
        );
        assert_eq!(escape("a(b)|c"), "a\\(b\\)\\|c");
        let many: Vec<(String, TestKind)> = (0..2000)
            .map(|n| (format!("Ns.Class{}.Method{n}", n % 3), TestKind::Test))
            .collect();
        let fitted = fit(many).unwrap();
        assert_eq!(fitted.len(), 3);
        assert!(fitted.iter().all(|(_, k)| *k == TestKind::Suite));
        assert_eq!(
            mtp_filter(
                true,
                &[
                    ("A.B.M".into(), TestKind::Test),
                    ("A.C".into(), TestKind::Suite)
                ]
            ),
            ["--filter-method", "A.B.M", "--filter-class", "A.C"]
        );
        // Ids that are not ours are refused before anything runs.
        assert!(split_id("../x.csproj::A").is_none());
        assert!(split_id("x.csproj::A B").is_none());
        assert!(split_id("x.csproj::A|B").is_none());
        assert!(split_id("--x.csproj").is_none());
        assert_eq!(split_id("t/x.csproj"), Some(("t/x.csproj", "")));
    }

    #[test]
    fn trx_results_are_named_by_definition_and_project() {
        let trx = r#"<?xml version="1.0" encoding="utf-8"?>
<TestRun xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">
  <Results>
    <UnitTestResult testId="a" testName="custom name (fast)" outcome="Passed" duration="00:00:01.5000000" />
    <UnitTestResult testId="b" testName="Shop.Tests.PricingTests.Sums(a: 1, b: 2)" outcome="Failed" duration="00:00:00.0100000">
      <Output><ErrorInfo><Message>Assert.Equal() Failure</Message><StackTrace>   at Shop.Tests.PricingTests.Sums() in /nowhere/PricingTests.cs:line 14</StackTrace></ErrorInfo></Output>
    </UnitTestResult>
    <UnitTestResult testId="c" testName="Later" outcome="NotExecuted" />
    <UnitTestResult testId="d" testName="Hangs" outcome="Timeout" />
  </Results>
  <TestDefinitions>
    <UnitTest id="a" storage="/w/tests/T/bin/Debug/net10.0/t.dll"><TestMethod className="Shop.Tests.PricingTests+Nested" name="Inner" /></UnitTest>
    <UnitTest id="b" storage="/w/tests/T/bin/Debug/net10.0/T.dll"><TestMethod className="Shop.Tests.PricingTests" name="Sums" /></UnitTest>
    <UnitTest id="c" storage="/w/other/Other.dll"><TestMethod className="O.C" name="Later" /></UnitTest>
    <UnitTest id="d" storage="C:\w\T\bin\T.dll"><TestMethod className="Shop.Tests.PricingTests" name="Hangs" /></UnitTest>
  </TestDefinitions>
</TestRun>"#;
        let projects = BTreeMap::from([("t".to_owned(), "tests/T/T.csproj".to_owned())]);
        let results = parse_trx_tests(trx, &projects, None).unwrap();
        let names: Vec<(&str, TestOutcome)> = results
            .iter()
            .map(|r| (r.name.as_str(), r.outcome))
            .collect();
        assert_eq!(
            names,
            [
                (
                    "tests/T/T.csproj::Shop.Tests.PricingTests+Nested.Inner",
                    TestOutcome::Passed
                ),
                (
                    "tests/T/T.csproj::Shop.Tests.PricingTests.Sums",
                    TestOutcome::Failed
                ),
                ("O.C.Later", TestOutcome::Skipped),
                (
                    "tests/T/T.csproj::Shop.Tests.PricingTests.Hangs",
                    TestOutcome::Errored
                ),
            ]
        );
        let cases: Vec<Option<&str>> = results.iter().map(|r| r.case.as_deref()).collect();
        assert_eq!(cases, [None, Some("a: 1, b: 2"), None, None]);
        assert_eq!(results[0].duration, Some(Duration::from_millis(1500)));
        assert_eq!(
            results[1].message.as_deref(),
            Some("Assert.Equal() Failure")
        );
        assert!(results[1].details.as_deref().unwrap().contains("line 14"));
        // The stack frame's file does not exist here: no location.
        assert_eq!(results[1].location, None);
        // One project run: results of unknown assemblies are its own.
        let results = parse_trx_tests(trx, &BTreeMap::new(), Some("x.csproj")).unwrap();
        assert_eq!(results[2].name, "x.csproj::O.C.Later");
    }
}
