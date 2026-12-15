//! Phase 3 036: basic cross-language reviewed edits. A Rust server root
//! and a TypeScript client root, one AI edit plan touching both, turned
//! into one multi-file proposal and applied through the common review
//! transaction: per-root sharing decisions, revision checks, preview,
//! conflict detection and undo all come from the existing infrastructure.
//! No language semantics are involved; the model is a recorded plan.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::ai::context::ContextBudget;
use ide_core::ai::edit::parse_edit_plan;
use ide_core::ai::host::ContextRequest;
use ide_core::ai::registry::{
    AiConfig, AiProviderId, AiRegistry, ClientFactory, ModelConfig, ModelId, ModelLimits,
    ProviderConfig, ProviderKind, Purpose, Route,
};
use ide_core::ai::service::{AiService, Answer, Instruction, Prepared, SchedulerLimits};
use ide_core::ai::{AiError, AiProvider, CancelToken, ChatMessage, Endpoint, ProviderDescription};
use ide_core::config::ConfigPaths;
use ide_core::trust::Permission;
use ide_core::{Ide, IdeOptions};

const SERVER: &str = "pub fn user_name(id: u32) -> String {\n    format!(\"user {id}\")\n}\n";
const CLIENT: &str =
    "export async function userName(id: number) {\n  return fetch(`/api/user_name/${id}`);\n}\n";

struct Never;

impl AiProvider for Never {
    fn describe(&self) -> ProviderDescription {
        ProviderDescription {
            name: "never".into(),
            endpoint: "memory".into(),
            model: "m".into(),
        }
    }
    fn stream(
        &self,
        _: &[ChatMessage],
        _: &CancelToken,
        _: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        Err(AiError::Cancelled)
    }
}

fn service() -> AiService {
    let provider = AiProviderId::new("local").unwrap();
    let config = AiConfig {
        enabled: true,
        providers: vec![ProviderConfig {
            id: provider.clone(),
            kind: ProviderKind::OpenAiCompatible.into(),
            endpoint: Endpoint::parse("http://127.0.0.1:9/v1").unwrap(),
            secret: None,
            api_version: None,
            models: vec![ModelConfig {
                id: ModelId::new("m").unwrap(),
                limits: ModelLimits::default(),
                capabilities: ide_core::ai::ModelCapabilities::default(),
                pricing: None,
            }],
        }],
        routes: BTreeMap::from([(
            Purpose::Edit,
            Route {
                provider,
                model: ModelId::new("m").unwrap(),
            },
        )]),
    };
    let factory: ClientFactory = Arc::new(|_, _, _| Ok(Arc::new(Never) as Arc<dyn AiProvider>));
    let registry = AiRegistry::new(config, factory, Arc::new(|_| None)).unwrap();
    AiService::new(registry, SchedulerLimits::default(), Arc::new(|| {}))
}

struct Fixture {
    _dir: tempfile::TempDir,
    server: PathBuf,
    client: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let server = base.join("server");
    let client = base.join("web");
    fs::create_dir_all(server.join("src")).unwrap();
    fs::create_dir_all(client.join("src")).unwrap();
    fs::write(server.join("src/api.rs"), SERVER).unwrap();
    fs::write(client.join("src/client.ts"), CLIENT).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&server).unwrap();
    let before = ide.roots_generation();
    ide.add_roots(vec![client.clone()]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while ide.roots_generation() == before {
        assert!(Instant::now() < deadline, "the second root was not added");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
    assert_eq!(ide.roots().len(), 2);
    Fixture {
        _dir: dir,
        server,
        client,
        ide,
    }
}

fn prepare(f: &Fixture, files: &[&Path]) -> Prepared {
    try_prepare(f, files).unwrap()
}

fn try_prepare(f: &Fixture, files: &[&Path]) -> Result<Prepared, AiError> {
    let requests: Vec<ContextRequest> = files
        .iter()
        .map(|p| ContextRequest::File {
            path: p.to_path_buf(),
        })
        .collect();
    service().prepare_with(
        &f.ide,
        Purpose::Edit,
        Instruction::Edit("rename user_name to display_name everywhere".into()),
        &requests,
        &[],
        ContextBudget::default(),
    )
}

fn revision_of(shared: &[(PathBuf, u64)], path: &Path) -> u64 {
    shared
        .iter()
        .find(|(p, _)| p == path)
        .map(|(_, r)| *r)
        .unwrap_or_else(|| panic!("{} was not shared: {shared:?}", path.display()))
}

/// The plan a model would answer with: both files, by labelled path.
fn rename_plan(server_revision: u64, client_revision: u64) -> String {
    serde_json::json!({
        "explanation": "rename the endpoint on both sides",
        "evidence": ["the client calls /api/user_name"],
        "changes": [
            {"path": "server/src/api.rs", "revision": server_revision.to_string(),
             "edits": [{"start_line": 1, "end_line": 1,
                "old_text": "pub fn user_name(id: u32) -> String {\n",
                "new_text": "pub fn display_name(id: u32) -> String {\n"}]},
            {"path": "web/src/client.ts", "revision": client_revision.to_string(),
             "edits": [{"start_line": 2, "end_line": 2,
                "old_text": "  return fetch(`/api/user_name/${id}`);\n",
                "new_text": "  return fetch(`/api/display_name/${id}`);\n"}]}
        ]
    })
    .to_string()
}

#[test]
fn one_plan_edits_both_roots_through_one_reviewed_transaction() {
    let mut f = fixture();
    let api = f.server.join("src/api.rs");
    let ts = f.client.join("src/client.ts");
    let prepared = prepare(&f, &[&api, &ts]);
    assert_eq!(prepared.answer, Answer::EditPlan);
    // Each file is shown under its root's label so the model can name it.
    assert!(
        prepared.body.contains("server/src/api.rs"),
        "{}",
        prepared.body
    );
    assert!(
        prepared.body.contains("web/src/client.ts"),
        "{}",
        prepared.body
    );
    let shared = prepared.shared_files();
    assert_eq!(shared.len(), 2, "{shared:?}");
    let plan = parse_edit_plan(&rename_plan(
        revision_of(&shared, &api),
        revision_of(&shared, &ts),
    ))
    .unwrap();
    let proposal = f
        .ide
        .proposal_from_plan("AI: rename", "local/m", &plan, &shared)
        .unwrap();
    assert_eq!(proposal.changes.len(), 2);
    f.ide.preflight(&proposal).unwrap();
    let preview = f.ide.preview_proposal(&proposal).unwrap();
    assert_eq!(preview.len(), 2);
    let tx = f.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    let text = |ide: &Ide, path: &Path| {
        let doc = ide.documents().find(|d| d.path == path).unwrap();
        doc.text.text()
    };
    assert!(text(&f.ide, &api).contains("display_name"));
    assert!(text(&f.ide, &ts).contains("/api/display_name/"));
    assert_eq!(
        fs::read_to_string(&api).unwrap(),
        SERVER,
        "applied, not saved"
    );
    assert_eq!(
        fs::read_to_string(&ts).unwrap(),
        CLIENT,
        "applied, not saved"
    );
    // One undo takes back both files: the documents the change opened
    // close again, and nothing was ever written.
    f.ide.undo_transaction(tx).unwrap();
    assert_eq!(f.ide.documents().count(), 0);
    assert_eq!(fs::read_to_string(&api).unwrap(), SERVER);
    assert_eq!(fs::read_to_string(&ts).unwrap(), CLIENT);
}

#[test]
fn each_root_decides_for_its_own_files() {
    let mut f = fixture();
    let api = f.server.join("src/api.rs");
    let ts = f.client.join("src/client.ts");
    let web = f.ide.roots()[1].id();
    // Sharing turned off for the client root: a request naming its file
    // is refused as a whole, a request for the server alone goes ahead,
    // and a plan naming the client file is refused.
    f.ide
        .set_root_permission(web, Permission::ExternalSharing, false)
        .unwrap();
    let refused = try_prepare(&f, &[&api, &ts]).unwrap_err();
    assert!(refused.to_string().contains("web"), "{refused}");
    let prepared = prepare(&f, &[&api]);
    let shared = prepared.shared_files();
    assert_eq!(shared.len(), 1, "{shared:?}");
    assert!(!prepared.body.contains("fetch("), "{}", prepared.body);
    let plan = parse_edit_plan(&rename_plan(revision_of(&shared, &api), 1)).unwrap();
    let why = f
        .ide
        .proposal_from_plan("AI: rename", "local/m", &plan, &shared)
        .unwrap_err()
        .join("; ");
    assert!(why.contains("web/src/client.ts"), "{why}");

    // Shared while allowed, then revoked before the plan comes back: the
    // whole plan is refused, nothing partial.
    f.ide
        .set_root_permission(web, Permission::ExternalSharing, true)
        .unwrap();
    let prepared = prepare(&f, &[&api, &ts]);
    let shared = prepared.shared_files();
    assert_eq!(shared.len(), 2);
    let plan = parse_edit_plan(&rename_plan(
        revision_of(&shared, &api),
        revision_of(&shared, &ts),
    ))
    .unwrap();
    f.ide
        .set_root_permission(web, Permission::ExternalSharing, false)
        .unwrap();
    let why = f
        .ide
        .proposal_from_plan("AI: rename", "local/m", &plan, &shared)
        .unwrap_err()
        .join("; ");
    assert!(why.contains("web/src/client.ts: refused"), "{why}");
    // A path in the primary root's spelling cannot reach another root.
    let sneaky = rename_plan(revision_of(&shared, &api), revision_of(&shared, &ts))
        .replace("web/src/client.ts", "../web/src/client.ts");
    assert!(
        parse_edit_plan(&sneaky).is_err() || {
            let plan = parse_edit_plan(&sneaky).unwrap();
            f.ide.proposal_from_plan("AI", "m", &plan, &shared).is_err()
        }
    );
}

#[test]
fn a_change_in_either_root_after_sharing_stops_the_whole_change() {
    let mut f = fixture();
    let api = f.server.join("src/api.rs");
    let ts = f.client.join("src/client.ts");
    // The server file is open in the editor; the client file is closed.
    let doc = f.ide.open_file(&api).unwrap();
    let prepared = prepare(&f, &[&api, &ts]);
    let shared = prepared.shared_files();
    let plan = parse_edit_plan(&rename_plan(
        revision_of(&shared, &api),
        revision_of(&shared, &ts),
    ))
    .unwrap();

    // Changed on disk after sharing: refused before any proposal exists.
    fs::write(&ts, format!("// moved\n{CLIENT}")).unwrap();
    let why = f
        .ide
        .proposal_from_plan("AI: rename", "local/m", &plan, &shared)
        .unwrap_err()
        .join("; ");
    assert!(why.contains("changed on disk"), "{why}");
    fs::write(&ts, CLIENT).unwrap();

    // Changed during the review: the reviewed apply finds the conflict and
    // changes neither root.
    let proposal = f
        .ide
        .proposal_from_plan("AI: rename", "local/m", &plan, &shared)
        .unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    fs::write(&ts, format!("{CLIENT}// later\n")).unwrap();
    let conflicts = f
        .ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap_err();
    assert!(!conflicts.is_empty());
    assert_eq!(f.ide.document(doc).unwrap().text.text(), SERVER);
    assert!(f.ide.transactions().is_empty());
}

#[test]
fn a_root_label_is_not_judged_as_a_folder_name() {
    // A root whose folder is called `build` is still shared; a build
    // folder inside a root is not.
    let mut f = fixture();
    let build = f.server.parent().unwrap().join("build");
    fs::create_dir_all(build.join("src")).unwrap();
    fs::create_dir_all(build.join("target")).unwrap();
    fs::write(build.join("src/gen.ts"), "export const x = 1;\n").unwrap();
    fs::write(build.join("target/out.ts"), "export const y = 2;\n").unwrap();
    let before = f.ide.roots_generation();
    f.ide.add_roots(vec![build.clone()]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while f.ide.roots_generation() == before {
        assert!(Instant::now() < deadline);
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(10));
    }
    let prepared = prepare(
        &f,
        &[&build.join("src/gen.ts"), &build.join("target/out.ts")],
    );
    assert!(
        prepared.body.contains("build/src/gen.ts"),
        "{}",
        prepared.body
    );
    assert!(!prepared.body.contains("const y"), "{}", prepared.body);
}

/// Reviewed configuration and version-control file edits: a plan that
/// changes a manifest and `.gitignore` is applied to buffers through the
/// review, and nothing is saved, staged or committed.
#[test]
fn config_and_vcs_files_are_edited_only_through_the_review() {
    let mut f = fixture();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&f.server)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &f.server)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let manifest = "[package]\nname = \"server\"\n";
    fs::write(f.server.join("Cargo.toml"), manifest).unwrap();
    fs::write(f.server.join(".gitignore"), "/target\n").unwrap();
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.invalid",
        "commit",
        "-q",
        "-m",
        "init",
    ]);
    let cargo = f.server.join("Cargo.toml");
    let ignore = f.server.join(".gitignore");
    let prepared = prepare(&f, &[&cargo, &ignore]);
    let shared = prepared.shared_files();
    assert_eq!(shared.len(), 2, "{shared:?}");
    let plan = serde_json::json!({
        "explanation": "ignore logs and add an edition",
        "changes": [
            {"path": "server/Cargo.toml", "revision": revision_of(&shared, &cargo).to_string(),
             "edits": [{"start_line": 3, "end_line": 2, "old_text": "",
                "new_text": "edition = \"2024\"\n"}]},
            {"path": "server/.gitignore", "revision": revision_of(&shared, &ignore).to_string(),
             "edits": [{"start_line": 2, "end_line": 1, "old_text": "", "new_text": "*.log\n"}]}
        ]
    })
    .to_string();
    let proposal = f
        .ide
        .proposal_from_plan(
            "AI: config",
            "local/m",
            &parse_edit_plan(&plan).unwrap(),
            &shared,
        )
        .unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    f.ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    let text = |path: &Path| {
        f.ide
            .documents()
            .find(|d| d.path == path)
            .unwrap()
            .text
            .text()
    };
    assert!(text(&cargo).ends_with("edition = \"2024\"\n"));
    assert_eq!(text(&ignore), "/target\n*.log\n");
    // Nothing written, staged or committed.
    assert_eq!(fs::read_to_string(&cargo).unwrap(), manifest);
    assert_eq!(git(&["status", "--porcelain"]), "");
    assert_eq!(git(&["rev-list", "--count", "HEAD"]).trim(), "1");
}
