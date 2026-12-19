use super::*;
use ide_language_api::prelude::{CancelToken, LanguageProvider, SnapshotLimits, WorkspaceSnapshot};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A pnpm workspace: `@demo/app` depends on `@demo/lib` and references
/// its tsconfig; lib exports two subpaths; app's tsconfig extends a base.
fn fixture(root: &Path) {
    write(
        root,
        "package.json",
        r#"{"name": "demo", "private": true, "packageManager": "pnpm@10.28.0"}"#,
    );
    write(root, "pnpm-workspace.yaml", "packages:\n  - 'packages/*'\n");
    write(
        root,
        "tsconfig.base.json",
        r#"{"compilerOptions": {"strict": true, "baseUrl": ".", "paths": {"@lib/*": ["packages/lib/src/*"]}}}"#,
    );
    write(
        root,
        "packages/lib/package.json",
        r#"{"name": "@demo/lib", "exports": {".": "./dist/index.js", "./utils": "./dist/utils.js"}}"#,
    );
    write(
        root,
        "packages/lib/tsconfig.json",
        r#"{"compilerOptions": {"composite": true, "rootDir": "src", "outDir": "dist"}}"#,
    );
    write(root, "packages/lib/src/index.ts", "export const x = 1;\n");
    write(
        root,
        "packages/app/package.json",
        r#"{"name": "@demo/app", "dependencies": {"@demo/lib": "workspace:*", "left-pad": "^1.3.0"}}"#,
    );
    write(
        root,
        "packages/app/tsconfig.json",
        r#"{"extends": "../../tsconfig.base.json", "compilerOptions": {"outDir": "out"}, "references": [{"path": "../lib"}]}"#,
    );
    write(
        root,
        "packages/app/src/main.ts",
        "import { x } from '@demo/lib';\n",
    );
    write(root, "packages/app/test/main.test.ts", "\n");
}

fn discover(root: &Path) -> Vec<ProjectDescriptor> {
    let snapshot =
        WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap();
    crate::providers::JsProjects::new()
        .discover_projects(&snapshot, &CancelToken::new())
        .unwrap()
}

#[test]
fn a_workspace_gives_members_edges_exports_and_output_folders() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let found = discover(dir.path());
    assert_eq!(found.len(), 1, "{found:?}");
    let p = &found[0];
    let root = &p.root;
    let f = &p.model;
    let group = f.group.as_ref().unwrap();
    assert_eq!(group.kind, GroupKind::PackageWorkspace);
    assert_eq!(group.file, root.join("pnpm-workspace.yaml"));
    assert_eq!(f.meta("js.package-manager"), Some("pnpm@10.28.0"));
    let lib_dir = root.join("packages/lib");
    assert!(
        f.source_sets
            .iter()
            .any(|s| s.path == lib_dir.join("src") && s.kind == SourceSetKind::Main)
    );
    assert!(
        f.source_sets
            .iter()
            .any(|s| s.path == root.join("packages/app/test") && s.kind == SourceSetKind::Test)
    );
    assert!(f.exclusions.contains(&lib_dir.join("dist")));
    assert!(f.exclusions.contains(&root.join("packages/app/out")));
    let app = f.variants.iter().find(|v| v.name == "@demo/app").unwrap();
    assert_eq!(
        app.references,
        std::slice::from_ref(&lib_dir),
        "workspace dependency and tsconfig reference, once"
    );
    assert_eq!(app.packages, ["left-pad@^1.3.0"]);
    let lib = f.variants.iter().find(|v| v.name == "@demo/lib").unwrap();
    assert_eq!(lib.defines, ["export:.", "export:./utils"]);
    // The base config is named, not guessed.
    assert_eq!(f.origin, FactOrigin::Partial);
    assert!(
        f.unresolved
            .iter()
            .any(|u| u.contains("extends ../../tsconfig.base.json"))
    );
}

#[test]
fn show_config_gives_effective_options_and_path_mappings() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let p = discover(dir.path()).remove(0);
    assert!(consent(&p).unwrap().contains("Nothing is compiled"));
    let mut done = Vec::new();
    let mut labels = Vec::new();
    while let Some(step) = next_step(&p, &done) {
        assert!(step.invocation.args.contains(&"--showConfig".to_owned()));
        labels.push(step.label.clone());
        let stdout = if step.label.contains("app") {
            serde_json::json!({
                "compilerOptions": {"strict": true, "baseUrl": "../..", "paths": {"@lib/*": ["packages/lib/src/*"]}, "outDir": "./out"},
                "references": [{"path": "../lib"}],
                "files": ["./src/main.ts", "./test/main.test.ts"]
            })
        } else {
            serde_json::json!({"compilerOptions": {"composite": true, "rootDir": "./src", "outDir": "./dist"}, "files": ["./src/index.ts"]})
        };
        done.push(EvaluationOutput {
            label: step.label,
            success: true,
            status: "exit status 0".into(),
            stdout: stdout.to_string(),
            stderr_tail: Vec::new(),
        });
    }
    assert_eq!(labels.len(), 2, "{labels:?}");
    let model = read_evaluation(&p, &done).unwrap();
    let f = &model.facts;
    assert!(f.origin.is_evaluated());
    assert!(f.unresolved.is_empty(), "{:?}", f.unresolved);
    let app = f.variants.iter().find(|v| v.name == "@demo/app").unwrap();
    assert!(
        app.defines
            .contains(&"path:@lib/*=packages/lib/src/*".to_owned()),
        "{:?}",
        app.defines
    );
    assert_eq!(f.meta("ts.files.@demo/app"), Some("2"));
    assert!(
        model
            .inputs
            .contains(&p.root.join("packages/app/tsconfig.json"))
    );
}
