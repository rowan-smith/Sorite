//! NF-023: the settings dialog (U16). It opens from the toolbar, lists
//! only categories with settings, filters them by a search, previews the
//! theme at once and undoes it on Cancel, applies other pages on Apply,
//! lists planned features as unavailable, embeds an extension's settings,
//! and every control is named for a screen reader.

use eframe::egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::theme::{BUILTIN_DARK, BUILTIN_LIGHT};

use super::super::{AxiomApp, Dialog};
use super::kit::{Workspace, assert_every_control_named, frames, press, type_text, wait_until};

fn launch() -> (Harness<'static, AxiomApp>, Workspace) {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    (h, ws)
}

fn open(h: &mut Harness<'static, AxiomApp>) {
    let ctx = h.ctx.clone();
    h.state_mut().run_command("app.settings", &ctx);
    frames(h, 4);
}

fn is_open(app: &AxiomApp) -> bool {
    matches!(app.dialog, Some(Dialog::Settings(_)))
}

/// The dialog's categories, as listed (each is a named tab, checked by
/// `assert_every_control_named` and by clicking them by name).
fn tabs(h: &Harness<'static, AxiomApp>) -> Vec<String> {
    let app = h.state();
    let Some(Dialog::Settings(s)) = &app.dialog else {
        return Vec::new();
    };
    s.categories(&app.ide)
        .into_iter()
        .map(|c| c.title().to_owned())
        .collect()
}

#[test]
fn settings_open_from_the_toolbar_with_their_categories() {
    let (mut h, _ws) = launch();
    h.get_by_label_contains("Settings…").click();
    frames(&mut h, 4);
    assert!(
        is_open(h.state()),
        "the toolbar's Settings opens the dialog"
    );
    let tabs = tabs(&h);
    assert_eq!(tabs.first().map(String::as_str), Some("Appearance"));
    assert_eq!(tabs.last().map(String::as_str), Some("Experiments"));
    assert!(
        !tabs.iter().any(|t| t == "Database"),
        "no settings: not listed"
    );
    assert_every_control_named(h.root().accesskit_node());
    press(&mut h, Modifiers::NONE, Key::Escape);
    frames(&mut h, 3);
    assert!(!is_open(h.state()));
}

#[test]
fn the_theme_previews_at_once_and_cancel_puts_it_back() {
    let (mut h, _ws) = launch();
    let before = h.state().ide.theme().id.clone();
    let (other, label) = if before == BUILTIN_DARK {
        (BUILTIN_LIGHT, "Sorite Light")
    } else {
        (BUILTIN_DARK, "Sorite Dark")
    };
    open(&mut h);
    h.get_by_label_contains("Colour theme:").click();
    frames(&mut h, 4);
    h.get_by_label(label).click();
    frames(&mut h, 4);
    assert_eq!(h.state().ide.theme().id, other, "previewed at once");
    assert!(h.query_by_label_contains("previewing").is_some());
    h.get_by_label("Cancel").click();
    frames(&mut h, 3);
    assert!(!is_open(h.state()));
    assert_eq!(h.state().ide.theme().id, before, "Cancel puts it back");
}

#[test]
fn experiments_apply_on_apply_and_list_planned_features() {
    let (mut h, ws) = launch();
    open(&mut h);
    h.get_by_label("Experiments").click();
    frames(&mut h, 3);
    assert!(
        h.query_by_label("Power Save Mode").is_some(),
        "planned, listed"
    );
    h.get_by_label("Continuous testing").click();
    frames(&mut h, 3);
    assert!(
        !h.state().ide.settings().tests.continuous,
        "waits for Apply"
    );
    assert!(h.query_by_label_contains("not applied yet").is_some());
    h.get_by_label("Apply").click();
    frames(&mut h, 3);
    assert!(h.state().ide.settings().tests.continuous);
    let saved = std::fs::read_to_string(ws.config.join("settings.toml")).unwrap();
    assert!(saved.contains("continuous = true"), "{saved}");
    h.get_by_label("Restore Defaults").click();
    frames(&mut h, 3);
    h.get_by_label("OK").click();
    frames(&mut h, 3);
    assert!(!is_open(h.state()));
    assert!(!h.state().ide.settings().tests.continuous);
}

#[test]
fn the_search_filters_categories_from_the_keyboard() {
    let (mut h, _ws) = launch();
    open(&mut h);
    h.get_by_label("Search settings").focus();
    frames(&mut h, 2);
    type_text(&mut h, "keymap");
    frames(&mut h, 3);
    assert_eq!(tabs(&h), vec!["Keymap".to_owned()]);
    assert!(h.query_by_label_contains("Base keymap:").is_some());
    // Clear the search: Down moves to the next category.
    for _ in 0.."keymap".len() {
        press(&mut h, Modifiers::NONE, Key::Backspace);
    }
    frames(&mut h, 2);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    frames(&mut h, 3);
    let Some(Dialog::Settings(s)) = &h.state().dialog else {
        panic!("open");
    };
    assert_ne!(s.category.title(), "Keymap");
}

#[test]
fn an_extensions_settings_open_inside_the_dialog() {
    let (mut h, _ws) = launch();
    open(&mut h);
    h.get_by_label("Extensions").click();
    frames(&mut h, 3);
    h.get_by_label("Rainbow Indents settings").click();
    frames(&mut h, 4);
    assert!(
        h.query_by_label("Reset all settings of Rainbow Indents")
            .is_some(),
        "the extension settings component is embedded"
    );
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Back to Extensions").click();
    frames(&mut h, 3);
    assert!(h.query_by_label("Rainbow Indents settings").is_some());
}
