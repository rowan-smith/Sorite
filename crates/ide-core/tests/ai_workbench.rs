//! AW-004: the AI workbench's contributions exist only while AI is on,
//! with AI off the registries are exactly those of a build without AI,
//! and the workbench activates lazily on first use.

use ide_contracts::Origin;
use ide_core::ai_workbench::{self, ActivationCause};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

fn ide_with(config: &std::path::Path, settings: &str) -> Ide {
    std::fs::create_dir_all(config).unwrap();
    std::fs::write(config.join("settings.toml"), settings).unwrap();
    Ide::new(IdeOptions::new(ConfigPaths::at(config)))
}

const AI_ON: &str = "[ai]\nenabled = true\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\"]\n\n[ai.routes]\nchat = \"local/small\"\n";

/// Everything the registries hold that a person could see.
fn snapshot(ide: &Ide) -> (Vec<String>, Vec<String>) {
    let mut commands: Vec<String> = ide.commands().iter().map(|c| c.id.clone()).collect();
    commands.sort();
    (ide.presentation().ids_of(&Origin::BuiltIn), commands)
}

fn workbench_commands() -> Vec<String> {
    ai_workbench::COMMANDS
        .iter()
        .map(|(id, _)| (*id).to_owned())
        .collect()
}

#[test]
fn with_ai_off_nothing_is_registered_and_the_registries_match_a_build_without_ai() {
    let dir = tempfile::tempdir().unwrap();
    let unconfigured = ide_with(&dir.path().join("none"), "");
    let off = ide_with(
        &dir.path().join("off"),
        &AI_ON.replace("enabled = true", "enabled = false"),
    );
    assert!(!off.ai_enabled());
    assert_eq!(snapshot(&unconfigured), snapshot(&off));
    let (ids, commands) = snapshot(&off);
    for id in ai_workbench::presentation_ids() {
        assert!(!ids.contains(&id), "{id} registered with AI off");
    }
    for id in workbench_commands() {
        assert!(!commands.contains(&id), "{id} listed with AI off");
    }
}

#[test]
fn turning_ai_on_registers_the_contributions_and_turning_it_off_removes_them() {
    let dir = tempfile::tempdir().unwrap();
    let baseline = snapshot(&ide_with(&dir.path().join("none"), ""));
    let mut ide = ide_with(&dir.path().join("on"), AI_ON);
    assert!(ide.ai_enabled());

    let (ids, commands) = snapshot(&ide);
    for id in ai_workbench::presentation_ids() {
        assert!(ids.contains(&id), "{id} missing with AI on");
    }
    for id in workbench_commands() {
        assert!(commands.contains(&id), "{id} missing with AI on");
    }
    let tab = ide
        .presentation()
        .tab_type(ai_workbench::CONVERSATION_TAB)
        .expect("conversation tab type");
    assert!(tab.restore);
    let status = ide
        .presentation()
        .status_item(ai_workbench::ACTIVITY_STATUS)
        .expect("activity status");
    assert_eq!(status.command.as_deref(), Some("sorite.ai.showAgents"));
    // Only the workbench's own entries are added.
    let added: Vec<&String> = ids.iter().filter(|i| !baseline.0.contains(i)).collect();
    assert_eq!(added.len(), ai_workbench::presentation_ids().len());

    ide.set_ai_enabled(false);
    assert_eq!(snapshot(&ide), baseline, "AI off restores the baseline");
    ide.set_ai_enabled(true);
    assert_eq!(snapshot(&ide).0, ids, "and on registers them again");
    ide.set_ai_enabled(true);
    assert_eq!(snapshot(&ide).0, ids, "repeated syncs change nothing");
}

#[test]
fn the_workbench_activates_on_first_use_only_and_never_with_ai_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide_with(dir.path(), AI_ON);
    assert!(
        ide.ai_workbench_activation().is_none(),
        "starting (and restoring) does not activate"
    );
    let first = ide
        .activate_ai_workbench(ActivationCause::View(ai_workbench::SESSIONS_VIEW.into()))
        .unwrap();
    let again = ide
        .activate_ai_workbench(ActivationCause::Command("sorite.ai.newConversation".into()))
        .unwrap();
    assert_eq!(first, again, "activation happens once");
    assert_eq!(
        first.cause,
        ActivationCause::View(ai_workbench::SESSIONS_VIEW.into())
    );
    // Both parts, so that a slow one on another machine can be told.
    assert!(
        first.took < std::time::Duration::from_millis(50),
        "activation took {:?}, of it {:?} for the conversations",
        first.took,
        first.conversations
    );
    // With no earlier history to move, activation writes nothing (a
    // durable write on the owner thread cost 60 ms on Windows CI).
    let store = ConfigPaths::at(dir.path()).conversations();
    assert!(
        !std::fs::read_dir(&store).is_ok_and(|mut d| d.next().is_some()),
        "activation wrote to {}",
        store.display()
    );

    ide.set_ai_enabled(false);
    assert!(ide.ai_workbench_activation().is_none());
    assert!(
        ide.activate_ai_workbench(ActivationCause::ConversationTab)
            .is_err()
    );
    ide.set_ai_enabled(true);
    assert!(
        ide.ai_workbench_activation().is_none(),
        "forgotten when off"
    );
    let next = ide
        .activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    assert_eq!(next.cause, ActivationCause::ConversationTab);
}
