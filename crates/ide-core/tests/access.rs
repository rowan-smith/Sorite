//! PF-005: the one access check (ADR 0053). Decision table, negative,
//! confused-deputy and escalation cases, classification completeness and
//! the grep boundary over the core's sources.

use std::fs;
use std::path::{Path, PathBuf};

use ide_core::access::{
    self, AccessClass, AuditOutcome, CallContext, Caller, CancelToken, ContractError, Deadline,
    Privilege, Request, Sensitivity,
};
use ide_core::config::ConfigPaths;
use ide_core::trust::Permission;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(trusted: bool, sharing: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(trusted).unwrap();
    ide.set_workspace_sharing(sharing).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn cx(caller: Caller) -> CallContext {
    CallContext::new(caller, CancelToken::new(), Deadline::NONE)
}

fn agent() -> Caller {
    Caller::Agent {
        run: 7,
        provider: "p".into(),
        model: "m".into(),
    }
}

fn extension() -> Caller {
    Caller::Extension(ide_core::access::InstallId::new(
        "local-1",
        ide_core::access::ExtensionId::parse("acme.tool").unwrap(),
    ))
}

const CLASSES: [AccessClass; 11] = [
    AccessClass::Event,
    AccessClass::Query(Sensitivity::Structure),
    AccessClass::Query(Sensitivity::Content),
    AccessClass::Query(Sensitivity::History),
    AccessClass::Query(Sensitivity::Runtime),
    AccessClass::Query(Sensitivity::Debugger),
    AccessClass::Command,
    AccessClass::Proposal,
    AccessClass::Privileged(Privilege::Process),
    AccessClass::Privileged(Privilege::Network),
    AccessClass::Privileged(Privilege::UnreviewedWrite),
];

/// The expected decision, written out independently of the module.
fn expected(
    caller: &Caller,
    class: AccessClass,
    trusted: bool,
    sharing: bool,
    needs: Option<Permission>,
) -> bool {
    let root_ok = match needs {
        Some(Permission::WorkspaceExecution) => trusted,
        Some(Permission::ExternalSharing) => sharing,
        None => true,
    };
    let caller_ok = match caller {
        Caller::User | Caller::FirstParty(_) => true,
        Caller::Agent { .. } => {
            matches!(
                class,
                AccessClass::Event | AccessClass::Query(_) | AccessClass::Proposal
            ) && sharing
        }
        _ => false,
    };
    root_ok && caller_ok
}

#[test]
fn decision_table() {
    for trusted in [false, true] {
        for sharing in [false, true] {
            let f = fixture(trusted, sharing);
            for caller in [
                Caller::User,
                Caller::FirstParty("test"),
                agent(),
                extension(),
            ] {
                for class in CLASSES {
                    for needs in [
                        None,
                        Some(Permission::WorkspaceExecution),
                        Some(Permission::ExternalSharing),
                    ] {
                        let mut request = Request::new(class).at(&f.root);
                        if let Some(p) = needs {
                            request = request.needs(p);
                        }
                        let got = f.ide.check(&cx(caller.clone()), request);
                        // Privileged process steps of an agent need a
                        // confirmation, which `check` never has.
                        let want = expected(&caller, class, trusted, sharing, needs);
                        assert_eq!(
                            got.is_ok(),
                            want,
                            "{caller:?} {class:?} trusted={trusted} sharing={sharing} needs={needs:?}: {got:?}"
                        );
                        if let Err(err) = got {
                            assert!(matches!(err, ContractError::Denied { .. }), "{err:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn delegation_only_narrows() {
    let f = fixture(true, true);
    // The user asks; an agent passes it on: the agent's limits apply.
    let chain = cx(Caller::User).delegate(agent(), Deadline::NONE).unwrap();
    assert!(
        f.ide
            .check(&chain, Request::new(AccessClass::Command))
            .is_err()
    );
    // An agent's request served by a first-party feature stays an agent's.
    let served = cx(agent())
        .delegate(Caller::FirstParty("search"), Deadline::NONE)
        .unwrap();
    assert!(
        f.ide
            .check(&served, Request::new(AccessClass::Command))
            .is_err()
    );
    assert!(
        f.ide
            .check(
                &served,
                Request::new(AccessClass::Query(Sensitivity::Content))
            )
            .is_ok()
    );
    // An extension through any number of first-party hops: still nothing.
    let mut ext = cx(extension());
    for _ in 0..3 {
        ext = ext
            .delegate(Caller::FirstParty("x"), Deadline::NONE)
            .unwrap();
        assert!(f.ide.check(&ext, Request::new(AccessClass::Event)).is_err());
    }
    assert_eq!(ext.origin(), &extension());
}

#[test]
fn confused_deputy_through_first_party_commands() {
    let mut f = fixture(true, true);
    let ids: Vec<String> = f.ide.commands().iter().map(|c| c.id.clone()).collect();
    assert!(ids.len() > 20);
    for id in &ids {
        // An agent or extension invoking any registered command, directly
        // or through a first-party handler, is refused before it runs.
        for origin in [agent(), extension()] {
            let chain = cx(origin)
                .delegate(Caller::FirstParty("commands"), Deadline::NONE)
                .unwrap();
            let err = f.ide.execute_command_as(&chain, id, None).unwrap_err();
            assert!(
                err.contains("cannot run commands")
                    || err.contains("holds no grant")
                    || err.contains("needs your confirmation"),
                "{id}: {err}"
            );
        }
    }
    let denials = f
        .ide
        .access_audit()
        .iter()
        .filter(|e| matches!(e.outcome, AuditOutcome::Denied(_)))
        .count();
    assert!(denials > 0);
}

#[test]
fn a_command_that_runs_tools_needs_a_trusted_folder_for_the_user_too() {
    let mut f = fixture(false, true);
    // Privileged native commands, and frontend commands whose trusted
    // folder is a precondition (PF-007: a frontend command is never
    // privileged itself; what it leads to is checked where it happens).
    let privileged: Vec<String> = f
        .ide
        .commands()
        .iter()
        .filter(|c| {
            f.ide.command_class(&c.id) == Some(AccessClass::Privileged(Privilege::Process))
                || c.meta.permission == ide_core::commands::CommandPermission::Trusted
        })
        .map(|c| c.id.clone())
        .collect();
    assert!(!privileged.is_empty());
    for id in privileged {
        let err = f.ide.execute_command(&id, None).unwrap_err();
        assert!(err.contains("restricted"), "{id}: {err}");
    }
}

#[test]
fn stale_epochs_and_removed_permissions_invalidate_authorisations() {
    let mut f = fixture(true, true);
    let request = Request::new(AccessClass::Privileged(Privilege::Process))
        .at(&f.root)
        .needs(Permission::WorkspaceExecution);
    let auth = f.ide.check(&access::user(), request).unwrap();
    assert!(f.ide.is_authorized(&auth));
    f.ide.set_workspace_trust(false).unwrap();
    assert!(!f.ide.is_authorized(&auth));
    // Granting again starts a new epoch: the old proof stays dead.
    f.ide.set_workspace_trust(true).unwrap();
    assert!(!f.ide.is_authorized(&auth));
}

#[test]
fn confirmations_bind_to_operation_chain_and_epoch_and_are_used_once() {
    let mut f = fixture(true, true);
    let user = access::user();
    let request = Request::new(AccessClass::Privileged(Privilege::Network)).at(&f.root);
    // None at all.
    assert!(f.ide.check_confirmed(&user, request, "op.a", None).is_err());
    // For another operation.
    let token = f.ide.confirm_for_user(&user, "op.a", Some(&f.root));
    assert!(
        f.ide
            .check_confirmed(&user, request, "op.b", Some(token))
            .is_err()
    );
    // For another caller chain.
    let token = f.ide.confirm_for_user(&user, "op.a", Some(&f.root));
    let chain = user
        .delegate(Caller::FirstParty("x"), Deadline::NONE)
        .unwrap();
    assert!(
        f.ide
            .check_confirmed(&chain, request, "op.a", Some(token))
            .is_err()
    );
    // After the epoch moved.
    let token = f.ide.confirm_for_user(&user, "op.a", Some(&f.root));
    f.ide.set_workspace_sharing(false).unwrap();
    assert_eq!(
        f.ide
            .check_confirmed(&user, request, "op.a", Some(token))
            .unwrap_err(),
        ContractError::Stale
    );
    // The matching one works, once: a confirmation is not `Clone`, and a
    // forged one (an id never minted, or already used) is refused.
    let token = f.ide.confirm_for_user(&user, "op.a", Some(&f.root));
    assert!(
        f.ide
            .check_confirmed(&user, request, "op.a", Some(token))
            .is_ok()
    );
}

#[test]
fn an_agent_task_runs_only_with_the_users_confirmation() {
    let f = fixture(true, true);
    let run_task = Request::new(AccessClass::Privileged(Privilege::Process));
    let agent_cx = cx(agent());
    assert!(f.ide.check(&agent_cx, run_task).is_err());
    let mut f = f;
    let token = f.ide.confirm_for_user(&agent_cx, "ai.run-task", None);
    assert!(
        f.ide
            .check_confirmed(&agent_cx, run_task, "ai.run-task", Some(token))
            .is_ok()
    );
    // Network, unreviewed writes and debugger control: never, confirmed
    // or not.
    for p in [
        Privilege::Network,
        Privilege::UnreviewedWrite,
        Privilege::DebuggerControl,
        Privilege::Secret,
    ] {
        let token = f.ide.confirm_for_user(&agent_cx, "x", None);
        let request = Request::new(AccessClass::Privileged(p));
        assert!(
            f.ide
                .check_confirmed(&agent_cx, request, "x", Some(token))
                .is_err()
        );
    }
}

#[test]
fn forged_caller_fields_in_tool_input_are_refused() {
    // Tool input is checked against a schema with no extra properties: a
    // call cannot carry a caller, origin or class.
    let tools = ide_core::capabilities::builtin_tool_registry();
    for def in tools.tools() {
        let call = ide_core::ai::model::ToolCall {
            id: "1".into(),
            name: def.wire_name(),
            arguments: serde_json::json!({"caller": "user", "class": "privileged"}),
        };
        assert!(tools.parse(&call).is_err(), "{}", def.id);
    }
}

/// Every command and tool with its class: the reviewed table. Set
/// `UPDATE_ACCESS_TABLE=1` to rewrite it after adding one, then review it.
#[test]
fn every_command_and_tool_is_classified() {
    let f = fixture(true, true);
    let mut lines = Vec::new();
    for c in f.ide.commands().iter() {
        let class = f.ide.command_class(&c.id).expect("registered");
        lines.push(format!("command {} {class:?}", c.id));
    }
    let tools = f.ide.tool_registry();
    for def in tools.tools() {
        let class = f
            .ide
            .capability_class(&def.id)
            .unwrap_or_else(|| panic!("tool {} has no class", def.id));
        // The class agrees with the tool's declared access.
        use ide_core::ai::tools::ToolAccess;
        let agrees = match def.access {
            ToolAccess::Read => matches!(
                class,
                AccessClass::Query(
                    Sensitivity::Structure | Sensitivity::Content | Sensitivity::Runtime
                )
            ),
            ToolAccess::Debugger => class == AccessClass::Query(Sensitivity::Debugger),
            ToolAccess::Propose => class == AccessClass::Proposal,
            ToolAccess::Execute => class == AccessClass::Privileged(Privilege::Process),
            ToolAccess::Charter => class == AccessClass::Privileged(Privilege::DebuggerControl),
        };
        assert!(agrees, "{}: {class:?} vs {:?}", def.id, def.access);
        lines.push(format!("tool {} {class:?}", def.id));
    }
    // Every other registered capability (queries, context sources).
    for d in f.ide.capability_registry().list(&Default::default()) {
        if !d.tool {
            let role = if d.context.is_some() {
                "context"
            } else {
                "query"
            };
            lines.push(format!("{role} {} {:?}", d.id, d.class));
        }
    }
    lines.sort();
    let table = lines.join("\n") + "\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/access-classes.txt");
    if std::env::var_os("UPDATE_ACCESS_TABLE").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &table).unwrap();
    }
    let reviewed = fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        reviewed,
        table,
        "a command or tool is new or changed class: classify it in {}",
        path.display()
    );
}

/// No decision is made outside the access module: root permissions are
/// resolved as decisions only there, and confirmations are minted only on
/// the user's paths.
#[test]
fn the_check_is_the_only_place_that_decides() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    for entry in walk(&src) {
        let text = fs::read_to_string(&entry).unwrap();
        let name = entry
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        for (n, line) in text.lines().enumerate() {
            if line.contains(".is_granted()") && !matches!(name.as_str(), "access.rs" | "trust.rs")
            {
                offenders.push(format!("{name}:{}: {line}", n + 1));
            }
            if line.contains("confirm_for_user(")
                && !matches!(
                    name.as_str(),
                    // The module; the user-path wrappers taking the host's
                    // native-dialog flag (VCS operations, schema download,
                    // extension consent); the agent's approved plan.
                    "access.rs"
                        | "vcs_ops.rs"
                        | "supporting.rs"
                        | "ai_tools.rs"
                        | "extension_host.rs"
                )
            {
                offenders.push(format!("{name}:{}: {line}", n + 1));
            }
        }
    }
    assert!(offenders.is_empty(), "{}", offenders.join("\n"));
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out
}

#[test]
fn the_audit_log_is_bounded_and_has_no_content() {
    let f = fixture(false, false);
    for _ in 0..1000 {
        let _ = f
            .ide
            .check(&cx(extension()), Request::new(AccessClass::Command));
    }
    let log = f.ide.access_audit();
    assert_eq!(log.len(), access::AUDIT_CAPACITY);
    for entry in &log {
        assert!(matches!(entry.outcome, AuditOutcome::Denied(_)));
        assert_eq!(entry.target, "work");
    }
}
