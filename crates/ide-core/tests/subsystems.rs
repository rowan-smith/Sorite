//! PF-006: subsystem ownership and lifecycle. Version control work runs on
//! a bounded pool, starts nothing before first use, is cancelled at
//! shutdown, and a result that finishes after the workspace changed is
//! dropped. Structure rules: `Ide` gains no field outside an allow-list,
//! and a subsystem module never imports another subsystem module (every
//! subsystem is checked; shared vocabulary only as listed with a reason).

use std::collections::BTreeSet;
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

/// Every subsystem (a type with `impl Subsystem`, ADR 0054) and the source
/// files that belong to it. [`every_subsystem_is_checked`] fails when a new
/// `impl Subsystem` lives in a file missing here, so no subsystem escapes the
/// isolation check.
const SUBSYSTEMS: &[(&str, &[&str])] = &[
    (
        "agent_sessions",
        &[
            "agent_sessions.rs",
            "agent_debug.rs",
            "agent_evidence.rs",
            "agent_observe.rs",
        ],
    ),
    ("analysis", &["analysis.rs", "analysis/embedded.rs"]),
    ("appearance", &["appearance.rs"]),
    ("artifacts", &["artifacts.rs", "artifact_listings.rs"]),
    ("breakpoints", &["breakpoints.rs"]),
    ("capabilities", &["capabilities.rs"]),
    (
        "conversations",
        &["conversation_store.rs", "conversation_writer.rs"],
    ),
    ("coverage", &["coverage.rs"]),
    ("credentials", &["credentials.rs"]),
    ("debug", &["debug.rs"]),
    ("decorations", &["decorations.rs"]),
    ("dependencies", &["dependencies.rs"]),
    ("documentation", &["documentation.rs"]),
    ("extension_modules", &["extension_modules.rs"]),
    ("hosting", &["hosting.rs"]),
    ("http", &["http_client.rs"]),
    ("index_stores", &["index_store.rs"]),
    (
        "indexing",
        &[
            "indexing/mod.rs",
            "indexing/governor.rs",
            "indexing/platform.rs",
            "indexing/scheduler.rs",
            "indexing/worker.rs",
        ],
    ),
    ("output", &["output.rs"]),
    ("profiling", &["profiling.rs", "profiling/live.rs"]),
    ("prediction", &["prediction.rs"]),
    (
        "project_model",
        &["project_model.rs", "project_model/evaluation.rs"],
    ),
    ("workspace_session", &["workspace_session.rs"]),
    ("project_templates", &["project_templates.rs"]),
    ("proposals", &["proposals.rs"]),
    ("recent_projects", &["recent_projects.rs"]),
    (
        "resource_monitor",
        &["resource_monitor.rs", "program_history.rs"],
    ),
    ("run_configs", &["run_configs.rs"]),
    ("search", &["search.rs"]),
    (
        "services",
        &[
            "services/mod.rs",
            "services/connections.rs",
            "services/exec.rs",
            "services/left.rs",
            "services/runs.rs",
            "services/streams.rs",
            "services/synthetic.rs",
            "services/workers.rs",
        ],
    ),
    ("symbols", &["symbols.rs"]),
    ("tasks", &["tasks.rs"]),
    ("terminals", &["terminals.rs"]),
    ("tool_discovery", &["tool_discovery.rs"]),
    ("toolchain_install", &["toolchain_install.rs"]),
    (
        "test_explorer",
        &[
            "test_explorer.rs",
            "test_explorer/impact.rs",
            "test_explorer/store.rs",
        ],
    ),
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

/// Items one subsystem may name from another, each with its reason:
/// `(from, to, items, reason)`. Empty since P4-040: ids that several
/// subsystems name are in `shared_ids.rs`, and tasks to run and their
/// results in `task_requests.rs`. Neither file holds state.
const ALLOWED: &[(&str, &str, &[&str], &str)] = &[];

/// `text` without comment lines and without `impl Ide` blocks: those
/// blocks are the composition root, which may use every subsystem.
fn subsystem_code(text: &str) -> String {
    let mut text: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for head in ["\nimpl Ide {", "\nimpl crate::Ide {"] {
        while let Some(start) = text.find(head) {
            let open = start + head.len() - 1;
            let mut depth = 0usize;
            let mut end = open;
            for (i, c) in text[open..].char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = open + i + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            text.replace_range(start..end, "");
        }
    }
    text
}

fn ident(s: &str) -> &str {
    let end = s
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    &s[..end]
}

/// Each `crate::module::item` and `super::module::item` path in `text`,
/// with `{a, b}` groups expanded one level: `(module, item)`.
fn module_paths(text: &str) -> Vec<(String, String)> {
    fn group(s: &str) -> Vec<&str> {
        let mut items = Vec::new();
        let (mut depth, mut from) = (0usize, 0usize);
        for (i, c) in s.char_indices() {
            match c {
                '{' => depth += 1,
                '}' if depth == 0 => {
                    items.push(&s[from..i]);
                    return items;
                }
                '}' => depth -= 1,
                ',' if depth == 0 => {
                    items.push(&s[from..i]);
                    from = i + 1;
                }
                _ => {}
            }
        }
        items
    }
    let mut out = Vec::new();
    for root in ["crate::", "super::"] {
        for (at, _) in text.match_indices(root) {
            let rest = &text[at + root.len()..];
            let entries: Vec<&str> = match rest.strip_prefix('{') {
                Some(inner) => group(inner).into_iter().map(str::trim).collect(),
                None => vec![rest],
            };
            for entry in entries {
                let module = ident(entry);
                let after = &entry[module.len()..];
                let items: Vec<String> = match after.strip_prefix("::") {
                    Some(tail) => match tail.strip_prefix('{') {
                        Some(inner) => group(inner)
                            .into_iter()
                            .map(|i| ident(i.trim()).to_owned())
                            .collect(),
                        None => vec![ident(tail).to_owned()],
                    },
                    None => vec!["(the module itself)".to_owned()],
                };
                for item in items {
                    out.push((module.to_owned(), item));
                }
            }
        }
    }
    out
}

fn subsystem_of(module: &str) -> Option<&'static str> {
    SUBSYSTEMS.iter().find_map(|(name, files)| {
        files
            .iter()
            .any(|f| f.trim_end_matches(".rs") == module)
            .then_some(*name)
    })
}

/// Subsystems do not call each other: cooperation goes through the
/// composition root (a value, an invalidation or a proposal). Shared
/// vocabulary is allowed only as listed in [`ALLOWED`], and an allowance that
/// is no longer used must be removed.
#[test]
fn no_subsystem_imports_another() {
    let mut found = Vec::new();
    let mut reached = std::collections::BTreeSet::new();
    for (name, files) in SUBSYSTEMS {
        for file in *files {
            for (module, item) in module_paths(&subsystem_code(&source(file))) {
                let Some(other) = subsystem_of(&module) else {
                    continue;
                };
                if other == *name {
                    continue;
                }
                let allowed = ALLOWED.iter().any(|(from, to, items, _)| {
                    from == name && *to == other && items.contains(&item.as_str())
                });
                if !allowed {
                    reached.insert(format!(
                        "{file} (subsystem {name}) reaches subsystem {other} through \
                         `{module}::{item}`"
                    ));
                }
                found.push((*name, other, item));
            }
        }
    }
    assert!(
        reached.is_empty(),
        "{reached:#?}\nPass a value through the composition root, move a shared type to a neutral \
         module, or list it in ALLOWED with a reason (ADR 0054)"
    );
    for (from, to, items, reason) in ALLOWED {
        assert!(!reason.is_empty());
        for item in *items {
            assert!(
                found
                    .iter()
                    .any(|(f, t, i)| f == from && t == to && i == item),
                "ALLOWED lists {from} -> {to}::{item}, which is no longer used: remove it"
            );
        }
    }
}

/// Every type that implements `Subsystem` lives in a file listed in
/// [`SUBSYSTEMS`], so a new subsystem cannot skip the isolation check.
#[test]
fn every_subsystem_is_checked() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src.clone()];
    let mut unlisted = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            let implements = text.lines().any(|l| {
                let l = l.trim_start();
                l.starts_with("impl Subsystem for ")
                    || l.starts_with("impl crate::subsystem::Subsystem for ")
            });
            let relative = path
                .strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if implements
                && !SUBSYSTEMS
                    .iter()
                    .any(|(_, files)| files.contains(&relative.as_str()))
            {
                unlisted.push(relative);
            }
        }
    }
    assert!(
        unlisted.is_empty(),
        "{unlisted:?} implement Subsystem but are not in SUBSYSTEMS: add them so the isolation \
         check covers them (ADR 0054)"
    );
}

/// Product files that may use the system's temporary folder, and why. Many
/// tools look for settings in every folder above the one they run in, and on
/// Linux everybody can write in `/tmp`: a program is started in a folder of
/// `tool_runs::private_folder` or in `ide_process::neutral_folder`, and a
/// name that can be guessed is used only in `support::private_temp_dir`.
const TEMPORARY: &[(&str, &str)] = &[
    (
        "crates/ide-core/src/run_pages.rs",
        "a browser's profile, named by its path",
    ),
    (
        "crates/ide-core/src/services/exec.rs",
        "a program's empty settings, named by path",
    ),
    (
        "crates/ide-language-api/src/support.rs",
        "makes the private folder",
    ),
    (
        "crates/ide-process/src/lib.rs",
        "Windows, where it is each user's own",
    ),
    (
        "extensions/languages/dotnet/src/providers.rs",
        "checks a report's place",
    ),
    (
        "extensions/languages/dotnet/src/testing.rs",
        "checks a report's place",
    ),
    (
        "extensions/languages/python/src/providers.rs",
        "checks a report's place",
    ),
    (
        "extensions/languages/python/src/testing.rs",
        "checks a report's place",
    ),
    (
        "extensions/version-control/git/src/git/operations.rs",
        "a list for Git, named by its path",
    ),
];

/// Source files with nothing but tests, and the code only they use.
const TEST_FILES: [&str; 3] = ["tests.rs", "docs_screenshots.rs", "ui_kit.rs"];

#[test]
fn nothing_runs_in_a_folder_that_everybody_can_write() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = BTreeSet::new();
    let mut folders = vec![
        root.join("crates"),
        root.join("extensions"),
        root.join("apps/desktop/src"),
    ];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if !["tests", "examples", "bin", "target"].contains(&name.as_str()) {
                    folders.push(path);
                }
                continue;
            }
            let rel = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if !name.ends_with(".rs")
                || TEST_FILES.iter().any(|t| name.ends_with(t))
                || !rel.contains("/src/")
            {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            let product = text
                .split("#[cfg(test)]\nmod ")
                .next()
                .and_then(|t| t.split("#[cfg(all(test,").next())
                .unwrap();
            if [".tempdir()", "tempfile::tempdir", "env::temp_dir()"]
                .iter()
                .any(|call| product.contains(call))
            {
                found.insert(rel);
            }
        }
    }
    let known: BTreeSet<String> = TEMPORARY.iter().map(|(f, _)| (*f).to_owned()).collect();
    assert_eq!(found, known);
}
