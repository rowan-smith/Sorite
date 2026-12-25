//! One table row per recognised file: the text, the constraint it
//! becomes and how it reads, plus malformed, oversized and conflicting
//! inputs.

use std::fs;

use super::*;
use ide_toolchains::requirements::Role;

/// (file name, ecosystem, text, tool, constraint description).
const VALID: &[(&str, &str, &str, &str, &str)] = &[
    (
        "rust-toolchain.toml",
        "rust",
        "[toolchain]\nchannel = \"1.83.0\"\n",
        "rustc",
        "exactly 1.83.0",
    ),
    (
        "rust-toolchain.toml",
        "rust",
        "[toolchain]\nchannel = \"nightly-2024-01-01\"\n",
        "rustc",
        "the nightly channel",
    ),
    ("rust-toolchain", "rust", "1.80\n", "rustc", "1.80.x"),
    (
        "global.json",
        "dotnet",
        r#"{"sdk":{"version":"8.0.400","rollForward":"latestFeature"}}"#,
        "dotnet-sdk",
        "8.0.400 or later by rollForward latestFeature",
    ),
    (
        "global.json",
        "dotnet",
        r#"{"sdk":{"version":"8.0.100","allowPrerelease":false}}"#,
        "dotnet-sdk",
        "8.0.100 or later by rollForward latestPatch, releases only",
    ),
    (
        "app.csproj",
        "dotnet",
        "<Project><PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup></Project>",
        "dotnet-runtime",
        "8.0.x",
    ),
    (
        ".python-version",
        "python",
        "3.12.1\n3.11\n",
        "python",
        "exactly 3.12.1",
    ),
    (
        ".python-version",
        "python",
        "pypy3.10\n",
        "python",
        "not decidable here (`pypy3.10` is a pyenv name, not a version)",
    ),
    (
        "pyproject.toml",
        "python",
        "[project]\nname='a'\nrequires-python = \">=3.9,<3.13\"\n",
        "python",
        "≥ 3.9 and < 3.13",
    ),
    (
        "pyproject.toml",
        "python",
        "[project]\nrequires-python = \"~=3.10\"\n",
        "python",
        "≥ 3.10 and 3.x",
    ),
    (
        ".venv/pyvenv.cfg",
        "python",
        "home = /usr/bin\nversion = 3.11.7\n",
        "python",
        "exactly 3.11.7",
    ),
    (
        "environment.yml",
        "python",
        "name: x\ndependencies:\n  - python=3.11\n  - numpy\n",
        "python",
        "3.11.x",
    ),
    (
        ".nvmrc",
        "javascript",
        "v20.11.0\n",
        "node",
        "exactly 20.11.0",
    ),
    (".nvmrc", "javascript", "20\n", "node", "20.x"),
    (
        ".nvmrc",
        "javascript",
        "lts/iron\n",
        "node",
        "not decidable here (`lts/iron` needs Node release data to know which line is LTS)",
    ),
    (".node-version", "javascript", "22.1\n", "node", "22.1.x"),
    (
        "package.json",
        "javascript",
        r#"{"engines":{"node":">=18 <21"}}"#,
        "node",
        "≥ 18.0.0 and < 21.0.0",
    ),
    (
        "package.json",
        "javascript",
        r#"{"engines":{"node":"^18.17.0 || >=20"}}"#,
        "node",
        "≥ 18.17.0 and < 19.0.0, or ≥ 20.0.0",
    ),
    (
        "package.json",
        "javascript",
        r#"{"packageManager":"pnpm@8.15.0+sha512.abc"}"#,
        "pnpm",
        "exactly 8.15.0",
    ),
    (
        ".java-version",
        "java",
        "temurin64-21.0.2\n",
        "java",
        "exactly 21.0.2",
    ),
    (
        ".sdkmanrc",
        "java",
        "# x\njava=17.0.9-tem\n",
        "java",
        "exactly 17.0.9",
    ),
    (
        "pom.xml",
        "java",
        "<project><properties><maven.compiler.release>17</maven.compiler.release></properties></project>",
        "java",
        "≥ 17",
    ),
    (
        "pom.xml",
        "java",
        "<project><build><plugins><plugin><configuration><toolchains><jdk><version>[11,18)</version></jdk></toolchains></configuration></plugin></plugins></build></project>",
        "java",
        "≥ 11 and < 18",
    ),
    (
        "build.gradle.kts",
        "java",
        "java { toolchain { languageVersion = JavaLanguageVersion.of(21) } }",
        "java",
        "21.x",
    ),
    (
        ".tool-versions",
        "javascript",
        "nodejs 20.11.0 18.19.0\npython 3.12.1\n",
        "node",
        "exactly 20.11.0",
    ),
    (
        "mise.toml",
        "python",
        "[tools]\npython = [\"3.12\", \"3.11\"]\nnode = \"20\"\n",
        "python",
        "3.12.x",
    ),
    (
        "CMakePresets.json",
        "cpp",
        r#"{"version":3,"configurePresets":[{"name":"d","cacheVariables":{"CMAKE_CXX_COMPILER":"/usr/bin/clang++-18"}}]}"#,
        "clang",
        "18.x",
    ),
];

fn read_one(name: &str, ecosystem: &str, text: &str) -> ProjectRequirements {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, text).unwrap();
    read_project(dir.path(), dir.path(), &[ecosystem])
}

#[test]
fn every_recognised_file_gives_its_constraint_and_explanation() {
    for (name, ecosystem, text, tool, described) in VALID {
        let got = read_one(name, ecosystem, text);
        assert!(got.problems.is_empty(), "{name}: {:?}", got.problems);
        let r = got
            .requirements
            .iter()
            .find(|r| r.tool == *tool)
            .unwrap_or_else(|| panic!("{name}: no {tool} in {got:#?}"));
        assert_eq!(r.constraint.describe(), *described, "{name}: {text}");
        assert_eq!(r.role, Role::Project);
        let source = r.source.file.as_ref().unwrap();
        assert!(source.ends_with(name), "{name}");
        assert!(
            r.source.line.is_some(),
            "{name}: line of {:?}",
            r.source.text
        );
    }
}

#[test]
fn malformed_and_refused_files_are_problems_not_guesses() {
    let bad: &[(&str, &str, &str, &str)] = &[
        (
            "global.json",
            "dotnet",
            "{ not json",
            "key must be a string",
        ),
        (
            "global.json",
            "dotnet",
            r#"{"sdk":{"version":"8","rollForward":"latestPatch"}}"#,
            "not an SDK version",
        ),
        (
            "global.json",
            "dotnet",
            r#"{"sdk":{"version":"8.0.100","rollForward":"sometimes"}}"#,
            "unknown rollForward",
        ),
        (
            "global.json",
            "dotnet",
            r#"{"sdk":{"paths":["./.dotnet"]}}"#,
            "not followed",
        ),
        (
            "rust-toolchain.toml",
            "rust",
            "[toolchain]\npath = \"/opt/rust\"\n",
            "not followed",
        ),
        (
            "rust-toolchain.toml",
            "rust",
            "[toolchain\n",
            "unclosed table",
        ),
        (
            "package.json",
            "javascript",
            r#"{"engines":{"node":"banana"}}"#,
            "not a version range",
        ),
        (
            "package.json",
            "javascript",
            r#"{"packageManager":"bun@1.0.0"}"#,
            "not known",
        ),
        (".nvmrc", "javascript", "\n# only a comment\n", "empty"),
        (
            "pyproject.toml",
            "python",
            "[project]\nrequires-python = \">=\"\n",
            "not a version specifier",
        ),
        ("pom.xml", "java", "<project>", "never closed"),
        (".sdkmanrc", "java", "java=banana\n", "not a version"),
    ];
    for (name, ecosystem, text, reason) in bad {
        let got = read_one(name, ecosystem, text);
        assert_eq!(got.problems.len(), 1, "{name}: {got:#?}");
        assert!(
            got.problems[0]
                .1
                .to_lowercase()
                .contains(&reason.to_lowercase()),
            "{name}: {:?}",
            got.problems[0].1
        );
    }
    // Oversized files are not read.
    let huge = format!(
        "{{\"sdk\":{{\"version\":\"8.0.100\"}},\"pad\":\"{}\"}}",
        "x".repeat(MAX_FILE_BYTES as usize)
    );
    let got = read_one("global.json", "dotnet", &huge);
    assert!(got.problems[0].1.contains("not read"));
    // Deep nesting is refused by the parser's own limit.
    let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    let got = read_one("package.json", "javascript", &deep);
    assert_eq!(got.problems.len(), 1);
}

#[test]
fn conditional_target_frameworks_are_unresolved_and_the_sdk_covers_the_highest() {
    let text = r#"<Project>
  <PropertyGroup><TargetFrameworks>net6.0;net8.0;net48</TargetFrameworks></PropertyGroup>
  <PropertyGroup Condition="'$(X)' == 'y'"><TargetFramework>net9.0</TargetFramework></PropertyGroup>
</Project>"#;
    let got = read_one("lib.csproj", "dotnet", text);
    let described: Vec<(String, String)> = got
        .requirements
        .iter()
        .map(|r| (r.tool.clone(), r.constraint.describe()))
        .collect();
    assert_eq!(
        described,
        [
            ("dotnet-runtime".into(), "6.0.x".into()),
            ("dotnet-runtime".into(), "8.0.x".into()),
            (
                "dotnet-runtime".into(),
                "not decidable here (the target framework is conditional or computed)".into()
            ),
            ("dotnet-sdk".into(), "≥ 8.0.100".into()),
        ]
    );
}

#[test]
fn version_files_are_found_upwards_within_the_workspace_folder_only() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    let app = ws.join("apps/web");
    fs::create_dir_all(&app).unwrap();
    // Above the workspace folder: never read.
    fs::write(dir.path().join(".nvmrc"), "16\n").unwrap();
    let got = read_project(&app, &ws, &["javascript"]);
    assert!(got.requirements.is_empty(), "{got:#?}");
    // Monorepo: the root says 20, a nested project says 22.
    fs::write(ws.join(".nvmrc"), "20\n").unwrap();
    let api = ws.join("apps/api");
    fs::create_dir_all(&api).unwrap();
    fs::write(api.join(".nvmrc"), "22\n").unwrap();
    let web = read_project(&app, &ws, &["javascript"]);
    let api = read_project(&api, &ws, &["javascript"]);
    assert_eq!(
        web.requirements[0].constraint,
        Constraint::Prefix("20".into())
    );
    assert_eq!(
        api.requirements[0].constraint,
        Constraint::Prefix("22".into())
    );
}

#[test]
fn dedicated_files_come_before_shared_ones_and_manifests() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".nvmrc"), "20\n").unwrap();
    fs::write(dir.path().join(".tool-versions"), "nodejs 18.19.0\n").unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{"engines":{"node":">=22"}}"#,
    )
    .unwrap();
    let got = read_project(dir.path(), dir.path(), &["javascript"]);
    let order: Vec<String> = got
        .requirements
        .iter()
        .map(|r| {
            r.source
                .file
                .as_ref()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(order, [".nvmrc", ".tool-versions", "package.json"]);
}

#[test]
fn ranges_parse_like_their_ecosystems() {
    let admits = |c: &Constraint, v: &str| c.admits(Some(v));
    let compat = pep440("~=3.10.2").unwrap();
    assert!(admits(&compat, "3.10.9") && !admits(&compat, "3.11.0") && !admits(&compat, "3.10.1"));
    let not = pep440("!=3.11.*").unwrap();
    assert!(!admits(&not, "3.11.4") && admits(&not, "3.12.0"));
}

#[test]
fn a_declared_target_architecture_is_kept() {
    let got = read_one(
        "app.csproj",
        "dotnet",
        "<Project><PropertyGroup><TargetFramework>net8.0</TargetFramework><RuntimeIdentifier>linux-arm64</RuntimeIdentifier></PropertyGroup></Project>",
    );
    assert!(
        got.requirements
            .iter()
            .all(|r| r.architecture == Some(ide_toolchains::Arch::Aarch64))
    );
    let any = read_one(
        "app.csproj",
        "dotnet",
        "<Project><PropertyGroup><TargetFramework>net8.0</TargetFramework><PlatformTarget>AnyCPU</PlatformTarget></PropertyGroup></Project>",
    );
    assert!(any.requirements.iter().all(|r| r.architecture.is_none()));
}

#[test]
fn requirement_files_come_from_the_ecosystems_and_the_shared_list() {
    for name in [
        "rust-toolchain.toml",
        "global.json",
        "App.csproj",
        "pyproject.toml",
        ".python-version",
        ".nvmrc",
        ".tool-versions",
        "CMakePresets.json",
    ] {
        assert!(is_requirement_file(name), "{name}");
    }
    for name in ["Cargo.toml", "main.py", "csproj", "README.md"] {
        assert!(!is_requirement_file(name), "{name}");
    }
}

#[test]
fn components_a_project_asks_for_are_read() {
    let asked = |name: &str, ecosystem: &str, text: &str, tool: &str| {
        let got = read_one(name, ecosystem, text);
        assert!(got.problems.is_empty(), "{:?}", got.problems);
        let r = got.requirements.into_iter().find(|r| r.tool == tool);
        r.unwrap_or_else(|| panic!("no {tool}: {text}")).components
    };
    let rust = |text: &str| asked("rust-toolchain.toml", "rust", text, "rustc");
    assert_eq!(
        rust(
            "[toolchain]\nchannel = \"1.83.0\"\n\
             components = [\"clippy\", \"llvm-tools-preview\", \"cargo\", \"a b\"]\n\
             targets = [\"wasm32-unknown-unknown\"]\n"
        ),
        ["clippy", "llvm-tools", "target:wasm32-unknown-unknown"]
    );
    // Without a channel any toolchain will do, with these components.
    assert_eq!(
        rust("[toolchain]\ncomponents = [\"rust-src\"]\n"),
        ["rust-src"]
    );
    let dotnet = |frameworks: &str| {
        let text = format!(
            "<Project><PropertyGroup><TargetFrameworks>{frameworks}</TargetFrameworks>\
             </PropertyGroup></Project>"
        );
        asked("app.csproj", "dotnet", &text, "dotnet-sdk")
    };
    assert_eq!(
        dotnet("net10.0-android;net10.0-ios18.0;net10.0-windows;net8.0"),
        ["workload:android", "workload:ios"]
    );
    assert!(dotnet("net10.0").is_empty());
}
