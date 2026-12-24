//! AG-015: version control and package work in agent sessions. Queries
//! and proposals keep the rules they have outside a session; a change set
//! (files to stage and a commit message) is staged only when the person
//! uses it; and no VCS or package write path is reachable by an agent.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_contracts::wire::{CharterRequest, ContractError};
use ide_contracts::{AgentBinding, CallContext, Caller, CancelToken, Deadline};
use ide_core::agent_sessions::RouteBinding;
use ide_core::agent_vcs::CommitProposalState;
use ide_core::ai_tools::{AgentTools, ToolSession};
use ide_core::capabilities::CapabilityFilter;
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};
use ide_vcs::OperationRequest;

const RUN: u64 = 7;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    ide_core::containment::use_test_supervisor();
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    git(&root, &["init", "-q"]);
    fs::write(root.join("src/a.txt"), "one\n").unwrap();
    fs::write(root.join("src/b.txt"), "two\n").unwrap();
    fs::write(
        root.join("package.json"),
        "{ \"name\": \"shop\", \"version\": \"1.0.0\", \"dependencies\": {} }\n",
    )
    .unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "init"]);
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.vcs.debounce = Duration::from_millis(20);
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    ide.vcs_activate();
    let mut f = Fixture {
        _dir: dir,
        root,
        ide,
    };
    f.settle("the repository", |ide| {
        !ide.vcs_discovering() && ide.vcs_repositories().len() == 1
    });
    f
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&mut self.ide) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Change `a.txt`, add an untracked `c.txt`, and wait for the status.
    fn change(&mut self) {
        fs::write(self.root.join("src/a.txt"), "one!\n").unwrap();
        fs::write(self.root.join("src/c.txt"), "new\n").unwrap();
        self.ide.vcs_refresh();
        let (a, c) = (self.root.join("src/a.txt"), self.root.join("src/c.txt"));
        self.settle("the changes", |ide| {
            ide.vcs_path_status(&a).is_some() && ide.vcs_path_status(&c).is_some()
        });
    }

    fn staged(&self) -> String {
        git(&self.root, &["diff", "--cached", "--name-only"])
    }

    fn commits(&self) -> String {
        git(&self.root, &["rev-list", "--count", "HEAD"])
    }
}

fn route() -> RouteBinding {
    RouteBinding {
        provider: "p".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    }
}

fn approve(f: &mut Fixture) -> CallContext {
    approve_for(f, RUN)
}

/// A session for an agent run's tools.
fn session(f: &mut Fixture) -> (CallContext, AgentTools) {
    let mut tools = AgentTools::new("p/m");
    let cx = approve_for(f, tools.run());
    tools.bind_agent_session(cx.agent_session());
    tools.set_endpoint(&route().endpoint);
    (cx, tools)
}

fn approve_for(f: &mut Fixture, run: u64) -> CallContext {
    let request = CharterRequest {
        roots: f
            .ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: Vec::new(),
        tests: Vec::new(),
        classes: vec!["debug.observe".into()],
        budgets: None,
        purpose: "tidy up the change".into(),
    };
    let draft = f.ide.agent_charter_draft(run, route(), &request).unwrap();
    let session = f.ide.approve_agent_charter(draft).unwrap();
    CallContext::new(
        Caller::Agent {
            run,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(AgentBinding {
        session,
        generation: f.ide.agent_session(session).unwrap().generation,
    })
    .with_route_endpoint("http://127.0.0.1:9/v1")
}

fn reason<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
    match result {
        Ok(ok) => panic!("allowed: {ok:?}"),
        Err(ContractError::Denied { reason, .. }) => reason,
        Err(other) => format!("{other:?}"),
    }
}

fn strings(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| (*p).to_owned()).collect()
}

/// Call tool `id` of the registry as the session's agent.
fn call(
    f: &mut Fixture,
    tools: &mut AgentTools,
    id: &str,
    args: serde_json::Value,
) -> Result<ide_ai::tools::ToolStart, ide_ai::tools::ToolError> {
    let registry = f.ide.tool_registry();
    let def = registry
        .by_id(id)
        .unwrap_or_else(|| panic!("no tool {id}"))
        .clone();
    let input = (def.validate)(&def, &args)?;
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools,
    };
    ide_ai::tools::ToolHost::start_tool(&mut s, 1, &input, &def.limits, None)
}

fn done_json(started: ide_ai::tools::ToolStart) -> serde_json::Value {
    match started {
        ide_ai::tools::ToolStart::Done(out) => serde_json::from_str(&out.content).unwrap(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_change_set_is_staged_only_when_the_person_uses_it() {
    let mut f = fixture();
    f.change();
    let cx = approve(&mut f);
    let session = cx.agent_session().unwrap().session;
    let message = "Shout in a\n\nAnd add c.";
    let id = f
        .ide
        .agent_propose_commit(&cx, &strings(&["src/a.txt", "src/c.txt"]), message)
        .unwrap();
    // Proposed: nothing staged, nothing committed.
    assert_eq!(f.staged(), "");
    assert_eq!(f.commits(), "1");
    let view = f.ide.agent_session(session).unwrap();
    let proposal = &view.commits[0];
    assert_eq!(proposal.state, CommitProposalState::Waiting);
    assert_eq!(proposal.message, message);
    assert_eq!(
        proposal.paths,
        [f.root.join("src/a.txt"), f.root.join("src/c.txt")]
    );
    assert_eq!(
        f.ide.agent_commit_proposal_state(&cx, id).unwrap(),
        CommitProposalState::Waiting
    );
    // The person uses it: exactly those files are staged; they commit.
    let (text, skipped) = f.ide.use_agent_commit_proposal(session, id).unwrap();
    assert_eq!(text, message);
    assert!(skipped.is_empty());
    let root = f.root.clone();
    let deadline = Instant::now() + Duration::from_secs(20);
    while git(&root, &["diff", "--cached", "--name-only"]) != "src/a.txt\nsrc/c.txt" {
        assert!(Instant::now() < deadline, "staged: {}", f.staged());
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(10));
    }
    assert_eq!(f.commits(), "1", "the person commits, not the proposal");
    assert_eq!(
        f.ide.agent_commit_proposal_state(&cx, id).unwrap(),
        CommitProposalState::Used
    );
    assert!(f.ide.use_agent_commit_proposal(session, id).is_err());
    // A dismissed one stages nothing.
    fs::write(f.root.join("src/b.txt"), "two!\n").unwrap();
    f.ide.vcs_refresh();
    let b = f.root.join("src/b.txt");
    f.settle("b changed", |ide| ide.vcs_path_status(&b).is_some());
    let other = f
        .ide
        .agent_propose_commit(&cx, &strings(&["src/b.txt"]), "b")
        .unwrap();
    assert!(f.ide.dismiss_agent_commit_proposal(session, other));
    assert!(f.ide.use_agent_commit_proposal(session, other).is_err());
    assert!(!f.staged().contains("b.txt"));
    // The person keeps the proposals after the session ends.
    f.ide.end_agent_session(session);
    assert_eq!(f.ide.agent_session(session).unwrap().commits.len(), 2);
}

#[test]
fn a_change_set_names_only_changed_shared_files_of_one_repository() {
    let mut f = fixture();
    f.change();
    let cx = approve(&mut f);
    let cases: &[(&[&str], &str, &str)] = &[
        (&[], "m", "1 to 64 files"),
        (&["src/a.txt"], "  \n", "needs a commit message"),
        (&["src/a.txt"], "a\0b", "at most 4096 bytes"),
        (&["src/b.txt"], "m", "has no changes"),
        (
            &["../outside.txt"],
            "m",
            "relative path inside the workspace",
        ),
        (&["/etc/passwd"], "m", "relative path inside the workspace"),
        (
            &[".git/config"],
            "m",
            "version-control, build or dependency folder",
        ),
        (&["src"], "m", "has no changes"),
    ];
    for (paths, message, why) in cases {
        let got = reason(f.ide.agent_propose_commit(&cx, &strings(paths), message));
        assert!(got.contains(why), "{paths:?}: {got}");
    }
    let many: Vec<String> = (0..65).map(|i| format!("src/{i}.txt")).collect();
    let got = reason(f.ide.agent_propose_commit(&cx, &many, "m"));
    assert!(got.contains("1 to 64 files"), "{got}");
    let long = "x".repeat(4097);
    let got = reason(
        f.ide
            .agent_propose_commit(&cx, &strings(&["src/a.txt"]), &long),
    );
    assert!(got.contains("at most 4096 bytes"), "{got}");
    // Outside a session there is no change set.
    let plain = CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    );
    let got = reason(
        f.ide
            .agent_propose_commit(&plain, &strings(&["src/a.txt"]), "m"),
    );
    assert!(got.contains("only in an agent session"), "{got}");
    // Without the sharing grant, refused like any proposal (in a session
    // approved after the grant was withdrawn).
    f.ide.set_workspace_sharing(false).unwrap();
    f.ide.end_agent_session(cx.agent_session().unwrap().session);
    f.ide.agent_cleanup_at(Instant::now());
    let cx = approve(&mut f);
    let got = reason(
        f.ide
            .agent_propose_commit(&cx, &strings(&["src/a.txt"]), "m"),
    );
    assert!(got.contains("shar"), "{got}");
    assert_eq!(f.staged(), "");
}

#[test]
fn every_vcs_and_package_write_path_refuses_an_agent() {
    let mut f = fixture();
    f.change();
    git(&f.root, &["add", "src/a.txt"]);
    let cx = approve(&mut f);
    let session = cx.agent_session().unwrap().session;

    // Provider operations, reviewed by the person, still cannot run for
    // the agent: a write is an unreviewed write, a read a command.
    let target = f
        .ide
        .vcs_operations(&f.root)
        .into_iter()
        .find(|o| o.target.provider == "git")
        .unwrap()
        .target;
    for request in [
        OperationRequest::new("git.commit").arg("message", "agent"),
        OperationRequest::new("git.commit")
            .arg("message", "agent")
            .arg("amend", "true"),
        OperationRequest::new("git.reflog"),
    ] {
        let plan = f.ide.vcs_plan_operation(&target, request).unwrap();
        // Even with the person's own confirmation of exactly this plan.
        let confirmation = f.ide.confirm_for_user(
            &ide_core::access::user(),
            &Ide::vcs_operation_key(plan.id),
            Some(&f.root),
        );
        let err = f
            .ide
            .vcs_run_operation_as(&cx, plan.id, Some(confirmation))
            .unwrap_err();
        assert!(err.contains("agent"), "{err}");
    }
    assert!(f.ide.vcs_operation_runs().is_empty());

    // Every version control, hosting and package command.
    let ids: Vec<String> = f
        .ide
        .commands()
        .iter()
        .map(|d| d.id.clone())
        .filter(|id| {
            id.starts_with("vcs.") || id.starts_with("packages.") || id.starts_with("git.")
        })
        .collect();
    assert!(ids.len() >= 10, "{ids:?}");
    let (mut cx, mut session) = (cx, session);
    for id in &ids {
        // Refusals past ten a minute drain the session (a flood): go on
        // in a fresh one.
        if f.ide.agent_session(session).unwrap().state
            != ide_core::agent_sessions::AgentSessionState::Active
        {
            f.ide.agent_cleanup_at(Instant::now());
            cx = approve(&mut f);
            session = cx.agent_session().unwrap().session;
        }
        let before = f.ide.agent_session(session).unwrap().audit.len();
        let err = f.ide.execute_command_as(&cx, id, None).unwrap_err();
        assert!(err.contains("agent"), "{id}: {err}");
        assert!(
            f.ide.agent_session(session).unwrap().audit.len() > before,
            "{id} was not accounted"
        );
    }
    assert!(f.ide.vcs_operation_runs().is_empty());
    assert!(f.ide.package_runs().is_empty());

    // No tool or capability writes to version control or packages: they
    // are reads, or the change set proposal.
    let registry = f.ide.tool_registry();
    for def in registry.tools() {
        let words = ["vcs", "git", "package", "dependenc", "commit"];
        if !words.iter().any(|w| def.id.contains(w)) {
            continue;
        }
        let expected = if def.id == "sorite.propose_commit" {
            ide_ai::tools::ToolAccess::Charter
        } else {
            ide_ai::tools::ToolAccess::Read
        };
        assert_eq!(def.access, expected, "{}", def.id);
    }
    for d in f
        .ide
        .capability_registry()
        .list(&CapabilityFilter::default())
    {
        use ide_contracts::wire::{AccessClass, Privilege};
        assert!(
            !matches!(
                d.class,
                AccessClass::Command
                    | AccessClass::Privileged(Privilege::UnreviewedWrite)
                    | AccessClass::Privileged(Privilege::Network)
                    | AccessClass::Privileged(Privilege::Secret)
            ),
            "{} is {:?}",
            d.id,
            d.class
        );
    }

    // run_task is no way around: a `git commit` or `npm install` task.
    f.ide.end_agent_session(session);
    f.ide.agent_cleanup_at(Instant::now());
    let (_cx, mut tools) = self::session(&mut f);
    for task in ["git-commit", "npm-install"] {
        let err = call(
            &mut f,
            &mut tools,
            "sorite.run_task",
            serde_json::json!({ "task_id": task }),
        )
        .unwrap_err();
        assert!(
            err.message.contains("tasks run only through the charter"),
            "{err:?}"
        );
    }
    // Nor an edit into the repository's own files (hooks, config).
    for path in [".git/hooks/pre-commit", ".git/config"] {
        let err = call(
            &mut f,
            &mut tools,
            "sorite.propose_edit",
            serde_json::json!({ "explanation": "x", "new_files": [{ "path": path, "text": "#!/bin/sh\n" }] }),
        )
        .unwrap_err();
        assert!(err.message.contains("refused"), "{path}: {err:?}");
    }
    assert_eq!(f.commits(), "1");
    assert_eq!(f.staged(), "src/a.txt", "the person's staging is untouched");
}

#[test]
fn queries_and_manifest_edits_keep_their_rules_in_a_session() {
    let mut f = fixture();
    f.change();
    let (cx, mut tools) = session(&mut f);
    // The diff reads an open document's base, as outside a session.
    let a = f.ide.open_file(&f.root.join("src/a.txt")).unwrap();
    f.settle("the base", |ide| ide.vcs_document_changes(a).is_some());
    // Status and diff are reads under the sharing grant, as outside.
    for (id, args) in [
        ("sorite.vcs_status", serde_json::json!({})),
        (
            "sorite.vcs_diff",
            serde_json::json!({ "path": "src/a.txt" }),
        ),
    ] {
        let started = f.ide.call_capability(&cx, id, args);
        assert!(started.is_ok(), "{id}: {:?}", started.err());
    }
    // A manifest edit is an ordinary edit proposal: read, then proposed
    // for review (pending the person), and nothing installs.
    let read = call(
        &mut f,
        &mut tools,
        "sorite.read_range",
        serde_json::json!({ "path": "package.json", "start_line": 1, "end_line": 5 }),
    )
    .unwrap();
    let ide_ai::tools::ToolStart::Done(read) = read else {
        panic!("{read:?}")
    };
    let revision = read
        .content
        .split("revision ")
        .nth(1)
        .and_then(|r| r.split(',').next())
        .unwrap()
        .to_owned();
    let old = "{ \"name\": \"shop\", \"version\": \"1.0.0\", \"dependencies\": {} }";
    let new = "{ \"name\": \"shop\", \"version\": \"1.0.0\", \"dependencies\": { \"left-pad\": \"1.3.0\" } }";
    let started = call(
        &mut f,
        &mut tools,
        "sorite.propose_edit",
        serde_json::json!({ "explanation": "add left-pad", "changes": [{
            "path": "package.json", "revision": revision,
            "edits": [{ "start_line": 1, "end_line": 1, "old_text": old, "new_text": new }]
        }] }),
    )
    .unwrap();
    assert!(
        matches!(started, ide_ai::tools::ToolStart::Pending),
        "{started:?}"
    );
    assert!(
        fs::read_to_string(f.root.join("package.json"))
            .unwrap()
            .contains("{}"),
        "unchanged until the person applies it"
    );
    let out = done_json(
        call(
            &mut f,
            &mut tools,
            "sorite.propose_commit",
            serde_json::json!({ "paths": ["src/a.txt"], "message": "Shout" }),
        )
        .unwrap(),
    );
    assert_eq!(out["state"], "waiting", "{out}");
    let started = call(
        &mut f,
        &mut tools,
        "sorite.commit_proposal_state",
        serde_json::json!({ "proposal": 1 }),
    );
    assert!(started.is_ok(), "{:?}", started.err());
    // The tool takes paths and a message only.
    let err = call(
        &mut f,
        &mut tools,
        "sorite.propose_commit",
        serde_json::json!({ "paths": ["src/a.txt"], "message": "m", "push": true }),
    )
    .unwrap_err();
    assert_eq!(err.kind, ide_ai::tools::ToolErrorKind::InvalidInput);
    assert!(f.ide.package_runs().is_empty());
    assert_eq!(f.staged(), "");
}
