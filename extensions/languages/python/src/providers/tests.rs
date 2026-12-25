use super::*;
use ide_language_api::prelude::{ResolvedTools, SnapshotLimits};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn snapshot(root: &Path) -> WorkspaceSnapshot {
    WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap()
}

fn discover(root: &Path) -> Vec<ProjectDescriptor> {
    PythonProjects::new()
        .discover_projects(&snapshot(root), &CancelToken::new())
        .unwrap()
}

/// A src-layout project with a runnable package, a library package and
/// tests, plus a flat-layout tool with only `setup.py`.
fn shop(root: &Path) {
    write(
        root,
        "pyproject.toml",
        "[project]\nname = \"shop\"\nrequires-python = \">=3.10\"\ndynamic = [\"version\"]\n",
    );
    write(root, "src/shop/__init__.py", "");
    write(root, "src/shop/__main__.py", "print('hi')\n");
    write(root, "src/pricing/__init__.py", "");
    write(root, "tests/test_pricing.py", "");
    write(root, "tests/helpers.py", "");
    write(
        root,
        "tools/gen/setup.py",
        "raise SystemExit('never run')\n",
    );
    write(root, "tools/gen/gen/__init__.py", "");
}

#[test]
fn projects_packages_and_tests_are_found_statically() {
    let dir = tempfile::tempdir().unwrap();
    shop(dir.path());
    let projects = discover(dir.path());
    let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["sorite.python/project#.", "sorite.python/project#tools/gen"]
    );
    let shape: Vec<(TargetKind, &str, &str)> = projects[0]
        .targets
        .iter()
        .map(|t| (t.kind, t.name.as_str(), t.package.as_deref().unwrap_or("")))
        .collect();
    assert_eq!(
        shape,
        [
            (TargetKind::Package, "shop", "."),
            (TargetKind::Library, "pricing", "src/pricing"),
            (TargetKind::Binary, "shop", "src/shop"),
            (TargetKind::Test, "tests", "tests"),
        ]
    );
    assert_eq!(projects[0].targets[0].frameworks, ["python>=3.10"]);
    assert_eq!(
        projects[0].targets[0].unresolved,
        ["some project metadata is computed by the build backend"]
    );
    let gen_targets = &projects[1].targets;
    assert_eq!(gen_targets[0].kind, TargetKind::Package);
    assert!(gen_targets[0].unresolved[0].contains("setup.py is never run"));
    assert!(
        gen_targets
            .iter()
            .any(|t| t.name == "gen" && t.kind == TargetKind::Library)
    );
}

/// A virtual environment laid out as `python -m venv` makes one, without
/// running Python. `base` is the `home` it names.
fn fake_venv(dir: &Path, base: &Path, version: &str) -> PathBuf {
    write(
        dir,
        "pyvenv.cfg",
        &format!(
            "home = {}\ninclude-system-site-packages = false\nversion = {version}\n",
            base.display()
        ),
    );
    let python = venv_python(dir);
    std::fs::create_dir_all(python.parent().unwrap()).unwrap();
    std::fs::write(&python, "").unwrap();
    let site = if cfg!(windows) {
        dir.join("Lib/site-packages")
    } else {
        dir.join(format!("lib/python{}/site-packages", &version[..4]))
    };
    std::fs::create_dir_all(site).unwrap();
    python
}

fn project(root: &Path, toolchain: Option<PathBuf>) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.python/project#.".into(),
        provider: id("sorite.python/project"),
        root: root.to_path_buf(),
        language: LanguageId::new("python"),
        model: Default::default(),
        toolchain,
        targets: vec![
            ProjectTarget {
                name: "shop".into(),
                kind: TargetKind::Binary,
                package: Some("src/shop".into()),
                ..Default::default()
            },
            ProjectTarget {
                name: "tests".into(),
                kind: TargetKind::Test,
                package: Some("tests".into()),
                ..Default::default()
            },
        ],
    }
}

#[test]
fn environments_are_read_from_their_files_and_broken_ones_reported() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    std::fs::create_dir_all(&base).unwrap();
    let root = dir.path().join("work");
    let good = fake_venv(&root.join(".venv"), &base, "3.13.1");
    // `home` no longer exists.
    fake_venv(&root.join("venv"), &dir.path().join("gone"), "3.12.4");
    let candidates =
        PythonToolchain::new().toolchain_candidates(&project(&root, None), &ResolvedTools::new());
    let labels: Vec<(&str, bool)> = candidates
        .iter()
        .map(|c| (c.label.as_str(), c.problem.is_some()))
        .collect();
    assert_eq!(
        labels,
        [
            (".venv (Python 3.13.1)", false),
            ("venv (Python 3.12.4)", true)
        ]
    );
    assert_eq!(candidates[0].path, good);

    // Resolved interpreters are also candidates.
    let bin = dir.path().join("bin");
    let exe = bin.join(format!(
        "{}{}",
        default_python(),
        std::env::consts::EXE_SUFFIX
    ));
    write(
        &bin,
        &format!("{}{}", default_python(), std::env::consts::EXE_SUFFIX),
        "",
    );
    let mut tools = ResolvedTools::new();
    tools.push("python", exe.clone(), "3.12.1, system location");
    let candidates = PythonToolchain::new().toolchain_candidates(&project(&root, None), &tools);
    let last = candidates.last().unwrap();
    assert_eq!(last.path, exe);
    assert!(
        last.label.ends_with("(3.12.1, system location)"),
        "{}",
        last.label
    );
    // Not selected: the project's own environment, whatever is on PATH.
    let unselected = |tools: ResolvedTools| {
        PythonToolchain::new()
            .discover_toolchain(
                &ToolchainRequest {
                    project: Some(project(&root, None)),
                    tools,
                },
                &CancelToken::new(),
            )
            .unwrap()
    };
    match unselected(tools.clone()) {
        ToolchainStatus::Found { version, path, .. } => {
            assert_eq!(path, good);
            assert_eq!(
                version.unwrap(),
                "3.13.1 (the project's .venv environment, not selected)"
            );
        }
        other => panic!("{other:?}"),
    }
    // Selected: its version from pyvenv.cfg.
    let status = PythonToolchain::new()
        .discover_toolchain(
            &ToolchainRequest {
                project: Some(project(&root, Some(good.clone()))),
                tools: ResolvedTools::new(),
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert!(matches!(
        status,
        ToolchainStatus::Found { version: Some(v), .. } if v == "3.13.1 (selected environment)"
    ));
    // Selected but deleted since.
    std::fs::remove_file(&good).unwrap();
    let status = PythonToolchain::new()
        .discover_toolchain(
            &ToolchainRequest {
                project: Some(project(&root, Some(good))),
                tools: ResolvedTools::new(),
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert!(
        matches!(status, ToolchainStatus::Missing { guidance, .. } if guidance.contains("no longer exists"))
    );
    // The project's only other environment is broken, so its python is the
    // resolved one, and the status says why.
    match unselected(tools) {
        ToolchainStatus::Found { version, path, .. } => {
            assert_eq!(path, exe);
            let version = version.unwrap();
            assert!(
                version.contains("not selected") && version.contains("cannot be used"),
                "{version}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn selection_is_validated_without_running_anything() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    std::fs::create_dir_all(&base).unwrap();
    let root = dir.path().join("work");
    let good = fake_venv(&root.join(".venv"), &base, "3.13.1");
    let broken = fake_venv(&root.join("venv"), &dir.path().join("gone"), "3.12.4");
    write(&root, "notes.txt", "");
    let toolchain = PythonToolchain::new();
    let p = project(&root, None);
    // A relative path is taken from the project root and kept unresolved.
    let relative = if cfg!(windows) {
        ".venv/Scripts/python.exe"
    } else {
        ".venv/bin/python"
    };
    assert_eq!(
        toolchain
            .validate_toolchain(&p, Path::new(relative))
            .unwrap(),
        good
    );
    assert!(
        toolchain
            .validate_toolchain(&p, &broken)
            .unwrap_err()
            .to_string()
            .contains("broken")
    );
    assert!(
        toolchain
            .validate_toolchain(&p, &root.join("notes.txt"))
            .is_err()
    );
    assert!(
        toolchain
            .validate_toolchain(&p, &root.join("missing/python"))
            .is_err()
    );
}

#[test]
fn pyright_gets_the_selected_interpreter() {
    let none = PyrightSemantic::new()
        .server_settings(&project(Path::new("/w"), None))
        .unwrap();
    assert!(none["python"].get("pythonPath").is_none());
    assert_eq!(none["python"]["analysis"]["autoSearchPaths"], true);
    let chosen = PyrightSemantic::new()
        .server_settings(&project(
            Path::new("/w"),
            Some(PathBuf::from("/w/.venv/bin/python")),
        ))
        .unwrap();
    assert_eq!(chosen["python"]["pythonPath"], "/w/.venv/bin/python");
}

#[test]
fn tasks_use_the_selected_interpreter_and_discovered_names_only() {
    let root = Path::new("/w");
    let provider = PythonTasks::new();
    let p = project(root, Some(PathBuf::from("/w/.venv/bin/python")));
    let tasks = provider.tasks(&p).unwrap();
    let ids: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["run:shop", "test:pytest", "test:unittest"]);
    let plan = |id: &str, p: &ProjectDescriptor| {
        let task = TaskDescriptor {
            id: id.into(),
            ..tasks[0].clone()
        };
        provider.resolve_task(p, &task).map(|plan| plan.invocation)
    };
    let run = plan("run:shop", &p).unwrap();
    assert_eq!(run.program, PathBuf::from("/w/.venv/bin/python"));
    assert_eq!(run.args, ["-m", "shop"]);
    assert_eq!(
        run.env.get("PYTHONPATH").map(String::as_str),
        Some(root.join("src").to_str().unwrap())
    );
    assert_eq!(
        run.env.get("PYTHONDONTWRITEBYTECODE").map(String::as_str),
        Some("1")
    );
    // A run configuration's module (P4-026), listed or not; dotted names
    // only.
    assert_eq!(
        plan("module:shop.cli", &p).unwrap().args,
        ["-m", "shop.cli"]
    );
    assert!(plan("module:-c", &p).is_err());
    assert!(plan("module:shop cli", &p).is_err());
    let pytest = plan("test:pytest", &p).unwrap();
    assert_eq!(pytest.args[..3], ["-m", "pytest", "tests"]);
    assert!(pytest.args[3].starts_with("--junitxml="));
    let unittest = plan("test:unittest", &p).unwrap();
    // A plain tests folder is its own top level ...
    assert_eq!(
        unittest.args,
        ["-m", "unittest", "discover", "-v", "-s", "tests"]
    );
    // ... a test package is imported from the project root.
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "tests/__init__.py", "");
    let package = project(dir.path(), None);
    assert_eq!(
        plan("test:unittest", &package).unwrap().args,
        ["-m", "unittest", "discover", "-v", "-s", "tests", "-t", "."]
    );
    // No selection: the interpreter from PATH, by name.
    assert_eq!(
        plan("run:shop", &project(root, None)).unwrap().program,
        PathBuf::from(default_python())
    );
    for bad in ["run:os", "run:shop;rm", "test:nose", "install"] {
        assert!(plan(bad, &p).is_err(), "{bad}");
    }
}

#[test]
fn tracebacks_and_unittest_output_become_results() {
    let mut parser = PythonParser {
        unittest: true,
        ..PythonParser::default()
    };
    let mut out = Vec::new();
    for line in [
        "test_adds (tests.test_pricing.PricingTests.test_adds) ... ok",
        "test_vat (tests.test_pricing.PricingTests.test_vat) ... FAIL",
        "test_later (tests.test_pricing.PricingTests.test_later) ... skipped 'not yet'",
        "",
        "======================================================================",
        "FAIL: test_vat (tests.test_pricing.PricingTests.test_vat)",
        "----------------------------------------------------------------------",
        "Traceback (most recent call last):",
        "  File \"/w/tests/test_pricing.py\", line 9, in test_vat",
        "    self.assertEqual(with_vat(10), 13)",
        "AssertionError: 12.0 != 13",
        "",
        "Ran 3 tests in 0.001s",
        "FAILED (failures=1, skipped=1)",
    ] {
        parser.line(OutputStream::Stderr, line, &mut out);
    }
    parser.finish(&mut out);
    let tests: Vec<&TestResult> = out
        .iter()
        .filter_map(|i| match i {
            ParsedItem::Test(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tests.len(), 3, "{out:?}");
    assert_eq!(tests[0].outcome, TestOutcome::Passed);
    assert_eq!(tests[1].name, "tests.test_pricing.PricingTests.test_vat");
    assert_eq!(
        tests[1].message.as_deref(),
        Some("AssertionError: 12.0 != 13")
    );
    assert_eq!(
        tests[1].location,
        Some((PathBuf::from("/w/tests/test_pricing.py"), 9))
    );
    assert_eq!(tests[2].outcome, TestOutcome::Skipped);

    // A program's uncaught exception: a problem at the innermost frame.
    let mut parser = PythonParser::default();
    let mut out = Vec::new();
    for line in [
        "Traceback (most recent call last):",
        "  File \"<frozen runpy>\", line 198, in _run_module_as_main",
        "  File \"/w/src/shop/__main__.py\", line 3, in <module>",
        "    main()",
        "ZeroDivisionError: division by zero",
    ] {
        parser.line(OutputStream::Stderr, line, &mut out);
    }
    match &out[..] {
        [ParsedItem::Diagnostic(d)] => {
            assert_eq!(d.path, PathBuf::from("/w/src/shop/__main__.py"));
            assert_eq!(d.line, 3);
            assert_eq!(d.message, "ZeroDivisionError: division by zero");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn pytest_junit_reports_are_read_and_removed() {
    let report = results_file();
    std::fs::write(
        &report,
        r#"<?xml version="1.0" encoding="utf-8"?><testsuites><testsuite name="pytest" tests="3">
<testcase classname="tests.test_pricing" name="test_adds" time="0.001" />
<testcase classname="tests.test_pricing" name="test_vat" time="0.001"><failure message="assert 12.0 == 13">def test_vat():
&gt;       assert with_vat(10) == 13
E       assert 12.0 == 13

tests/test_pricing.py:9: AssertionError</failure></testcase>
<testcase classname="tests.test_pricing" name="test_later" time="0"><skipped type="pytest.skip" message="not yet">tests/test_pricing.py:12: not yet</skipped></testcase>
</testsuite></testsuites>"#,
    )
    .unwrap();
    let mut parser = PythonParser {
        junit: Some(report.clone()),
        ..PythonParser::default()
    };
    let mut out = Vec::new();
    parser.line(
        OutputStream::Stdout,
        "1 failed, 1 passed, 1 skipped in 0.02s",
        &mut out,
    );
    parser.finish(&mut out);
    let tests: Vec<&TestResult> = out
        .iter()
        .filter_map(|i| match i {
            ParsedItem::Test(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tests.len(), 3);
    assert_eq!(tests[0].name, "tests.test_pricing.test_adds");
    assert_eq!(tests[1].outcome, TestOutcome::Failed);
    assert_eq!(tests[1].message.as_deref(), Some("assert 12.0 == 13"));
    assert_eq!(
        tests[1].location,
        Some((PathBuf::from("tests/test_pricing.py"), 9))
    );
    assert_eq!(tests[2].outcome, TestOutcome::Skipped);
    assert!(!report.exists());
    // DTDs are refused.
    assert!(
        parse_junit("<!DOCTYPE x [<!ENTITY a SYSTEM 'file:///etc/passwd'>]><x>&a;</x>").is_err()
    );
}

#[test]
fn a_missing_pytest_is_explained() {
    let mut parser = PythonParser::default();
    let mut out = Vec::new();
    parser.line(
        OutputStream::Stderr,
        "/w/.venv/bin/python: No module named pytest",
        &mut out,
    );
    parser.finish(&mut out);
    assert!(out.iter().any(|i| matches!(
        i,
        ParsedItem::Diagnostic(d) if d.message.contains("pytest is not installed") && d.message.contains("never installs")
    )));
}

#[test]
fn debug_plans_need_a_python_file_and_debugpy() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    std::fs::create_dir_all(&base).unwrap();
    let python = fake_venv(&dir.path().join(".venv"), &base, "3.13.1");
    write(dir.path(), "app.py", "print(1)\n");
    let config = |program: PathBuf| DebugConfig {
        env: Default::default(),
        cwd: None,
        adapter: None,
        name: "app".into(),
        project: None,
        request: DebugRequest::Launch {
            program,
            args: Vec::new(),
        },
        toolchain: Some(python.clone()),
        tools: ResolvedTools::new(),
    };
    let debug = PythonDebug::new();
    assert!(
        debug
            .debug_plan(&config(dir.path().join("missing.py")))
            .is_err()
    );
    let err = debug
        .debug_plan(&config(dir.path().join("app.py")))
        .unwrap_err()
        .to_string();
    assert!(err.contains("debugpy is not installed"), "{err}");
    let site = std::fs::read_dir(dir.path().join(if cfg!(windows) {
        ".venv/Lib"
    } else {
        ".venv/lib"
    }))
    .unwrap()
    .flatten()
    .next()
    .unwrap()
    .path();
    let site = if cfg!(windows) {
        site
    } else {
        site.join("site-packages")
    };
    std::fs::create_dir_all(site.join("debugpy")).unwrap();
    let plan = debug
        .debug_plan(&config(dir.path().join("app.py")))
        .unwrap();
    assert_eq!(plan.adapter.program, python);
    assert_eq!(plan.adapter.args, ["-m", "debugpy.adapter"]);
    assert!(plan.arguments.get("env").is_none(), "a plain script");

    // A module of a src-layout package gets `src` on its import path.
    write(dir.path(), "pyproject.toml", "[project]\nname = \"shop\"\n");
    write(dir.path(), "src/shop/__init__.py", "");
    write(dir.path(), "src/shop/__main__.py", "from shop import x\n");
    let plan = debug
        .debug_plan(&config(dir.path().join("src/shop/__main__.py")))
        .unwrap();
    let path = plan.arguments["env"]["PYTHONPATH"].as_str().unwrap();
    assert!(
        path.starts_with(dir.path().join("src").to_str().unwrap()),
        "{path}"
    );
    // Not for a file directly in `src`, or without a project file.
    write(dir.path(), "src/loose.py", "");
    let plan = debug
        .debug_plan(&config(dir.path().join("src/loose.py")))
        .unwrap();
    assert!(plan.arguments.get("env").is_none());

    // A module by name (P4-026): debugpy's `module`, from the project's
    // folder, with `src` on the path when the package lives there.
    let module = |name: &str, cwd: Option<PathBuf>| DebugConfig {
        cwd,
        request: DebugRequest::Module {
            module: name.into(),
            args: vec!["--fast".into()],
        },
        ..config(dir.path().join("app.py"))
    };
    let plan = debug
        .debug_plan(&module("shop", Some(dir.path().to_path_buf())))
        .unwrap();
    assert_eq!(plan.arguments["module"], "shop");
    assert!(plan.arguments.get("program").is_none());
    assert_eq!(plan.arguments["args"], serde_json::json!(["--fast"]));
    assert_eq!(plan.arguments["cwd"], serde_json::json!(dir.path()));
    assert!(plan.arguments["env"]["PYTHONPATH"].is_string());
    assert_eq!(plan.request, module("shop", None).request);
    // Only dotted names reach `-m`, and only from a given folder.
    for bad in ["-c", "shop;rm", "1shop", "shop..cli", "", "../shop"] {
        assert!(
            debug
                .debug_plan(&module(bad, Some(dir.path().to_path_buf())))
                .is_err(),
            "{bad:?}"
        );
    }
    assert!(debug.debug_plan(&module("shop", None)).is_err());

    // An endpoint (contract 3.26): debugpy's own adapter listens there,
    // so nothing is started and the host connects.
    let connect = DebugConfig {
        request: DebugRequest::Connect {
            host: "127.0.0.1".into(),
            port: 5678,
        },
        ..config(dir.path().join("app.py"))
    };
    let plan = debug.debug_plan(&connect).unwrap();
    assert_eq!(
        plan.transport,
        ide_language_api::provider::AdapterTransport::Endpoint
    );
    assert_eq!(plan.arguments["request"], "attach");
    assert!(plan.adapter.program.as_os_str().is_empty());
    // An endpoint takes no variables or folder.
    let with_cwd = DebugConfig {
        cwd: Some(dir.path().to_path_buf()),
        ..connect
    };
    assert!(debug.debug_plan(&with_cwd).is_err());
}

#[test]
fn package_metadata_and_lock_files_are_facts() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "uvapp/pyproject.toml",
        r#"[project]
name = "uvapp"
version = "1.2.0"
requires-python = ">=3.11"
dependencies = ["httpx>=0.27", "rich"]

[build-system]
requires = ["hatchling"]
build-backend = "hatchling.build"
"#,
    );
    write(dir.path(), "uvapp/uv.lock", "version = 1\n");
    write(
        dir.path(),
        "legacy/pyproject.toml",
        r#"[tool.poetry]
name = "legacy"
version = "0.9.0"

[tool.poetry.dependencies]
python = "^3.9"
requests = "^2.31"
"#,
    );
    write(dir.path(), "legacy/poetry.lock", "");
    let projects = discover(dir.path());
    let facts = |id: &str| {
        let project = projects
            .iter()
            .find(|p| p.id.ends_with(id))
            .unwrap_or_else(|| panic!("{projects:?}"));
        assert_eq!(project.targets[0].kind, TargetKind::Package);
        project.targets[0].frameworks.clone()
    };
    assert_eq!(
        facts("#uvapp"),
        [
            "python>=3.11",
            "version 1.2.0",
            "backend hatchling.build",
            "lock uv.lock",
            "depends httpx>=0.27",
            "depends rich"
        ]
    );
    assert_eq!(
        facts("#legacy"),
        ["version 0.9.0", "lock poetry.lock", "depends requests"]
    );
    assert_eq!(
        poetry_project(&dir.path().join("legacy")).as_deref(),
        Some("legacy")
    );
    assert_eq!(
        poetry_project(&dir.path().join("uvapp")),
        None,
        "not Poetry"
    );
}

/// Every use of a project's Python follows one rule: the chosen
/// interpreter, else the project's own environment, else PATH's.
#[test]
fn every_consumer_uses_the_same_interpreter() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    std::fs::create_dir_all(&base).unwrap();
    let root = dir.path().join("work");
    let own = fake_venv(&root.join("venv"), &base, "3.12.4");
    let other = fake_venv(&dir.path().join("elsewhere"), &base, "3.14.0");
    for (chosen, expected) in [(None, &own), (Some(other.clone()), &other)] {
        let p = project(&root, chosen);
        assert_eq!(&crate::dependencies::interpreter(&p), expected);
        let evaluated = crate::project_facts::next_step(&p, &[]).unwrap();
        assert_eq!(&evaluated.invocation.program, expected);
        assert!(
            crate::project_facts::consent(&p)
                .unwrap()
                .contains(&expected.display().to_string())
        );
        let settings = PyrightSemantic::new().server_settings(&p).unwrap();
        assert_eq!(
            settings["python"]["pythonPath"].as_str().map(Path::new),
            Some(expected.as_path())
        );
        let env = python_env(&p);
        let folder = expected.parent().and_then(Path::parent).unwrap();
        assert_eq!(env["VIRTUAL_ENV"], folder.display().to_string());
    }
}

/// A conda environment is used without running its activation scripts: its
/// folders and names are what activation sets.
#[test]
fn a_conda_environment_gets_its_folders_and_names() {
    use crate::environments::{activated_folders, activated_variables};
    let dir = tempfile::tempdir().unwrap();
    let env = dir.path().join("envs").join("lab");
    for folder in ["conda-meta", "bin", "Scripts", "Library/bin"] {
        std::fs::create_dir_all(env.join(folder)).unwrap();
    }
    // Windows keeps `python.exe` in the environment's own folder.
    let windows = env.join("python.exe");
    assert_eq!(
        activated_folders(&windows),
        [
            env.clone(),
            env.join("Library").join("bin"),
            env.join("Scripts"),
            env.join("bin")
        ]
    );
    let unix = env.join("bin").join("python");
    assert!(!activated_folders(&unix).contains(&env));
    assert!(activated_folders(&unix).contains(&env.join("bin")));
    for python in [windows, unix] {
        assert_eq!(
            activated_variables(&python),
            [
                ("CONDA_PREFIX".to_owned(), env.display().to_string()),
                ("CONDA_DEFAULT_ENV".to_owned(), "lab".to_owned())
            ]
        );
    }
    assert!(activated_folders(&dir.path().join("bin/python")).is_empty());
    assert!(activated_variables(&dir.path().join("bin/python")).is_empty());
}
