//! Icon Preview in the editor (P4E-032): the drawing beside the text, the
//! popup it opens, and nothing of it while the extension is off.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::text::{EditCommand, Selection};

use super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

const ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 8\"><path fill=\"#e5484d\" d=\"M0 0h8v8H0z\"/></svg>";

fn caret(h: &mut Harness<'static, SoriteApp>, needle: &str) {
    let app = h.state_mut();
    let doc = app.active().unwrap();
    let text = app.ide.document(doc).unwrap().text.text();
    let at = text[..text.find(needle).unwrap()].chars().count();
    app.ide.set_selection(doc, Selection::caret(at));
    app.views.entry(doc).or_default().request_focus = true;
}

/// How many pictures are on the graphics card.
fn drawn(app: &SoriteApp) -> usize {
    app.editor.pictures.len()
}

#[test]
fn a_named_icon_is_drawn_and_opens_larger() {
    let ws = Workspace::new().file("icons/stop.svg", ICON).file(
        "bar.ts",
        "export const stop = \"./icons/stop.svg\";\nexport const gone = \"./icons/gone.svg\";\n",
    );
    let mut h = ws.open_file("bar.ts");
    let ctx = h.ctx.clone();
    frames(&mut h, 3);
    h.state_mut().run_command("editor.pictureAtCaret", &ctx);
    frames(&mut h, 2);
    assert!(h.state().picture.is_none(), "off: only a notice");
    assert_eq!(drawn(h.state()), 0);

    let ide = &mut h.state_mut().ide;
    ide.set_extension_enabled("sorite.icon-preview", true)
        .unwrap();
    wait_until(&mut h, "the drawing", |app| drawn(app) == 1);
    caret(&mut h, "./icons/stop.svg");
    frames(&mut h, 2);
    h.state_mut().run_command("editor.pictureAtCaret", &ctx);
    frames(&mut h, 4);
    h.get_by_label("stop.svg");
    h.get_by_label("Box: 0 0 8 8");
    h.get_by_label("Colours: #e5484d");
    h.get_by_label(&format!(
        "File: {}",
        std::path::Path::new("icons").join("stop.svg").display()
    ));
    assert!(h.get_by_label("Open File").is_focused());
    assert_every_control_named(h.root().accesskit_node());
    wait_until(&mut h, "the larger drawing", |app| drawn(app) == 2);

    h.get_by_label("Open File").click();
    wait_until(&mut h, "the icon's file", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path.ends_with("icons/stop.svg"))
    });
    assert!(h.state().picture.is_none());
}

#[test]
fn a_name_without_a_file_shows_nothing_and_an_edit_closes_the_popup() {
    let ws = Workspace::new()
        .settings("enabled_extensions = [\"sorite.icon-preview\"]\n")
        .file(
            "page.html",
            "<img src=\"gone.svg\">\n<svg viewBox=\"0 0 8 8\"><path d=\"M0 0h8v8z\"/></svg>\n",
        );
    let mut h = ws.open_file("page.html");
    let ctx = h.ctx.clone();
    wait_until(&mut h, "the drawing of the element", |app| drawn(app) == 1);
    h.state_mut().run_command("editor.pictureAtCaret", &ctx);
    frames(&mut h, 2);
    assert!(h.state().picture.is_none(), "there is no such file");

    caret(&mut h, "viewBox");
    h.state_mut().run_command("editor.pictureAtCaret", &ctx);
    frames(&mut h, 4);
    h.get_by_label("SVG in this file");
    assert!(h.query_by_label("Open File").is_none());
    let app = h.state_mut();
    let doc = app.active().unwrap();
    app.ide.edit(doc, EditCommand::Insert(" ".into()));
    frames(&mut h, 2);
    assert!(h.state().picture.is_none());
}
