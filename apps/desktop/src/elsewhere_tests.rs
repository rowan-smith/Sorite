//! The window of the WSL experiment (P4-039A): the form, the question for
//! trust, a file edited here and saved there, a conflict and a lost
//! connection. The host is the real one, on streams of this process.

use std::fs;
use std::io::pipe;

use eframe::egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::IdeOptions;
use ide_core::config::ConfigPaths;
use ide_remote::link::Link;
use ide_workbench::remote::{Remote, State};
use workspace_host as host;

use super::super::SoriteApp;
use super::super::elsewhere_ui::Elsewhere;
use super::kit::{
    Workspace, active_text, assert_every_control_named, click, frames, press, type_text,
    wait_for_label, wait_until,
};

/// The window with one "distribution", whose host opens folders here.
fn window(ws: &Workspace) -> Harness<'static, SoriteApp> {
    let config = ws.config.join("there");
    let connect = move |place, wake| {
        let config = config.clone();
        let dial = move |wake| {
            let (from, said) = pipe().unwrap();
            let (heard, to) = pipe().unwrap();
            let options = IdeOptions::new(ConfigPaths::at(&config));
            std::thread::spawn(move || host::serve_with(heard, said, options));
            Ok(Link::over(from, to, wake))
        };
        Ok(Remote::connect_with(place, Box::new(dial), wake))
    };
    let mut h = ws.open_empty();
    h.state_mut().elsewhere = Some(Elsewhere::with(vec!["Ubuntu".into()], Box::new(connect)));
    frames(&mut h, 3);
    h
}

fn picture(h: &mut Harness<'static, SoriteApp>, name: &str) {
    if let Some(dir) = std::env::var_os("SORITE_ELSEWHERE_PICTURES") {
        let image = h.render().unwrap();
        image.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}

fn state(app: &SoriteApp) -> &State {
    app.elsewhere
        .as_ref()
        .unwrap()
        .remote
        .as_ref()
        .unwrap()
        .state()
}

#[test]
fn a_folder_elsewhere_is_asked_about_then_edited_and_saved() {
    let ws = Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .file("notes.txt", "one\n");
    let mut h = window(&ws);
    assert!(h.query_by_label_contains("This is an experiment").is_some());
    let folder = ws.root.display().to_string();
    h.state_mut().elsewhere.as_mut().unwrap().folder = folder;
    frames(&mut h, 2);
    picture(&mut h, "1-form.png");
    click(&mut h, "Connect…");
    frames(&mut h, 2);
    // Nothing is started before the answer.
    assert!(
        h.query_by_label_contains("Do you trust the authors")
            .is_some()
    );
    assert!(h.state().elsewhere.as_ref().unwrap().remote.is_none());
    assert_every_control_named(h.root().accesskit_node());
    picture(&mut h, "2-trust.png");
    click(&mut h, "Open Restricted");
    wait_until(&mut h, "connected", |app| {
        matches!(state(app), State::Ready { .. })
    });
    wait_for_label(&mut h, "notes.txt");
    assert!(h.query_by_label("Find Tasks").is_none(), "restricted");
    click(&mut h, "notes.txt");
    wait_until(&mut h, "open", |app| active_text(app) == "one\n");
    wait_for_label(&mut h, "Editor: notes.txt");
    h.get_by_label("Editor: notes.txt").click();
    frames(&mut h, 2);
    press(&mut h, Modifiers::COMMAND, Key::Home);
    type_text(&mut h, "zero ");
    assert_eq!(active_text(h.state()), "zero one\n");

    // Saving goes there and asks for no name.
    press(&mut h, Modifiers::COMMAND, Key::S);
    let there = ws.path("notes.txt");
    wait_until(&mut h, "saved", |_| {
        fs::read_to_string(&there).unwrap() == "zero one\n"
    });
    assert!(h.state().dialog.is_none());

    // Closing with Save waits for the other place and loses nothing.
    type_text(&mut h, "x");
    let id = h.state().active().unwrap();
    h.state_mut().close_document(id, false);
    frames(&mut h, 2);
    click(&mut h, "Save");
    wait_until(&mut h, "saved", |app| {
        fs::read_to_string(&there).unwrap() == "zero xone\n"
            && app.ide.document(id).is_some_and(|d| !d.text.is_dirty())
    });
    assert_eq!(active_text(h.state()), "zero xone\n");

    // It changes there; what is typed here is not written over it.
    type_text(&mut h, "and ");
    fs::write(&there, "somebody else\n").unwrap();
    press(&mut h, Modifiers::COMMAND, Key::S);
    wait_for_label(&mut h, "Take Theirs");
    assert_eq!(fs::read_to_string(&there).unwrap(), "somebody else\n");
    assert_every_control_named(h.root().accesskit_node());
    picture(&mut h, "3-conflict.png");
    click(&mut h, "Take Theirs");
    wait_until(&mut h, "taken", |app| active_text(app) == "somebody else\n");

    // Closing the connection keeps the text here.
    click(&mut h, "Disconnect");
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "somebody else\n");
    assert!(h.query_by_label("Connect…").is_some());
}

#[test]
fn a_start_without_the_flag_has_no_such_window() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let h = ws.open();
    assert!(h.state().elsewhere.is_none());
}
