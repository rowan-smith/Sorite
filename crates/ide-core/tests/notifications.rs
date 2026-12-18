//! NF-R8: the notification store. Notices land as notifications; keys
//! deduplicate; the store, titles and texts are bounded and redacted; a
//! flood stays within the bound; tasks report start and outcome and are
//! cancelled through their notification; an extension's action runs with
//! the extension's grants, not the person's.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::runtime::InstallId;
use ide_core::contracts::wire::ExtensionId;
use ide_core::invalidations::Invalidation;
use ide_core::languages::provider::TaskAction;
use ide_core::notifications::{
    MAX_NOTIFICATIONS, MAX_TEXT_BYTES, NotificationAction, NotificationLevel, NotificationSource,
    NotificationSpec,
};
use ide_core::tasks::{TaskCommand, TaskConfig};
use ide_core::{Ide, IdeOptions, Notice};

fn fake_proc() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-proc{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-process", "--bin", "ide-fake-proc"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

fn ide() -> (tempfile::TempDir, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    (dir, ide)
}

fn spec(title: &str, text: &str) -> NotificationSpec {
    NotificationSpec::new(
        NotificationLevel::Info,
        NotificationSource::Subsystem("test"),
        title,
        text,
    )
}

fn marked(ide: &mut Ide) -> bool {
    ide.take_invalidations()
        .contains(&Invalidation::Notifications)
}

#[test]
fn notices_land_keys_deduplicate_and_pages_report_changes_and_removals() {
    let (_dir, mut ide) = ide();
    ide.take_invalidations();
    ide.take_notices();
    let start = ide.notifications_since(0).revision;

    let a = ide.notify(spec("A", "first"));
    assert!(marked(&mut ide));
    let mut keyed = spec("B", "once");
    keyed.key = Some("b".into());
    let b = ide.notify(keyed.clone());
    keyed.text = "twice".into();
    assert_eq!(ide.notify(keyed), b, "same source and key: one entry");
    let page = ide.notifications_since(start);
    assert_eq!(page.live, [a, b]);
    let entry = ide.notification(b).unwrap();
    assert_eq!((entry.count, entry.text.as_str()), (2, "twice"));

    // Only what changed since a revision comes back; dismissals show as
    // missing ids.
    let seen = page.revision;
    assert!(ide.notifications_since(seen).changed.is_empty());
    assert!(ide.dismiss_notification(a));
    let page = ide.notifications_since(seen);
    assert!(page.changed.is_empty());
    assert_eq!(page.live, [b]);

    // Every core notice becomes a notification (source `core`).
    ide.dismiss_all_notifications();
    assert!(ide.notifications_since(0).live.is_empty());

    // Every core notice becomes a notification (source `core`): a typo in
    // settings.toml gives a warning notice once the commands are known.
    let dir = tempfile::tempdir().unwrap();
    let config = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[keybindings]\n\"no.such\" = \"Alt+2\"\n",
    )
    .unwrap();
    let mut other = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    other.take_notices();
    let seen = other.notifications_since(0).revision;
    other.check_keybindings();
    let notices = other.take_notices();
    assert!(notices.iter().any(|n| matches!(n, Notice::Warning(_))));
    let page = other.notifications_since(seen);
    let core: Vec<_> = page
        .changed
        .iter()
        .filter(|n| n.source == NotificationSource::Subsystem("core"))
        .collect();
    assert_eq!(core.len(), 1, "{:?}", page.changed);
    assert_eq!(core[0].level, NotificationLevel::Warning);
    assert!(core[0].text.contains("no.such"));
}

#[test]
fn a_flood_stays_bounded_cut_and_redacted() {
    let (_dir, mut ide) = ide();
    let started = Instant::now();
    for n in 0..10_000 {
        ide.notify(spec("flood", &format!("message {n}")));
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    let page = ide.notifications_since(0);
    assert_eq!(page.live.len(), MAX_NOTIFICATIONS);
    assert_eq!(
        ide.notification(*page.live.last().unwrap()).unwrap().text,
        "message 9999",
        "the newest stay"
    );

    let long = ide.notify(spec(&"t".repeat(1000), &"x".repeat(10_000)));
    let entry = ide.notification(long).unwrap();
    assert!(entry.title.len() <= 200);
    assert!(entry.text.len() <= MAX_TEXT_BYTES);
    let secret = ide.notify(spec(
        "push failed",
        "remote: https://user:hunter2@example.com/repo.git Authorization: Bearer abc123",
    ));
    let text = &ide.notification(secret).unwrap().text;
    assert!(
        !text.contains("hunter2") && !text.contains("abc123"),
        "{text}"
    );
}

#[test]
fn a_task_reports_its_outcome_and_is_cancelled_through_its_notification() {
    let (_dir, mut ide) = ide();
    ide.set_workspace_trust(true).unwrap();
    let task = |ide: &mut Ide, label: &str, args: &[&str]| {
        let mut config = TaskConfig::custom(label, TaskAction::Run, fake_proc().to_string_lossy());
        if let TaskCommand::Custom { args: a, .. } = &mut config.command {
            *a = args.iter().map(|s| s.to_string()).collect();
        }
        let id = ide.add_custom_task(config).unwrap();
        ide.run_task(&id).unwrap();
        let page = ide.notifications_since(0);
        page.live
            .into_iter()
            .rev()
            .find(|id| ide.notification(*id).unwrap().title == label)
            .unwrap()
    };
    let wait = |ide: &mut Ide, id| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !ide.notification(id).unwrap().finished {
            assert!(Instant::now() < deadline, "timed out");
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
        ide.notification(id).unwrap().clone()
    };

    let ok = task(&mut ide, "quick", &["exit", "0"]);
    let entry = ide.notification(ok).unwrap();
    assert!(entry.awaited && !entry.finished);
    assert!(entry.progress.as_ref().unwrap().cancellable);
    assert_eq!(wait(&mut ide, ok).level, NotificationLevel::Success);

    let failing = task(&mut ide, "failing", &["exit", "3"]);
    assert_eq!(wait(&mut ide, failing).level, NotificationLevel::Error);

    let sleeper = task(&mut ide, "sleeper", &["sleep"]);
    ide.cancel_notification(sleeper).unwrap();
    let done = wait(&mut ide, sleeper);
    assert_eq!(done.text, "Cancelled");
    assert!(
        ide.cancel_notification(sleeper).is_err(),
        "nothing left to cancel"
    );
    // A plain message has nothing to cancel either.
    let plain = ide.notify(spec("plain", "text"));
    assert!(ide.cancel_notification(plain).is_err());
}

#[test]
fn an_extensions_action_runs_with_the_extensions_grants() {
    let (_dir, mut ide) = ide();
    let action = vec![NotificationAction {
        title: "Toggle theme".into(),
        command: ide_core::commands::ids::TOGGLE_THEME.into(),
    }];
    let mut first_party = spec("mine", "text");
    first_party.actions = action.clone();
    let mine = ide.notify(first_party);
    let mut theirs = spec("theirs", "text");
    theirs.source = NotificationSource::Extension(InstallId::new(
        "builtin:acme.ext",
        ExtensionId::parse("acme.ext").unwrap(),
    ));
    theirs.actions = action;
    let theirs = ide.notify(theirs);

    let ok = ide.run_notification_action(mine, 0, None);
    assert!(ok.is_ok(), "{ok:?}");
    let err = ide.run_notification_action(theirs, 0, None).unwrap_err();
    assert!(!err.is_empty() && !err.contains("unknown"), "{err}");
    assert!(ide.run_notification_action(mine, 5, None).is_err());
}

#[test]
fn a_file_operation_reports_its_outcome_and_cannot_be_cancelled() {
    use ide_core::resources::ResourceOp;
    let (dir, mut ide) = ide();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    let seen = ide.notifications_since(0).revision;
    ide.apply_resources(
        "New folder",
        &[ResourceOp::CreateFolder {
            path: root.join("made"),
        }],
        None,
    )
    .unwrap();
    let page = ide.notifications_since(seen);
    let id = page
        .changed
        .iter()
        .find(|n| n.source == NotificationSource::Subsystem("files"))
        .expect("a files notification")
        .id;
    assert!(ide.cancel_notification(id).is_err(), "not cancellable");

    let deadline = Instant::now() + Duration::from_secs(10);
    while !ide.notification(id).unwrap().finished {
        assert!(Instant::now() < deadline, "timed out");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
    let done = ide.notification(id).unwrap();
    assert_eq!(done.level, NotificationLevel::Success);
    assert!(root.join("made").is_dir());
}

#[test]
fn a_progress_record_lists_at_most_thirty_two_plain_steps() {
    use ide_core::notifications::{
        MAX_PROGRESS_STEPS, MAX_STEP_TITLE_BYTES, NotificationProgress, ProgressStep, StepState,
    };
    let (_dir, mut ide) = ide();
    let mut running = spec("Plan", "Working");
    running.progress = Some(NotificationProgress {
        cancellable: true,
        ..NotificationProgress::default()
    });
    let id = ide.notify(running);
    ide.take_invalidations();
    let step = |title: &str, state| ProgressStep {
        title: title.into(),
        state,
    };
    // Bounded: one step too many is refused, the steps stay as they were.
    let too_many: Vec<ProgressStep> = (0..=MAX_PROGRESS_STEPS)
        .map(|i| step(&format!("step {i}"), StepState::Pending))
        .collect();
    assert!(ide.notification_steps(id, too_many).is_err());
    assert!(
        ide.notification(id)
            .unwrap()
            .progress
            .as_ref()
            .unwrap()
            .steps
            .is_empty()
    );
    // Plain text, cut to its bound; every state kept.
    let long = "é".repeat(MAX_STEP_TITLE_BYTES);
    ide.notification_steps(
        id,
        vec![
            step("build\u{7}", StepState::Done),
            step(&long, StepState::Running),
            step("test", StepState::Pending),
            step("lint", StepState::Failed),
            step("deploy", StepState::Skipped),
        ],
    )
    .unwrap();
    assert!(marked(&mut ide));
    let steps = ide
        .notification(id)
        .unwrap()
        .progress
        .clone()
        .unwrap()
        .steps;
    assert_eq!(steps.len(), 5);
    assert!(!steps[0].title.contains('\u{7}'), "{:?}", steps[0].title);
    assert!(steps[1].title.len() <= MAX_STEP_TITLE_BYTES);
    assert_eq!(
        steps.iter().map(|s| s.state.label()).collect::<Vec<_>>(),
        ["done", "running", "pending", "failed", "skipped"]
    );
    // Finished: the steps go with the progress, and no more are taken.
    ide.finish_notification(id, NotificationLevel::Success, "Done");
    ide.notification_steps(id, vec![step("late", StepState::Done)])
        .unwrap();
    assert!(ide.notification(id).unwrap().progress.is_none());
}
