use super::*;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn descriptor(root: &Path, model: ProjectFacts) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.python/project#app".into(),
        provider: crate::providers::id("sorite.python/project"),
        root: root.to_path_buf(),
        language: ide_language_api::prelude::LanguageId::new("python"),
        model,
        toolchain: None,
        targets: Vec::new(),
    }
}

#[test]
fn a_uv_workspace_member_has_its_layout_edges_and_group() {
    let dir = tempfile::tempdir().unwrap();
    let top = dir.path();
    write(
        top,
        "pyproject.toml",
        "[project]\nname = \"suite\"\n[tool.uv.workspace]\nmembers = [\"packages/*\"]\n",
    );
    write(
        top,
        "packages/app/pyproject.toml",
        "[project]\nname = \"app\"\nrequires-python = \">=3.11\"\ndependencies = [\"core\"]\n\
         [tool.uv.sources]\ncore = { workspace = true }\nextra = { path = \"../../vendor/extra\" }\n",
    );
    write(
        top,
        "packages/core/pyproject.toml",
        "[project]\nname = \"Core\"\n",
    );
    let root = top.join("packages/app");
    let files = [
        "pyproject.toml",
        "src/app/__init__.py",
        "src/app/main.py",
        "src/acme/plugins/x.py",
        "tests/test_main.py",
        "src/app.egg-info/PKG-INFO",
    ];
    let facts = static_facts(&root, top, &files);
    assert_eq!(facts.origin, FactOrigin::Static);
    let group = facts.group.as_ref().unwrap();
    assert_eq!(group.kind, GroupKind::PackageWorkspace);
    assert_eq!(group.name, "suite");
    assert_eq!(group.file, top.join("pyproject.toml"));
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.kind == SourceSetKind::Main && s.path == root.join("src"))
    );
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.kind == SourceSetKind::Test && s.path == root.join("tests"))
    );
    assert!(
        facts
            .metadata
            .contains(&("python.namespace".into(), "acme".into()))
    );
    assert!(
        !facts
            .metadata
            .contains(&("python.namespace".into(), "app".into()))
    );
    assert!(
        facts
            .metadata
            .contains(&("python.requires".into(), ">=3.11".into()))
    );
    assert!(facts.exclusions.contains(&root.join(".venv")));
    assert!(facts.exclusions.contains(&root.join("src/app.egg-info")));
    let refs: Vec<&Path> = facts.references.iter().map(|r| r.path.as_path()).collect();
    assert!(
        refs.contains(&top.join("packages/core").as_path()),
        "{refs:?}"
    );
    assert!(
        refs.contains(&top.join("vendor/extra").as_path()),
        "{refs:?}"
    );
}

#[test]
fn setup_py_and_dynamic_metadata_are_partial() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "setup.py", "from setuptools import setup\nsetup()\n");
    let facts = static_facts(root, root, &["setup.py", "pkg/__init__.py"]);
    assert_eq!(facts.origin, FactOrigin::Partial);
    assert!(facts.unresolved.iter().any(|u| u.contains("setup.py")));
    assert!(facts.source_sets.iter().any(|s| s.path == root));

    write(
        root,
        "pyproject.toml",
        "[project]\nname = \"d\"\ndynamic = [\"version\"]\n",
    );
    let facts = static_facts(root, root, &["pyproject.toml"]);
    assert_eq!(facts.origin, FactOrigin::Partial);
}

#[test]
fn the_interpreter_report_adds_editable_roots_and_the_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "pyproject.toml", "[project]\nname = \"app\"\n");
    let facts = static_facts(root, root, &["pyproject.toml", "app/__init__.py"]);
    let project = descriptor(root, facts);
    let step = next_step(&project, &[]).unwrap();
    assert!(step.invocation.args.contains(&"-E".to_owned()));
    assert_eq!(step.invocation.cwd, root);
    let venv = root.join(".venv");
    let report = serde_json::json!({
        "version": "3.12.4",
        "prefix": venv,
        "base_prefix": "/usr",
        "executable": venv.join("bin/python"),
        "path": [
            root,
            "/usr/lib/python312.zip",
            venv.join("lib/python3.12/site-packages"),
            root.join("plugins/src"),
        ],
    });
    let output = EvaluationOutput {
        label: step.label.clone(),
        success: true,
        status: "exit status: 0".into(),
        stdout: format!("noise from a .pth file\n{report}\n"),
        stderr_tail: Vec::new(),
    };
    assert!(next_step(&project, std::slice::from_ref(&output)).is_none());
    let model = read_evaluation(&project, &[output]).unwrap();
    let facts = model.facts;
    assert!(matches!(facts.origin, FactOrigin::Evaluated(_)));
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == root.join("plugins/src"))
    );
    assert!(!facts.source_sets.iter().any(|s| s.path.starts_with(&venv)));
    assert!(
        facts
            .metadata
            .contains(&("python.version".into(), "3.12.4".into()))
    );
    assert!(model.inputs.contains(&root.join("pyproject.toml")));
    assert!(model.inputs.contains(&venv.join("pyvenv.cfg")));

    let failed = EvaluationOutput {
        label: "python".into(),
        success: false,
        status: "exit status: 1".into(),
        stdout: String::new(),
        stderr_tail: vec!["ModuleNotFoundError: no".into()],
    };
    let err = read_evaluation(&project, &[failed]).unwrap_err();
    assert!(err.contains("ModuleNotFoundError"), "{err}");
}
