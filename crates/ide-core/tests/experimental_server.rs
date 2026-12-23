//! An experimental alternative language server (ADR 0108, stage 1): off
//! unless turned on, used instead of the language's own server, and never
//! at the same time as it. Uses the deterministic fake server for both.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::languages::provider::ExperimentalServer;
use ide_core::languages::support::ServerProvider;
use ide_core::{Ide, IdeOptions, SemanticStatus};

const EXPERIMENT: ExperimentalServer = ExperimentalServer {
    id: "test.demo/new",
    replaces: "test.demo/old",
    title: "New server",
    description: "Experimental.",
};

const MANIFEST: &str = r#"
manifest_version = 2
id = "test.demo"
name = "Demo"
version = "0.1.0"
publisher = "test"
engine = "^0.1"

[[contributes.languages]]
id = "demo"
name = "Demo"
extensions = ["demo"]
providers = { semantic = "test.demo/old" }
"#;

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

fn ide(config: &std::path::Path, root: &std::path::Path) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(config));
    options.extra_extensions = vec![MANIFEST.into()];
    options.providers = vec![
        // It never answers `shutdown`, so it lives until the deadline.
        Arc::new(ServerProvider::new(
            EXPERIMENT.replaces,
            ServerConfig::new("old", fake_server(), &["--ignore-shutdown"]),
        )),
        Arc::new(
            ServerProvider::new(EXPERIMENT.id, ServerConfig::new("new", fake_server(), &[]))
                .experimental(EXPERIMENT),
        ),
    ];
    let mut ide = Ide::new(options);
    ide.open_workspace(root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide
}

/// Poll until `id` is served by the running `server`, checking at every
/// step that only one of the two has a process.
fn served_by(ide: &mut Ide, id: DocumentId, server: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        let live: Vec<String> = ide
            .service_statuses()
            .into_iter()
            .filter(|s| s.pid.is_some() || s.state == ServiceState::Starting)
            .map(|s| s.key.server_id)
            .collect();
        assert!(live.len() <= 1, "both servers at once: {live:?}");
        if let SemanticStatus::Service {
            server: current,
            state: ServiceState::Running,
            ..
        } = ide.language_status(id).semantic
            && current == server
        {
            return;
        }
        assert!(Instant::now() < deadline, "{server} never ran");
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn an_experimental_server_is_opt_in_and_never_runs_beside_the_one_it_replaces() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (config, root) = (base.join("config"), base.join("project"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.demo"), "let x = 1;\n").unwrap();

    let mut ide = self::ide(&config, &root);
    assert!(
        ide.experimental_servers().iter().all(|(_, on)| !on),
        "off by default"
    );
    let id = ide.open_file(&root.join("a.demo")).unwrap();
    served_by(&mut ide, id, "old");

    ide.set_experimental_server(EXPERIMENT.id, true).unwrap();
    served_by(&mut ide, id, "new");
    ide.set_experimental_server(EXPERIMENT.id, false).unwrap();
    served_by(&mut ide, id, "old");
    assert!(
        ide.set_experimental_server("test.demo/other", true)
            .is_err()
    );

    // The choice is saved, and a new session starts only the chosen one.
    ide.set_experimental_server(EXPERIMENT.id, true).unwrap();
    ide.shutdown();
    drop(ide);
    let mut ide = self::ide(&config, &root);
    let id = ide.open_file(&root.join("a.demo")).unwrap();
    served_by(&mut ide, id, "new");
}
