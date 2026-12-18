//! UI-006: the notification centre through the real application: the
//! right bar's badge, the Notifications tool window (dismiss, dismiss all,
//! actions, navigation, keyboard), transient notifications only for errors
//! and awaited outcomes, the status bar's progress with cancel, and a
//! flood from one source.

use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::notifications::{
    MAX_NOTIFICATIONS, NotificationAction, NotificationLevel, NotificationSource, NotificationSpec,
    NotificationTarget,
};

use super::super::SoriteApp;
use super::kit::{Workspace, frames, press, wait_until};

fn workspace() -> Workspace {
    Workspace::new().file("src/main.rs", "fn main() {\n    helper();\n}\n")
}

fn opened(ws: &Workspace) -> Harness<'static, SoriteApp> {
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    frames(&mut h, 3);
    h
}

fn command(h: &mut Harness<'static, SoriteApp>, id: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().run_command(id, &ctx);
    frames(h, 2);
}

fn spec(level: NotificationLevel, title: &str) -> NotificationSpec {
    NotificationSpec::new(level, NotificationSource::Subsystem("tasks"), title, "")
}

fn notify(h: &mut Harness<'static, SoriteApp>, spec: NotificationSpec) -> u64 {
    let id = h.state_mut().ide.notify(spec);
    frames(h, 2);
    id
}

fn transient_count(h: &Harness<'static, SoriteApp>) -> usize {
    // Rows of the centre have no dismiss button named like this while it
    // is hidden: every one found is a transient notification.
    h.query_all_by_label("Dismiss notification").count()
}

fn rows(h: &Harness<'static, SoriteApp>) -> Vec<String> {
    h.query_all_by_role(Role::ListItem)
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

/// The badge counts unread notifications until the centre is seen; the
/// centre lists them newest first and dismisses one or all.
#[test]
fn the_centre_counts_unread_lists_and_dismisses() {
    let ws = workspace();
    let mut h = opened(&ws);
    // Leave out whatever the start-up reported.
    h.state_mut().ide.dismiss_all_notifications();
    frames(&mut h, 2);
    notify(&mut h, spec(NotificationLevel::Info, "Indexed"));
    notify(&mut h, spec(NotificationLevel::Warning, "Restore is slow"));
    h.get_by_role_and_label(Role::Tab, "Notifications (2)");

    command(&mut h, "view.toggleNotifications");
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Tab, "Notifications");
    assert_eq!(h.state().notifications.unread(), 0);
    let listed = rows(&h);
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(
        listed[0].starts_with("Warning: Restore is slow"),
        "{listed:?}"
    );
    assert!(listed[1].starts_with("Information: Indexed"), "{listed:?}");

    // A repeat (same key) is one row with a count, at the top.
    let mut again = spec(NotificationLevel::Info, "Indexed");
    again.key = Some("indexed".into());
    notify(&mut h, again.clone());
    notify(&mut h, again);
    let listed = rows(&h);
    assert_eq!(listed.len(), 3, "{listed:?}");
    assert!(
        listed[0].starts_with("Information: Indexed (2×)"),
        "{listed:?}"
    );

    h.get_all_by_label("Dismiss notification")
        .next()
        .unwrap()
        .click();
    frames(&mut h, 2);
    assert_eq!(rows(&h).len(), 2);
    assert_eq!(h.state().ide.notifications_since(0).live.len(), 2);

    h.get_by_label("Dismiss All Notifications").click();
    frames(&mut h, 2);
    assert!(rows(&h).is_empty());
    h.get_by_label("You’re all caught up.");
}

/// Routine background work never appears over the editor; errors and the
/// outcomes the person waits on do, at the levels the setting allows.
#[test]
fn only_errors_and_awaited_outcomes_appear_transiently() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.state_mut().toasts.clear();
    frames(&mut h, 1);
    notify(&mut h, spec(NotificationLevel::Info, "Indexed"));
    notify(&mut h, spec(NotificationLevel::Success, "Restored"));
    assert_eq!(transient_count(&h), 0, "routine work stays in the centre");

    notify(&mut h, spec(NotificationLevel::Error, "Build failed"));
    assert_eq!(transient_count(&h), 1);
    let mut awaited = spec(NotificationLevel::Success, "Pushed");
    awaited.awaited = true;
    notify(&mut h, awaited);
    assert_eq!(transient_count(&h), 2);
    // Dismissing a transient notification leaves it in the centre.
    h.get_all_by_label("Dismiss notification")
        .next()
        .unwrap()
        .click();
    frames(&mut h, 2);
    assert_eq!(transient_count(&h), 1);
    assert_eq!(h.state().notifications.len(), 4);
}

/// A notification's action runs its registered command; activating the
/// notification goes to its file and line.
#[test]
fn actions_run_their_command_and_activation_navigates() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.state_mut().ide.dismiss_all_notifications();
    let mut s = spec(NotificationLevel::Warning, "Unused import");
    s.actions.push(NotificationAction {
        title: "Show Output".into(),
        command: "view.toggleOutput".into(),
    });
    s.target = Some(NotificationTarget::File {
        path: ws.path("src/main.rs"),
        line: 2,
        column: 5,
    });
    notify(&mut h, s);
    command(&mut h, "view.toggleNotifications");
    assert!(!h.state().shell_view_shown("output"));
    h.get_by_label("Show Output").click();
    frames(&mut h, 2);
    assert!(h.state().shell_view_shown("output"), "the action ran");

    command(&mut h, "view.toggleNotifications");
    frames(&mut h, 1);
    if !h.state().shell_view_shown("notifications") {
        command(&mut h, "view.toggleNotifications");
    }
    h.get_by_role(Role::ListItem).click();
    wait_until(&mut h, "the file to open", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path.ends_with("main.rs"))
    });
    let app = h.state();
    let doc = app.ide.document(app.active().unwrap()).unwrap();
    let at = doc.text.char_to_position(doc.selection.head);
    assert_eq!((at.line, at.column), (1, 4), "line 2, column 5");
}

/// The list works from the keyboard alone: arrows move, Delete
/// dismisses, Enter activates.
#[test]
fn the_centre_works_from_the_keyboard() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.state_mut().ide.dismiss_all_notifications();
    for title in ["First", "Second", "Third"] {
        let mut s = spec(NotificationLevel::Info, title);
        s.target = Some(NotificationTarget::View("problems".into()));
        notify(&mut h, s);
    }
    command(&mut h, "view.toggleNotifications");
    {
        let app = h.state_mut();
        app.notifications.selected = Some(0);
        app.notifications_focus = true;
    }
    frames(&mut h, 3);
    let focused = || {
        move |h: &Harness<'static, SoriteApp>| {
            h.query_by(|n| n.is_focused())
                .and_then(|n| n.accesskit_node().label())
                .unwrap_or_default()
        }
    };
    assert!(
        focused()(&h).starts_with("Information: Third"),
        "{}",
        focused()(&h)
    );
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    frames(&mut h, 2);
    assert!(
        focused()(&h).starts_with("Information: Second"),
        "{}",
        focused()(&h)
    );
    press(&mut h, Modifiers::NONE, Key::Delete);
    frames(&mut h, 3);
    let listed = rows(&h);
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(!listed.iter().any(|r| r.contains("Second")));
    assert!(
        focused()(&h).starts_with("Information: First"),
        "{}",
        focused()(&h)
    );
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 2);
    assert!(
        h.state().shell_view_shown("problems"),
        "Enter went to the target"
    );
}

fn waiting_task() -> ide_core::tasks::TaskConfig {
    use ide_core::languages::provider::TaskAction;
    use ide_core::tasks::{TaskCommand, TaskConfig};
    let mut task = TaskConfig::custom("Wait", TaskAction::Run, "sleep");
    task.command = if cfg!(windows) {
        TaskCommand::Custom {
            program: "ping".into(),
            args: vec!["-n".into(), "60".into(), "127.0.0.1".into()],
        }
    } else {
        TaskCommand::Custom {
            program: "sleep".into(),
            args: vec!["60".into()],
        }
    };
    task
}

/// A running task shows in the status bar's progress, which opens the
/// centre; Cancel there stops the task through its own cancellation.
#[test]
fn a_running_task_reports_progress_and_cancels_from_the_centre() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    h.state_mut().ide.add_custom_task(waiting_task()).unwrap();
    frames(&mut h, 3);
    command(&mut h, "run.run");
    wait_until(&mut h, "the task's notification", |app| {
        app.notifications.running().count() == 1
    });
    frames(&mut h, 2);
    let progress = h
        .query_all_by_role(Role::Button)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.contains("Wait"))
                && n.rect().top() > 400.0
        })
        .expect("the status bar shows the running task");
    progress.click();
    frames(&mut h, 2);
    assert!(h.state().shell_view_shown("notifications"));
    // The centre's Cancel (the Run tool window may offer its own): the one
    // in the right dock.
    let cancel = h
        .get_all_by_label("Cancel")
        .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .unwrap();
    assert!(cancel.rect().left() > 900.0, "{:?}", cancel.rect());
    cancel.click();
    wait_until(&mut h, "the task to stop", |app| {
        app.ide.task_runs().iter().all(|r| !r.state.is_active())
    });
    wait_until(&mut h, "its notification to finish", |app| {
        app.notifications.running().count() == 0
    });
}

/// Ten thousand notifications from one source stay within the bound, and
/// typing in the editor stays responsive with the centre open.
#[test]
fn a_flood_from_one_source_stays_bounded_and_typing_stays_responsive() {
    let ws = workspace();
    let mut h = opened(&ws);
    let path = ws.path("src/main.rs");
    h.state_mut().open_file(&path);
    wait_until(&mut h, "the file to open", |app| app.active().is_some());
    command(&mut h, "view.toggleNotifications");
    for i in 0..10_000u32 {
        let mut s = spec(NotificationLevel::Warning, &format!("Warning {i}"));
        s.text = "detail ".repeat(50);
        h.state_mut().ide.notify(s);
        if i % 1000 == 999 {
            h.step();
        }
    }
    frames(&mut h, 2);
    assert!(h.state().ide.notifications_since(0).live.len() <= MAX_NOTIFICATIONS);
    assert!(h.state().notifications.len() <= MAX_NOTIFICATIONS);
    // The editor gets the keyboard back; each typed key is one frame.
    h.get_by_label("Editor: main.rs").click();
    h.step();
    let mut slowest = Duration::ZERO;
    for _ in 0..20 {
        let started = Instant::now();
        h.get_by_label("Editor: main.rs").type_text("x");
        h.step();
        slowest = slowest.max(started.elapsed());
    }
    assert!(
        super::kit::active_text(h.state()).contains(&"x".repeat(20)),
        "the keys reached the editor"
    );
    eprintln!("flood: slowest key {slowest:?}");
    // Generous for a debug build on a shared runner: the virtualised list
    // draws a screenful, not ten thousand rows (advisory, not a budget).
    assert!(
        slowest < Duration::from_millis(500),
        "slowest key {slowest:?}"
    );
    assert!(
        h.state().notifications.pulls < 200,
        "pulls follow invalidations, not keys: {}",
        h.state().notifications.pulls
    );
}

/// The outcome of a task the person ran appears transiently (it is
/// awaited), while its start does not.
#[test]
fn a_task_the_person_ran_reports_its_outcome_transiently() {
    use ide_core::languages::provider::TaskAction;
    use ide_core::tasks::{TaskCommand, TaskConfig};
    let ws = workspace();
    let mut h = opened(&ws);
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    let mut task = TaskConfig::custom("Quick", TaskAction::Run, "quick");
    task.command = if cfg!(windows) {
        TaskCommand::Custom {
            program: "cmd".into(),
            args: vec!["/C".into(), "exit 0".into()],
        }
    } else {
        TaskCommand::Custom {
            program: "true".into(),
            args: Vec::new(),
        }
    };
    h.state_mut().ide.add_custom_task(task).unwrap();
    frames(&mut h, 3);
    h.state_mut().toasts.clear();
    command(&mut h, "run.run");
    wait_until(&mut h, "the task to finish", |app| {
        app.notifications
            .rows()
            .any(|e| e.title.contains("Quick") && !e.item.running())
    });
    frames(&mut h, 3);
    assert_eq!(transient_count(&h), 1, "{:?}", h.state().toasts);
    command(&mut h, "view.toggleNotifications");
    frames(&mut h, 2);
    assert_eq!(h.state().toasts.len(), 1, "opening the centre keeps it");
}

/// AW-003: an operation's plan is listed on its card, step by step and in
/// its accessible name; the Problems entry of the activity bar carries a
/// badge counting the core's problems. Both in the dark and light themes.
#[test]
fn a_plan_and_the_problems_badge_draw_in_both_themes() {
    use ide_core::notifications::{NotificationProgress, ProgressStep, StepState};
    let ws = workspace().file("data.json", "{\"a\": 1},\n");
    let mut h = opened(&ws);
    h.state_mut().ide.dismiss_all_notifications();
    let mut running = spec(NotificationLevel::Info, "Deploy");
    running.progress = Some(NotificationProgress::default());
    let id = notify(&mut h, running);
    let step = |title: &str, state| ProgressStep {
        title: title.into(),
        state,
    };
    h.state_mut()
        .ide
        .notification_steps(
            id,
            vec![
                step("Build", StepState::Done),
                step("Test", StepState::Running),
                step("Publish", StepState::Pending),
            ],
        )
        .unwrap();
    frames(&mut h, 2);
    command(&mut h, "view.toggleNotifications");
    // A problem the core finds itself (a JSON syntax error).
    let path = ws.path("data.json");
    let doc = h.state_mut().ide.open_file(&path).unwrap();
    h.state_mut().show_document(doc);
    wait_until(&mut h, "a problem in data.json", |app| {
        app.ide.problems().iter().any(|f| !f.problems.is_empty())
    });
    for theme in ["first", "second"] {
        wait_until(&mut h, "the Problems badge", |app| {
            app.badges.get("problems").is_some()
        });
        frames(&mut h, 2);
        let card = rows(&h)
            .into_iter()
            .find(|r| r.contains("Deploy"))
            .unwrap_or_else(|| panic!("{theme}: the card"));
        assert!(
            card.contains("Step 1 of 3, done: Build")
                && card.contains("Step 2 of 3, running: Test")
                && card.contains("Step 3 of 3, pending: Publish"),
            "{theme}: {card}"
        );
        let badge = h
            .query_all_by_role(Role::Tab)
            .filter_map(|n| n.accesskit_node().label())
            .find(|l| l.starts_with("Problems ("))
            .unwrap_or_else(|| panic!("{theme}: the Problems entry has a badge"));
        assert!(badge.ends_with(", errors)"), "{theme}: {badge}");
        command(&mut h, "view.toggleTheme");
    }
    // Fixed: the badge goes, asked again after the diagnostics changed.
    h.state_mut()
        .ide
        .set_selection(doc, ide_core::text::Selection::caret(8));
    h.state_mut()
        .ide
        .edit(doc, ide_core::text::EditCommand::DeleteForward);
    wait_until(&mut h, "the badge to go", |app| {
        app.badges.get("problems").is_none()
    });
}
