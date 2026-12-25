//! Discovery against synthetic directory trees, fake runners and a fake
//! registry. Nothing on the real machine is looked at except the
//! temporary folders these tests create.

// Some tests describe a Unix PATH and run on Unix only.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use ide_toolchains::discover::Limits;
use ide_toolchains::host::RunLimits;
use ide_toolchains::{
    Arch, Choice, Health, Host, Options, Origin, Os, Override, OverrideScope, Probes, Problem,
    Registry, RunOutcome, Runner, Snapshot, VersionSource, discover,
};

fn tool(path: &Path) {
    write_exe(path, b"#!/bin/sh\n");
}

fn write_exe(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A described Unix `PATH`. Tests that put this process's temporary
/// folders into one run on Unix only: a Windows `C:\…` folder cannot be
/// written in a `:`-separated list. Windows layouts have their own
/// Windows-described tests.
fn join_path(dirs: &[&Path]) -> String {
    dirs.iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(":")
}

fn host(home: &Path, env: &[(&str, &str)]) -> Host {
    let mut vars: BTreeMap<String, String> = env
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    vars.entry("PATH".into()).or_default();
    let mut host = Host::new(
        Os::Linux,
        Some(Arch::X86_64),
        Some(home.to_path_buf()),
        vars,
    );
    // This machine's own `/usr/bin` stays out of the synthetic one.
    host.system_root = Some(home.join("system-root"));
    host
}

const PROBES: &str = r#"
format = 1
ecosystem = "demo"
languages = ["demo"]

[[tool]]
id = "rustc"
kind = "compiler"
executables = ["rustc"]

[[tool.location]]
origin = { version-manager = "rustup" }
roots = ["$RUSTUP_HOME/toolchains/*", "~/.rustup/toolchains/*"]

[[tool.location]]
origin = { version-manager = "rustup" }
roots = ["$CARGO_HOME", "~/.cargo"]
shim = true

[[tool.version]]
from = "file"
file = "lib/rustlib/multirust-channel-manifest.toml"
pattern = '\[pkg\.rustc\]\s*\nversion = "([0-9][^ "]*)'

[[tool.version]]
from = "path"
pattern = 'toolchains/([0-9][^-/]*)'

[[tool]]
id = "python"
kind = "runtime"
executables = ["python3", "python"]

[[tool.location]]
origin = { version-manager = "pyenv" }
roots = ["$PYENV_ROOT/versions/*", "~/.pyenv/versions/*"]

[[tool.location]]
origin = { vendor = "registry" }
locator = { registry = { key = 'HKCU\Software\Python\PythonCore\*\InstallPath', value = "" } }
bin = "."
os = ["windows"]

[[tool.version]]
from = "path"
pattern = 'versions/([0-9][^/]*)$'

[[tool.version]]
from = "command"
args = ["--version"]
pattern = 'Python ([0-9.]+)'

[[tool]]
id = "node"
kind = "runtime"
executables = ["node"]

[[tool.location]]
origin = { version-manager = "nvm" }
roots = ["$NVM_DIR/versions/node/*", "~/.nvm/versions/node/*"]

[[tool.version]]
from = "path"
pattern = 'node/v([0-9][^/]*)$'

[[tool]]
id = "dotnet-sdk"
kind = "sdk"
executables = ["dotnet"]

[[tool.location]]
origin = "system"
roots = ["$DOTNET_ROOT/sdk/*", "~/.dotnet/sdk/*"]
bin = "../.."

[[tool.version]]
from = "path"
pattern = 'sdk/([0-9][^/]*)$'

[[tool]]
id = "clangd"
kind = "language-server"
executables = ["clangd"]
versioned_names = true

[[tool]]
id = "cl"
kind = "compiler"
executables = ["cl"]
path = false

[[tool.location]]
origin = { vendor = "vswhere" }
roots = ["$FAKE_VS"]
bin = "VC/Tools/MSVC/*/bin/Hostx64/x64"

[[tool.version]]
from = "path"
pattern = 'MSVC/([0-9.]+)/'

[[tool]]
id = "java"
kind = "runtime"
executables = ["java"]
path = false

[[tool.location]]
origin = { vendor = "java_home" }
locator = { command = { program = "$FAKE_JAVA_HOME_TOOL", args = ["-v"] } }

[[tool.version]]
from = "file"
file = "release"
pattern = 'JAVA_VERSION="([^"]+)"'
"#;

fn probes() -> Probes {
    Probes::parse(PROBES).unwrap()
}

fn run(host: &Host, options: &Options<'_>) -> Snapshot {
    let p = probes();
    discover(&[&p], host, options)
}

#[derive(Default)]
struct Recorder {
    ran: Mutex<Vec<PathBuf>>,
    answer: Option<(PathBuf, String)>,
}

impl Runner for Recorder {
    fn run(&self, program: &Path, _args: &[String], _limits: RunLimits) -> RunOutcome {
        self.ran.lock().unwrap().push(program.to_path_buf());
        match &self.answer {
            Some((p, out)) if p == program => RunOutcome::Done {
                success: true,
                stdout: out.clone().into_bytes(),
            },
            _ => RunOutcome::Done {
                success: true,
                stdout: b"Python 3.11.7\n".to_vec(),
            },
        }
    }
}

#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
#[test]
fn version_managers_are_found_with_path_reduced_to_system_folders() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let system = dir.path().join("usr/bin");
    std::fs::create_dir_all(&system).unwrap();
    // rustup: the proxy and a toolchain with its channel manifest.
    tool(&home.join(".cargo/bin/rustc"));
    let toolchain = home.join(".rustup/toolchains/1.83.0-x86_64-unknown-linux-gnu");
    tool(&toolchain.join("bin/rustc"));
    std::fs::create_dir_all(toolchain.join("lib/rustlib")).unwrap();
    std::fs::write(
        toolchain.join("lib/rustlib/multirust-channel-manifest.toml"),
        "[pkg.cargo]\nversion = \"1.83.0 (x)\"\n[pkg.rustc]\nversion = \"1.83.0 (90b35a623 2024-11-26)\"\n",
    )
    .unwrap();
    tool(&home.join(".rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc"));
    // pyenv, nvm, user-local dotnet with two SDKs.
    tool(&home.join(".pyenv/versions/3.12.1/bin/python3"));
    tool(&home.join(".nvm/versions/node/v20.11.0/bin/node"));
    tool(&home.join(".dotnet/dotnet"));
    std::fs::create_dir_all(home.join(".dotnet/sdk/8.0.100")).unwrap();
    std::fs::create_dir_all(home.join(".dotnet/sdk/9.0.101")).unwrap();

    let h = host(&home, &[("PATH", system.to_str().unwrap())]);
    let snap = run(&h, &Options::default());

    let rustc = snap.of("rustc");
    assert_eq!(rustc.len(), 3, "{rustc:#?}");
    let manifest = rustc
        .iter()
        .find(|i| i.version.as_deref() == Some("1.83.0"))
        .unwrap();
    assert!(matches!(
        manifest.version_source,
        Some(VersionSource::File(_))
    ));
    assert_eq!(manifest.origin, Origin::VersionManager("rustup".into()));
    assert!(
        rustc
            .iter()
            .any(|i| i.shim && i.executable.ends_with(".cargo/bin/rustc"))
    );

    let python = snap.of("python");
    assert_eq!(python.len(), 1);
    assert_eq!(python[0].version.as_deref(), Some("3.12.1"));
    assert_eq!(python[0].version_source, Some(VersionSource::Path));
    assert_eq!(snap.of("node")[0].version.as_deref(), Some("20.11.0"));

    let sdks = snap.of("dotnet-sdk");
    assert_eq!(
        sdks.iter()
            .map(|i| i.version.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["9.0.101", "8.0.100"],
        "newest first"
    );
    assert!(
        sdks.iter()
            .all(|i| i.executable == home.join(".dotnet/dotnet"))
            || sdks.len() == 1
    );

    // Nothing was run; the missing tools name where they were looked for.
    assert_eq!(snap.stats.spawned, 0);
    let missing = snap
        .diagnostics
        .iter()
        .find(|d| d.tool == "clangd")
        .expect("clangd is missing");
    assert_eq!(missing.problem, Problem::Missing);
    assert!(
        missing.message().contains(system.to_str().unwrap()),
        "{}",
        missing.message()
    );
    assert!(snap.diagnostics.iter().all(|d| d.tool != "python"));
}

#[test]
fn environment_variables_move_version_managers() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let pyenv = dir.path().join("elsewhere/pyenv");
    tool(&pyenv.join("versions/3.13.0/bin/python3"));
    let snap = run(
        &host(&home, &[("PYENV_ROOT", pyenv.to_str().unwrap())]),
        &Options::default(),
    );
    assert_eq!(snap.of("python")[0].version.as_deref(), Some("3.13.0"));
}

#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
#[test]
fn several_versions_are_listed_and_equal_ones_are_not_picked_silently() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    tool(&home.join(".pyenv/versions/3.12.1/bin/python3"));
    tool(&home.join(".pyenv/versions/3.11.9/bin/python3"));
    let snap = run(&host(&home, &[]), &Options::default());
    assert_eq!(snap.of("python").len(), 2);
    assert!(
        matches!(snap.choice("python"), Choice::One(i) if i.version.as_deref() == Some("3.12.1"))
    );

    // Two PATH folders with the same unversioned tool tie.
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    tool(&a.join("node"));
    tool(&b.join("node"));
    let path = join_path(&[&a, &b]);
    let snap = run(&host(&home, &[("PATH", &path)]), &Options::default());
    assert!(matches!(snap.choice("node"), Choice::Ambiguous(all) if all.len() == 2));
}

#[test]
fn overrides_win_are_validated_and_shown_with_their_source() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    tool(&home.join(".nvm/versions/node/v22.0.0/bin/node"));
    let custom = dir.path().join("custom-node");
    tool(&custom.join("bin/node"));
    let overrides = [
        Override {
            tool: "node".into(),
            scope: OverrideScope::Project,
            path: custom.clone(),
        },
        Override {
            tool: "python".into(),
            scope: OverrideScope::User,
            path: dir.path().join("nowhere"),
        },
        Override {
            tool: "rustc".into(),
            scope: OverrideScope::Workspace,
            path: custom.clone(),
        },
    ];
    let snap = run(
        &host(&home, &[]),
        &Options {
            overrides: &overrides,
            ..Options::default()
        },
    );
    match snap.choice("node") {
        Choice::One(i) => {
            assert_eq!(i.origin, Origin::Override(OverrideScope::Project));
            assert_eq!(i.executable, custom.join("bin/node"));
        }
        other => panic!("{other:?}"),
    }
    let invalid: Vec<_> = snap
        .diagnostics
        .iter()
        .filter(|d| d.problem == Problem::InvalidOverride)
        .map(|d| (d.tool.as_str(), d.detail.clone()))
        .collect();
    assert_eq!(invalid.len(), 2, "{invalid:?}");
    assert!(
        invalid
            .iter()
            .any(|(t, d)| *t == "python" && d.contains("does not exist"))
    );
    assert!(
        invalid
            .iter()
            .any(|(t, d)| *t == "rustc" && d.contains("contains no rustc"))
    );
}

#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
#[test]
fn versions_are_read_from_metadata_first_and_workspace_binaries_are_not_run() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let workspace = dir.path().join("ws");
    let outside = dir.path().join("tools");
    tool(&workspace.join("venv/bin/python3"));
    tool(&outside.join("python3"));
    let path = join_path(&[&workspace.join("venv/bin"), &outside]);
    let runner = Recorder::default();
    let may_run = |p: &Path| !p.starts_with(&workspace);
    let snap = run(
        &host(&home, &[("PATH", &path)]),
        &Options {
            runner: Some(&runner),
            may_run: &may_run,
            ..Options::default()
        },
    );
    let ran = runner.ran.lock().unwrap().clone();
    assert_eq!(
        ran,
        vec![outside.join("python3")],
        "only the binary outside the workspace ran"
    );
    let python = snap.of("python");
    let inside = python
        .iter()
        .find(|i| i.executable.starts_with(&workspace))
        .unwrap();
    assert_eq!(inside.version, None);
    assert!(
        inside
            .version_note
            .as_deref()
            .unwrap()
            .contains("execution permission")
    );
    let out = python
        .iter()
        .find(|i| i.executable.starts_with(&outside))
        .unwrap();
    assert_eq!(out.version.as_deref(), Some("3.11.7"));
    assert_eq!(out.version_source, Some(VersionSource::Command));
    assert_eq!(snap.stats.spawned, 1);
}

#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
#[test]
fn launchers_are_never_run_and_commands_are_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let mut path = Vec::new();
    for i in 0..5 {
        let d = dir.path().join(format!("p{i}"));
        tool(&d.join("python3"));
        path.push(d.display().to_string());
    }
    let runner = Recorder::default();
    let snap = run(
        &host(&home, &[("PATH", &path.join(":"))]),
        &Options {
            runner: Some(&runner),
            limits: Limits {
                max_commands: 2,
                ..Limits::default()
            },
            ..Options::default()
        },
    );
    assert_eq!(snap.stats.spawned, 2);
    assert_eq!(snap.of("python").len(), 5);
}

#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
#[test]
fn broken_wrong_architecture_and_dangling_tools_are_diagnosed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = dir.path().join("bin");
    // An aarch64 ELF on an x86_64 Linux host.
    let mut elf = b"\x7fELF\x02\x01\x01".to_vec();
    elf.resize(18, 0);
    elf.extend_from_slice(&0xb7u16.to_le_bytes());
    write_exe(&bin.join("node"), &elf);
    #[cfg(unix)]
    {
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("python3"), "not executable").unwrap();
        std::os::unix::fs::symlink(dir.path().join("gone"), bin.join("clangd")).unwrap();
    }
    let snap = run(
        &host(&home, &[("PATH", bin.to_str().unwrap())]),
        &Options::default(),
    );
    let problem = |tool: &str| {
        snap.diagnostics
            .iter()
            .find(|d| d.tool == tool && d.problem != Problem::Missing)
            .map(|d| (d.problem, d.message()))
    };
    let (p, message) = problem("node").unwrap();
    assert_eq!(p, Problem::WrongArchitecture);
    assert!(
        message.contains("arm64") && message.contains("x86_64"),
        "{message}"
    );
    assert!(matches!(
        snap.of("node")[0].health,
        Health::WrongArchitecture { .. }
    ));
    assert!(matches!(snap.choice("node"), Choice::None));
    #[cfg(unix)]
    {
        assert_eq!(problem("python").unwrap().0, Problem::Broken);
        let (p, message) = problem("clangd").unwrap();
        assert_eq!(p, Problem::Broken);
        assert!(message.contains("points nowhere"), "{message}");
    }
}

#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
#[test]
fn versioned_names_take_the_newest_major() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    tool(&bin.join("clangd-15"));
    tool(&bin.join("clangd-18"));
    let snap = run(
        &host(&dir.path().join("home"), &[("PATH", bin.to_str().unwrap())]),
        &Options::default(),
    );
    assert_eq!(snap.of("clangd")[0].executable, bin.join("clangd-18"));
}

struct FakeRegistry(BTreeMap<String, Vec<String>>, BTreeMap<String, String>);

impl Registry for FakeRegistry {
    fn subkeys(&self, key: &str) -> Vec<String> {
        self.0.get(key).cloned().unwrap_or_default()
    }
    fn value(&self, key: &str, name: &str) -> Option<String> {
        assert_eq!(name, "");
        self.1.get(key).cloned()
    }
}

#[test]
fn vendor_locators_use_the_registry_and_fixed_programs() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let python = dir.path().join("Python312");
    write_exe(&python.join("python3.exe"), b"MZ");
    let registry = FakeRegistry(
        BTreeMap::from([(
            r"HKCU\Software\Python\PythonCore".to_owned(),
            vec!["3.12".to_owned(), "3.99".to_owned()],
        )]),
        BTreeMap::from([(
            r"HKCU\Software\Python\PythonCore\3.12\InstallPath".to_owned(),
            format!("{}\\", python.display()),
        )]),
    );
    let mut vars = BTreeMap::new();
    vars.insert("Path".to_owned(), String::new());
    let win = Host::new(Os::Windows, Some(Arch::X86_64), Some(home.clone()), vars);
    let snap = run(
        &win,
        &Options {
            registry: Some(&registry),
            ..Options::default()
        },
    );
    let found = snap.of("python");
    assert_eq!(found.len(), 1, "{:#?}", snap);
    assert_eq!(found[0].origin, Origin::Vendor("registry".into()));
    assert_eq!(found[0].executable, python.join("python3.exe"));

    // java_home-style locator: a fixed program prints the installation.
    let jdk = dir.path().join("jdk-21");
    tool(&jdk.join("bin/java"));
    std::fs::write(jdk.join("release"), "JAVA_VERSION=\"21.0.2\"\n").unwrap();
    let locator = dir.path().join("java_home");
    tool(&locator);
    let runner = Recorder {
        answer: Some((locator.clone(), format!("{}\n", jdk.display()))),
        ..Recorder::default()
    };
    let snap = run(
        &host(&home, &[("FAKE_JAVA_HOME_TOOL", locator.to_str().unwrap())]),
        &Options {
            runner: Some(&runner),
            ..Options::default()
        },
    );
    let java = snap.of("java");
    assert_eq!(java.len(), 1, "{snap:#?}");
    assert_eq!(java[0].version.as_deref(), Some("21.0.2"));
    assert_eq!(java[0].origin, Origin::Vendor("java_home".into()));
}

/// A made-up machine on a Mac still got the Mac's own JDK: the folders
/// went through its system root, the locator program did not.
#[cfg(unix)]
#[test]
fn a_locator_program_is_the_described_machines_own() {
    let dir = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let real = base.join("real/java_home");
    tool(&real);
    let probes = Probes::parse(&PROBES.replace("$FAKE_JAVA_HOME_TOOL", real.to_str().unwrap()));
    let probes = probes.unwrap();
    let host = host(&base.join("home"), &[]);
    let recorder = Recorder::default();
    let options = Options {
        runner: Some(&recorder),
        ..Options::default()
    };
    let snap = discover(&[&probes], &host, &options);
    assert!(snap.of("java").is_empty(), "{snap:#?}");
    assert!(recorder.ran.lock().unwrap().is_empty(), "the real one ran");
    // The machine's own, at the same place below its root, is asked.
    let own = (host.system_root.as_ref().unwrap()).join(real.strip_prefix("/").unwrap());
    tool(&own);
    discover(&[&probes], &host, &options);
    assert_eq!(*recorder.ran.lock().unwrap(), [own]);
}

#[test]
fn cancellation_stops_between_tools() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(true);
    let snap = run(
        &host(dir.path(), &[]),
        &Options {
            cancel: Some(&cancel),
            ..Options::default()
        },
    );
    assert!(snap.cancelled);
    assert!(snap.installations.is_empty() && snap.diagnostics.is_empty());
}

/// Precedence is a total order consistent with origin rank, then
/// version: whatever order installations are found in, the result is
/// the same and sorted.
#[test]
fn precedence_ordering_is_total_and_stable() {
    use ide_toolchains::Installation;
    use ide_toolchains::model::compare_versions;
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let origins = [
        Origin::Override(OverrideScope::Project),
        Origin::Override(OverrideScope::User),
        Origin::Managed,
        Origin::VersionManager("x".into()),
        Origin::PackageManager("y".into()),
        Origin::System,
        Origin::Path,
    ];
    let versions = [
        None,
        Some("1.2"),
        Some("1.10"),
        Some("1.2.1"),
        Some("1.2-beta"),
        Some("2"),
    ];
    for _ in 0..200 {
        let mut items: Vec<Installation> = (0..(2 + next(10)))
            .map(|i| Installation {
                tool: "t".into(),
                ecosystem: "e".into(),
                kind: ide_toolchains::ToolKind::Runtime,
                version: versions[next(versions.len() as u64) as usize].map(str::to_owned),
                version_source: None,
                version_note: None,
                archs: Vec::new(),
                root: PathBuf::from(format!("/r{i}")),
                executable: PathBuf::from(format!("/r{i}/t")),
                origin: origins[next(origins.len() as u64) as usize].clone(),
                health: Health::Ok,
                shim: false,
                path_order: (next(3) > 0).then(|| next(5) as u32),
                host: None,
                components: Vec::new(),
            })
            .collect();
        let mut sorted = items.clone();
        sorted.sort_by(|a, b| a.precedence(b));
        items.reverse();
        items.sort_by(|a, b| a.precedence(b));
        assert_eq!(items, sorted, "independent of discovery order");
        for w in sorted.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            assert!(a.tier() <= b.tier());
            if a.tier() == b.tier() {
                assert_ne!(
                    compare_versions(a.version.as_deref(), b.version.as_deref()),
                    std::cmp::Ordering::Less,
                    "newer first within an origin"
                );
            }
        }
    }
}

#[test]
fn executable_folders_may_contain_wildcards() {
    let dir = tempfile::tempdir().unwrap();
    let vs = dir.path().join("VS");
    tool(&vs.join("VC/Tools/MSVC/14.38.33130/bin/Hostx64/x64/cl"));
    tool(&vs.join("VC/Tools/MSVC/14.40.33807/bin/Hostx64/x64/cl"));
    let snap = run(
        &host(
            &dir.path().join("home"),
            &[("FAKE_VS", vs.to_str().unwrap())],
        ),
        &Options::default(),
    );
    let versions: Vec<_> = snap
        .of("cl")
        .iter()
        .map(|i| i.version.clone().unwrap())
        .collect();
    assert_eq!(versions, ["14.40.33807", "14.38.33130"]);
}

#[test]
#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
fn system_folders_and_path_follow_the_launch_path_order() {
    // A folder the user put before /usr/bin wins over the system copy, as
    // in a terminal (013E: CI's setup-python interpreter lost to
    // /usr/bin/python3); after it, the system copy wins; a system folder
    // missing from PATH comes after everything on PATH.
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let root = host(&home, &[]).system_root.clone().unwrap();
    let opt = dir.path().join("opt/rust/bin");
    tool(&opt.join("rustc"));
    tool(&root.join("usr/bin/rustc"));
    let usr_bin = root.join("usr/bin");
    let order = |path: String| {
        let snap = run(&host(&home, &[("PATH", &path)]), &Options::default());
        snap.of("rustc")
            .iter()
            .map(|i| i.executable.parent().unwrap().to_path_buf())
            .collect::<Vec<_>>()
    };
    let before = join_path(&[&opt, &usr_bin]);
    assert_eq!(order(before), vec![opt.clone(), usr_bin.clone()]);
    let after = join_path(&[&usr_bin, &opt]);
    assert_eq!(order(after), vec![usr_bin.clone(), opt.clone()]);
    assert_eq!(order(join_path(&[&opt])), vec![opt.clone(), usr_bin]);
}

#[test]
fn package_manager_folders_are_searched_when_path_misses_them() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let linux = host(&home, &[]);
    let root = linux.system_root.clone().unwrap();
    tool(&root.join("home/linuxbrew/.linuxbrew/bin/rustc"));
    tool(&root.join("usr/bin/rustc"));
    let snap = run(&linux, &Options::default());
    let found = snap.of("rustc");
    assert_eq!(found.len(), 2, "{snap:#?}");
    assert_eq!(found[0].origin, Origin::PackageManager("homebrew".into()));
    assert_eq!(found[1].origin, Origin::System);
    assert_eq!(found[1].root, root.join("usr"));

    // Windows: Scoop's shims forward elsewhere; WinGet's links do not.
    let local = dir.path().join("Local");
    write_exe(&home.join("scoop/shims/rustc.exe"), b"MZ");
    write_exe(&local.join("Microsoft/WinGet/Links/rustc.exe"), b"MZ");
    let vars = BTreeMap::from([
        ("Path".to_owned(), String::new()),
        ("LOCALAPPDATA".to_owned(), local.display().to_string()),
    ]);
    let win = Host::new(Os::Windows, Some(Arch::X86_64), Some(home.clone()), vars);
    let snap = run(&win, &Options::default());
    let found = snap.of("rustc");
    let scoop = found
        .iter()
        .find(|i| i.origin == Origin::PackageManager("scoop".into()))
        .expect("scoop shim");
    assert!(scoop.shim);
    let winget = found
        .iter()
        .find(|i| i.origin == Origin::PackageManager("winget".into()))
        .expect("winget link");
    assert!(!winget.shim);
}

#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
#[test]
fn debug_adapters_keep_a_reserved_command_budget() {
    const ADAPTERS: &str = r#"
format = 1
ecosystem = "test"
languages = ["test"]

[[tool]]
id = "python"
kind = "runtime"
executables = ["python3"]

[[tool.version]]
from = "command"
args = ["--version"]
pattern = 'Python ([0-9.]+)'

[[tool]]
id = "lldb-dap"
kind = "debug-adapter"
executables = ["lldb-dap"]

[[tool.version]]
from = "command"
program = "lldb"
args = ["--version"]
pattern = 'lldb version ([0-9.]+)'
"#;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bins: Vec<PathBuf> = (0..3).map(|i| dir.path().join(format!("p{i}"))).collect();
    for b in &bins {
        tool(&b.join("python3"));
    }
    let llvm = dir.path().join("llvm/bin");
    tool(&llvm.join("lldb-dap"));
    tool(&llvm.join("lldb"));
    let mut dirs: Vec<&Path> = bins.iter().map(PathBuf::as_path).collect();
    dirs.push(&llvm);
    let runner = Recorder {
        // Discovery runs the sibling beside the link-free executable
        // (macOS temporary folders sit behind `/var` -> `/private/var`).
        answer: Some((
            std::fs::canonicalize(llvm.join("lldb")).unwrap(),
            "lldb version 18.1.3\n".into(),
        )),
        ..Recorder::default()
    };
    let probes = Probes::parse(ADAPTERS).unwrap();
    let snap = discover(
        &[&probes],
        &host(&home, &[("PATH", &join_path(&dirs))]),
        &Options {
            runner: Some(&runner),
            limits: Limits {
                // The three Pythons spend the shared budget.
                max_commands: 3,
                max_adapter_commands: 1,
                ..Limits::default()
            },
            ..Options::default()
        },
    );
    let adapter = &snap.of("lldb-dap")[0];
    assert_eq!(adapter.version.as_deref(), Some("18.1.3"));
    assert_eq!(snap.stats.spawned, 4);
}

/// Components as data (P4-037): one of everything a probe can say.
const COMPONENTS: &str = r#"
format = 1
ecosystem = "demo"
languages = ["demo"]

[[tool]]
id = "sdk"
kind = "sdk"
executables = ["sdk"]
path = false

[[tool.location]]
origin = { version-manager = "manager" }
roots = ["~/managed/*"]

[[tool.location]]
origin = "system"
roots = ["~/plain/*"]

[[tool.version]]
from = "path"
pattern = '/([0-9][0-9.]*)$'

[[tool.component]]
id = "linter"
name = "The linter"
purpose = "linting"
paths = ["bin/lint", "bin/lint.exe"]
repair = "Run `manager add linter --to {folder}`."
repair_manager = "manager"

[[tool.component]]
id = "compiler"
name = "The compiler"
purpose = "building"
paths = ["bin/compile"]
needed = true

[[tool.component]]
id = "workload:*"
name = "The workload {name}"
purpose = "building for it"
paths = ["../../metadata/{band}/{name}"]
repair = "Run `sdk add {name}`."

[[tool.component]]
id = "library"
name = "The library"
purpose = "importing it"
paths = ["lib/v{minor}/library", "$KITS/*/library"]

[[tool.component]]
id = "elsewhere"
name = "Something for another system"
purpose = "nothing here"
paths = ["bin/elsewhere"]
os = ["windows"]
"#;

#[test]
fn components_are_found_in_the_files_and_missing_ones_come_with_advice() {
    use ide_toolchains::components::judge;
    use ide_toolchains::requirements::{
        Constraint, Requirement, RequirementSource, Resolution, Role, resolve,
    };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let full = home.join("managed/10.0.405");
    for file in ["bin/sdk", "bin/lint", "bin/compile"] {
        tool(&full.join(file));
    }
    std::fs::create_dir_all(full.join("lib/v10.0/library")).unwrap();
    // The workloads of band 10.0.400 are this version's; 10.0.100's not.
    for (band, name) in [("10.0.400", "phone"), ("10.0.100", "watch")] {
        std::fs::create_dir_all(home.join("metadata").join(band)).unwrap();
        std::fs::write(home.join("metadata").join(band).join(name), "").unwrap();
    }
    tool(&home.join("managed/9.0.100/bin/sdk"));
    tool(&home.join("plain/8.0.100/bin/sdk"));
    std::fs::create_dir_all(home.join("kits/1/library")).unwrap();

    let probes = Probes::parse(COMPONENTS).unwrap();
    let kits = home.join("kits").display().to_string();
    // No runner: nothing can have been started to find any of this.
    let snapshot = discover(
        &[&probes],
        &host(home, &[("KITS", &kits)]),
        &Options::default(),
    );
    let of = |version: &str| {
        let list = snapshot.of("sdk");
        list.iter()
            .find(|i| i.version.as_deref() == Some(version))
            .unwrap_or_else(|| panic!("{version}: {list:#?}"))
    };
    let states = |version: &str| -> Vec<(String, bool)> {
        let all = of(version).components.iter();
        all.map(|c| (c.id.clone(), c.present)).collect()
    };
    let expect = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
        list.iter().map(|(n, p)| ((*n).to_owned(), *p)).collect()
    };
    assert_eq!(
        states("10.0.405"),
        expect(&[
            ("linter", true),
            ("compiler", true),
            ("workload:phone", true),
            ("library", true)
        ])
    );
    // Without a member, a family lists nothing; the library is one of the
    // kits', which every installation shares.
    assert_eq!(
        states("9.0.100"),
        expect(&[("linter", false), ("compiler", false), ("library", true)])
    );

    // Without the variable nobody can tell whether the library is there.
    let untold = discover(&[&probes], &host(home, &[]), &Options::default());
    let nine = untold
        .of("sdk")
        .iter()
        .find(|i| i.version.as_deref() == Some("9.0.100"));
    assert!(nine.unwrap().components.iter().all(|c| c.id != "library"));

    let ask = |version: &str, components: &[&str]| -> Resolution {
        let mut r = resolve(
            &Requirement {
                tool: "sdk".into(),
                role: Role::Project,
                constraint: Constraint::Exact(version.into()),
                source: RequirementSource::service("a test"),
                architecture: None,
                components: components.iter().map(|c| (*c).to_owned()).collect(),
            },
            &snapshot,
            None,
        );
        judge(&mut r, &probes.set.tools[0].components, Os::Linux);
        assert!(r.chosen().is_some(), "still what runs: {r:#?}");
        r
    };
    let fine = ask("10.0.405", &["linter", "workload:phone"]);
    assert!(fine.problems.is_empty(), "{:#?}", fine.problems);
    assert_eq!(
        ask("10.0.405", &["workload:watch", "docs"]).problems,
        [
            "sdk 10.0.405: Not installed: The workload watch (for building for it). Run `sdk add watch`."
        ]
    );
    // One nobody can check is said, not reported as missing.
    let unknown = ask("10.0.405", &["docs"]);
    assert!(unknown.problems.is_empty() && unknown.explanation.contains("cannot check docs"));
    // The manager's advice names the folder; elsewhere there is none.
    let managed = ask("9.0.100", &["linter"]).problems.join("\n");
    assert!(
        managed.contains("Run `manager add linter --to 9.0.100`."),
        "{managed}"
    );
    assert!(managed.contains("Not installed: The compiler"), "{managed}");
    let plain = ask("8.0.100", &["linter"]).problems.join("\n");
    assert!(
        plain.contains("Not installed: The linter (for linting).")
            && !plain.contains("manager add"),
        "{plain}"
    );
    // Text from a project file never becomes part of advice as it is.
    let odd = ask("10.0.405", &["workload:x`; rm -rf /"]);
    assert!(odd.problems.is_empty(), "{:#?}", odd.problems);
}

#[test]
fn component_probes_are_checked() {
    let bad = |from: &str, to: &str| Probes::parse(&COMPONENTS.replacen(from, to, 1)).unwrap_err();
    assert!(bad("workload:*", "work*load").contains("family"));
    assert!(bad("../../metadata/{band}/{name}", "x").contains("{name}"));
    assert!(bad(r#"purpose = "linting""#, r#"purpose = """#).contains("purpose"));
    assert!(bad(r#"["bin/compile"]"#, "[]").contains("paths"));
}

/// Answers every run the same way.
struct Always(RunOutcome);

impl Runner for Always {
    fn run(&self, _: &Path, _: &[String], _: RunLimits) -> RunOutcome {
        self.0.clone()
    }
}

#[cfg(unix)] // a Unix PATH of temporary folders (see `join_path`)
#[test]
fn a_tool_that_fails_when_run_is_broken_and_one_that_was_not_run_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let outside = dir.path().join("tools");
    tool(&outside.join("python3"));
    let path = join_path(&[&outside]);
    let health = |outcome: RunOutcome| {
        let runner = Always(outcome);
        let options = Options {
            runner: Some(&runner),
            ..Options::default()
        };
        let snap = run(&host(&home, &[("PATH", &path)]), &options);
        let health = snap.of("python")[0].health.clone();
        let broken = snap
            .diagnostics
            .iter()
            .any(|d| d.tool == "python" && d.problem == Problem::Broken);
        assert_eq!(broken, matches!(health, Health::Broken(_)), "and reported");
        health
    };
    let failed = RunOutcome::Done {
        success: false,
        stdout: Vec::new(),
    };
    assert_eq!(
        health(failed),
        Health::Broken("`python3` exited with an error".into())
    );
    // These can pass, so they do not rule the tool out.
    assert_eq!(health(RunOutcome::TimedOut), Health::Ok);
    assert_eq!(
        health(RunOutcome::Failed("too many open files".into())),
        Health::Ok
    );
}
