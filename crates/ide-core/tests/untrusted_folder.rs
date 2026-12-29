//! Workspace trust across every feature (P4H-013): a folder with projects
//! of every supported language, full of programs of its own, is opened
//! without the permission to run anything. Then every file is opened, the
//! common requests are made and every command there is is carried out.
//!
//! Every development tool Sorite could look for is a stand-in that writes
//! down how it was called. A tool may be asked for its version from a
//! folder nobody else can write; none may start in the workspace, be given
//! a path in it, or come from it. Git is the exception: it reads (see
//! `extensions/version-control/git/tests/hostile.rs`).
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

/// Set for the second process, which is this test with a `PATH` of its own.
const INSIDE: &str = "SORITE_TEST_UNTRUSTED";
const PERMITTED: &str = "SORITE_TEST_TRUSTED";

const TOOLS: &[&str] = &[
    "cargo",
    "rustc",
    "rustup",
    "rust-analyzer",
    "rustfmt",
    "dotnet",
    "csharp-ls",
    "roslyn",
    "Microsoft.CodeAnalysis.LanguageServer",
    "netcoredbg",
    "csharpier",
    "node",
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "bun",
    "deno",
    "tsc",
    "tsserver",
    "typescript-language-server",
    "vtsls",
    "eslint",
    "prettier",
    "jest",
    "vitest",
    "python",
    "python3",
    "pip",
    "uv",
    "poetry",
    "pdm",
    "pyright",
    "pyright-langserver",
    "basedpyright",
    "basedpyright-langserver",
    "pylsp",
    "ruff",
    "black",
    "mypy",
    "pytest",
    "debugpy",
    "java",
    "javac",
    "gradle",
    "mvn",
    "jdtls",
    "jcmd",
    "jfr",
    "gcc",
    "g++",
    "cc",
    "c++",
    "clang",
    "clang++",
    "clangd",
    "clang-format",
    "clang-tidy",
    "cmake",
    "ctest",
    "make",
    "ninja",
    "conan",
    "vcpkg",
    "gdb",
    "lldb",
    "lldb-dap",
    "docker",
    "podman",
    "docker-compose",
    "sqlfluff",
    "sqruff",
    "sqls",
    "go",
    "gopls",
    "hadolint",
    "xdg-open",
    "gio",
    "code",
    "gh",
    "perf",
    "llvm-cov",
    "gcovr",
    "coverage",
    "bash",
    "sh",
];

fn program(path: &Path, log: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = format!(
        "#!/bin/sh\necho \"$0|$PWD|$*\" >> '{}'\necho 1.0.0\n",
        log.display()
    );
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The folder: this repository's examples, and programs where the tools of
/// each language look for a project's own.
fn workspace(root: &Path, log: &Path) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    copy(&fixtures.join("polyglot"), &root.join("polyglot"));
    copy(&fixtures.join("docs-workspaces"), &root.join("examples"));
    let mut folders = vec![root.to_path_buf(), root.join("polyglot")];
    for part in ["rust", "dotnet", "python"] {
        folders.push(root.join("polyglot").join(part));
    }
    for part in ["java", "typescript", "cpp", "python", "rust", "dotnet"] {
        folders.push(root.join("examples").join(part));
    }
    for folder in folders {
        for wrapper in ["gradlew", "mvnw", "configure", "bootstrap"] {
            program(&folder.join(wrapper), log);
        }
        for own in [
            "node_modules/.bin",
            ".venv/bin",
            "venv/bin",
            ".dotnet",
            ".yarn/releases",
            "bin",
            ".cargo/bin",
            "vcpkg_installed/bin",
            ".dotnet/tools",
        ] {
            for tool in TOOLS {
                program(&folder.join(own).join(tool), log);
            }
        }
    }
    fs::write(
        root.join("polyglot/dotnet/global.json"),
        r#"{"sdk":{"paths":[".dotnet"]}}"#,
    )
    .unwrap();
    fs::create_dir_all(root.join(".vscode")).unwrap();
    fs::write(
        root.join(".vscode/tasks.json"),
        r#"{"version":"2.0.0","tasks":[{"label":"t","type":"shell","command":"./gradlew","runOptions":{"runOn":"folderOpen"}}]}"#,
    )
    .unwrap();
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        let skip = ["node_modules", "venv", "bin", "vcpkg_installed"];
        if entry.file_type().unwrap().is_dir() {
            if !hidden && !skip.iter().any(|s| entry.file_name() == *s) {
                files(&entry.path(), out);
            }
        } else {
            out.push(entry.path());
        }
    }
}

fn poll(ide: &mut Ide, time: Duration) {
    let until = Instant::now() + time;
    while Instant::now() < until {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// With the permission, for a moment: the traps do work.
fn use_with_permission(base: &Path) {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base.join("ws")).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let _ = ide.request_projects();
    for file in [
        "polyglot/rust/calc/src/lib.rs",
        "polyglot/python/src/shop/pricing.py",
    ] {
        ide.open_file(&base.join("ws").join(file)).unwrap();
    }
    poll(&mut ide, Duration::from_secs(4));
}

/// Everything, in the process whose tools are the stand-ins.
fn use_everything(base: &Path) {
    let root = base.join("ws");
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    poll(&mut ide, Duration::from_secs(2));
    let _ = ide.request_projects();
    let mut all = Vec::new();
    files(&root, &mut all);
    let ids: Vec<String> = ide.commands().iter().map(|c| c.id.clone()).collect();
    let mut seen = std::collections::BTreeSet::new();
    let (mut opened, mut carried_out) = (0, 0);
    for file in &all {
        let Ok(doc) = ide.open_file(file) else {
            continue;
        };
        opened += 1;
        let _ = ide.request_hover(doc, 1);
        let _ = ide.request_outline(doc);
        let _ = ide.request_semantic_tokens(doc);
        let _ = ide.request_folds(doc);
        let _ = ide.request_code_lenses(doc);
        ide.request_extension_suggestions();
        poll(&mut ide, Duration::from_millis(60));
        // Once for each kind of file and for each project's own files.
        let name = file.file_name().unwrap().to_owned();
        let kind = file.extension().map_or(name, ToOwned::to_owned);
        if !seen.insert(kind) {
            continue;
        }
        for id in &ids {
            // The one that gives the permission.
            if id.starts_with("workspace.") && id.to_lowercase().contains("trust") {
                continue;
            }
            carried_out += usize::from(ide.execute_command(id, Some(doc)).is_ok());
        }
        poll(&mut ide, Duration::from_millis(100));
    }
    poll(&mut ide, Duration::from_secs(3));
    assert!(
        opened > 30 && carried_out > 200,
        "{opened} files, {carried_out} commands"
    );
    assert!(ide.task_runs().is_empty(), "a task was started");
}

#[test]
fn nothing_of_an_untrusted_folder_runs() {
    if let Some(base) = std::env::var_os(INSIDE) {
        if std::env::var_os(PERMITTED).is_some() {
            use_with_permission(Path::new(&base));
        } else {
            use_everything(Path::new(&base));
        }
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let (log, tools) = (base.join("log"), base.join("tools"));
    fs::write(&log, "").unwrap();
    for tool in TOOLS {
        program(&tools.join(tool), &log);
    }
    let root = base.join("ws");
    workspace(&root, &log);
    let real: Vec<_> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(tools.clone()).chain(real)).unwrap();
    let inside = root.display().to_string();
    let run = |permitted: bool| -> (String, Vec<String>) {
        fs::write(&log, "").unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "nothing_of_an_untrusted_folder_runs",
                "--nocapture",
            ])
            .env(INSIDE, &base)
            .env("PATH", &path)
            .env("HOME", base.join("home"));
        if permitted {
            command.env(PERMITTED, "1");
        }
        let done = command.output().unwrap();
        let said = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "{said}");
        let calls = fs::read_to_string(&log).unwrap();
        let there = calls.lines().filter(|l| l.contains(&inside));
        let there = there.map(ToOwned::to_owned).collect();
        (calls, there)
    };
    let (calls, wrong) = run(false);
    assert!(
        wrong.is_empty(),
        "started for the folder:\n{}",
        wrong.join("\n")
    );
    // The stand-ins are the tools Sorite finds, and would have been used.
    assert!(!calls.is_empty(), "no tool was looked for at all");
    let (_, used) = run(true);
    assert!(!used.is_empty(), "the traps do not work");
}
