//! PF-006: subsystem ownership and lifecycle. Version control work runs on
//! a bounded pool, starts nothing before first use, is cancelled at
//! shutdown, and a result that finishes after the workspace changed is
//! dropped. Structure rules: `Ide` gains no field outside an allow-list,
//! and a subsystem module never imports another subsystem module.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::vcs::RepoStatus;
use ide_core::{Ide, IdeOptions};
use ide_vcs::model::capabilities;
use ide_vcs::{
    Capability, Change, FileStatus, Offer, Repository, StatusContext, StatusReport, VcsError,
    VcsProvider,
};

#[derive(Debug, Default)]
struct Gate {
    started: AtomicBool,
    saw_cancel: AtomicBool,
    release: AtomicBool,
    /// Keep running after cancellation until released (a provider that
    /// does not look at its token).
    ignore_cancel: AtomicBool,
}

/// Repositories are folders holding `.synthetic/`. Status of a folder
/// named `slow` waits on the gate; others answer at once.
#[derive(Debug)]
struct Slow(Arc<Gate>);

impl VcsProvider for Slow {
    fn id(&self) -> &str {
        "synthetic"
    }
    fn label(&self) -> &str {
        "Synthetic"
    }
    fn offer(&self) -> Offer {
        Offer {
            contract: ide_vcs::CONTRACT_VERSION,
            capabilities: capabilities(&[Capability::Status]),
            provider_capabilities: Vec::new(),
        }
    }
    fn metadata_names(&self) -> &[&str] {
        &[".synthetic"]
    }
    fn probe(&self, dir: &Path) -> Vec<Repository> {
        let storage = dir.join(".synthetic");
        if !storage.is_dir() {
            return Vec::new();
        }
        vec![Repository {
            provider: "synthetic".into(),
            root: dir.to_path_buf(),
            storage: storage.clone(),
            common_storage: storage,
            working_tree: true,
            initialised: true,
            read_only: false,
            labels: Vec::new(),
            revision: None,
        }]
    }
    fn status(&self, repo: &Repository, ctx: &StatusContext) -> Result<StatusReport, VcsError> {
        let report = StatusReport {
            files: vec![FileStatus {
                path: repo.root.join("late.txt"),
                is_dir: false,
                change: Change::Modified,
                states: Vec::new(),
            }],
            ..StatusReport::default()
        };
        if repo.root.file_name().is_none_or(|n| n != "slow") {
            return Ok(report);
        }
        let gate = &self.0;
        gate.started.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if ctx.cancel.is_cancelled() {
                gate.saw_cancel.store(true, Ordering::SeqCst);
                if !gate.ignore_cancel.load(Ordering::SeqCst) {
                    return Err(VcsError::Cancelled);
                }
            }
            if gate.release.load(Ordering::SeqCst) {
                return Ok(report);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(VcsError::Cancelled)
    }
}

fn session(base: &Path, gate: &Arc<Gate>) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.vcs.debounce = Duration::from_millis(10);
    options.vcs_providers = vec![Arc::new(Slow(Arc::clone(gate)))];
    Ide::new(options)
}

fn repo(base: &Path, name: &str) -> PathBuf {
    let root = base.join(name);
    fs::create_dir_all(root.join(".synthetic")).unwrap();
    root
}

fn until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn base() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    (dir, base)
}

#[test]
fn shutdown_cancels_a_running_version_control_read() {
    let (_dir, base) = base();
    let gate = Arc::new(Gate::default());
    let mut ide = session(&base, &gate);
    ide.open_workspace(&repo(&base, "slow")).unwrap();
    ide.vcs_activate();
    until(&mut ide, "the read to start", |_| {
        gate.started.load(Ordering::SeqCst)
    });
    let asked = Instant::now();
    ide.shutdown();
    while !gate.saw_cancel.load(Ordering::SeqCst) {
        assert!(
            asked.elapsed() < Duration::from_secs(5),
            "shutdown did not cancel the running read"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_read_finishing_after_the_workspace_changed_is_dropped() {
    let (_dir, base) = base();
    let gate = Arc::new(Gate::default());
    gate.ignore_cancel.store(true, Ordering::SeqCst);
    let mut ide = session(&base, &gate);
    let slow = repo(&base, "slow");
    let other = repo(&base, "other");
    ide.open_workspace(&slow).unwrap();
    ide.vcs_activate();
    until(&mut ide, "the read to start", |_| {
        gate.started.load(Ordering::SeqCst)
    });
    ide.open_workspace(&other).unwrap();
    let asked = Instant::now();
    while !gate.saw_cancel.load(Ordering::SeqCst) {
        assert!(
            asked.elapsed() < Duration::from_secs(5),
            "changing the workspace cancels the running read"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    gate.release.store(true, Ordering::SeqCst);
    // The other folder's status arrives; the old one's late result never
    // shows.
    until(&mut ide, "the new folder's status", |ide| {
        ide.vcs_repositories()
            .iter()
            .any(|r| r.root == other && matches!(r.status, RepoStatus::Ready(_)))
    });
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(ide.vcs_repositories().iter().all(|r| r.root != slow));
    assert!(ide.vcs_path_status(&slow.join("late.txt")).is_none());
    assert!(ide.vcs_path_status(&other.join("late.txt")).is_some());
}

// ---- structure -------------------------------------------------------------

fn source(name: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(name)).unwrap()
}

/// Fields of `pub struct Ide`, in order.
fn ide_fields() -> Vec<String> {
    let text = source("session.rs");
    let start = text.find("pub struct Ide {").expect("struct Ide");
    let body = &text[start..];
    let end = body.find("\n}").unwrap();
    body[..end]
        .lines()
        .skip(1)
        .filter_map(|line| {
            let line = line.strip_prefix("    ")?;
            if line.starts_with(' ') || line.starts_with("//") || line.starts_with('#') {
                return None;
            }
            let line = line
                .strip_prefix("pub(crate) ")
                .or_else(|| line.strip_prefix("pub "))
                .unwrap_or(line);
            let (name, _) = line.split_once(':')?;
            Some(name.trim().to_owned())
        })
        .collect()
}

/// A new feature is a subsystem with its own state (ADR 0054). Adding a
/// field to `Ide` needs a reason: update the list in
/// `tests/fixtures/ide-fields.txt` in the same change and say why.
#[test]
fn ide_gains_no_field_outside_the_allow_list() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ide-fields.txt");
    let fields = ide_fields();
    let listed: Vec<String> = fs::read_to_string(&fixture)
        .unwrap()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect();
    let added: Vec<&String> = fields.iter().filter(|f| !listed.contains(f)).collect();
    assert!(
        added.is_empty(),
        "new fields on Ide: {added:?}. Put new state in a subsystem (ADR 0054), or list the \
         field in {} with a reason",
        fixture.display()
    );
    let gone: Vec<&String> = listed.iter().filter(|f| !fields.contains(f)).collect();
    assert!(gone.is_empty(), "remove {gone:?} from the allow-list");
}

/// Subsystem modules and the module names that belong to each.
const SUBSYSTEMS: &[(&str, &[&str])] = &[
    ("tasks", &["tasks.rs"]),
    ("terminals", &["terminals.rs"]),
    ("artifacts", &["artifacts.rs", "artifact_listings.rs"]),
    ("analysis", &["analysis.rs"]),
    (
        "vcs",
        &[
            "vcs.rs",
            "vcs_diff.rs",
            "vcs_history.rs",
            "vcs_merge.rs",
            "vcs_ops.rs",
        ],
    ),
];

/// Subsystems do not call each other: cooperation goes through the
/// composition root (a value, an invalidation or a proposal).
#[test]
fn no_subsystem_imports_another() {
    for (name, files) in SUBSYSTEMS {
        for file in *files {
            let text = source(file);
            for (other, _) in SUBSYSTEMS.iter().filter(|(o, _)| o != name) {
                for pattern in [
                    format!("crate::session::{other}::"),
                    format!("super::{other}::"),
                    format!("crate::{other}::"),
                    format!("self.{other}."),
                    format!("use super::{other}"),
                ] {
                    assert!(
                        !text.contains(&pattern),
                        "{file} (subsystem {name}) reaches subsystem {other} through `{pattern}`"
                    );
                }
            }
        }
    }
}
