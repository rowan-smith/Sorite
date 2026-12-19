use super::*;
use ide_language_api::prelude::SnapshotLimits;

pub(crate) fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

pub(crate) fn discover(root: &Path) -> Vec<ProjectDescriptor> {
    let snapshot =
        WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap();
    JsProjects::new()
        .discover_projects(&snapshot, &CancelToken::new())
        .unwrap()
}

pub(crate) fn shape(project: &ProjectDescriptor) -> Vec<(TargetKind, String, String)> {
    project
        .targets
        .iter()
        .map(|t| {
            (
                t.kind,
                t.name.clone(),
                t.package.clone().unwrap_or_default(),
            )
        })
        .collect()
}

pub(crate) fn target<'a>(project: &'a ProjectDescriptor, name: &str) -> &'a ProjectTarget {
    project
        .targets
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no target {name}: {:#?}", project.targets))
}

/// A pnpm workspace: a TypeScript library, a React web app tested with
/// Vitest that references the library, a JavaScript API tested with Jest.
pub(crate) fn shop(root: &Path) {
    write(
        root,
        "package.json",
        r#"{"name":"shop","private":true,"packageManager":"pnpm@10.0.0",
            "scripts":{"build":"tsc -b","lint":"eslint ."},
            "devDependencies":{"typescript":"5.9.3"}}"#,
    );
    write(
        root,
        "pnpm-workspace.yaml",
        "packages:\n  - \"packages/*\"\n  - \"apps/*\"\n",
    );
    write(
        root,
        "tsconfig.json",
        r#"{ "files": [], // solution
             "references": [{ "path": "packages/core" }, { "path": "apps/web" },] }"#,
    );
    write(
        root,
        "packages/core/package.json",
        r#"{"name":"@shop/core","main":"dist/index.js"}"#,
    );
    write(
        root,
        "packages/core/tsconfig.json",
        r#"{"compilerOptions":{"composite":true,"outDir":"dist","sourceMap":true}}"#,
    );
    write(
        root,
        "packages/core/src/index.ts",
        "export const one = 1;\n",
    );
    write(
        root,
        "apps/web/package.json",
        r#"{"name":"@shop/web","scripts":{"dev":"vite","test":"vitest run"},
            "dependencies":{"@shop/core":"workspace:*","react":"^19.0.0"},
            "devDependencies":{"vitest":"3.2.4","typescript":"5.9.3","vite":"7.0.0"}}"#,
    );
    write(
        root,
        "apps/web/tsconfig.json",
        r#"{"extends":"@tsconfig/strictest/tsconfig.json","compilerOptions":{"jsx":"react-jsx"},
            "references":[{"path":"../../packages/core/tsconfig.json"}]}"#,
    );
    write(
        root,
        "apps/web/src/App.tsx",
        "export const App = () => <p/>;\n",
    );
    write(
        root,
        "apps/api/package.json",
        r#"{"name":"@shop/api","main":"src/main.js","scripts":{"start":"node src/main.js","test":"jest"},
            "devDependencies":{"jest":"30.2.0"}}"#,
    );
    write(root, "apps/api/src/main.js", "console.log(1);\n");
    write(root, "pnpm-lock.yaml", "lockfileVersion: '9.0'\n");
}

#[test]
fn a_pnpm_workspace_is_one_project_with_its_packages_and_references() {
    let dir = tempfile::tempdir().unwrap();
    shop(dir.path());
    // Installed TypeScript is found from the workspace's node_modules.
    write(
        dir.path(),
        "node_modules/typescript/package.json",
        r#"{"name":"typescript","version":"5.9.3"}"#,
    );
    // A stray package under node_modules is never a project.
    write(
        dir.path(),
        "node_modules/left-pad/package.json",
        r#"{"name":"left-pad"}"#,
    );
    let projects = discover(dir.path());
    assert_eq!(projects.len(), 1, "{projects:#?}");
    let shop = &projects[0];
    assert_eq!(shop.id, "sorite.javascript/project#.");
    assert_eq!(shop.language.as_str(), "typescript");
    assert_eq!(
        shape(shop),
        [
            (TargetKind::Package, "shop".into(), ".".into()),
            (TargetKind::Package, "@shop/api".into(), "apps/api".into()),
            (
                TargetKind::Binary,
                "@shop/api:start".into(),
                "apps/api".into()
            ),
            (
                TargetKind::Binary,
                "apps/api/src/main.js".into(),
                "apps/api".into()
            ),
            (
                TargetKind::Test,
                "@shop/api tests".into(),
                "apps/api".into()
            ),
            (TargetKind::Package, "@shop/web".into(), "apps/web".into()),
            (
                TargetKind::Binary,
                "@shop/web:dev".into(),
                "apps/web".into()
            ),
            (
                TargetKind::Test,
                "@shop/web tests".into(),
                "apps/web".into()
            ),
            (
                TargetKind::Package,
                "@shop/core".into(),
                "packages/core".into()
            ),
        ]
    );
    let root = target(shop, "shop");
    assert!(
        root.frameworks
            .contains(&"pnpm (packageManager `pnpm@10.0.0`)".to_owned())
    );
    assert!(
        root.frameworks
            .contains(&"typescript 5.9.3 (workspace)".to_owned())
    );
    assert!(root.frameworks.contains(&"workspace".to_owned()));
    assert_eq!(
        root.references,
        ["@shop/core", "@shop/web"],
        "solution references"
    );
    let web = target(shop, "@shop/web");
    assert_eq!(
        web.references,
        ["@shop/core"],
        "dependency and tsconfig reference, once"
    );
    for f in ["react", "vite", "vitest", "typescript 5.9.3 (workspace)"] {
        assert!(
            web.frameworks.contains(&f.to_owned()),
            "{f}: {:?}",
            web.frameworks
        );
    }
    assert!(
        web.unresolved
            .iter()
            .any(|u| u.contains("@tsconfig/strictest"))
    );
    assert_eq!(target(shop, "@shop/web:dev").frameworks, ["react", "vite"]);
    assert_eq!(target(shop, "@shop/api tests").frameworks, ["jest"]);
    assert_eq!(target(shop, "apps/api/src/main.js").frameworks, ["node"]);
}

#[test]
fn npm_and_yarn_workspaces_exclude_and_leave_others_alone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "web/package.json",
        r#"{"name":"web","workspaces":["pkgs/*","!pkgs/old"]}"#,
    );
    write(
        root,
        "web/pkgs/a/package.json",
        r#"{"name":"a","dependencies":{"b":"*"}}"#,
    );
    write(root, "web/pkgs/b/package.json", r#"{"name":"b"}"#);
    write(root, "web/pkgs/old/package.json", r#"{"name":"old"}"#);
    write(root, "web/yarn.lock", "");
    write(
        root,
        "tools/cli/package.json",
        r#"{"name":"cli","bin":{"cli":"index.js"}}"#,
    );
    let projects = discover(root);
    let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "sorite.javascript/project#tools/cli",
            "sorite.javascript/project#web",
            "sorite.javascript/project#web/pkgs/old",
        ],
        "an excluded member is a package of its own"
    );
    let web = &projects[1];
    assert_eq!(web.language.as_str(), "javascript");
    assert_eq!(target(web, "a").references, ["b"]);
    assert!(
        target(web, "web")
            .frameworks
            .contains(&"yarn (yarn.lock)".to_owned())
    );
    assert!(
        target(web, "web")
            .frameworks
            .contains(&"workspace".to_owned())
    );
}

#[test]
fn loose_sources_and_broken_manifests_are_reported_not_guessed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "scripts/build.mjs", "console.log(1)\n");
    write(root, "scripts/check.ts", "const a: number = 1;\n");
    write(root, "scripts/types.d.ts", "declare const x: number;\n");
    write(root, "broken/package.json", "{ not json");
    write(
        root,
        "broken/tsconfig.json",
        "{ \"references\": [{ \"path\": \"../../outside\" }] }",
    );
    let projects = discover(root);
    assert_eq!(projects.len(), 2, "{projects:#?}");
    let broken = &projects[0];
    let package = target(broken, "broken");
    assert!(
        package
            .unresolved
            .iter()
            .any(|u| u.starts_with("package.json:"))
    );
    assert!(
        package
            .unresolved
            .iter()
            .any(|u| u.contains("outside this project"))
    );
    let scripts = &projects[1];
    assert_eq!(scripts.language.as_str(), "typescript");
    assert_eq!(
        shape(scripts),
        [
            (TargetKind::Package, "scripts".into(), ".".into()),
            (TargetKind::Binary, "build.mjs".into(), ".".into()),
            (TargetKind::Binary, "check.ts".into(), ".".into()),
        ],
        "declaration files are not programs"
    );
    assert!(target(scripts, "scripts").unresolved[0].contains("no package.json"));
}

#[test]
fn declared_but_missing_typescript_is_explained() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "package.json",
        r#"{"name":"x","devDependencies":{"typescript":"^5"}}"#,
    );
    let project = &discover(dir.path())[0];
    assert!(
        target(project, "x")
            .unresolved
            .iter()
            .any(|u| u.contains("not installed"))
    );
}

#[test]
fn node_is_selected_validated_and_reported_missing() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("node-v22/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join(node_name()), "").unwrap();
    std::fs::write(dir.path().join("npm"), "").unwrap();
    let toolchain = NodeToolchain::new();
    let project = ProjectDescriptor {
        id: "p".into(),
        provider: toolchain.id.clone(),
        root: dir.path().into(),
        language: LanguageId::new("javascript"),
        targets: Vec::new(),
        model: Default::default(),
        toolchain: None,
    };
    assert_eq!(
        toolchain
            .validate_toolchain(&project, &dir.path().join("node-v22"))
            .unwrap(),
        bin.join(node_name()),
        "a Node folder is accepted for its node"
    );
    assert!(
        toolchain
            .validate_toolchain(&project, Path::new("npm"))
            .is_err()
    );
    let mut tools = ResolvedTools::new();
    let request = ToolchainRequest {
        project: Some(project.clone()),
        tools: tools.clone(),
    };
    assert!(matches!(
        toolchain
            .discover_toolchain(&request, &CancelToken::new())
            .unwrap(),
        ToolchainStatus::Missing { .. }
    ));
    tools.push("node", bin.join(node_name()), "22.11.0, nvm");
    let request = ToolchainRequest {
        project: Some(project.clone()),
        tools: tools.clone(),
    };
    let ToolchainStatus::Found { version, .. } = toolchain
        .discover_toolchain(&request, &CancelToken::new())
        .unwrap()
    else {
        panic!("node is found")
    };
    assert_eq!(version.as_deref(), Some("22.11.0, nvm"));
    let candidates = toolchain.toolchain_candidates(&project, &tools);
    assert_eq!(candidates[0].label, "Node.js (22.11.0, nvm)");
    let gone = ProjectDescriptor {
        model: Default::default(),
        toolchain: Some(dir.path().join("gone/node")),
        ..project
    };
    let request = ToolchainRequest {
        project: Some(gone),
        tools,
    };
    assert!(matches!(
        toolchain
            .discover_toolchain(&request, &CancelToken::new())
            .unwrap(),
        ToolchainStatus::Missing { .. }
    ));
}
