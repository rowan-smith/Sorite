//! PF-011: output channels and the invalidations that announce them, and
//! the toolchain invalidation.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_contracts::wire::{Invalidation, RegistryKind};
use ide_core::config::ConfigPaths;
use ide_core::output::{NOTICES, OutputKind, OutputLevel};
use ide_core::{Ide, IdeOptions};

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// Every core notice lands in `notices`, once, with its level; the first
/// line also announces the new channel.
#[test]
fn notices_are_kept_in_their_channel() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), "this is = = not toml").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    let events = ide.poll(Instant::now());
    let notices: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, ide_core::IdeEvent::Notice(_)))
        .collect();
    assert!(!notices.is_empty());
    let marks = ide.take_invalidations();
    assert!(marks.contains(&Invalidation::Registry {
        registry: RegistryKind::OutputChannels
    }));
    assert!(marks.contains(&Invalidation::Output {
        channel: NOTICES.into()
    }));

    let channels = ide.output_channels();
    assert_eq!(channels[0].id, NOTICES);
    assert_eq!(channels[0].kind, OutputKind::Notices);
    let page = ide.output_since(NOTICES, 0, 100).unwrap();
    assert_eq!(
        page.lines.len(),
        notices.len(),
        "each notice once: {notices:?} {:?}",
        page.lines
    );
    assert!(
        page.lines
            .iter()
            .any(|l| l.level == OutputLevel::Error && l.text.contains("settings"))
    );
    // Polling again neither repeats them nor marks their channel. (Other
    // channels may legitimately get lines on a later poll: on macOS a
    // background line arrived here, so only `notices` is asserted.)
    ide.poll(Instant::now());
    assert_eq!(ide.output_channels()[0].last_seq, channels[0].last_seq);
    let marks = ide.take_invalidations();
    assert!(
        !marks.contains(&Invalidation::Output {
            channel: NOTICES.into()
        }),
        "{marks:?} {:?}",
        ide.output_channels()
    );
}

/// A server's `window/logMessage` lines and its stderr go to
/// `language/<server id>`.
#[test]
fn language_server_logs_and_stderr_are_kept() {
    use ide_core::languages::LanguageId;
    use ide_core::languages::lsp::ServerConfig;

    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {} // LOG_NOW\n").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "rust-analyzer".into(),
            command: fake_server(),
            args: Vec::new(),
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: ide_core::languages::lsp::ServerReadiness::Running,
        }),
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.wait_for_background(Duration::from_secs(5));
    ide.open_file(&root.join("src/main.rs")).unwrap();
    let channel = "language/rust-analyzer";
    let mut marked = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ide.poll(Instant::now());
        marked |= ide.take_invalidations().contains(&Invalidation::Output {
            channel: channel.into(),
        });
        let lines = ide
            .output_since(channel, 0, 100)
            .map(|p| p.lines)
            .unwrap_or_default();
        let log = lines
            .iter()
            .any(|l| l.level == OutputLevel::Warning && l.text == "fake log line");
        let stderr = lines
            .iter()
            .any(|l| l.level == OutputLevel::Stderr && l.text == "fake stderr line");
        if log && stderr {
            break;
        }
        assert!(Instant::now() < deadline, "timed out: {lines:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(marked);
    let info = ide
        .output_channels()
        .into_iter()
        .find(|c| c.id == channel)
        .unwrap();
    assert_eq!(info.kind, OutputKind::Language);
    assert_eq!(info.label, "rust-analyzer");
}

/// Toolchain discovery starting and finishing marks `Toolchains`.
#[test]
fn toolchain_discovery_marks_toolchains() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.poll(Instant::now());
    ide.take_invalidations();
    ide.toolchains_activate_all();
    assert!(ide.take_invalidations().contains(&Invalidation::Toolchains));
    let deadline = Instant::now() + Duration::from_secs(30);
    while ide.toolchains_discovering() {
        assert!(Instant::now() < deadline);
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    ide.poll(Instant::now());
    assert!(ide.take_invalidations().contains(&Invalidation::Toolchains));
}

/// PF-012: every outbound request appears in the `network` channel, with
/// its host and outcome and nothing else.
#[test]
fn outbound_requests_are_listed_in_the_network_channel() {
    use ide_core::outbound::{Purpose, Request};

    let dir = tempfile::tempdir().unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.poll(Instant::now());
    ide.take_invalidations();
    let refused = ide_core::outbound::prepare(Request::get(
        Purpose::SchemaDownload,
        "network-channel-test",
        "http://user:pw@example.com/schema.json",
    ));
    assert!(refused.is_err());
    ide.poll(Instant::now());
    assert!(ide.take_invalidations().contains(&Invalidation::Output {
        channel: ide_core::output::NETWORK.into()
    }));
    let page = ide
        .output_since(ide_core::output::NETWORK, 0, 1000)
        .unwrap();
    let line = page
        .lines
        .iter()
        .find(|l| l.text.contains("network-channel-test"))
        .expect("the request is listed");
    assert!(line.text.contains("example.com") && line.text.contains("refused"));
    assert!(!line.text.contains("pw") && !line.text.contains("user:"));
    assert_eq!(line.level, OutputLevel::Warning);
}
