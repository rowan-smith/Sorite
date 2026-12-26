//! Sorite-managed installations in the session (task 013C): a download
//! needs a confirmation or remembered consent for its source, runs as a
//! job with progress, and the installed tool is then found by discovery
//! with the `managed` origin; consent can be revoked; removal is a job
//! too. The network is a loopback fixture standing in for an https host.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::toolchain_install::{JobAction, ManagedOptions};
use ide_core::{Ide, IdeOptions};
use ide_toolchains::install::Platform;
use ide_toolchains::install::catalogue::Catalogue;
use ide_toolchains::install::fetch::HttpFetcher;
use ide_toolchains::install::store::Layout;
use ide_toolchains::{Arch, Host, Origin, Os};
use sha2::Digest;

fn node_archive() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let gz = flate2::write::GzEncoder::new(&mut out, flate2::Compression::default());
        let mut b = tar::Builder::new(gz);
        for (name, body) in [
            ("node-v26.0.0-x/bin/node", "#!/bin/sh\necho v26.0.0\n"),
            ("node-v26.0.0-x/lib/readme", "managed"),
        ] {
            let mut h = tar::Header::new_gnu();
            h.set_path(name).unwrap();
            h.set_mode(0o755);
            h.set_size(body.len() as u64);
            h.set_cksum();
            b.append(&h, body.as_bytes()).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap();
    }
    out
}

/// Serves one file at `/node.tar.gz` and counts requests.
fn serve(body: Vec<u8>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
            }
            let ok = line.contains("/node.tar.gz ");
            let head = if ok {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
            };
            let _ = stream.write_all(head.as_bytes());
            if ok {
                let _ = stream.write_all(&body);
            }
        }
    });
    port
}

fn ide(config: &Path, home: &Path, port: u16, archive: &[u8]) -> Ide {
    ide_with(config, home, port, archive, Vec::new(), None)
}

fn ide_with(
    config: &Path,
    home: &Path,
    port: u16,
    archive: &[u8],
    servers: Vec<(LanguageId, Option<ServerConfig>)>,
    layout: Option<Layout>,
) -> Ide {
    let platform = Platform::current().unwrap();
    let arch = match platform.arch {
        Arch::X86_64 => "x86-64",
        Arch::Aarch64 => "aarch64",
        Arch::X86 => "x86",
        Arch::Arm => "arm",
    };
    let catalogue = Catalogue::parse(&format!(
        "format = 1\nreviewed = \"2026-12-09\"\n[[source]]\nid = \"fixture\"\nname = \"Fixture\"\nhost = \"fixture.test\"\n\
         [[tool]]\ntool = \"node\"\necosystem = \"javascript\"\nclass = \"download\"\nlicence = \"MIT\"\nlicence_review = \"test\"\nsource = \"fixture\"\n\
         [[tool.release]]\nversion = \"26.0.0\"\n[[tool.release.artifact]]\nos = \"{}\"\narch = \"{arch}\"\n{}url = \"https://fixture.test/node.tar.gz\"\n\
         sha256 = \"{:x}\"\nsize = {}\narchive = \"tar-gz\"\nstrip = 1\nchecksums = \"https://fixture.test/SHASUMS256.txt\"\n",
        platform.os.label(),
        platform.libc.as_deref().map(|l| format!("libc = \"{l}\"\n")).unwrap_or_default(),
        sha2::Sha256::digest(archive),
        archive.len()
    ))
    .unwrap();
    std::fs::create_dir_all(config).unwrap();
    let settings = config.join("settings.toml");
    if !settings.exists() {
        std::fs::write(settings, "[toolchains]\nsources = [\"fixture\"]\n").unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(config));
    let env = std::collections::BTreeMap::from([("PATH".to_owned(), String::new())]);
    let mut host = Host::new(
        Os::current(),
        Arch::current(),
        Some(home.to_path_buf()),
        env,
    );
    host.system_root = Some(home.join("system-root"));
    options.toolchain_host = Some(host);
    options.server_overrides = servers;
    options.managed_toolchains = ManagedOptions {
        catalogue: Some(Arc::new(catalogue)),
        fetcher: Some(Arc::new(
            HttpFetcher::new().with_loopback_origin("fixture.test", port),
        )),
        platform: Some(platform),
        stall: Duration::from_secs(10),
        layout,
    };
    Ide::new(options)
}

fn wait_job(ide: &mut Ide, id: u64) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        ide.poll(Instant::now());
        let view = ide.managed_toolchains();
        if let Some(r) = view
            .jobs
            .iter()
            .find(|j| j.id == id)
            .and_then(|j| j.result.clone())
        {
            return r;
        }
        assert!(Instant::now() < deadline, "job {id} did not finish");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn managed_node(ide: &mut Ide) -> Option<(String, Origin)> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if !ide.toolchains_discovering()
            && let Some(s) = ide.toolchains()
        {
            return s
                .of("node")
                .iter()
                .find(|i| i.origin == Origin::Managed)
                .map(|i| (i.version.clone().unwrap_or_default(), i.origin.clone()));
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn approved_downloads_install_managed_tools_that_discovery_finds() {
    let dir = tempfile::tempdir().unwrap();
    let archive = node_archive();
    let port = serve(archive.clone());
    let config = dir.path().join("config");
    let mut ide = ide(&config, &dir.path().join("home"), port, &archive);
    ide.toolchains_activate(["javascript".to_owned()]);
    assert_eq!(managed_node(&mut ide), None);

    let plan = ide.toolchain_plan("node", None).unwrap();
    assert!(!plan.remembered);
    assert_eq!(plan.plan.source.host, "fixture.test");
    assert!(plan.plan.destination.starts_with(config.join("toolchains")));
    // No confirmation and no remembered consent: refused.
    assert!(
        ide.toolchain_install("node", None, false, false, false)
            .is_err()
    );
    let id = ide
        .toolchain_install("node", None, false, true, true)
        .unwrap();
    assert_eq!(wait_job(&mut ide, id).unwrap(), "installed in 2 files");
    let view = ide.managed_toolchains();
    assert_eq!(view.installed.len(), 1);
    assert_eq!(view.consent, vec!["fixture".to_owned()]);
    assert_eq!(
        managed_node(&mut ide),
        Some(("26.0.0".into(), Origin::Managed))
    );

    // Remembered: repair runs without a new confirmation.
    let id = ide
        .toolchain_install("node", None, true, false, false)
        .unwrap();
    assert_eq!(wait_job(&mut ide, id).unwrap(), "verified and replaced");
    // Consent is revocable and survives restarts.
    drop(ide);
    let mut ide = self::ide(&config, &dir.path().join("home"), port, &archive);
    assert!(ide.toolchain_plan("node", None).unwrap().remembered);
    ide.toolchain_forget_source("fixture").unwrap();
    assert!(
        ide.toolchain_install("node", None, true, false, false)
            .is_err()
    );

    // Removal.
    let key = ide.managed_toolchains().installed[0].1.key();
    let id = ide.toolchain_remove(&key).unwrap();
    assert_eq!(wait_job(&mut ide, id).unwrap(), "removed");
    assert!(ide.managed_toolchains().installed.is_empty());
    assert!(
        ide.managed_toolchains()
            .jobs
            .iter()
            .any(|j| j.action == JobAction::Remove)
    );
    ide.toolchains_activate(["javascript".to_owned()]);
    assert_eq!(managed_node(&mut ide), None);
    // Nothing was written outside the configuration folder.
    for e in std::fs::read_dir(dir.path()).unwrap().flatten() {
        assert!(
            ["config", "home"].contains(&e.file_name().to_str().unwrap()),
            "{e:?}"
        );
    }
}

/// P4-040: closing Sorite ends a download that is under way, instead of
/// leaving it to run for as long as the process does.
#[test]
fn closing_ends_a_running_download() {
    let dir = tempfile::tempdir().unwrap();
    // Large, and sent a little at a time.
    let archive = vec![0x1f; 1 << 20];
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    let body = archive.clone();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                break;
            }
        }
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
        stream.write_all(head.as_bytes()).unwrap();
        tx.send("sending").unwrap();
        let sent = body.chunks(1024).try_for_each(|c| {
            std::thread::sleep(Duration::from_millis(20));
            stream.write_all(c)
        });
        let _ = tx.send(if sent.is_err() { "hung up" } else { "all sent" });
    });
    let config = dir.path().join("config");
    let mut ide = ide(&config, &dir.path().join("home"), port, &archive);
    ide.toolchain_install("node", None, false, true, false)
        .unwrap();
    let wait = Duration::from_secs(8);
    assert_eq!(rx.recv_timeout(wait), Ok("sending"));
    // The session itself is kept: only closing can end it.
    ide.shutdown();
    assert_eq!(rx.recv_timeout(wait), Ok("hung up"));
    assert!(ide.managed_toolchains().installed.is_empty());
}

/// Tools an earlier Sorite kept beside its settings move at the next
/// start, before anything runs; choices follow, also one written by hand,
/// and nothing is downloaded again (the server is gone).
#[test]
fn tools_move_out_of_the_settings_folder_and_choices_follow() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (config, home) = (base.join("config"), base.join("home"));
    let archive = node_archive();
    let mut ide = ide(&config, &home, serve(archive.clone()), &archive);
    let id = ide.toolchain_install("node", None, false, true, false);
    wait_job(&mut ide, id.unwrap()).unwrap();
    ide.toolchains_activate(["javascript".to_owned()]);
    managed_node(&mut ide).unwrap();
    let was = ide.toolchains().unwrap().of("node")[0].executable.clone();
    assert!(was.starts_with(config.join("toolchains")));
    ide.set_tool_override("node", Some(&was)).unwrap();
    drop(ide);

    let layout = Layout::new(base.join("data/toolchains"), base.join("cache/downloads"))
        .with_former(config.join("toolchains"), config.join("cache/toolchains"));
    let again = || {
        // No server listens on this port.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        ide_with(
            &config,
            &home,
            port,
            &archive,
            Vec::new(),
            Some(layout.clone()),
        )
    };
    let mut ide = again();
    let now = base
        .join("data/toolchains")
        .join(was.strip_prefix(config.join("toolchains")).unwrap());
    let said: Vec<String> = ide
        .take_notices()
        .iter()
        .map(|n| n.text().to_owned())
        .collect();
    assert!(said.iter().any(|t| t.contains("are now in")), "{said:?}");
    assert!(now.is_file() && !was.exists());
    assert_eq!(
        ide.tool_overrides(),
        [("node".to_owned(), now.clone(), true)]
    );
    ide.toolchains_activate(["javascript".to_owned()]);
    managed_node(&mut ide);
    let found = ide.toolchains().unwrap();
    assert!(
        found.of("node").iter().all(|i| i.executable == now),
        "{found:#?}"
    );
    // Repaired from the kept download, then without one it cannot be.
    let id = ide.toolchain_install("node", None, true, true, false);
    assert_eq!(
        wait_job(&mut ide, id.unwrap()).unwrap(),
        "verified and replaced"
    );
    assert_eq!(ide.managed_toolchains().downloads, archive.len() as u64);
    let version = ide.managed_version();
    ide.toolchain_clear_downloads().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while ide.managed_version() == version {
        assert!(Instant::now() < deadline);
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(ide.managed_toolchains().downloads, 0);
    assert_eq!(ide.managed_toolchains().installed.len(), 1);
    drop(ide);

    // Said once. A hand-written override of the old path is followed
    // where it is used; the person's file is not changed.
    let settings = config.join("settings.toml");
    let text = std::fs::read_to_string(&settings).unwrap()
        + &format!(
            "[[toolchains.override]]\ntool = \"node\"\npath = {:?}\n",
            was.display().to_string()
        );
    std::fs::write(&settings, &text).unwrap();
    let mut ide = again();
    assert!(
        ide.take_notices()
            .iter()
            .all(|n| !n.text().contains("are now in"))
    );
    ide.toolchains_activate(["javascript".to_owned()]);
    managed_node(&mut ide);
    let found = ide.toolchains().unwrap();
    assert!(!found.of("node").is_empty());
    assert!(
        found.of("node").iter().all(|i| i.executable == now),
        "{found:#?}"
    );
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), text);
}

#[test]
fn disabled_sources_and_guided_tools_are_never_downloaded() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.managed_toolchains.platform = Platform::current();
    let mut ide = Ide::new(options);
    // The bundled catalogue: every source off until enabled in settings.
    let err = ide.toolchain_plan("node", None).unwrap_err();
    assert!(err.contains("not enabled"), "{err}");
    assert!(
        ide.toolchain_install("node", None, false, true, true)
            .is_err()
    );
    let err = ide.toolchain_plan("python", None).unwrap_err();
    assert!(err.contains("vendor's own installer"), "{err}");
    let view = ide.managed_toolchains();
    assert!(view.jobs.is_empty());
    assert!(view.catalogue.iter().any(|t| t.tool == "dotnet-sdk"));
}

/// One real install per downloadable class from the bundled catalogue
/// (extended tier: `cargo test -p ide-core --test managed_toolchains --
/// --ignored`): Node.js and the .NET SDK from their vendors, verified,
/// then found by discovery as `managed`. Prints time and disk use.
#[test]
#[ignore = "downloads about 300 MB from nodejs.org and builds.dotnet.microsoft.com"]
fn real_installs_from_the_bundled_catalogue() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("settings.toml"),
        "[toolchains]\nsources = [\"nodejs\", \"dotnet\"]\n",
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    let env = std::collections::BTreeMap::from([("PATH".to_owned(), String::new())]);
    let home = dir.path().join("home");
    let mut host = Host::new(Os::current(), Arch::current(), Some(home.clone()), env);
    host.system_root = Some(home.join("system-root"));
    options.toolchain_host = Some(host);
    let mut ide = Ide::new(options);
    for (tool, ecosystem, version) in [
        ("node", "javascript", "26.15.0"),
        ("dotnet-sdk", "dotnet", "10.0.405"),
    ] {
        let plan = ide.toolchain_plan(tool, None).unwrap();
        let started = Instant::now();
        let id = ide
            .toolchain_install(tool, None, false, true, false)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(900);
        let result = loop {
            ide.poll(Instant::now());
            let view = ide.managed_toolchains();
            if let Some(r) = view
                .jobs
                .iter()
                .find(|j| j.id == id)
                .and_then(|j| j.result.clone())
            {
                break r;
            }
            assert!(Instant::now() < deadline, "{tool} did not finish");
            std::thread::sleep(Duration::from_millis(50));
        };
        let took = started.elapsed();
        result.unwrap();
        let (_, manifest) = ide
            .managed_toolchains()
            .installed
            .into_iter()
            .find(|(_, m)| m.tool == tool)
            .unwrap();
        println!(
            "MEASURE {tool} {version}: {:.1} s, download {:.1} MB, unpacked {:.1} MB in {} files",
            took.as_secs_f64(),
            plan.plan.size as f64 / 1e6,
            manifest.bytes as f64 / 1e6,
            manifest.files
        );
        ide.toolchains_activate([ecosystem.to_owned()]);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            ide.poll(Instant::now());
            if !ide.toolchains_discovering()
                && let Some(s) = ide.toolchains()
                && let Some(i) = s.of(tool).iter().find(|i| i.origin == Origin::Managed)
            {
                assert_eq!(i.version.as_deref(), Some(version));
                assert!(i.health.usable(), "{:?}", i.health);
                break;
            }
            assert!(Instant::now() < deadline, "{tool} not discovered");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn fake_server() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join("ide-fake-lsp");
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// 013D: a language server whose runtime is missing does not start; once
/// the runtime is installed from the catalogue (a loopback fixture) and
/// discovery finds it, the service starts with that runtime on its `PATH`
/// without restarting the IDE.
#[test]
fn installing_a_missing_runtime_starts_the_language_service() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let archive = node_archive();
    let port = serve(archive.clone());
    let ws = base.join("ws");
    std::fs::create_dir_all(ws.join("app")).unwrap();
    std::fs::write(ws.join("pyproject.toml"), "[project]\nname = \"app\"\n").unwrap();
    std::fs::write(ws.join("app/__init__.py"), "VALUE = 1\n").unwrap();
    // A server that, like Pyright's launcher, needs `node` on its PATH.
    let wrapper = base.join("bin/needs-node");
    std::fs::create_dir_all(wrapper.parent().unwrap()).unwrap();
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\ncommand -v node >/dev/null 2>&1 || {{ echo 'node: not found' >&2; exit 3; }}\nexec {}\n",
            fake_server().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let server = ServerConfig::new("needs-node", &wrapper, &[]).needing(&["node"]);
    let mut ide = ide_with(
        &base.join("config"),
        &base.join("home"),
        port,
        &archive,
        vec![(LanguageId::new("python"), Some(server))],
        None,
    );
    ide.open_workspace(&ws).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let doc = ide.open_file(&ws.join("app/__init__.py")).unwrap();
    let state = |ide: &Ide| {
        ide.service_statuses()
            .into_iter()
            .find(|s| s.key.server_id == "needs-node")
            .map(|s| s.state)
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if matches!(
            state(&ide),
            Some(ServiceState::Crashed { .. } | ServiceState::Failed { .. })
        ) {
            break;
        }
        assert!(Instant::now() < deadline, "{:?}", state(&ide));
        std::thread::sleep(Duration::from_millis(20));
    }
    // Only the launch environment's PATH (empty here): no runtime ahead.
    assert_eq!(
        ide.server_runtime_environment(&["node".to_owned()]),
        vec![("PATH".to_owned(), String::new())]
    );

    let id = ide
        .toolchain_install("node", None, false, true, false)
        .unwrap();
    assert_eq!(wait_job(&mut ide, id).unwrap(), "installed in 2 files");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        ide.poll(Instant::now());
        if state(&ide) == Some(ServiceState::Running) {
            break;
        }
        assert!(Instant::now() < deadline, "{:?}", state(&ide));
        std::thread::sleep(Duration::from_millis(20));
    }
    let env = ide.server_runtime_environment(&["node".to_owned()]);
    let path = &env.iter().find(|(k, _)| k == "PATH").unwrap().1;
    assert!(
        std::env::split_paths(path)
            .next()
            .unwrap()
            .starts_with(base.join("config").join("toolchains")),
        "{path}"
    );
    assert!(ide.document(doc).is_some());
}
