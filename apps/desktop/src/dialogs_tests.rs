//! NF-024: one dialog at a time. A question raised by an event (here a
//! save that found the file changed on disk) does not replace the dialog
//! the person is using: it waits and shows when that one closes.

use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;

use super::super::Dialog;
use super::kit::{Workspace, frames, press, type_text, wait_until};

#[test]
fn a_save_conflict_waits_for_the_open_dialog() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open_file("src/main.rs");
    type_text(&mut h, "// edited\n");
    frames(&mut h, 2);
    // Another program changes the file.
    std::fs::write(ws.path("src/main.rs"), "fn main() { changed(); }\n").unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("app.settings", &ctx);
    frames(&mut h, 3);
    h.state_mut().run_command("file.save", &ctx);
    wait_until(&mut h, "the conflict to wait", |app| app.waiting.len() == 1);
    assert!(
        matches!(h.state().dialog, Some(Dialog::Settings(_))),
        "the open dialog is kept"
    );
    press(&mut h, Modifiers::NONE, Key::Escape);
    frames(&mut h, 3);
    assert!(
        matches!(h.state().dialog, Some(Dialog::SaveConflict { .. })),
        "the conflict shows once the dialog closed"
    );
    assert!(h.state().waiting.is_empty());
    assert!(h.query_by_label("Reload (discard mine)").is_some());
}
