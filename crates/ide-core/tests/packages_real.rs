//! Phase 3 029: package operations against each ecosystem's real tool and
//! registry. Each slice plans, consents and runs through the core as the
//! frontend does; changes run in a copy and come back as a proposal while
//! the project stays as it was.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --test packages_real --
//! --ignored --test-threads=1`. These reach public registries. A slice
//! whose tools are missing says so and stops, unless
//! `PACKAGES_REAL_REQUIRED` is set, as the real-toolchains CI job does.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::dependencies::DependencyKind;
use ide_core::languages::packages::{PackageAnswer, PackageRequest, Preview};
use ide_core::package_ops::{PackageConsent, PackageRunState};
use ide_core::{Ide, IdeOptions, ProjectsState};

#[path = "tests_support/tool_name.rs"]
mod tool_name;
use tool_name::tool;

const ALL: PackageConsent = PackageConsent {
    network: true,
    code: true,
};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
    project: String,
}

impl Fixture {
    /// A project made of `files`, prepared by `setup` (a lockfile), then
    /// opened and trusted.
    fn new(files: &[(&str, &str)], setup: &[(&str, &[&str])]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = ide_core::workspace::canonicalize(dir.path())
            .unwrap()
            .join("work");
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        for (program, args) in setup {
            let out = std::process::Command::new(tool(program))
                .args(*args)
                .current_dir(&root)
                .env_remove("CARGO_TARGET_DIR")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{program} {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
        ide.open_workspace(&root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        ide.request_projects().unwrap();
        wait(&mut ide, "project discovery", 60, |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
                && ide.dependency_projects().iter().any(|p| p.root == root)
        });
        let project = ide
            .dependency_projects()
            .into_iter()
            .find(|p| p.root == root)
            .unwrap()
            .id;
        Fixture {
            _dir: dir,
            root,
            ide,
            project,
        }
    }

    fn run(&mut self, request: PackageRequest, consent: PackageConsent) -> PackageRunState {
        let plan = self
            .ide
            .plan_package_operation(&self.project, request)
            .unwrap();
        let run = self.ide.run_package_operation(plan.id, consent).unwrap();
        let mut state = PackageRunState::Running;
        wait(&mut self.ide, "the operation", 300, |ide| {
            state = ide
                .package_runs()
                .into_iter()
                .find(|r| r.id == run)
                .unwrap()
                .state;
            state != PackageRunState::Running
        });
        state
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }

    /// The file names a proposal changes, sorted.
    fn proposed(&mut self, state: PackageRunState) -> Vec<String> {
        let PackageRunState::Proposed(proposal) = state else {
            panic!("a proposal, not {state:?}")
        };
        let mut names: Vec<String> = self
            .ide
            .preview_proposal(&proposal)
            .unwrap()
            .iter()
            .map(|p| p.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

fn wait(ide: &mut Ide, what: &str, seconds: u64, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

/// Whether `program args` runs; when not, the slice stops (or fails in CI).
fn have(program: &str, args: &[&str]) -> bool {
    let out = std::process::Command::new(tool(program))
        .args(args)
        .output();
    let ok = out.as_ref().is_ok_and(|o| o.status.success());
    if !ok {
        // What it said, so a missing tool and a failing one differ.
        let said = match &out {
            Ok(o) => format!(
                "{}: {}{}",
                o.status,
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
            Err(e) => e.to_string(),
        };
        assert!(
            std::env::var_os("PACKAGES_REAL_REQUIRED").is_none(),
            "`{program} {}` is needed here ({said})",
            args.join(" ")
        );
        eprintln!("`{program} {}` not available; skipped", args.join(" "));
    }
    ok
}

fn add(name: &str, version: Option<&str>) -> PackageRequest {
    PackageRequest::Add {
        name: name.into(),
        version: version.map(str::to_owned),
        kind: DependencyKind::Normal,
        member: None,
    }
}

const CARGO_TOML: &str = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nitoa = \"1.0.0\"\nsmallvec = \"=1.6.0\"\n";

#[test]
#[ignore = "real tool: cargo and crates.io"]
fn cargo_changes_are_previewed_in_a_copy_and_queries_answer() {
    if !have("cargo", &["--version"]) {
        return;
    }
    let mut f = Fixture::new(
        &[("Cargo.toml", CARGO_TOML), ("src/lib.rs", "")],
        &[
            ("cargo", &["generate-lockfile"]),
            (
                "cargo",
                &["update", "--package", "itoa", "--precise", "1.0.0"],
            ),
        ],
    );
    let manifest = f.read("Cargo.toml");
    let lock = f.read("Cargo.lock");

    // Add: the copy changes, the project does not.
    let state = f.run(add("ryu", Some("1")), ALL);
    assert_eq!(f.proposed(state), ["Cargo.lock", "Cargo.toml"]);
    assert_eq!(f.read("Cargo.toml"), manifest);
    assert_eq!(f.read("Cargo.lock"), lock);
    // The change's dependencies: ryu added directly, at a locked version.
    let summary = f
        .ide
        .package_runs()
        .last()
        .unwrap()
        .summary
        .clone()
        .unwrap();
    let ryu = summary.changes.iter().find(|c| c.name == "ryu").unwrap();
    assert!(
        ryu.direct
            && ryu.before.is_none()
            && ryu.after.as_deref().is_some_and(|v| v.starts_with("1.")),
        "{summary:?}"
    );
    assert_eq!(summary.files, ["Cargo.lock", "Cargo.toml"]);

    // A crate that does not exist fails, and the project stays.
    let PackageRunState::Failed(why) = f.run(add("sorite-no-such-crate-zzqx", None), ALL) else {
        panic!("a failure")
    };
    assert!(why.contains("sorite-no-such-crate-zzqx"), "{why}");
    assert_eq!(f.read("Cargo.toml"), manifest);

    // Search.
    let PackageRunState::Answered(PackageAnswer::Found(found)) = f.run(
        PackageRequest::Search {
            query: "serde".into(),
        },
        ALL,
    ) else {
        panic!("a search")
    };
    assert!(found.iter().any(|p| p.name == "serde"), "{found:?}");

    // Outdated: itoa is locked at 1.0.0 under `1.0.0`.
    let PackageRunState::Answered(PackageAnswer::Outdated(outdated)) =
        f.run(PackageRequest::Outdated, ALL)
    else {
        panic!("outdated")
    };
    let itoa = outdated.iter().find(|p| p.name == "itoa").unwrap();
    assert_eq!(itoa.current.as_deref(), Some("1.0.0"));
    assert_ne!(itoa.wanted.as_deref(), Some("1.0.0"));
    assert_eq!(f.read("Cargo.lock"), lock, "a dry run changes nothing");

    // Versions: Cargo has no command; refused with the reason.
    let refused = f
        .ide
        .plan_package_operation(
            &f.project,
            PackageRequest::Versions {
                name: "itoa".into(),
            },
        )
        .unwrap_err();
    assert!(refused.contains("Cargo cannot"), "{refused}");
}

#[test]
#[ignore = "real tool: cargo-audit and the RustSec database"]
fn cargo_audit_reports_rustsec_advisories() {
    if !have("cargo", &["audit", "--version"]) {
        return;
    }
    let mut f = Fixture::new(
        &[("Cargo.toml", CARGO_TOML), ("src/lib.rs", "")],
        &[("cargo", &["generate-lockfile"])],
    );
    let PackageRunState::Answered(PackageAnswer::Audit(report)) = f.run(PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert!(report.source.contains("RustSec"), "{}", report.source);
    let smallvec: Vec<_> = report
        .findings
        .iter()
        .filter(|a| a.package == "smallvec")
        .collect();
    assert!(!smallvec.is_empty(), "{report:?}");
    assert!(smallvec.iter().all(|a| a.id.starts_with("RUSTSEC-")));
    assert!(
        smallvec
            .iter()
            .all(|a| a.version.as_deref() == Some("1.6.0"))
    );

    // A broken manifest: cargo audit runs and fails, never clean.
    fs::remove_file(f.root.join("Cargo.lock")).unwrap();
    fs::write(f.root.join("Cargo.toml"), "not toml [").unwrap();
    let PackageRunState::Failed(why) = f.run(PackageRequest::Audit, ALL) else {
        panic!("failed")
    };
    assert!(why.contains("cargo audit"), "{why}");
}

const HOOK: &str = r#"{"name":"hooky","version":"1.0.0","private":true,"scripts":{"postinstall":"node -e \"require('fs').writeFileSync('hook.sentinel','ran')\""},"dependencies":{"minimist":"0.0.8"}}"#;

#[test]
#[ignore = "real tool: npm and the npm registry"]
fn npm_changes_never_run_scripts_and_a_restore_needs_consent() {
    if !have("npm", &["--version"]) || !have("node", &["--version"]) {
        return;
    }
    let mut f = Fixture::new(
        &[("package.json", HOOK)],
        &[(
            "npm",
            &[
                "install",
                "--package-lock-only",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
            ],
        )],
    );
    let sentinel = f.root.join("hook.sentinel");
    let manifest = f.read("package.json");

    let state = f.run(add("left-pad", Some("1.3.0")), ALL);
    assert_eq!(f.proposed(state), ["package-lock.json", "package.json"]);
    assert_eq!(f.read("package.json"), manifest);
    assert!(!sentinel.exists(), "a change runs no lifecycle script");

    let PackageRunState::Failed(_) = f.run(add("sorite-no-such-package-zzqx", None), ALL) else {
        panic!("a failure")
    };

    let PackageRunState::Answered(PackageAnswer::Versions(versions)) = f.run(
        PackageRequest::Versions {
            name: "left-pad".into(),
        },
        ALL,
    ) else {
        panic!("versions")
    };
    assert!(versions.contains(&"1.3.0".to_owned()), "{versions:?}");

    let PackageRunState::Answered(PackageAnswer::Outdated(outdated)) =
        f.run(PackageRequest::Outdated, ALL)
    else {
        panic!("outdated")
    };
    assert!(
        outdated.iter().any(|p| p.name == "minimist"),
        "{outdated:?}"
    );

    let PackageRunState::Answered(PackageAnswer::Audit(report)) = f.run(PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert!(
        report
            .findings
            .iter()
            .any(|a| a.package == "minimist" && a.id.starts_with("GHSA-")),
        "{report:?}"
    );

    // The restore runs the project's postinstall: it says so and needs
    // consent to run code.
    let plan = f
        .ide
        .plan_package_operation(&f.project, PackageRequest::Restore)
        .unwrap();
    assert!(plan.hooks.as_deref().unwrap().contains("postinstall"));
    assert!(matches!(plan.preview, Preview::None(_)));
    let refused = f
        .ide
        .run_package_operation(
            plan.id,
            PackageConsent {
                network: true,
                code: false,
            },
        )
        .unwrap_err();
    assert!(refused.contains("may run code"), "{refused}");
    assert!(!sentinel.exists());
    assert_eq!(f.run(PackageRequest::Restore, ALL), PackageRunState::Done);
    assert!(sentinel.exists(), "the restore ran the hook, with consent");

    // Without a lockfile npm audit cannot answer: unavailable, not clean.
    fs::remove_file(f.root.join("package-lock.json")).unwrap();
    let PackageRunState::Unavailable(why) = f.run(PackageRequest::Audit, ALL) else {
        panic!("unavailable")
    };
    assert!(why.contains("needs package-lock.json"), "{why}");
}

#[test]
#[ignore = "real tool: pnpm and the npm registry"]
fn pnpm_changes_touch_only_the_manifest_and_lockfile() {
    if !have("pnpm", &["--version"]) {
        return;
    }
    let mut f = Fixture::new(
        &[(
            "package.json",
            r#"{"name":"p","version":"1.0.0","dependencies":{"minimist":"0.0.8"}}"#,
        )],
        &[("pnpm", &["install", "--lockfile-only", "--ignore-scripts"])],
    );
    let state = f.run(add("left-pad", Some("1.3.0")), ALL);
    assert_eq!(f.proposed(state), ["package.json", "pnpm-lock.yaml"]);
    assert!(!f.root.join("node_modules").exists());
    let PackageRunState::Answered(PackageAnswer::Audit(report)) = f.run(PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert!(
        report.findings.iter().any(|a| a.package == "minimist"),
        "{report:?}"
    );
}

#[test]
#[ignore = "real tool: Yarn 1 and the npm registry"]
fn yarn_classic_changes_are_previewed_and_audits_answer() {
    if !have("yarn", &["--version"])
        || !std::process::Command::new(tool("yarn"))
            .arg("--version")
            .output()
            .is_ok_and(|o| o.stdout.starts_with(b"1."))
    {
        return;
    }
    let mut f = Fixture::new(
        &[(
            "package.json",
            r#"{"name":"y","version":"1.0.0","license":"MIT","dependencies":{"minimist":"0.0.8"}}"#,
        )],
        &[(
            "yarn",
            &["install", "--ignore-scripts", "--non-interactive"],
        )],
    );
    let state = f.run(add("left-pad", Some("1.3.0")), ALL);
    assert_eq!(f.proposed(state), ["package.json", "yarn.lock"]);
    let PackageRunState::Answered(PackageAnswer::Audit(report)) = f.run(PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert!(
        report.findings.iter().any(|a| a.package == "minimist"),
        "{report:?}"
    );
}

const UV_PROJECT: &str = "[project]\nname = \"pyu\"\nversion = \"0.1.0\"\nrequires-python = \">=3.9\"\ndependencies = [\"idna==2.7\"]\n";

#[test]
#[ignore = "real tool: uv and PyPI"]
fn uv_changes_lock_without_installing_and_audits_read_osv() {
    if !have("uv", &["--version"]) {
        return;
    }
    let mut f = Fixture::new(&[("pyproject.toml", UV_PROJECT)], &[("uv", &["lock"])]);
    let manifest = f.read("pyproject.toml");
    let state = f.run(add("six", Some("1.16.0")), ALL);
    assert_eq!(f.proposed(state), ["pyproject.toml", "uv.lock"]);
    assert_eq!(f.read("pyproject.toml"), manifest);
    assert!(!f.root.join(".venv").exists(), "nothing was installed");

    let PackageRunState::Answered(PackageAnswer::Outdated(outdated)) =
        f.run(PackageRequest::Outdated, ALL)
    else {
        panic!("outdated")
    };
    let idna = outdated.iter().find(|p| p.name == "idna").unwrap();
    assert_eq!(idna.current.as_deref(), Some("2.7"));

    let PackageRunState::Answered(PackageAnswer::Audit(report)) = f.run(PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert!(
        report
            .findings
            .iter()
            .any(|a| a.package == "idna" && a.version.as_deref() == Some("2.7")),
        "{report:?}"
    );

    let refused = f
        .ide
        .plan_package_operation(
            &f.project,
            PackageRequest::Search {
                query: "idna".into(),
            },
        )
        .unwrap_err();
    assert!(refused.contains("no search API"), "{refused}");
}

#[test]
#[ignore = "real tool: Poetry and PyPI"]
fn poetry_changes_only_lock() {
    if !have("poetry", &["--version"]) {
        return;
    }
    let mut f = Fixture::new(
        &[(
            "pyproject.toml",
            "[project]\nname = \"pyp\"\nversion = \"0.1.0\"\nrequires-python = \">=3.9\"\ndependencies = [\"idna (==2.7)\"]\n\n[tool.poetry]\npackage-mode = false\n",
        )],
        &[("poetry", &["lock"])],
    );
    let state = f.run(add("six", Some("1.16.0")), ALL);
    assert_eq!(f.proposed(state), ["poetry.lock", "pyproject.toml"]);
    let PackageRunState::Answered(PackageAnswer::Outdated(outdated)) =
        f.run(PackageRequest::Outdated, ALL)
    else {
        panic!("outdated")
    };
    assert!(outdated.iter().any(|p| p.name == "idna"), "{outdated:?}");
}

#[test]
#[ignore = "real tool: pip-audit, pip and PyPI"]
fn requirements_are_edited_as_text_and_audited_by_pip_audit() {
    if !have("pip-audit", &["--version"]) {
        return;
    }
    // A project found by its pyproject.toml (tool settings only) whose
    // packages are listed in requirements.txt.
    let mut f = Fixture::new(
        &[
            ("pyproject.toml", "[tool.black]\nline-length = 100\n"),
            ("requirements.txt", "idna==2.7\n"),
        ],
        &[],
    );
    let plan = f
        .ide
        .plan_package_operation(&f.project, add("six", Some("1.16.0")))
        .unwrap();
    assert!(!plan.network, "a text edit needs no network");
    let state = f.run(add("six", Some("1.16.0")), ALL);
    assert_eq!(f.proposed(state), ["requirements.txt"]);
    assert_eq!(f.read("requirements.txt"), "idna==2.7\n");

    let PackageRunState::Answered(PackageAnswer::Audit(report)) = f.run(PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert!(
        report.findings.iter().any(|a| a.package == "idna"),
        "{report:?}"
    );

    let PackageRunState::Answered(PackageAnswer::Versions(versions)) = f.run(
        PackageRequest::Versions {
            name: "idna".into(),
        },
        ALL,
    ) else {
        panic!("versions")
    };
    assert!(versions.contains(&"2.7".to_owned()), "{versions:?}");
}

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.1" />
  </ItemGroup>
</Project>
"#;

#[test]
#[ignore = "real tool: the .NET SDK and nuget.org"]
fn nuget_changes_edit_the_project_file_and_audits_read_the_restore() {
    if !have("dotnet", &["--version"]) {
        return;
    }
    let mut f = Fixture::new(&[("lib.csproj", CSPROJ), ("Class1.cs", "")], &[]);
    // Before a restore the report cannot be produced: unavailable.
    let PackageRunState::Unavailable(why) = f.run(PackageRequest::Audit, ALL) else {
        panic!("unavailable")
    };
    assert!(why.contains("have not been restored"), "{why}");

    let project = f.read("lib.csproj");
    let state = f.run(add("Humanizer.Core", Some("2.14.1")), ALL);
    assert_eq!(f.proposed(state), ["lib.csproj"]);
    assert_eq!(f.read("lib.csproj"), project);

    assert_eq!(f.run(PackageRequest::Restore, ALL), PackageRunState::Done);
    let PackageRunState::Answered(PackageAnswer::Audit(report)) = f.run(PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert!(
        report
            .findings
            .iter()
            .any(|a| a.package == "Newtonsoft.Json" && a.id.starts_with("GHSA-")),
        "{report:?}"
    );
    let PackageRunState::Answered(PackageAnswer::Outdated(outdated)) =
        f.run(PackageRequest::Outdated, ALL)
    else {
        panic!("outdated")
    };
    assert!(
        outdated.iter().any(|p| p.name == "Newtonsoft.Json"),
        "{outdated:?}"
    );
    let PackageRunState::Answered(PackageAnswer::Versions(versions)) = f.run(
        PackageRequest::Versions {
            name: "Newtonsoft.Json".into(),
        },
        ALL,
    ) else {
        panic!("versions")
    };
    assert!(versions.contains(&"12.0.1".to_owned()), "{versions:?}");
}

#[test]
#[ignore = "real tool: the .NET SDK and nuget.org"]
fn nuget_updates_without_a_version_restore_in_the_copy_and_show_resolved_changes() {
    if !have("dotnet", &["--version"]) {
        return;
    }
    let locked = CSPROJ.replace(
        "<TargetFramework>net10.0</TargetFramework>",
        "<TargetFramework>net10.0</TargetFramework>\n    <RestorePackagesWithLockFile>true</RestorePackagesWithLockFile>",
    );
    let mut f = Fixture::new(&[("lib.csproj", &locked), ("Class1.cs", "")], &[]);
    assert_eq!(f.run(PackageRequest::Restore, ALL), PackageRunState::Done);
    let lock = f.read("packages.lock.json");
    let request = PackageRequest::Update {
        name: "Newtonsoft.Json".into(),
        version: None,
    };
    // The plan says it restores, and that restoring may run code.
    let plan = f
        .ide
        .plan_package_operation(&f.project, request.clone())
        .unwrap();
    assert!(plan.hooks.is_some(), "{plan:?}");
    let state = f.run(request, ALL);
    assert_eq!(
        f.proposed(state.clone()),
        ["lib.csproj", "packages.lock.json"]
    );
    // The project is as it was; the change waits for review.
    assert_eq!(f.read("lib.csproj"), locked);
    assert_eq!(f.read("packages.lock.json"), lock);
    let summary = f
        .ide
        .package_runs()
        .last()
        .unwrap()
        .summary
        .clone()
        .unwrap();
    assert_eq!(
        summary.facts,
        Some(ide_core::languages::dependencies::Facts::Locked)
    );
    let json = summary
        .changes
        .iter()
        .find(|c| c.name == "Newtonsoft.Json")
        .unwrap_or_else(|| panic!("{summary:?}"));
    assert!(json.direct);
    assert_eq!(json.before.as_deref(), Some("12.0.1"));
    assert!(
        json.after.as_deref().is_some_and(|v| v != "12.0.1"),
        "{json:?}"
    );
    let PackageRunState::Proposed(proposal) = state else {
        unreachable!()
    };
    assert!(
        proposal
            .evidence
            .iter()
            .any(|l| l.starts_with("Direct: Newtonsoft.Json 12.0.1 -> ")),
        "{:?}",
        proposal.evidence
    );
}

const POM: &str = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>dev.sorite</groupId>
  <artifactId>shop</artifactId>
  <version>1</version>
  <dependencies>
    <dependency>
      <groupId>com.google.guava</groupId>
      <artifactId>guava</artifactId>
      <version>30.0-jre</version>
    </dependency>
  </dependencies>
</project>
"#;

#[test]
#[ignore = "real tool: Maven and Maven Central"]
fn maven_edits_the_pom_and_reports_updates() {
    if !have("mvn", &["--version"]) {
        return;
    }
    let mut f = Fixture::new(&[("pom.xml", POM)], &[]);
    let plan = f
        .ide
        .plan_package_operation(&f.project, add("junit:junit", Some("4.13.2")))
        .unwrap();
    assert!(!plan.network);
    let state = f.run(add("junit:junit", Some("4.13.2")), ALL);
    assert_eq!(f.proposed(state), ["pom.xml"]);
    assert_eq!(f.read("pom.xml"), POM);

    let PackageRunState::Answered(PackageAnswer::Outdated(outdated)) =
        f.run(PackageRequest::Outdated, ALL)
    else {
        panic!("outdated")
    };
    let guava = outdated
        .iter()
        .find(|p| p.name == "com.google.guava:guava")
        .unwrap_or_else(|| panic!("{outdated:?}"));
    assert_eq!(guava.current.as_deref(), Some("30.0-jre"));
    assert_eq!(f.run(PackageRequest::Restore, ALL), PackageRunState::Done);

    let refused = f
        .ide
        .plan_package_operation(&f.project, PackageRequest::Audit)
        .unwrap_err();
    // Without Dependency-Check in the pom there is no audit, and Sorite
    // does not add the plugin.
    assert!(refused.starts_with("the audit is unavailable"), "{refused}");
    assert!(refused.contains("does not add plugins"), "{refused}");
}

#[test]
#[ignore = "real project: Gradle build files (no tool runs)"]
fn gradle_scripts_are_edited_as_text() {
    let script = "plugins {\n    java\n}\n\nrepositories {\n    mavenCentral()\n}\n\ndependencies {\n    implementation(\"com.google.guava:guava:30.0-jre\")\n}\n";
    let mut f = Fixture::new(
        &[
            ("settings.gradle.kts", "rootProject.name = \"shop\"\n"),
            ("build.gradle.kts", script),
        ],
        &[],
    );
    let state = f.run(add("junit:junit", Some("4.13.2")), ALL);
    assert_eq!(f.proposed(state), ["build.gradle.kts"]);
    assert_eq!(f.read("build.gradle.kts"), script);
}

#[test]
#[ignore = "real tool: Conan 2 and ConanCenter"]
fn conan_edits_conanfile_txt_and_reads_remotes() {
    if !have("conan", &["--version"]) {
        return;
    }
    let txt = "[requires]\nzlib/1.2.13\n\n[generators]\nCMakeDeps\n";
    let mut f = Fixture::new(&[("conanfile.txt", txt), ("CMakeLists.txt", "")], &[]);
    let state = f.run(add("fmt", Some("10.2.1")), ALL);
    assert_eq!(f.proposed(state), ["conanfile.txt"]);
    assert_eq!(f.read("conanfile.txt"), txt);

    let PackageRunState::Answered(PackageAnswer::Versions(versions)) = f.run(
        PackageRequest::Versions {
            name: "zlib".into(),
        },
        ALL,
    ) else {
        panic!("versions")
    };
    assert!(versions.contains(&"1.2.13".to_owned()), "{versions:?}");
    let PackageRunState::Answered(PackageAnswer::Outdated(outdated)) =
        f.run(PackageRequest::Outdated, ALL)
    else {
        panic!("outdated")
    };
    let zlib = outdated.iter().find(|p| p.name == "zlib").unwrap();
    assert_eq!(zlib.current.as_deref(), Some("1.2.13"));
    // conan audit runs, but without a token set up in Conan it is
    // unavailable (the runner and this machine have none; Sorite never
    // holds one).
    let PackageRunState::Unavailable(why) = f.run(PackageRequest::Audit, ALL) else {
        panic!("unavailable")
    };
    assert!(why.contains("no token"), "{why}");
}

#[test]
#[ignore = "real tool: vcpkg"]
fn vcpkg_adds_ports_with_its_own_command() {
    if std::env::var_os("VCPKG_ROOT").is_none() {
        assert!(
            std::env::var_os("PACKAGES_REAL_REQUIRED").is_none(),
            "VCPKG_ROOT is needed here"
        );
        eprintln!("VCPKG_ROOT not set; skipped");
        return;
    }
    if !have("vcpkg", &["version"]) {
        return;
    }
    let manifest = "{\n  \"name\": \"app\",\n  \"version\": \"1.0.0\",\n  \"dependencies\": [\n    \"fmt\"\n  ]\n}\n";
    let mut f = Fixture::new(&[("vcpkg.json", manifest), ("CMakeLists.txt", "")], &[]);
    let state = f.run(add("zlib", None), ALL);
    assert_eq!(f.proposed(state), ["vcpkg.json"]);
    assert_eq!(f.read("vcpkg.json"), manifest);
    let PackageRunState::Answered(PackageAnswer::Found(found)) = f.run(
        PackageRequest::Search {
            query: "zlib".into(),
        },
        ALL,
    ) else {
        panic!("a search")
    };
    assert!(found.iter().any(|p| p.name == "zlib"), "{found:?}");
}

// ---- unused dependencies (P4-017) ---------------------------------------------

impl Fixture {
    /// Run the unused-dependency check with `consent`.
    fn unused(&mut self, consent: PackageConsent) -> ide_core::languages::packages::UnusedReport {
        match self.run(PackageRequest::Unused, consent) {
            PackageRunState::Answered(PackageAnswer::Unused(r)) => r,
            other => panic!("an unused-dependency report, not {other:?}"),
        }
    }

    /// Remove the reported `name` through a planned, reviewed removal,
    /// apply it and save, as the person would.
    fn remove_reported(
        &mut self,
        report: &ide_core::languages::packages::UnusedReport,
        name: &str,
        consent: PackageConsent,
    ) {
        let finding = report
            .findings
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("{name} in {report:?}"))
            .clone();
        let plan = self
            .ide
            .plan_dependency_removal(&self.project, &finding)
            .unwrap();
        let run = self.ide.run_package_operation(plan.id, consent).unwrap();
        let mut state = PackageRunState::Running;
        wait(&mut self.ide, "the removal", 300, |ide| {
            state = ide
                .package_runs()
                .into_iter()
                .find(|r| r.id == run)
                .unwrap()
                .state;
            state != PackageRunState::Running
        });
        let PackageRunState::Proposed(proposal) = state else {
            panic!("a proposal, not {state:?}")
        };
        let reviewed = self.ide.preview_proposal(&proposal).unwrap();
        self.ide
            .apply_reviewed(&proposal, &|_, _| true, &reviewed)
            .unwrap();
        assert_eq!(self.ide.save_all(), []);
    }

    /// `program args` succeeds in the project.
    fn builds(&self, program: &str, args: &[&str]) {
        let out = std::process::Command::new(tool(program))
            .args(args)
            .current_dir(&self.root)
            .env_remove("CARGO_TARGET_DIR")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{program} {args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
#[ignore = "real tool: cargo-machete and crates.io"]
fn cargo_machete_reports_unused_crates_and_removing_one_keeps_the_build() {
    // The binary itself: under `cargo test` (CARGO_PKG_NAME set)
    // cargo-machete 0.9 takes `cargo machete --version`'s arguments for
    // paths. Sorite's own run passes a minimal environment without it.
    if !have("cargo-machete", &["--version"]) {
        return;
    }
    let manifest = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nitoa = \"1\"\nmemchr = \"2\"\n";
    let mut f = Fixture::new(
        &[
            ("Cargo.toml", manifest),
            (
                "src/lib.rs",
                "pub fn first_a(s: &[u8]) -> Option<usize> { memchr::memchr(b'a', s) }\n",
            ),
        ],
        &[("cargo", &["generate-lockfile"])],
    );
    let plan = f
        .ide
        .plan_package_operation(&f.project, PackageRequest::Unused)
        .unwrap();
    assert!(!plan.network && plan.hooks.is_none(), "{plan:?}");
    // Reads files only: no consent needed.
    let report = f.unused(PackageConsent::default());
    let names: Vec<&str> = report.findings.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["itoa"], "{report:?}");
    f.remove_reported(&report, "itoa", ALL);
    assert!(!f.read("Cargo.toml").contains("itoa"));
    f.builds("cargo", &["build", "--quiet"]);
}

#[test]
#[ignore = "real tool: deptry"]
fn deptry_reports_unused_requirements_and_removing_one_keeps_the_import() {
    if !have("deptry", &["--version"]) {
        return;
    }
    // click and packaging are installed with deptry itself.
    let mut f = Fixture::new(
        &[
            ("pyproject.toml", "[tool.black]\nline-length = 100\n"),
            ("requirements.txt", "click\npackaging\n"),
            ("app/__init__.py", "import click\n"),
        ],
        &[],
    );
    let plan = f
        .ide
        .plan_package_operation(&f.project, PackageRequest::Unused)
        .unwrap();
    assert!(!plan.network && plan.hooks.is_none(), "{plan:?}");
    let report = f.unused(PackageConsent::default());
    let unused: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.issue == ide_core::languages::packages::DependencyIssue::Unused)
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(unused, ["packaging"], "{report:?}");
    f.remove_reported(&report, "packaging", ALL);
    assert_eq!(f.read("requirements.txt"), "click\n");
    f.builds("python3", &["-c", "import app"]);
}

#[test]
#[ignore = "real tool: knip, npm and the npm registry"]
fn knip_reports_unused_and_unlisted_packages_and_removal_keeps_the_require() {
    if !have("knip", &["--version"]) || !have("npm", &["--version"]) {
        return;
    }
    let manifest = "{\n  \"name\": \"shop\",\n  \"version\": \"1.0.0\",\n  \"main\": \"src/index.js\",\n  \"dependencies\": {\n    \"left-pad\": \"1.3.0\",\n    \"ms\": \"2.1.3\"\n  }\n}\n";
    let mut f = Fixture::new(
        &[
            ("package.json", manifest),
            (
                "src/index.js",
                "const ms = require(\"ms\");\nconst c = require(\"chalk\");\nmodule.exports = { ms, c };\n",
            ),
        ],
        &[],
    );
    let plan = f
        .ide
        .plan_package_operation(&f.project, PackageRequest::Unused)
        .unwrap();
    assert!(plan.hooks.is_some(), "knip loads configuration code");
    // Without consent to run project code the plan does not run.
    assert!(
        f.ide
            .run_package_operation(plan.id, PackageConsent::default())
            .is_err()
    );
    let report = f.unused(ALL);
    let got: Vec<(&str, ide_core::languages::packages::DependencyIssue)> = report
        .findings
        .iter()
        .map(|f| (f.name.as_str(), f.issue))
        .collect();
    use ide_core::languages::packages::DependencyIssue::{Undeclared, Unused};
    assert_eq!(
        got,
        [("left-pad", Unused), ("chalk", Undeclared)],
        "{report:?}"
    );
    f.remove_reported(&report, "left-pad", ALL);
    assert!(!f.read("package.json").contains("left-pad"));
    f.builds(
        "npm",
        &["install", "--ignore-scripts", "--no-audit", "--no-fund"],
    );
    f.builds("node", &["-e", "require('ms')"]);
}

const POM_UNUSED: &str = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>dev.sorite</groupId>
  <artifactId>shop</artifactId>
  <version>1</version>
  <properties>
    <maven.compiler.release>17</maven.compiler.release>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
  <dependencies>
    <dependency>
      <groupId>com.google.guava</groupId>
      <artifactId>guava</artifactId>
      <version>33.0.0-jre</version>
    </dependency>
    <dependency>
      <groupId>org.apache.commons</groupId>
      <artifactId>commons-lang3</artifactId>
      <version>3.14.0</version>
    </dependency>
  </dependencies>
</project>
"#;

#[test]
#[ignore = "real tool: Maven and Maven Central"]
fn maven_analyze_reports_unused_artifacts_and_removing_one_keeps_the_build() {
    if !have("mvn", &["--version"]) {
        return;
    }
    let mut f = Fixture::new(
        &[
            ("pom.xml", POM_UNUSED),
            (
                "src/main/java/shop/App.java",
                "package shop;\npublic class App {\n  public static String up(String s) { return org.apache.commons.lang3.StringUtils.upperCase(s); }\n}\n",
            ),
        ],
        &[],
    );
    let plan = f
        .ide
        .plan_package_operation(&f.project, PackageRequest::Unused)
        .unwrap();
    assert!(
        plan.hooks
            .as_deref()
            .is_some_and(|h| h.contains("compiles")),
        "{plan:?}"
    );
    let report = f.unused(ALL);
    let unused: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.issue == ide_core::languages::packages::DependencyIssue::Unused)
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(unused, ["com.google.guava:guava"], "{report:?}");
    f.remove_reported(&report, "com.google.guava:guava", ALL);
    assert!(!f.read("pom.xml").contains("guava"));
    f.builds("mvn", &["-B", "-q", "-ntp", "compile"]);
}
