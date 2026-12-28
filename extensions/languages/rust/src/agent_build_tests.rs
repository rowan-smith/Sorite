//! What decides the code a Cargo build runs, from folders laid out like
//! real ones. The builds themselves run in `ide-core`'s
//! `agent_builds_real.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_language_api::build_definition::{BuildCodeKind, BuildVariables};
use ide_language_api::prelude::*;

use super::*;

struct Machine {
    dir: tempfile::TempDir,
    vars: BTreeMap<String, String>,
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// A workspace `w` with a program, a build script, a procedural macro and a
/// plain library, a rustup with two toolchains, and an outer folder.
fn machine() -> Machine {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let w = base.join("w");
    write(
        &w,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\n[workspace.dependencies]\nshared = { path = \"crates/shared\" }\n",
    );
    write(
        &w,
        "Cargo.lock",
        "version = 4\n[[package]]\nname = \"x\"\nversion = \"1.0.0\"\nsource = \"registry+https://example.org\"\n",
    );
    write(
        &w,
        "crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nderive = { path = \"../derive\" }\nshared.workspace = true\n",
    );
    write(&w, "crates/app/src/main.rs", "fn main() {}");
    write(
        &w,
        "crates/app/build.rs",
        "mod helper;\nfn main() { println!(\"cargo:rerun-if-changed=x\"); include_str!(\"schema.txt\"); }",
    );
    write(&w, "crates/app/helper.rs", "pub fn f() {}");
    write(&w, "crates/app/schema.txt", "a");
    write(
        &w,
        "crates/derive/Cargo.toml",
        "[package]\nname = \"derive\"\nversion = \"0.1.0\"\n[lib]\nproc-macro = true\n[dependencies]\nparts = { path = \"../../../outside/parts\" }\n",
    );
    write(&w, "crates/derive/src/lib.rs", "// macros");
    write(
        &w,
        "crates/shared/Cargo.toml",
        "[package]\nname = \"shared\"\nversion = \"0.1.0\"\n",
    );
    write(&w, "crates/shared/src/lib.rs", "// ordinary");
    write(
        &base,
        "outside/parts/Cargo.toml",
        "[package]\nname = \"parts\"\nversion = \"0.1.0\"\n",
    );
    write(&base, "outside/parts/src/lib.rs", "// used by the macro");
    for name in ["cargo", "rustc", "rustup"] {
        write(&base, &format!("bin/{}", exe(name)), "launcher");
    }
    for toolchain in ["stable-host", "1.90-host"] {
        for name in ["cargo", "rustc"] {
            write(
                &base,
                &format!("rustup/toolchains/{toolchain}/bin/{}", exe(name)),
                toolchain,
            );
        }
    }
    write(
        &base,
        "rustup/settings.toml",
        "default_toolchain = \"stable\"\ndefault_host_triple = \"host\"\n",
    );
    std::fs::create_dir_all(base.join("cargo-home")).unwrap();
    let text = |p: &str| base.join(p).to_str().unwrap().to_owned();
    let vars = BTreeMap::from([
        ("PATH".into(), text("bin")),
        ("RUSTUP_HOME".into(), text("rustup")),
        ("CARGO_HOME".into(), text("cargo-home")),
    ]);
    Machine { dir, vars }
}

impl Machine {
    fn base(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }
    fn root(&self) -> PathBuf {
        self.base().join("w")
    }
    fn project(&self) -> ProjectDescriptor {
        let snapshot = WorkspaceSnapshot::scan(
            &self.root(),
            &SnapshotLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
        crate::providers::CargoProjects::new()
            .discover_projects(&snapshot, &CancelToken::default())
            .unwrap()
            .remove(0)
    }
    fn build(&self, program: &str) -> Result<AgentBuild, ProviderError> {
        let get = |name: &str| self.vars.get(name).cloned();
        build(
            &self.project(),
            &self.root().join(program),
            &self.own(),
            &BuildVariables(&get),
        )
    }
    /// The folder of the agent's own that it is built in.
    fn own(&self) -> PathBuf {
        self.base().join("own")
    }
    fn why(&self, program: &str) -> String {
        self.build(program).unwrap_err().to_string()
    }
    fn app(&self) -> AgentBuild {
        self.build(&format!("target/debug/{}", exe("app"))).unwrap()
    }
    /// The files named, relative to the folder all lies in.
    fn files(&self) -> Vec<String> {
        let base = self.base();
        self.app()
            .definition
            .files
            .iter()
            .map(|f| {
                f.strip_prefix(&base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect()
    }
}

#[test]
fn the_files_that_decide_what_runs_are_named_and_ordinary_sources_are_not() {
    let m = machine();
    assert_eq!(
        m.files(),
        [
            // Needed by a procedural macro, so it runs at build time.
            "outside/parts/Cargo.toml",
            "outside/parts/src/lib.rs",
            "rustup/settings.toml",
            "w/Cargo.lock",
            "w/Cargo.toml",
            "w/crates/app/Cargo.toml",
            "w/crates/app/build.rs",
            "w/crates/app/helper.rs",
            "w/crates/app/schema.txt",
            "w/crates/derive/Cargo.toml",
            "w/crates/derive/src/lib.rs",
            "w/crates/shared/Cargo.toml",
        ]
    );
    let built = m.app();
    let code: Vec<_> = built
        .definition
        .code
        .iter()
        .map(|c| (c.kind, c.name.as_str()))
        .collect();
    assert_eq!(
        code,
        [
            (BuildCodeKind::Script, "app"),
            (BuildCodeKind::CompilerPlugin, "derive")
        ]
    );
    assert_eq!(built.definition.external_packages, Some(1));
}

#[test]
fn a_library_a_build_script_needs_counts_with_all_its_files() {
    let m = machine();
    write(
        &m.root(),
        "crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[target.'cfg(unix)'.build-dependencies]\nshared.workspace = true\n",
    );
    assert!(m.files().contains(&"w/crates/shared/src/lib.rs".into()));
}

#[test]
fn a_local_package_in_place_of_a_downloaded_one_counts_with_all_its_files() {
    let m = machine();
    write(
        &m.root(),
        ".cargo/config.toml",
        "[patch.crates-io]\nx = { path = \"crates/shared\" }\n",
    );
    let files = m.files();
    assert!(files.contains(&"w/crates/shared/src/lib.rs".into()));
    assert!(files.contains(&"w/.cargo/config.toml".into()));
}

#[test]
fn configuration_counts_wherever_cargo_reads_it() {
    let m = machine();
    write(&m.base(), ".cargo/config.toml", "include = \"more.toml\"\n");
    write(&m.base(), ".cargo/more.toml", "[env]\nA = \"1\"\n");
    write(&m.base(), "cargo-home/config.toml", "");
    let files = m.files();
    for file in [
        ".cargo/config.toml",
        ".cargo/more.toml",
        "cargo-home/config.toml",
    ] {
        assert!(files.contains(&file.to_owned()), "{file}: {files:?}");
    }
    write(&m.base(), ".cargo/config.toml", "include = \"gone.toml\"\n");
    assert!(m.why("target/debug/app").contains("gone.toml"));
}

#[test]
fn programs_around_the_compiler_are_named_with_the_setting_that_chose_them() {
    let mut m = machine();
    write(&m.root(), &format!("tools/{}", exe("wrap")), "w");
    write(
        &m.root(),
        ".cargo/config.toml",
        &format!("[build]\nrustc-wrapper = \"tools/{}\"\n", exe("wrap")),
    );
    let built = m.app();
    assert_eq!(
        built.definition.programs["build.rustc-wrapper"],
        m.root().join("tools").join(exe("wrap"))
    );
    assert!(
        built
            .definition
            .code
            .iter()
            .any(|c| c.kind == BuildCodeKind::Wrapper && c.name == "build.rustc-wrapper")
    );
    // A variable wins over the file, as in Cargo.
    write(&m.base(), &format!("bin/{}", exe("other")), "o");
    m.vars.insert("RUSTC_WRAPPER".into(), "other".into());
    let built = m.app();
    assert!(built.definition.programs.contains_key("RUSTC_WRAPPER"));
    // One that is not there is not passed over.
    m.vars.insert("RUSTC_WRAPPER".into(), "nowhere".into());
    assert!(m.why("target/debug/app").contains("nowhere"));
}

#[test]
fn the_toolchains_own_cargo_runs_and_not_rustups_launcher() {
    let mut m = machine();
    let toolchain = |name: &str| m.base().join("rustup/toolchains").join(name).join("bin");
    let stable = toolchain("stable-host");
    let pinned = toolchain("1.90-host");
    let plan = m.app().plan.invocation;
    assert_eq!(plan.program, stable.join(exe("cargo")));
    assert_eq!(
        plan.env["RUSTC"],
        stable.join(exe("rustc")).to_str().unwrap()
    );
    assert_eq!(plan.env["RUSTUP_AUTO_INSTALL"], "0");
    assert_eq!(
        std::env::split_paths(&plan.env["PATH"]).next().unwrap(),
        stable
    );
    write(
        &m.root(),
        "rust-toolchain.toml",
        "[toolchain]\nchannel = \"1.90\"\n",
    );
    assert_eq!(m.app().plan.invocation.program, pinned.join(exe("cargo")));
    assert!(m.files().contains(&"w/rust-toolchain.toml".into()));
    write(
        &m.root(),
        "rust-toolchain.toml",
        "[toolchain]\nchannel = \"1.91\"\n",
    );
    assert!(
        m.why("target/debug/app")
            .contains("rustup toolchain install 1.91")
    );
    m.vars.insert("RUSTUP_TOOLCHAIN".into(), "stable".into());
    assert_eq!(m.app().plan.invocation.program, stable.join(exe("cargo")));
}

#[test]
fn the_command_builds_the_launched_program_and_nothing_else() {
    let mut m = machine();
    let own = m.own();
    let to = |start: &str| {
        format!(
            "{start} --message-format=json --target-dir {}",
            own.display()
        )
    };
    // The package by its place: others can have its name.
    let folder = m.root().join("crates/app");
    // As Cargo writes it, without the long form of Windows.
    let place = ide_language_api::uri::strip_verbatim_prefix(folder.to_str().unwrap());
    let place = place.replace('\\', "/");
    let place = format!("file:///{}#app", place.trim_start_matches('/'));
    let args = |b: AgentBuild| {
        let args = b.plan.invocation.args.join(" ");
        assert!(args.contains(&place), "{args}");
        args.replace(&place, "PLACE")
    };
    assert_eq!(args(m.app()), to("build --frozen -p PLACE --bin app"));
    let built = m.build(&format!("target/release/{}", exe("app"))).unwrap();
    assert_eq!((built.target.as_str(), built.kind.as_str()), ("app", "bin"));
    // Never the person's own output folder.
    assert_eq!(built.output, own);
    assert_eq!(built.program, own.join("release").join(exe("app")));
    assert_eq!(built.plan.invocation.env["CARGO_INCREMENTAL"], "0");
    assert_eq!(
        args(built),
        to("build --frozen -p PLACE --bin app --profile release")
    );
    for (program, why) in [
        ("target/debug/other", "no package"),
        ("target/debug/deps/app-1", "not where"),
        ("target/--x/app", "not where"),
        ("elsewhere/app", "not where"),
        ("target/debug/../../elsewhere/app", "not where"),
    ] {
        let program = if cfg!(windows) {
            format!("{program}.exe")
        } else {
            program.to_owned()
        };
        assert!(m.why(&program).contains(why), "{program}");
    }
    // The configuration's own output folder and target.
    let out = m.base().join("out");
    m.vars
        .insert("CARGO_TARGET_DIR".into(), out.to_str().unwrap().into());
    m.vars
        .insert("CARGO_BUILD_TARGET".into(), "some-triple".into());
    assert!(m.why("target/debug/app").contains("not where"));
    let program = out.join("some-triple/debug").join(exe("app"));
    let built = m.build(program.to_str().unwrap()).unwrap();
    assert_eq!(
        built.program,
        m.own().join("some-triple/debug").join(exe("app"))
    );
}

#[test]
fn what_is_not_understood_is_refused() {
    let m = machine();
    std::fs::remove_file(m.root().join("Cargo.lock")).unwrap();
    assert!(m.why("target/debug/app").contains("Cargo.lock"));
    let m = machine();
    write(
        &m.root(),
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/**\"]\n",
    );
    assert!(m.why("target/debug/app").contains("not understood"));
    let m = machine();
    write(&m.root(), ".cargo/config.toml", "include = 3\n");
    assert!(m.why("target/debug/app").contains("not understood"));
    let m = machine();
    write(&m.root(), "crates/derive/Cargo.toml", "not toml");
    assert!(m.why("target/debug/app").contains("cannot be read"));
}

#[test]
fn agent_tests_download_nothing_either() {
    let m = machine();
    let get = |name: &str| m.vars.get(name).cloned();
    let run = test_run(
        &m.project(),
        Some(&TestRequest::Run(TestSelection::All)),
        &BuildVariables(&get),
    )
    .unwrap();
    assert_eq!(run.plan.invocation.args[..2], ["test", "--frozen"]);
    assert!(!run.definition.files.is_empty());
}

#[test]
fn the_coverage_tool_is_one_of_the_programs_of_a_test_run() {
    let m = machine();
    let own = format!("cargo-home/bin/{}", exe("cargo-llvm-cov"));
    let data = format!(
        "rustup/toolchains/stable-host/lib/rustlib/host/bin/{}",
        exe("llvm-profdata")
    );
    write(&m.base(), &own, "tool");
    write(&m.base(), &data, "tool");
    let get = |name: &str| m.vars.get(name).cloned();
    for request in [
        None,
        Some(TestRequest::Coverage {
            selection: TestSelection::All,
            folder: m.base().join("report"),
        }),
    ] {
        let run = test_run(&m.project(), request.as_ref(), &BuildVariables(&get)).unwrap();
        let programs: Vec<_> = run.definition.programs.values().collect();
        for tool in [&own, &data] {
            assert!(programs.contains(&&m.base().join(tool)), "{programs:?}");
        }
    }
}

#[test]
fn inputs_are_read_as_cargo_writes_them() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("a b").join(exe("app"));
    let escaped = program.to_str().unwrap().replace(' ', "\\ ");
    write(
        dir.path(),
        "a b/app.d",
        &format!("{escaped}: /x/src/main.rs /y\\ z/lib.rs\n"),
    );
    assert_eq!(
        inputs(&program).unwrap().files,
        [
            PathBuf::from("/x/src/main.rs"),
            PathBuf::from("/y z/lib.rs")
        ]
    );
    // Another program's list, and none.
    write(dir.path(), "a b/app.d", "/other: /x\n");
    assert_eq!(inputs(&program), None);
    assert_eq!(inputs(&dir.path().join("none")), None);
    // Names relative to a folder nobody knows here.
    write(
        dir.path(),
        "a b/app.d",
        &format!("{escaped}: src/main.rs /y/lib.rs\n"),
    );
    assert_eq!(inputs(&program), None);
}

#[test]
fn what_decides_how_a_program_is_built_is_looked_for_up_to_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "Cargo.toml", "[workspace]\n");
    write(root, "app/Cargo.toml", "[package]\n");
    write(root, "app/src/main.rs", "fn main() {}\n");
    let found = definition_of(&[root.join("app/src/main.rs")]);
    for name in [
        "Cargo.toml",
        "app/Cargo.toml",
        // Neither exists: one that appears counts.
        "app/build.rs",
        ".cargo/config.toml",
    ] {
        assert!(found.contains(&root.join(name)), "{name}");
    }
}

/// The second review's R4: a folder can stand for any program or library.
#[test]
fn folders_of_programs_and_libraries_in_the_project_are_refused() {
    for settings in [
        "[build]\nrustflags = [\"-Clink-arg=-Btools\"]\n",
        "[build]\nrustflags = [\"-C\", \"link-args=-B tools\"]\n",
        "[build]\nrustflags = [\"-Ltools\"]\n",
        "[build]\nrustflags = [\"-L\", \"native=tools\", \"-lstart\"]\n",
        "[build]\nrustflags = [\"-Clink-arg=-Ltools\"]\n",
        "[build]\nrustflags = [\"-Clink-arg=-Wl,-rpath,tools\"]\n",
        "[build]\nrustflags = [\"-Clink-arg=-Wl,-L,tools\"]\n",
        "[build]\nrustflags = [\"-Clink-arg=--sysroot=tools\"]\n",
        "[env]\nCOMPILER_PATH = { value = \"tools\", relative = true }\n",
        "[env]\nGCC_EXEC_PREFIX = \"tools/\"\n",
        "[env]\nLIBRARY_PATH = \"tools\"\n",
        "[env]\nCFLAGS = \"-O2 -Btools\"\n",
        "[target.x86_64-unknown-linux-gnu.z]\nrustc-link-search = [\"tools\"]\n",
        "[target.x86_64-unknown-linux-gnu.z]\nrustc-flags = \"-L tools -l z\"\n",
    ] {
        let m = machine();
        write(&m.root(), "tools/ld", "l");
        write(&m.root(), ".cargo/config.toml", settings);
        let built = m.build(&format!("target/debug/{}", exe("app")));
        assert!(built.is_err(), "{settings}");
    }
}

#[test]
fn ordinary_flags_and_folders_are_not_refused() {
    let elsewhere = if cfg!(windows) {
        "C:/libs"
    } else {
        "/opt/libs"
    };
    for settings in [
        format!("[build]\nrustflags = [\"-L\", \"native={elsewhere}\", \"-lz\"]\n"),
        "[build]\nrustflags = [\"-Clink-arg=-Wl,-Bstatic\", \"-Clink-arg=-Wl,-rpath,$ORIGIN\"]\n".into(),
        "[build]\nrustflags = [\"-Ctarget-cpu=native\", \"-Clink-arg=-fPIC\", \"-Clink-arg=-lm\"]\n".into(),
        "[env]\nCFLAGS = \"-O2 -Wall -Iinclude\"\nNAME = \"value\"\n".into(),
    ] {
        let m = machine();
        write(&m.root(), ".cargo/config.toml", &settings);
        let built = m.build(&format!("target/debug/{}", exe("app")));
        assert!(built.is_ok(), "{settings}: {:?}", built.err());
    }
    // A folder a variable names is compared, file by file.
    let m = machine();
    write(&m.root(), "assets/deep/gen.sh", "g");
    write(
        &m.root(),
        ".cargo/config.toml",
        "[env]\nASSETS = { value = \"assets\", relative = true }\n",
    );
    assert!(m.files().contains(&"w/assets/deep/gen.sh".into()));
    // Also when the variable has a tool's name in it, or lists several.
    for variable in [
        "CMAKE_PREFIX_PATH = { value = \"assets\", relative = true }",
        "PROTOC_INCLUDE = \"assets\"",
        "CMAKE_PREFIX_PATH = \"none;assets\"",
        "CC_ROOT = { value = \"assets/deep\", relative = true }",
    ] {
        write(
            &m.root(),
            ".cargo/config.toml",
            &format!("[env]\n{variable}\n"),
        );
        assert!(
            m.files().contains(&"w/assets/deep/gen.sh".into()),
            "{variable}"
        );
    }
}

#[test]
fn a_tool_that_is_not_there_yet_is_refused() {
    let m = machine();
    for (variable, refused) in [
        ("CC = \"tools/cc\"", true),
        ("CC = \"ccache tools/cc\"", true),
        ("CMAKE_PREFIX_PATH = \"tools/a;tools/b\"", true),
        ("CC = \"no-such-compiler -O2\"", false),
        ("CC = \"/no/such/compiler\"", false),
        ("NOTE = \"tools/cc\"", false),
    ] {
        write(
            &m.root(),
            ".cargo/config.toml",
            &format!("[env]\n{variable}\n"),
        );
        let built = m.build(&format!("target/debug/{}", exe("app")));
        assert_eq!(built.is_err(), refused, "{variable}: {:?}", built.err());
    }
}

/// Cargo's own escapes are left to Cargo: versions differ in them.
#[cfg(unix)]
#[test]
fn a_package_is_named_by_its_place() {
    let named = |folder: &str| spec(Path::new(folder), "app");
    assert_eq!(named("/a b/x").as_deref(), Some("file:///a b/x#app"));
    assert_eq!(
        named("/50%/a#b/c?\\d").as_deref(),
        Some("file:///50%25/a%23b/c%3F%5Cd#app")
    );
    assert_eq!(named("/a\nb"), None);
}

#[cfg(windows)]
#[test]
fn a_package_is_named_by_its_place() {
    let named = |folder: &str| spec(Path::new(folder), "app");
    let expected = Some("file:///C:/a b/x#app");
    assert_eq!(named(r"C:\a b\x").as_deref(), expected);
    assert_eq!(named(r"\\?\C:\a b\x").as_deref(), expected);
    assert_eq!(
        named(r"\\server\share\x").as_deref(),
        Some("file://server/share/x#app")
    );
}

/// Anything in a linker's place can hand back what it linked before.
#[test]
fn only_known_linkers_outside_the_project_are_linkers() {
    let root = Path::new("/w");
    let known = |path: &str| crate::cargo_programs::is_linker(root, Path::new(path));
    for name in [
        "cc",
        "clang-18",
        "aarch64-linux-gnu-gcc",
        "x86_64-linux-gnu-gcc-13",
        "ld.lld",
        "ld.mold",
        "ld.gold",
        "gold",
        "bfd",
        "LINK.EXE",
        "rust-lld",
        "clang++",
    ] {
        assert!(known(&format!("/usr/bin/{name}")), "{name}");
    }
    for path in ["/usr/bin/cached-link", "/usr/bin/mygcc", "/w/tools/gcc"] {
        assert!(!known(path), "{path}");
    }
}

#[test]
fn a_toolchain_that_is_asked_for_by_folder_or_day_has_to_be_that_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let stable = root.join("toolchains/stable-x/bin/rustc");
    let nightly = root.join("toolchains/nightly-2024-01-01-x/bin/rustc");
    assert!(as_asked(root, &stable).is_ok());
    write(root, "rust-toolchain", "nightly-2024-01-01\n");
    assert!(as_asked(root, &stable).is_err());
    assert!(as_asked(root, &nightly).is_ok());
    // Sorite compares versions and channels itself.
    write(root, "rust-toolchain", "1.97.0-x86_64-unknown-linux-gnu\n");
    assert!(as_asked(root, &stable).is_ok());
    std::fs::remove_file(root.join("rust-toolchain")).unwrap();
    write(
        root,
        "rust-toolchain.toml",
        "[toolchain]\npath = \"toolchains/stable-x\"\n",
    );
    assert!(as_asked(root, &stable).is_ok());
    assert!(as_asked(root, &nightly).is_err());
}

/// A package inside another one is built without the outer one's manifest.
#[test]
fn only_the_nearest_manifest_of_a_source_is_one_the_build_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "outer/Cargo.toml", "[package]\n");
    write(root, "outer/inner/Cargo.toml", "[package]\n");
    write(root, "outer/inner/src/lib.rs", "");
    let sources = [root.join("outer/inner/src/lib.rs")];
    assert_eq!(
        packages_of(&sources),
        BTreeSet::from([root.join("outer/inner").as_path()])
    );
    // One that comes or goes further out can still count.
    assert!(definition_of(&sources).contains(&root.join("outer/Cargo.toml")));
}
