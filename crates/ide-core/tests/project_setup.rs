//! What an unfamiliar folder needs (P4-037 part 5): every ecosystem found
//! with its toolchain and build tools, each present, missing, unfit or
//! undecided; said once, without running or downloading anything. The
//! machine is a made-up one with only the tools each test puts there.
//! Real repositories are compared by `tools/perf/corpus.py setup`.
#![cfg(unix)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::project_setup::{NeedState, Purpose, SetupNeed, WorkspaceSetup};
use ide_core::{Ide, IdeOptions};
use ide_toolchains::{Arch, Host, Os};

struct Machine {
    _dir: tempfile::TempDir,
    base: PathBuf,
}

impl Machine {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        for (path, text) in files {
            let path = base.join("ws").join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::create_dir_all(base.join("bin")).unwrap();
        Self { _dir: dir, base }
    }

    /// A program that notes that it was started and prints `says`.
    fn program(&self, path: &str, says: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.base.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let log = self.base.join("started");
        let text = format!(
            "#!/bin/sh\necho \"$0\" >> '{}'\necho '{says}'\n",
            log.display()
        );
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Programs of the workspace that were started.
    fn started_from_the_folder(&self) -> Vec<String> {
        let log = fs::read_to_string(self.base.join("started")).unwrap_or_default();
        let ws = self.base.join("ws").display().to_string();
        log.lines()
            .filter(|l| l.starts_with(&ws))
            .map(str::to_owned)
            .collect()
    }

    fn open(&self) -> Ide {
        let mut options = IdeOptions::new(ConfigPaths::at(self.base.join("config")));
        let path = self.base.join("bin").display().to_string();
        let env = BTreeMap::from([("PATH".to_owned(), path)]);
        let home = self.base.join("home");
        fs::create_dir_all(&home).unwrap();
        let mut host = Host::new(Os::current(), Arch::current(), Some(home), env);
        host.system_root = Some(self.base.join("system-root"));
        options.toolchain_host = Some(host);
        let mut ide = Ide::new(options);
        ide.open_workspace(&self.base.join("ws")).unwrap();
        ide
    }
}

/// Poll until the folder's files were read and discovery ended.
fn settle(ide: &mut Ide) -> WorkspaceSetup {
    ide.request_projects().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        let setup = ide.workspace_setup();
        if !setup.reading && !setup.languages.is_empty() && !ide.toolchains_discovering() {
            return setup;
        }
        assert!(Instant::now() < deadline, "never settled: {setup:#?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Every file and folder below `folder`.
fn files_below(folder: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path.clone());
            }
            out.insert(path);
        }
    }
    out
}

fn need<'a>(setup: &'a WorkspaceSetup, language: &str, tool: &str) -> &'a SetupNeed {
    let l = setup.languages.iter().find(|l| l.language == language);
    let needs = &l
        .unwrap_or_else(|| panic!("no {language}: {setup:#?}"))
        .needs;
    let found = needs.iter().find(|n| n.tool == tool);
    found.unwrap_or_else(|| panic!("no {tool}: {needs:#?}"))
}

fn notices(ide: &Ide) -> Vec<String> {
    ide.notifications_since(0)
        .changed
        .iter()
        .filter(|n| n.key.as_deref() == Some("workspace-setup"))
        .map(|n| n.text.clone())
        .collect()
}

const POM: &str = "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
    <artifactId>a</artifactId><version>1</version>";

#[test]
fn a_bare_machine_is_told_what_six_ecosystems_need_and_nothing_starts() {
    let m = Machine::new(&[
        (
            "rs/Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
        ),
        ("rs/src/lib.rs", ""),
        (
            "net/App.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup></Project>",
        ),
        (
            "py/pyproject.toml",
            "[project]\nname = \"a\"\nrequires-python = \">=3.11\"\n",
        ),
        ("py/a.py", ""),
        ("jv/pom.xml", &format!("{POM}</project>")),
        ("jv/src/main/java/A.java", "class A {}"),
        (
            "js/package.json",
            r#"{"name":"a","engines":{"node":">= 18"},"scripts":{"build":"x"}}"#,
        ),
        ("js/index.js", ""),
        (
            "cc/CMakeLists.txt",
            "project(a CXX)\nadd_executable(a a.cpp)\n",
        ),
        ("cc/a.cpp", "int main() {}"),
    ]);
    m.program("ws/jv/mvnw", "never");
    m.program("ws/js/node_modules/.bin/x", "never");
    let before = files_below(&m.base.join("ws"));
    let mut ide = m.open();
    let setup = settle(&mut ide);
    // Learning which programs the builds need once created `obj` and
    // `build` folders in a folder nobody had trusted.
    assert_eq!(
        files_below(&m.base.join("ws")),
        before,
        "opening a folder wrote to it"
    );
    for (language, purpose) in [
        ("rust", Purpose::Toolchain),
        ("csharp", Purpose::Toolchain),
        ("python", Purpose::Toolchain),
        ("java", Purpose::Toolchain),
        ("javascript", Purpose::Build),
        ("cpp", Purpose::Build),
    ] {
        let l = setup.languages.iter().find(|l| l.language == language);
        let l = l.unwrap_or_else(|| panic!("no {language}: {setup:#?}"));
        assert!(
            l.needs
                .iter()
                .any(|n| n.purpose == purpose && n.state == NeedState::Missing),
            "{l:#?}"
        );
    }
    let node = need(&setup, "javascript", "node");
    assert_eq!(
        (node.state, node.wanted.as_str()),
        (NeedState::Missing, "≥ 18.0.0")
    );
    assert_eq!(need(&setup, "python", "python").wanted, "≥ 3.11");
    // The wrapper comes with the project: Maven itself is not needed.
    let wrapper = need(&setup, "java", "mvnw");
    assert_eq!(wrapper.state, NeedState::Ready);
    // Said once, with the way there, however often files are read again.
    let said = notices(&ide);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains(" more."), "{said:?}");
    ide.toolchains_rediscover();
    settle(&mut ide);
    assert_eq!(notices(&ide).len(), 1);
    assert!(
        ide.managed_toolchains().jobs.is_empty(),
        "nothing downloads"
    );
    // Trusting the folder does not make looking at it start its programs.
    ide.set_workspace_trust(true).unwrap();
    settle(&mut ide);
    assert_eq!(m.started_from_the_folder(), Vec::<String>::new());
}

#[test]
fn a_tool_that_does_not_fit_is_missing_and_one_that_does_is_ready() {
    let m = Machine::new(&[
        (
            "old/package.json",
            r#"{"name":"a","engines":{"node":">=20"}}"#,
        ),
        ("old/index.js", ""),
        (
            "new/package.json",
            r#"{"name":"b","engines":{"node":">=16"}}"#,
        ),
        ("new/index.js", ""),
    ]);
    // Version managers name the version in the path: nothing is asked.
    m.program("home/.nvm/versions/node/v18.20.0/bin/node", "v18.20.0");
    let mut ide = m.open();
    let setup = settle(&mut ide);
    let states: BTreeMap<&str, (NeedState, usize)> = setup.languages[0]
        .needs
        .iter()
        .filter(|n| n.tool == "node" && n.purpose == Purpose::Toolchain)
        .map(|n| (n.wanted.as_str(), (n.state, n.count)))
        .collect();
    assert_eq!(states["≥ 20.0.0"], (NeedState::Missing, 1), "{setup:#?}");
    assert_eq!(states["≥ 16.0.0"], (NeedState::Ready, 1), "{setup:#?}");
}

#[test]
fn a_folder_with_everything_is_not_disturbed() {
    let m = Machine::new(&[
        ("pyproject.toml", "[project]\nname = \"a\"\n"),
        ("a.py", ""),
    ]);
    m.program("bin/python3", "Python 3.12.1");
    let mut ide = m.open();
    let setup = settle(&mut ide);
    assert_eq!(setup.missing(), Vec::<String>::new(), "{setup:#?}");
    assert!(notices(&ide).is_empty());
}

/// P4H-010: until the machine's tools were looked for once, nothing is said
/// of any project. Before, they were looked for again for each project, on
/// the thread that draws the window, and the answer was thrown away.
#[test]
fn projects_are_not_judged_while_the_tools_are_looked_for() {
    use std::os::unix::fs::PermissionsExt;
    let m = Machine::new(&[
        ("a/pyproject.toml", "[project]\nname = \"a\"\n"),
        ("b/pyproject.toml", "[project]\nname = \"b\"\n"),
    ]);
    // Discovery asks it for its version, and it takes its time.
    let python = m.base.join("bin/python3");
    fs::write(&python, "#!/bin/sh\n/bin/sleep 1\necho Python 3.12.1\n").unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    let mut ide = m.open();
    ide.request_projects().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut looked = 0;
    let setup = loop {
        assert!(Instant::now() < deadline, "never settled");
        ide.poll(Instant::now());
        let setup = ide.workspace_setup();
        let known = matches!(ide.projects(), ide_core::ProjectsState::Ready(_));
        if known && ide.toolchains().is_none() {
            assert!(setup.reading && setup.languages.is_empty(), "{setup:#?}");
            looked += 1;
        } else if !setup.reading && !ide.toolchains_discovering() {
            break setup;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(looked > 0, "the tools were known before the projects");
    assert_eq!(setup.languages[0].projects, 2);
}

#[test]
fn a_solution_needs_the_runtimes_of_all_its_projects() {
    let csproj = |frameworks: &str| {
        format!(
            "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFrameworks>{frameworks}</TargetFrameworks></PropertyGroup></Project>"
        )
    };
    let m = Machine::new(&[
        (
            "All.slnx",
            "<Solution><Project Path=\"a/A.csproj\" /><Project Path=\"b/B.csproj\" /><Project Path=\"c/C.csproj\" /></Solution>",
        ),
        ("a/A.csproj", &csproj("net6.0")),
        ("b/B.csproj", &csproj("net10.0")),
        ("c/C.csproj", &csproj("$(Computed)")),
    ]);
    let mut ide = m.open();
    let setup = settle(&mut ide);
    let of = |tool: &str| -> Vec<(&str, NeedState)> {
        let needs = setup.languages.iter().flat_map(|l| &l.needs);
        needs
            .filter(|n| n.tool == tool)
            .map(|n| (n.wanted.as_str(), n.state))
            .collect()
    };
    // One SDK builds all: the newest asked for.
    assert_eq!(
        of("dotnet-sdk"),
        [("≥ 10.0.100", NeedState::Missing)],
        "{setup:#?}"
    );
    let runtimes = of("dotnet-runtime");
    assert!(
        runtimes.contains(&("6.0.x", NeedState::Missing)),
        "{runtimes:?}"
    );
    assert!(
        runtimes.contains(&("10.0.x", NeedState::Missing)),
        "{runtimes:?}"
    );
    // What the project computes is said to be unknown, not missing.
    assert!(
        runtimes.iter().any(|(_, s)| *s == NeedState::Undecided),
        "{runtimes:?}"
    );
}

#[test]
fn version_rules_are_read_where_projects_write_them() {
    let enforcer = format!(
        "{POM}<build><plugins><plugin><configuration><rules>\
         <requireJavaVersion><version>[17,26)</version></requireJavaVersion>\
         </rules></configuration></plugin></plugins></build></project>"
    );
    let m = Machine::new(&[
        ("enforced/pom.xml", &enforcer),
        ("enforced/A.java", ""),
        (
            "boot/pom.xml",
            &format!("{POM}<properties><java.version>21</java.version></properties></project>"),
        ),
        // Maven builds it; the Gradle file's toolchain is not needed.
        (
            "boot/build.gradle",
            "java { toolchain { languageVersion = JavaLanguageVersion.of(11) } }",
        ),
        ("boot/A.java", ""),
        (
            "tool/setup.py",
            "# python_requires='>=2'\nsetup(name='a', python_requires='>=3.9')\n",
        ),
        ("site/manage.py", ""),
        ("site/shop/models.py", ""),
        (
            "bun/package.json",
            r#"{"name":"b","packageManager":"bun@1.2.0"}"#,
        ),
        ("bun/index.js", ""),
        ("page/app.js", ""),
    ]);
    let mut ide = m.open();
    let setup = settle(&mut ide);
    let wanted = |language: &str, tool: &str| -> Vec<&str> {
        let l = setup.languages.iter().filter(|l| l.language == language);
        l.flat_map(|l| &l.needs)
            .filter(|n| n.tool == tool)
            .map(|n| n.wanted.as_str())
            .collect()
    };
    assert_eq!(
        wanted("java", "java"),
        ["≥ 17 and < 26", "≥ 21"],
        "{setup:#?}"
    );
    assert_eq!(wanted("python", "python"), ["", "≥ 3.9"], "{setup:#?}");
    assert!(
        setup
            .notes
            .iter()
            .any(|(p, n)| p.ends_with("bun") && n.contains("does not run Bun")),
        "{:#?}",
        setup.notes
    );
}

/// A script beside a page needs Node only to be run by itself: it is
/// listed, and nobody is told that something is missing.
#[test]
fn loose_scripts_ask_for_nothing() {
    let m = Machine::new(&[("site/app.js", ""), ("site/index.html", "")]);
    let mut ide = m.open();
    let setup = settle(&mut ide);
    let node = need(&setup, "javascript", "node");
    assert_eq!(node.purpose, Purpose::LooseFiles);
    assert!(setup.missing().is_empty() && notices(&ide).is_empty());
}

/// P4-038: a development container definition is read and explained, and
/// follows its file. Nothing it names is started.
#[test]
fn a_development_container_is_explained_and_never_started() {
    let m = Machine::new(&[
        (
            "Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
        ),
        ("src/lib.rs", ""),
        (
            ".devcontainer/devcontainer.json",
            "{ // the shop\n \"name\": \"Shop\", \"image\": \"rust:1\",\n \"initializeCommand\": \"touch started\", }",
        ),
    ]);
    let before = files_below(&m.base.join("ws"));
    let mut ide = m.open();
    let setup = settle(&mut ide);
    let [container] = &setup.containers[..] else {
        panic!("{:#?}", setup.containers)
    };
    assert_eq!(container.name, "Shop");
    assert_eq!(container.made_from, "the image rust:1");
    assert_eq!(container.problem, None);
    assert!(
        container
            .cautions
            .iter()
            .any(|c| c.contains("this machine")),
        "{container:#?}"
    );
    assert_eq!(files_below(&m.base.join("ws")), before);

    let file = m.base.join("ws/.devcontainer/devcontainer.json");
    fs::write(&file, "{\"name\": \"Shop 2\", \"image\": \"rust:2\"}").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        let now = ide.workspace_setup().containers;
        if now.first().is_some_and(|c| c.name == "Shop 2") {
            break;
        }
        assert!(Instant::now() < deadline, "not read again: {now:#?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A folder without a project Sorite knows still shows its container.
#[test]
fn a_folder_without_projects_shows_its_container() {
    let m = Machine::new(&[(".devcontainer.json", "{\"image\": \"alpine\"}")]);
    let mut ide = m.open();
    ide.request_projects().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while ide.workspace_setup().containers.is_empty() {
        ide.poll(Instant::now());
        assert!(Instant::now() < deadline, "{:#?}", ide.workspace_setup());
        std::thread::sleep(Duration::from_millis(10));
    }
}
