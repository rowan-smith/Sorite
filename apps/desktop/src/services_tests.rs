//! The Services tool window (DS-002): offered only once an extension
//! declares a service, reads nothing while hidden, shows a tree with
//! statuses in words, asks with Cancel focused before something is
//! removed, and hides sensitive values until asked. Every control is
//! named.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::contracts::{NodeId, ServiceChange, ServiceClass, ServiceConnectionId};
use ide_core::services::synthetic::Control;
use ide_workbench::model::services::{SERVICES_VIEW, labels};

use super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

pub(super) fn connect(h: &mut Harness<'static, SoriteApp>) -> (Arc<Control>, ServiceConnectionId) {
    let ide = &mut h.state_mut().ide;
    let control = ide.register_synthetic_service();
    let id = ide.connect_synthetic_service("Build farm");
    (control, id)
}

fn shows(app: &SoriteApp, label: &str) -> bool {
    // The rows as last built for drawing.
    app.services.view.built().iter().any(|r| r.label == label)
}

fn row(h: &Harness<'static, SoriteApp>, starts: &str) -> egui::Rect {
    h.get_all_by_role(egui::accesskit::Role::TreeItem)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with(starts))
        })
        .unwrap_or_else(|| panic!("no row {starts}"))
        .rect()
}

fn click(h: &mut Harness<'static, SoriteApp>, at: egui::Pos2, button: egui::PointerButton) {
    h.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    frames(h, 2);
}

/// Remove, in the context menu: the toolbar's button has the same name.
fn menu_remove(h: &mut Harness<'static, SoriteApp>) {
    let at = h
        .get_all_by_label("Remove")
        .map(|n| n.rect())
        .next_back()
        .unwrap()
        .center();
    click(h, at, egui::PointerButton::Primary);
}

/// Open the window, then the workers.
fn open_workers(h: &mut Harness<'static, SoriteApp>) {
    // Tall enough that nothing the tests press is scrolled away.
    h.state_mut().shell.change_layout(|l| l.panel_height = 420);
    h.state_mut().show_view(SERVICES_VIEW);
    wait_until(h, "the groups", |app| shows(app, "Workers"));
    frames(h, 2);
    let at = row(h, "Workers").center();
    click(h, at, egui::PointerButton::Primary);
    h.key_press(egui::Key::ArrowRight);
    wait_until(h, "the workers", |app| shows(app, "mailer"));
    frames(h, 2);
}

#[test]
fn the_services_window_reads_only_while_it_is_shown() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    h.state_mut().ide.turn_off_bundled_services();
    frames(&mut h, 3);
    assert!(!h.state().ide.services_offered());
    h.state_mut().show_view(SERVICES_VIEW);
    frames(&mut h, 2);
    assert!(
        !h.state().shell_view_shown(SERVICES_VIEW),
        "nothing declares a service"
    );

    let (control, _) = connect(&mut h);
    frames(&mut h, 5);
    assert_eq!(control.children_calls.load(Ordering::SeqCst), 0);

    open_workers(&mut h);
    assert_every_control_named(h.root().accesskit_node());
    let names: Vec<String> = h
        .get_all_by_role(egui::accesskit::Role::TreeItem)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert!(
        names.contains(&"mailer, Running, queue-1, 7 jobs".to_owned()),
        "{names:?}"
    );

    // Hidden again: a change is not read.
    h.state_mut().shell.toggle_view(SERVICES_VIEW, &|_| true);
    frames(&mut h, 2);
    assert!(!h.state().shell_view_shown(SERVICES_VIEW));
    let before = control.children_calls.load(Ordering::SeqCst);
    control.set_stopped("workers/0", true);
    frames(&mut h, 10);
    assert_eq!(control.children_calls.load(Ordering::SeqCst), before);
}

#[test]
fn keys_walk_the_tree_and_details_hide_what_is_sensitive() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (_control, _) = connect(&mut h);
    open_workers(&mut h);
    h.key_press(egui::Key::ArrowRight);
    frames(&mut h, 3);
    let chosen = h.state().services.view.detail_of().cloned().unwrap();
    assert_eq!(chosen.path.len(), 2, "the first worker");
    wait_until(&mut h, "its details", |app| {
        matches!(
            app.ide
                .service_detail(chosen.connection, chosen.node().unwrap()),
            Some(ide_core::services::DetailView::Ready(_))
        )
    });
    frames(&mut h, 3);
    assert_every_control_named(h.root().accesskit_node());
    assert!(h.query_by_label("example-only-key").is_none());
    let masked = h.get_all_by_label(ide_core::services::MASK).count();
    assert_eq!(masked, 1);
    h.get_by_label("Show Access key").click();
    frames(&mut h, 4);
    assert!(h.query_by_label(ide_core::services::MASK).is_none());
    h.get_by_label("Hide Access key").click();
    frames(&mut h, 3);
    assert_eq!(h.get_all_by_label(ide_core::services::MASK).count(), 1);
}

#[test]
fn removing_asks_first_and_cancel_has_the_focus() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, id) = connect(&mut h);
    h.state_mut()
        .ide
        .service_allow_for_test(id, ServiceClass::Destroy);
    open_workers(&mut h);
    let at = row(&h, "mailer").center();
    click(&mut h, at, egui::PointerButton::Secondary);
    menu_remove(&mut h);
    frames(&mut h, 4);
    let q = h.state().ide.service_confirmation().cloned().unwrap();
    assert_eq!(q.targets, ["mailer (workers/0)"]);
    assert!(h.query_by_label("Remove on Build farm?").is_some());
    assert!(h.get_by_label("Cancel").is_focused(), "the safe answer");
    h.key_press(egui::Key::Enter);
    frames(&mut h, 3);
    assert!(h.state().ide.service_confirmation().is_none());
    assert!(control.invocations.lock().unwrap().is_empty());

    // Asked again and agreed to.
    let at = row(&h, "mailer").center();
    click(&mut h, at, egui::PointerButton::Secondary);
    menu_remove(&mut h);
    frames(&mut h, 4);
    menu_remove(&mut h);
    wait_until(&mut h, "it to be gone", |app| !shows(app, "mailer"));
    assert_eq!(control.invocations.lock().unwrap().len(), 1);

    // A question is taken back when the window goes.
    let at = row(&h, "indexer").center();
    click(&mut h, at, egui::PointerButton::Secondary);
    menu_remove(&mut h);
    frames(&mut h, 3);
    assert!(h.state().ide.service_confirmation().is_some());
    h.state_mut().shell.toggle_view(SERVICES_VIEW, &|_| true);
    frames(&mut h, 3);
    assert!(h.state().ide.service_confirmation().is_none());
}

#[test]
fn an_action_the_connection_may_not_do_says_why() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, id) = connect(&mut h);
    open_workers(&mut h);
    let at = row(&h, "mailer").center();
    click(&mut h, at, egui::PointerButton::Primary);
    let tools: Vec<_> = h
        .get_all_by_label("Build farm may not be used to operate")
        .map(|n| n.accesskit_node().is_disabled())
        .collect();
    assert_eq!(tools, [true, true]);
    let beside = h.get_by_label("Stop mailer");
    assert!(beside.accesskit_node().is_disabled());

    // Allowed: the button beside the row stops it.
    h.state_mut()
        .ide
        .service_allow_for_test(id, ServiceClass::Operate);
    frames(&mut h, 3);
    h.get_by_label("Stop mailer").click();
    wait_until(&mut h, "it to stop", |app| {
        app.services
            .view
            .built()
            .iter()
            .any(|r| r.name().starts_with("mailer, Stopped"))
    });
    assert_eq!(
        control.invocations.lock().unwrap().as_slice(),
        [("stop".to_owned(), vec!["workers/0".to_owned()])]
    );
}

/// Choose the first worker and one of its tabs.
/// Type into the field `label`.
fn enter(
    h: &mut Harness<'static, SoriteApp>,
    role: egui::accesskit::Role,
    label: &str,
    text: &str,
) {
    h.get_by_role_and_label(role, label).focus();
    frames(h, 2);
    h.event(egui::Event::Text(text.into()));
    frames(h, 2);
}

fn state_of(app: &SoriteApp) -> ide_core::services::ConnectionState {
    app.ide.service_connections()[0].state.clone()
}

/// What an action needs is filled in first; the numbers go to the service
/// with it.
#[test]
fn an_action_with_fields_asks_for_them_first() {
    use egui::accesskit::Role;
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, id) = connect(&mut h);
    h.state_mut()
        .ide
        .service_allow_for_test(id, ServiceClass::Operate);
    open_workers(&mut h);
    let at = row(&h, "mailer").center();
    click(&mut h, at, egui::PointerButton::Secondary);
    h.get_by_label("Scale").click();
    frames(&mut h, 4);
    assert_every_control_named(h.root().accesskit_node());
    assert!(
        h.get_by_role_and_label(Role::TextInput, "Workers")
            .is_focused()
    );
    let go = |h: &mut Harness<'static, SoriteApp>| {
        h.get_by_role_and_label(Role::Button, "Scale").click();
        frames(h, 4);
    };
    go(&mut h);
    assert!(h.query_by_label("Workers is needed.").is_some());
    enter(&mut h, Role::TextInput, "Workers", "many");
    go(&mut h);
    assert!(
        h.state()
            .services
            .view
            .form
            .as_ref()
            .unwrap()
            .error
            .is_some()
    );
    assert!(control.inputs.lock().unwrap().is_empty());
    let form = h.state_mut().services.view.form.as_mut().unwrap();
    form.values.insert("count".into(), " 3 ".into());
    go(&mut h);
    assert!(h.state().services.view.form.is_none());
    wait_until(&mut h, "it to be done", |_| {
        !control.inputs.lock().unwrap().is_empty()
    });
    assert_eq!(control.inputs.lock().unwrap()[0].0["count"], "3");
}

/// A resource that a file of the folder describes: the file opens, and how
/// it is read is chosen here. Without the permission to run programs the
/// window says why there is none.
#[test]
fn a_file_that_describes_a_resource_opens_and_has_settings() {
    use egui::accesskit::Role;
    let ws = Workspace::new().file("farm.plan", "plan\n");
    let mut h = ws.open();
    h.state_mut().ide.set_workspace_trust(false).unwrap();
    let (control, _) = connect(&mut h);
    open_workers(&mut h);
    assert!(
        h.query_by_label_contains("Files for Example farm in the open folders are not read")
            .is_some()
    );
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    let kind = ide_core::services::synthetic::KIND;
    wait_until(&mut h, "the file", |app| {
        !app.ide.service_files(kind).is_empty()
    });
    let file = h.state().ide.service_files(kind)[0].file.id.clone();
    *control.file.lock().unwrap() = Some(file);
    control.set_stopped("workers/0", true);
    wait_until(&mut h, "its resource", |app| {
        let rows = app.services.view.built();
        rows.iter().any(|r| r.label == "mailer" && r.file.is_some())
    });
    frames(&mut h, 2);
    assert!(h.query_by_label_contains("are not read").is_none());
    let at = row(&h, "mailer").center();
    click(&mut h, at, egui::PointerButton::Primary);
    h.get_by_label("File Settings…").click();
    frames(&mut h, 4);
    assert_every_control_named(h.root().accesskit_node());
    enter(&mut h, Role::TextInput, "Other files", "../x.plan");
    h.get_by_label("Save").click();
    frames(&mut h, 3);
    assert!(
        h.state()
            .services
            .view
            .form
            .as_ref()
            .unwrap()
            .error
            .is_some(),
        "only files of the folder"
    );
    let form = h.state_mut().services.view.form.as_mut().unwrap();
    form.values.clear();
    form.values.insert("season".into(), "spring".into());
    h.get_by_label("Save").click();
    frames(&mut h, 3);
    assert!(h.state().services.view.form.is_none());
    assert_eq!(
        h.state().ide.service_files(kind)[0].settings["season"],
        "spring"
    );
    h.get_by_label("Open File").click();
    wait_until(&mut h, "the file to open", |app| {
        app.ide.documents().any(|d| d.path.ends_with("farm.plan"))
    });
}

/// Add a service, look at where it leads, allow looking, then test,
/// disconnect, change and remove it: all with the window's own controls.
#[test]
fn a_service_is_added_allowed_changed_and_removed_in_the_window() {
    use egui::accesskit::Role;
    use ide_core::services::ConnectionState as S;
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let control = h.state_mut().ide.register_synthetic_service();
    h.state_mut().shell.change_layout(|l| l.panel_height = 560);
    h.state_mut().show_view(SERVICES_VIEW);
    frames(&mut h, 3);
    h.get_by_label("Add Service…").click();
    frames(&mut h, 4);
    assert_every_control_named(h.root().accesskit_node());
    let form = h.state_mut().services.connections.form.as_mut().unwrap();
    let at = form
        .ways
        .iter()
        .position(|w| w.kind.id == "address")
        .unwrap();
    form.choose(at);
    frames(&mut h, 3);
    h.get_by_label("Save").click();
    frames(&mut h, 3);
    assert!(h.query_by_label("Address is needed.").is_some());
    enter(&mut h, Role::TextInput, "Address", "farm.example:7000");
    enter(&mut h, Role::PasswordInput, "Token", "sesame-9431");
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Save").click();

    // The question follows, with only looking ticked, and Cancel focused.
    wait_until(&mut h, "the question", |app| {
        app.services.connections.ticked.is_some()
    });
    frames(&mut h, 3);
    assert_every_control_named(h.root().accesskit_node());
    assert!(
        h.query_by_label("Leads to: farm.example:7000").is_some(),
        "it says where"
    );
    let ticked = h.state().services.connections.ticked.clone().unwrap().1;
    assert_eq!(
        ticked.into_iter().collect::<Vec<_>>(),
        [ServiceClass::Inspect]
    );
    assert!(control.reached.lock().unwrap().is_empty());
    h.key_press(egui::Key::Enter);
    frames(&mut h, 4);
    assert!(h.state().ide.service_access_request().is_none());
    assert!(matches!(state_of(h.state()), S::NeedsAccess(_)));

    // Ask again from the connection's page, and allow changes too.
    let ask = h.get_all_by_label("Allow Access…").next().unwrap().rect();
    click(&mut h, ask.center(), egui::PointerButton::Primary);
    wait_until(&mut h, "the question", |app| {
        app.services.connections.ticked.is_some()
    });
    frames(&mut h, 3);
    h.get_by_label("Change").click();
    frames(&mut h, 2);
    h.get_by_label("Allow").click();
    wait_until(&mut h, "connected", |app| {
        matches!(state_of(app), S::Connected(_))
    });
    frames(&mut h, 3);
    let access = h.state().ide.service_connections()[0].access.clone();
    assert_eq!(
        access.unwrap().classes.into_iter().collect::<Vec<_>>(),
        [ServiceClass::Inspect, ServiceClass::Operate]
    );
    assert_eq!(
        control.reached.lock().unwrap()[0].1.as_deref(),
        Some("sesame-9431")
    );
    assert!(h.query_by_label("Change: Allowed").is_some());
    assert!(h.query_by_label("Remove: Not allowed").is_some());
    assert!(h.query_by_label("Token: In the credential store").is_some());

    h.get_by_label("Test").click();
    wait_until(&mut h, "the answer", |app| {
        app.ide.service_connections()[0].tested.is_some()
    });
    h.get_by_label("Disconnect").click();
    frames(&mut h, 4);
    assert_eq!(state_of(h.state()), S::Disconnected);
    let again = h.get_all_by_label("Connect").next().unwrap().rect();
    click(&mut h, again.center(), egui::PointerButton::Primary);
    wait_until(&mut h, "connected", |app| {
        matches!(state_of(app), S::Connected(_))
    });
    frames(&mut h, 3);
    h.get_by_label("Take Back").click();
    frames(&mut h, 4);
    assert!(matches!(state_of(h.state()), S::NeedsAccess(_)));

    // Its secret is never shown again.
    h.get_by_label("Edit…").click();
    frames(&mut h, 4);
    assert_every_control_named(h.root().accesskit_node());
    assert!(h.query_by_label("Forget the saved Token").is_some());
    h.key_press(egui::Key::Escape);
    frames(&mut h, 3);
    assert!(h.state().services.connections.form.is_none());

    h.get_by_label("Remove…").click();
    frames(&mut h, 4);
    h.key_press(egui::Key::Enter);
    frames(&mut h, 3);
    assert_eq!(h.state().ide.service_connections().len(), 1, "Cancel");
    h.get_by_label("Remove…").click();
    frames(&mut h, 4);
    h.get_by_label("Remove").click();
    frames(&mut h, 3);
    assert!(h.state().ide.service_connections().is_empty());
}

/// Signing in to a place a service goes to: kept with its connection, the
/// password never shown again.
#[test]
fn a_person_signs_in_changes_it_and_signs_out_on_the_page_of_a_connection() {
    use egui::accesskit::Role;
    use ide_core::contracts::{ServiceCommand, ServiceSignIns};
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (_control, id) = connect(&mut h);
    let mut kind = ide_core::services::synthetic::descriptor();
    let program = kind.program.as_mut().unwrap();
    program.settings_args = vec!["script".into(), "out:{settings}".into()];
    let look = program.commands[0].clone();
    program.commands.push(ServiceCommand {
        id: "enter".into(),
        signs_in: true,
        ..look
    });
    kind.sign_ins = Some(ServiceSignIns {
        title: "Markets".into(),
        place: "Market".into(),
        hint: Some("For example market.example".into()),
        user: "Trader".into(),
        secret: "Password".into(),
    });
    h.state_mut().ide.register_service_kind(kind).unwrap();
    h.state_mut().shell.change_layout(|l| l.panel_height = 560);
    h.state_mut().services.view.choose_connection(id);
    h.state_mut().show_view(SERVICES_VIEW);
    frames(&mut h, 4);
    assert!(h.query_by_label("Not signed in anywhere.").is_some());
    h.get_by_label("Sign In…").click();
    frames(&mut h, 4);
    assert_every_control_named(h.root().accesskit_node());
    enter(&mut h, Role::TextInput, "Market", "market.example");
    enter(&mut h, Role::TextInput, "Trader", "ana");
    h.get_by_label("Save").click();
    frames(&mut h, 3);
    assert!(h.query_by_label("Password is needed.").is_some());
    enter(&mut h, Role::PasswordInput, "Password", "kiwi-9431");
    h.get_by_label("Save").click();
    frames(&mut h, 4);
    assert!(h.state().services.connections.signing_in.is_none());
    let signed = |h: &Harness<'static, SoriteApp>| {
        let c = h.state().ide.service_connections().remove(0);
        c.sign_ins.get("market.example").cloned()
    };
    assert_eq!(signed(&h).as_deref(), Some("ana"));
    assert!(
        h.query_by_label("market.example: signed in as ana")
            .is_some()
    );

    // Another name needs the password again; the place stays.
    h.get_by_label("Change the sign-in to market.example")
        .click();
    frames(&mut h, 4);
    let form = h.state().services.connections.signing_in.as_ref();
    assert_eq!(form.map(|f| f.secret.as_str()), Some(""));
    assert!(!format!("{form:?}").contains("kiwi"));
    h.key_press(egui::Key::Escape);
    frames(&mut h, 3);
    assert!(h.state().services.connections.signing_in.is_none());
    h.get_by_label("Sign out of market.example").click();
    frames(&mut h, 4);
    assert_eq!(signed(&h), None);
}

/// A hidden window has no question open.
#[test]
fn hiding_the_window_takes_the_question_back() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (_control, id) = connect(&mut h);
    open_workers(&mut h);
    h.state_mut().ide.service_ask_access(id);
    wait_until(&mut h, "the question", |app| {
        app.services.connections.ticked.is_some()
    });
    h.state_mut().shell.toggle_view(SERVICES_VIEW, &|_| true);
    frames(&mut h, 3);
    assert!(h.state().ide.service_access_request().is_none());
    assert!(h.state().services.connections.ticked.is_none());
}

fn open_tab(h: &mut Harness<'static, SoriteApp>, tab: &str) {
    open_workers(h);
    let at = row(h, "mailer").center();
    click(h, at, egui::PointerButton::Primary);
    h.get_by_role_and_label(egui::accesskit::Role::Tab, tab)
        .click();
    frames(h, 3);
}

fn log_lines(h: &Harness<'static, SoriteApp>) -> Vec<String> {
    h.get_all_by_role(egui::accesskit::Role::Label)
        .filter_map(|n| {
            let n = n.accesskit_node();
            n.label().or(n.value())
        })
        .filter(|l| l.contains("job ") || l.contains("line ") || l.contains(", trying"))
        .collect()
}

#[test]
fn a_log_follows_pauses_searches_and_stops_with_the_window() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, _) = connect(&mut h);
    open_tab(&mut h, "Log");
    wait_until(&mut h, "its lines", |app| {
        app.services.log.view.line(39).is_some()
    });
    frames(&mut h, 4);
    assert_every_control_named(h.root().accesskit_node());
    let seen = log_lines(&h);
    assert!(
        seen.len() < 40 && !seen.is_empty(),
        "only what is in view: {}",
        seen.len()
    );
    control.write("line 41 of it");
    wait_until(&mut h, "the line", |app| {
        app.services.log.view.line(40).is_some()
    });
    frames(&mut h, 3);
    let newest = log_lines(&h).pop().unwrap();
    assert!(newest.ends_with(": line 41 of it"), "{newest}");

    // Going up stops following: a new line does not move what is read.
    let log = h
        .get_all_by_role(egui::accesskit::Role::Log)
        .next()
        .unwrap()
        .rect();
    click(
        &mut h,
        log.left_top() + egui::vec2(60.0, 10.0),
        egui::PointerButton::Primary,
    );
    h.key_press(egui::Key::Home);
    frames(&mut h, 3);
    assert!(!h.state().services.log.view.follow);
    let top = log_lines(&h);
    assert!(top[0].contains("job 00700"), "{top:?}");
    control.write("line 42 of it");
    wait_until(&mut h, "the line", |app| {
        app.services.log.view.line(41).is_some()
    });
    frames(&mut h, 2);
    assert_eq!(log_lines(&h), top);
    h.get_by_label("Follow the newest line").click();
    frames(&mut h, 3);
    assert!(log_lines(&h).pop().unwrap().ends_with("line 42 of it"));
    // At the end already, it can still be turned off.
    h.get_by_label("Follow the newest line").click();
    frames(&mut h, 3);
    assert!(!h.state().services.log.view.follow);

    h.get_by_label("Pause").click();
    // A line that arrives before the click is handled is read as usual.
    frames(&mut h, 3);
    assert!(h.state().services.log.view.paused);
    control.write("line 43 of it");
    wait_until(&mut h, "the note", |app| {
        let s = app.services.view.stream(&app.ide).unwrap();
        app.services.log.view.waiting(&app.ide, s) == 1
    });
    frames(&mut h, 2);
    h.get_by_label("Paused. New lines: 1.");
    h.get_by_label("Search Log").click();
    frames(&mut h, 2);
    h.event(egui::Event::Text("TRYING".into()));
    frames(&mut h, 3);
    let found = log_lines(&h);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].contains("error output"), "never colour alone");

    // Pinned: it goes on beside another tab, says so, and can be ended.
    h.get_by_label("Keep reading while this is not shown")
        .click();
    frames(&mut h, 2);
    let details = egui::accesskit::Role::Tab;
    h.get_by_role_and_label(details, "Details").click();
    frames(&mut h, 3);
    h.get_by_label("Still reading Build farm: mailer, Log");
    h.get_by_label("Stop Reading").click();
    frames(&mut h, 3);
    assert!(h.query_by_label("Stop Reading").is_none());
    h.get_by_role_and_label(details, "Log").click();
    frames(&mut h, 3);

    // Hidden: the stream is let go after a moment.
    assert_eq!(control.open_streams(), 1);
    h.state_mut().shell.toggle_view(SERVICES_VIEW, &|_| true);
    frames(&mut h, 2);
    h.state_mut().ide.service_streams_leave_now_for_test();
    wait_until(&mut h, "it to stop", |app| {
        app.ide.service_counts().streams == 0
    });
    assert_eq!(control.open_streams(), 0);
}

#[test]
fn charts_say_what_they_show_and_measure_only_while_shown() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, _) = connect(&mut h);
    open_workers(&mut h);
    frames(&mut h, 5);
    assert_eq!(control.sample_calls.load(Ordering::SeqCst), 0);
    open_tab(&mut h, "Measurements");
    h.get_by_label("Waiting for the first measurement.");
    let c = Arc::clone(&control);
    wait_until(&mut h, "the sampler", move |_| c.samplers() == 1);
    for _ in 0..20 {
        control.measure();
        h.step();
    }
    frames(&mut h, 3);
    assert_every_control_named(h.root().accesskit_node());
    let charts: Vec<String> = h
        .get_all_by_role(egui::accesskit::Role::GraphicsObject)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(charts.len(), 2, "{charts:?}");
    assert!(charts[1].starts_with("Memory: ") && charts[1].contains(" MiB now, "));
    h.get_by_role_and_label(egui::accesskit::Role::Tab, "Details")
        .click();
    let c = Arc::clone(&control);
    wait_until(&mut h, "it to stop", move |_| c.samplers() == 0);
    assert_eq!(control.sample_calls.load(Ordering::SeqCst), 1);
}

/// The window with details in both themes as a scene summary (roles, names
/// and fills; text runs left out). After an intended change:
/// `UPDATE_SNAPSHOTS=1 xvfb-run -a cargo test -p sorite-desktop services::the_services_scene`.
#[test]
fn the_services_scene_in_both_themes() {
    for theme in ["dark", "light"] {
        let ws = Workspace::new()
            .file("a.txt", "a\n")
            .settings(&format!("theme = \"builtin.{theme}\"\n"));
        let mut h = ws.open();
        connect(&mut h);
        open_workers(&mut h);
        let at = row(&h, "mailer").center();
        click(&mut h, at, egui::PointerButton::Primary);
        let key = h.state().services.view.detail_of().cloned().unwrap();
        wait_until(&mut h, "its details", |app| {
            matches!(
                app.ide.service_detail(key.connection, key.node().unwrap()),
                Some(ide_core::services::DetailView::Ready(_))
            )
        });
        h.event(egui::Event::PointerGone);
        frames(&mut h, 4);
        let scene: String = super::shell::scene_summary(&h, &ws)
            .lines()
            .filter(|l| !l.trim_start().starts_with("TextRun "))
            .map(|l| format!("{l}\n"))
            .collect();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("snapshots")
            .join(format!("services-{theme}.scene"));
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &scene).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
        });
        if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
            panic!(
                "the {theme} Services window differs from {}:\n{diff}",
                path.display()
            );
        }
    }
}

/// How long a frame takes with a full tree that keeps changing (advisory;
/// the figures are in the DS-002 ledger). Run with
/// `--ignored --nocapture`, in a release build for figures.
#[test]
#[ignore = "a measurement"]
fn frame_time_with_a_large_changing_tree() {
    use std::time::{Duration, Instant};
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, id) = connect(&mut h);
    control.jobs.store(100_000, Ordering::SeqCst);
    h.state_mut().show_view(SERVICES_VIEW);
    wait_until(&mut h, "the groups", |app| shows(app, "Jobs"));
    let jobs = h
        .state()
        .services
        .view
        .built()
        .iter()
        .find(|r| r.label == "Jobs")
        .map(|r| r.key.clone())
        .unwrap();
    h.state_mut().services.view.toggle(&jobs);
    let start = Instant::now();
    loop {
        h.step();
        let list = h.state().ide.service_children(id, jobs.node()).cloned();
        if let Some(l) = list {
            if l.full || (!l.more && !l.nodes.is_empty()) {
                break;
            }
            if l.more && !l.loading {
                h.state_mut().ide.service_more(id, jobs.node());
            }
        }
        assert!(start.elapsed() < Duration::from_secs(60));
    }
    let rows = labels(h.state().services.view.built()).len();
    println!("rows {rows}, read in {:?}", start.elapsed());
    for (what, churn) in [("still", false), ("1000 changes/s", true)] {
        let mut times = Vec::new();
        let begun = Instant::now();
        let mut sent = 0u64;
        while begun.elapsed() < Duration::from_secs(8) {
            if churn {
                let due = begun.elapsed().as_millis() as u64;
                while sent < due {
                    control.report(&ServiceChange::Nodes {
                        ids: vec![NodeId::parse(&format!("jobs/{}", sent % 20_000)).unwrap()],
                    });
                    sent += 1;
                }
            }
            let t = Instant::now();
            h.step();
            times.push(t.elapsed());
            std::thread::sleep(Duration::from_millis(16).saturating_sub(t.elapsed()));
        }
        times.sort();
        println!(
            "{what}: frames {}, p50 {:?}, p95 {:?}, max {:?}, reads {}",
            times.len(),
            times[times.len() / 2],
            times[times.len() * 95 / 100],
            times[times.len() - 1],
            control.children_calls.load(Ordering::SeqCst)
        );
    }
}

/// How long a frame takes, and what is kept, while a service writes
/// 50,000 lines a second (advisory; the figures are in the DS-003
/// ledger). Run with `--ignored --nocapture`, in a release build for
/// figures.
#[test]
#[ignore = "a measurement"]
fn frame_time_with_a_flooded_log() {
    use std::time::{Duration, Instant};
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, _) = connect(&mut h);
    open_tab(&mut h, "Log");
    wait_until(&mut h, "its lines", |app| {
        app.services.log.view.line(39).is_some()
    });
    for (what, rate) in [("quiet", 0u64), ("50,000 lines/s", 50_000)] {
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = {
            let (control, done) = (Arc::clone(&control), Arc::clone(&done));
            std::thread::spawn(move || {
                let begun = Instant::now();
                let mut sent = 0u64;
                while !done.load(Ordering::SeqCst) {
                    let due = begun.elapsed().as_millis() as u64 * rate / 1000;
                    while sent < due {
                        control.write(&format!(
                            "line {sent} of a service that writes a great deal of text, all the time"
                        ));
                        sent += 1;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                sent
            })
        };
        let mut times = Vec::new();
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_secs(8) {
            let t = Instant::now();
            h.step();
            times.push(t.elapsed());
            std::thread::sleep(Duration::from_millis(16).saturating_sub(t.elapsed()));
        }
        done.store(true, Ordering::SeqCst);
        let sent = writer.join().unwrap();
        times.sort();
        let app = h.state();
        let stream = app.services.view.stream(&app.ide).unwrap();
        let mut after = 0;
        let (mut kept, mut bytes) = (0, 0);
        while let Some(page) =
            app.ide
                .output_since(&stream.channel, after, ide_core::output::MAX_PAGE)
            && let Some(last) = page.lines.last()
        {
            after = last.seq;
            kept += page.lines.len();
            bytes += page.lines.iter().map(|l| l.text.len()).sum::<usize>();
        }
        assert!(bytes <= ide_core::output::MAX_BYTES);
        println!(
            "{what}: written {sent}, frames {}, p50 {:?}, p95 {:?}, max {:?}, kept {kept} lines, {bytes} bytes",
            times.len(),
            times[times.len() / 2],
            times[times.len() * 95 / 100],
            times[times.len() - 1],
        );
    }
}

/// Open the workers and take `action` on the first, which asks.
fn ask_terminal(h: &mut Harness<'static, SoriteApp>, id: ServiceConnectionId) {
    h.state_mut()
        .ide
        .service_allow_for_test(id, ServiceClass::Execute);
    h.state_mut()
        .ide
        .service_program_for_test(ide_core::services::synthetic::KIND, super::fake_proc());
    open_workers(h);
    let at = row(h, "mailer").center();
    click(h, at, egui::PointerButton::Primary);
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, "terminal");
    frames(h, 4);
}

#[test]
fn a_terminal_in_a_service_opens_in_the_terminal_window_and_ends_with_its_permission() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (_control, id) = connect(&mut h);
    ask_terminal(&mut h, id);
    assert!(
        h.query_by_label("Open Terminal on Build farm?").is_some(),
        "running something is asked about first"
    );
    assert!(h.get_by_label("Cancel").is_focused());
    let confirm = h.state().ide.service_confirmation().unwrap().id;
    h.state_mut().ide.service_confirm(confirm).unwrap();
    wait_until(&mut h, "the terminal", |app| {
        app.shell_view_shown("terminal") && app.terminal.model.active.is_some()
    });
    let terminal = h.state().terminal.model.active.unwrap();
    assert_eq!(h.state().ide.terminal_service(terminal), Some(id));
    wait_until(&mut h, "its text", |app| {
        app.ide
            .terminal(terminal)
            .is_some_and(|t| t.contents().contains("workers/0 $"))
    });
    frames(&mut h, 3);
    assert!(h.query_all_by_label_contains("mailer · Build farm").count() > 0);

    // A file it names is one of the service, not of this computer.
    h.state_mut().open_terminal_link(
        terminal,
        ide_workbench::model::terminal::LinkTarget::File {
            path: "a.txt".into(),
            line: None,
            column: None,
        },
    );
    frames(&mut h, 2);
    assert!(h.state().active().is_none(), "the local file stays closed");

    h.state_mut().ide.service_withdraw_access(id);
    frames(&mut h, 3);
    assert!(h.state().ide.terminals().is_empty());
}

#[test]
fn something_in_a_service_is_set_up_in_the_run_configuration_editor() {
    use super::Dialog;
    use ide_core::commands::ids;
    use ide_core::runconfig::RunKind;
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    h.state_mut().ide.turn_off_bundled_services();
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command(ids::EDIT_CONFIGURATIONS, &ctx);
    frames(&mut h, 2);
    h.get_by_label("Add Configuration").click();
    frames(&mut h, 2);
    assert!(
        h.query_by_label("Service").is_none(),
        "nothing declares a service yet"
    );
    h.key_press(egui::Key::Escape);
    frames(&mut h, 2);

    let (control, id) = connect(&mut h);
    for class in [ServiceClass::Operate, ServiceClass::Execute] {
        h.state_mut().ide.service_allow_for_test(id, class);
    }
    h.state_mut()
        .ide
        .service_program_for_test(ide_core::services::synthetic::KIND, super::fake_proc());
    let call = ide_core::contracts::ProgramCall::new("run", ["sleep:600000"]);
    *control.plan.lock().unwrap() = Some(ide_core::contracts::RunPlan {
        elevated: Some("It can change files of this computer".into()),
        changes: vec!["The barn door is opened first".into()],
        ..ide_core::contracts::RunPlan::new(call)
    });
    if h.state().dialog.is_none() {
        h.state_mut().run_command(ids::EDIT_CONFIGURATIONS, &ctx);
        frames(&mut h, 2);
    }
    h.get_by_label("Add Configuration").click();
    frames(&mut h, 2);
    h.get_by_label("Service").click();
    frames(&mut h, 3);
    let choose = |h: &mut Harness<'static, SoriteApp>, what: &str, option: &str| {
        h.get_by_role_and_label(egui::accesskit::Role::ComboBox, what)
            .click();
        frames(h, 3);
        h.get_by_label(option).click();
        frames(h, 3);
    };
    choose(&mut h, "Service", "Example farm");
    choose(&mut h, "Connection", "Build farm");
    choose(&mut h, "What it does", "Start: Temporary worker");
    assert_every_control_named(h.root().accesskit_node());
    assert!(
        h.query_all_by_label_contains("Queue").count() > 1,
        "the field, and that it is missing"
    );
    enter(&mut h, egui::accesskit::Role::TextInput, "Queue", "queue-1");
    choose(&mut h, "Size", "Large");
    let written = ide_core::problem_format::ProblemFormat::Colons;
    choose(&mut h, "Problems in its output", written.example());
    h.get_by_label("Apply").click();
    frames(&mut h, 3);
    let saved = h.state().ide.run_configurations()[0].config.clone();
    assert_eq!(saved.kind, RunKind::Service);
    let service = saved.service.clone().unwrap();
    assert_eq!(service.connection.as_deref(), Some("Build farm"));
    assert_eq!(service.run.as_deref(), Some("worker"));
    assert_eq!(service.settings["queue"], "queue-1");
    assert_eq!(service.settings["size"], "large");
    assert_eq!(saved.problems, Some(written));

    // The preview: what would run, and what to agree to.
    let agree = format!("Agree for {}", saved.name);
    let begun = std::time::Instant::now();
    while h.query_by_label(&agree).is_none() {
        assert!(begun.elapsed().as_secs() < 20, "no preview");
        h.step();
    }
    assert!(
        h.query_by_label("It can change files of this computer")
            .is_some()
    );
    assert!(h.query_by_label("The barn door is opened first").is_some());
    assert_every_control_named(h.root().accesskit_node());
    if let Some(Dialog::RunConfigurations(e)) = &h.state().dialog {
        assert!(!e.changed());
    }
    let app = h.state_mut();
    app.ide
        .agree_to_service_run(
            &saved.id,
            &ide_core::services::ServiceRunTerms {
                words: "It can change files of this computer".into(),
                exactly: None,
            },
        )
        .unwrap();
    frames(&mut h, 3);
    assert!(h.query_by_label(&agree).is_none());
}

/// What a run of an earlier Sorite left is said in a notification, with
/// the names; its button removes exactly that.
#[test]
fn what_an_earlier_run_left_is_removed_from_its_notification() {
    let ws = Workspace::new().file("a.txt", "a\n").file(
        ".sorite/run.toml",
        &format!(
            "version = 1\n[[configuration]]\nid = \"mail\"\nname = \"Mail\"\ntype = \"service\"\n\
             [configuration.service]\nservice = \"{}\"\nrun = \"worker\"\nsettings = {{ queue = \"queue-1\", size = \"large\" }}\n",
            ide_core::services::synthetic::KIND
        ),
    );
    let mut h = ws.open();
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    let (control, id) = connect(&mut h);
    let ide = &mut h.state_mut().ide;
    ide.service_program_for_test(ide_core::services::synthetic::KIND, super::fake_proc());
    for class in [ServiceClass::Operate, ServiceClass::Execute] {
        ide.service_allow_for_test(id, class);
    }
    let call = ide_core::contracts::ProgramCall::new("run", ["sleep:600000"]);
    *control.plan.lock().unwrap() = Some(ide_core::contracts::RunPlan::new(call));
    ide.start_run_configuration("mail", ide_core::run_sessions::RunMode::Run)
        .unwrap();
    wait_until(&mut h, "the run", |app| !app.ide.task_runs().is_empty());
    h.state_mut().ide.services_lose_runs_for_test();
    wait_until(&mut h, "the offer", |app| {
        !app.ide.services_left().is_empty()
    });
    let ctx = h.ctx.clone();
    h.state_mut().run_command("view.toggleNotifications", &ctx);
    frames(&mut h, 3);
    let said = h
        .query_all_by_role(egui::accesskit::Role::ListItem)
        .filter_map(|n| n.accesskit_node().label())
        .find(|l| l.contains("Left in a service by earlier runs"));
    assert!(
        said.as_ref()
            .is_some_and(|l| l.contains("temporary worker (Mail)")),
        "{said:?}"
    );
    assert_every_control_named(h.root().accesskit_node());
    assert!(control.cleaned.lock().unwrap().is_empty());
    h.get_by_label("Remove").click();
    wait_until(&mut h, "it to go", |_| {
        control.cleaned.lock().unwrap().len() == 1
    });
    wait_until(&mut h, "the offer to go", |app| {
        let all = app.ide.notifications_since(0).changed;
        !all.iter().any(|n| n.title.starts_with("Left in a service"))
    });
}
