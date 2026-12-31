//! NF-023: the settings dialog (U16). It opens from the toolbar, lists
//! only categories with settings, filters them by a search, previews the
//! theme at once and undoes it on Cancel, applies other pages on Apply,
//! lists planned features as unavailable, embeds an extension's settings,
//! and every control is named for a screen reader.

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::theme::{BUILTIN_DARK, BUILTIN_LIGHT};

use super::super::{Dialog, SoriteApp};
use super::kit::{Workspace, assert_every_control_named, frames, press, type_text, wait_until};

fn launch() -> (Harness<'static, SoriteApp>, Workspace) {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    (h, ws)
}

fn open(h: &mut Harness<'static, SoriteApp>) {
    let ctx = h.ctx.clone();
    h.state_mut().run_command("app.settings", &ctx);
    frames(h, 4);
}

fn is_open(app: &SoriteApp) -> bool {
    matches!(app.dialog, Some(Dialog::Settings(_)))
}

/// The dialog's categories, as listed (each is a named tab, checked by
/// `assert_every_control_named` and by clicking them by name).
fn tabs(h: &Harness<'static, SoriteApp>) -> Vec<String> {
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
    assert_eq!(tabs.first().map(String::as_str), Some("General"));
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
    h.get_by_label("Appearance").click();
    frames(&mut h, 3);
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
        h.query_by_label("Close project").is_some(),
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

/// An extension enabled elsewhere while its settings show inside the
/// dialog (it is off by default): the page follows at once.
#[test]
fn an_embedded_extension_page_follows_a_change_made_elsewhere() {
    let (mut h, _ws) = launch();
    open(&mut h);
    h.get_by_label("Extensions").click();
    frames(&mut h, 3);
    h.get_by_label("Rainbow Indents settings").click();
    frames(&mut h, 4);
    assert!(h.query_by_label("Enable").is_some());
    assert!(
        h.query_by_label_contains("apply when the extension is enabled")
            .is_some()
    );
    h.state_mut()
        .ide
        .set_extension_enabled("sorite.rainbow-indents", true)
        .unwrap();
    frames(&mut h, 4);
    assert!(
        h.query_by_label("Disable").is_some(),
        "the embedded page shows the extension enabled"
    );
    let Some(Dialog::Settings(s)) = &h.state().dialog else {
        panic!("open");
    };
    assert!(s.pane.settings.view.as_ref().is_some_and(|v| v.enabled));
    assert!(
        h.query_by_label_contains("apply when the extension is enabled")
            .is_none()
    );
}

/// The development environment pages read the core only while they show,
/// list what discovery found, and the old read-only dialog now opens the
/// project requirements page.
#[test]
fn the_development_environment_pages_read_only_while_shown() {
    let (mut h, _ws) = launch();
    open(&mut h);
    let reads = |h: &Harness<'static, SoriteApp>| match &h.state().dialog {
        Some(Dialog::Settings(s)) => s.toolchains.reads,
        _ => panic!("open"),
    };
    frames(&mut h, 3);
    assert_eq!(reads(&h), 0, "a hidden page reads nothing");
    h.get_by_label("Languages and Frameworks").click();
    frames(&mut h, 3);
    assert!(h.query_by_label("Rediscover").is_some());
    assert!(h.query_by_label("Installed by Sorite").is_some());
    wait_until(&mut h, "discovery to settle", |app| {
        !app.ide.toolchains_discovering()
    });
    frames(&mut h, 3);
    assert!(reads(&h) > 0);
    // Background work (a requirements probe, the managed list) can still
    // move a version after discovery settles; a read then is right. What
    // must hold: five frames in which neither version moves read nothing.
    let versions = |h: &Harness<'static, SoriteApp>| {
        let ide = &h.state().ide;
        (ide.toolchains_version(), ide.managed_version())
    };
    let mut quiet = false;
    for _ in 0..20 {
        let (before, after) = (versions(&h), reads(&h));
        frames(&mut h, 5);
        if versions(&h) == before {
            assert_eq!(
                reads(&h),
                after,
                "read again only when the core's versions move"
            );
            quiet = true;
            break;
        }
    }
    assert!(quiet, "the core's versions kept moving");
    assert_every_control_named(h.root().accesskit_node());
    press(&mut h, Modifiers::NONE, Key::Escape);
    frames(&mut h, 3);
    let ctx = h.ctx.clone();
    h.state_mut()
        .apply_bar_action(ide_workbench::model::app_menu::Action::DevEnvironment, &ctx);
    frames(&mut h, 3);
    assert!(h.query_by_label("Project requirements").is_some());
}

/// The page is longer than the dialog: scroll to a control and wait until
/// it stands still, or a click goes to where it was. A scroll starts some
/// frames after it was asked for.
fn into_view(h: &mut Harness<'static, SoriteApp>, control: egui_kittest::kittest::By<'_>) {
    h.get(control.clone()).scroll_to_me();
    let mut at = h.get(control.clone()).rect();
    for _ in 0..50 {
        frames(h, 8);
        let now = h.get(control.clone()).rect();
        if now == at {
            return;
        }
        at = now;
    }
    panic!("the page keeps scrolling");
}

/// P4-037: the variables of a project are set on the Build page. The
/// secret goes to the credential store, is masked, and is forgotten with
/// its variable.
#[test]
fn a_projects_variables_are_set_in_the_settings() {
    use egui_kittest::kittest::by;
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open();
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    h.state_mut().ide.request_projects().unwrap();
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    // The summary above the button is there: nothing moves any more.
    wait_until(&mut h, "discovery to settle", |app| match &app.dialog {
        Some(Dialog::Settings(s)) => {
            let t = &s.toolchains;
            !t.environments.is_empty() && !t.setup.languages.is_empty() && !t.setup.reading
        }
        _ => false,
    });
    frames(&mut h, 2);
    let edit = |h: &mut Harness<'static, SoriteApp>| {
        into_view(h, by().label_contains("Edit variables of"));
        h.get_by_label_contains("Edit variables of").click();
        frames(h, 3);
    };
    let press = |h: &mut Harness<'static, SoriteApp>, label: &str| {
        into_view(h, by().label(label));
        h.get_by_label(label).click();
        frames(h, 3);
    };
    let fill = |h: &mut Harness<'static, SoriteApp>, label: &str, text: &str| {
        into_view(h, by().label(label).role(Role::TextInput));
        h.get(by().label(label).role(Role::TextInput)).click();
        frames(h, 2);
        h.event(eframe::egui::Event::Text(text.into()));
        frames(h, 2);
    };
    edit(&mut h);
    press(&mut h, "Add variable");
    fill(&mut h, "Variable 1 name", "REGION");
    fill(&mut h, "Variable 1 value", "north");
    press(&mut h, "Add variable");
    fill(&mut h, "Variable 2 name", "TOKEN");
    press(&mut h, "Variable 2 is a secret");
    // A secret without a value is not kept as if it had one.
    press(&mut h, "Save Variables");
    h.get_by_label("TOKEN needs a value");
    fill(&mut h, "Variable 2 value", "t0ken-value");
    press(&mut h, "Save Variables");
    h.get_by_label("REGION = north (set for this project)");
    h.get_by_label("TOKEN = •••••• (set for this project)");
    let project = h.state_mut().ide.project_toolchains().projects[0]
        .project
        .clone();
    assert_eq!(h.state().ide.project_environment(&project).len(), 2);
    assert_eq!(h.state().ide.run_secret_names().len(), 1);
    assert_every_control_named(h.root().accesskit_node());
    // Removed again, with its secret; OK keeps an open edit too.
    edit(&mut h);
    assert_every_control_named(h.root().accesskit_node());
    press(&mut h, "Remove variable 2");
    h.get_by_label("OK").click();
    frames(&mut h, 3);
    assert!(!is_open(h.state()));
    assert_eq!(h.state().ide.project_environment(&project).len(), 1);
    assert!(h.state().ide.run_secret_names().is_empty());
}

/// What the folder cannot be built without is said once, and the notice
/// leads to the page that lists every need.
#[test]
fn the_notice_about_missing_tools_opens_what_the_folder_needs() {
    let ws = Workspace::new()
        .file(
            "package.json",
            r#"{"name":"shop","engines":{"node":">=9999"}}"#,
        )
        .file("index.js", "");
    let mut h = ws.open();
    h.state_mut().ide.request_projects().unwrap();
    let notice = |app: &SoriteApp| {
        let page = app.ide.notifications_since(0);
        page.changed
            .iter()
            .find(|n| n.key.as_deref() == Some("workspace-setup"))
            .map(|n| n.text.clone())
    };
    wait_until(&mut h, "the notice", |app| notice(app).is_some());
    let text = notice(h.state()).unwrap();
    assert!(text.contains("node ≥ 9999"), "{text}");
    // A warning waits in the list of notifications; it covers nothing.
    let ctx = h.ctx.clone();
    h.state_mut().run_command("view.toggleNotifications", &ctx);
    frames(&mut h, 2);
    h.get_by_label("Show What It Needs").click();
    frames(&mut h, 3);
    h.get_by_label("What this folder needs");
    h.get_by_label_contains("node ≥ 9999.0.0 · toolchain");
    h.get_by_label_contains("Not found. package.json:1 asks for node");
    assert_every_control_named(h.root().accesskit_node());
}

/// A tool Sorite installed, as its files on the disk, with a download kept
/// for repairing it.
pub(super) fn installed_node(config: &std::path::Path) {
    let platform = ide_core::toolchains::install::Platform::current().unwrap();
    let key = ide_core::toolchains::install::store::Key {
        tool: "node".into(),
        version: "26.15.0".into(),
        arch: platform.arch,
        libc: platform.libc.clone(),
    };
    let dir = config.join("toolchains/node").join(key.folder());
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    let libc = platform.libc.map(|l| format!("libc = \"{l}\"\n"));
    let text = format!(
        "format = 1\ntool = \"node\"\nversion = \"26.15.0\"\nos = \"{}\"\narch = \"{}\"\n{}\
         source = \"nodejs\"\nurl = \"https://nodejs.org/\"\nsha256 = \"\"\nsize = 63894106\n\
         licence = \"MIT\"\nverification = \"SHA-256\"\ninstalled_at = 1766600000\nbin = \"bin\"\n\
         files = 5700\nbytes = 221000000\n",
        platform.os.label(),
        match platform.arch {
            ide_core::toolchains::model::Arch::X86_64 => "x86-64",
            _ => "aarch64",
        },
        libc.unwrap_or_default(),
    );
    std::fs::write(dir.join(".sorite-install.toml"), text).unwrap();
    let kept = config.join("cache/toolchains");
    std::fs::create_dir_all(&kept).unwrap();
    // Sparse: its size counts, not its content.
    let file = std::fs::File::create(kept.join("a".repeat(64))).unwrap();
    file.set_len(63_894_106).unwrap();
}

/// What Sorite installed can be repaired, after a question, and the
/// downloads kept for that can be deleted without touching the tool.
#[test]
fn installed_tools_are_repaired_and_their_downloads_deleted() {
    let ws = Workspace::new().settings("[toolchains]\nsources = [\"nodejs\"]\n");
    installed_node(&ws.config);
    let mut h = ws.open();
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Languages));
    // The installations found are listed above the buttons: when they arrive
    // between looking for a button and pressing it, the press hits another
    // place (macOS, run 51927798393).
    wait_until(&mut h, "the tools to be listed", |app| {
        app.ide.toolchains().is_some() && !app.ide.toolchains_discovering()
    });
    frames(&mut h, 3);
    let press = |h: &mut Harness<'static, SoriteApp>, label: &str| {
        into_view(h, egui_kittest::kittest::by().label(label));
        h.get_by_label(label).click();
        frames(h, 3);
    };
    press(&mut h, "Repair node 26.15.0");
    h.get_by_label_contains("Check node 26.15.0 and install it again");
    // Not without the answer.
    assert!(h.state_mut().ide.managed_toolchains().jobs.is_empty());
    press(&mut h, "Don't Install");
    h.get_by_label_contains("63.9 MB of downloads are kept");
    assert_every_control_named(h.root().accesskit_node());
    press(&mut h, "Delete Downloads");
    wait_until(&mut h, "the downloads to go", |app| match &app.dialog {
        Some(Dialog::Settings(s)) => s
            .toolchains
            .managed
            .as_ref()
            .is_some_and(|m| m.downloads == 0),
        _ => false,
    });
    frames(&mut h, 2);
    assert!(h.query_by_label("Delete Downloads").is_none());
    h.get_by_label("Repair node 26.15.0");
}

/// Reading the project files again says so without moving the buttons
/// below, or a click under way misses them.
#[test]
fn reading_project_files_again_moves_no_button() {
    let ws = Workspace::new().file(
        "Cargo.toml",
        "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    let mut h = ws.open();
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    h.state_mut().ide.request_projects().unwrap();
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    wait_until(&mut h, "discovery to settle", |app| match &app.dialog {
        Some(Dialog::Settings(s)) => {
            !s.toolchains.environments.is_empty()
                && !s.toolchains.requirements.reading
                && !app.ide.toolchains_discovering()
        }
        _ => false,
    });
    let mut at = |reading: bool| {
        let Some(Dialog::Settings(s)) = &mut h.state_mut().dialog else {
            panic!("the settings are open");
        };
        s.toolchains.requirements.reading = reading;
        frames(&mut h, 3);
        assert_eq!(
            h.query_by_label("Reading project files…").is_some(),
            reading
        );
        h.get_by_label_contains("Edit variables of").rect()
    };
    assert_eq!(at(false), at(true));
}

/// Discovery can end while a variable is being typed, and the page above
/// the field then changes. The field keeps the focus and what is typed
/// (found by CI run 51811399533).
#[test]
fn a_variable_being_typed_survives_a_change_above_it() {
    use egui_kittest::kittest::by;
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open();
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    h.state_mut().ide.request_projects().unwrap();
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    wait_until(&mut h, "discovery to settle", |app| match &app.dialog {
        Some(Dialog::Settings(s)) => {
            !s.toolchains.environments.is_empty() && !app.ide.toolchains_discovering()
        }
        _ => false,
    });
    h.get_by_label_contains("Edit variables of").scroll_to_me();
    frames(&mut h, 3);
    h.get_by_label_contains("Edit variables of").click();
    frames(&mut h, 3);
    h.get_by_label("Add variable").click();
    frames(&mut h, 2);
    for (field, text) in [("Variable 1 name", "REGION"), ("Variable 1 value", "north")] {
        h.get(by().label(field).role(Role::TextInput)).click();
        frames(&mut h, 2);
        let Some(Dialog::Settings(s)) = &mut h.state_mut().dialog else {
            panic!("the settings are open");
        };
        s.toolchains.requirements.projects[0]
            .file_problems
            .push(("rust-toolchain.toml".into(), "appeared meanwhile".into()));
        frames(&mut h, 2);
        h.event(eframe::egui::Event::Text(text.into()));
        frames(&mut h, 2);
    }
    let Some(Dialog::Settings(s)) = &h.state().dialog else {
        panic!("the settings are open");
    };
    let row = &s.toolchains.env_edit.as_ref().unwrap().rows[0];
    assert_eq!((row.name.as_str(), row.value.as_str()), ("REGION", "north"));
}

/// The Languages page lists the settings file's language and schema
/// associations and leads to the file to edit them.
#[test]
fn the_languages_page_lists_file_associations() {
    let ws = Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .settings(
            "[files]\nassociations = { \"*.conf\" = \"toml\" }\n\
             [schemas]\nassociations = { \"deploy/*.json\" = \"cargo\" }\n",
        );
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    open(&mut h);
    h.get_by_label("Languages and Frameworks").click();
    frames(&mut h, 3);
    assert!(h.query_by_label("File associations").is_some());
    assert!(h.query_by_label("*.conf").is_some());
    assert!(h.query_by_label("deploy/*.json").is_some());
    // An override starts from a tool Sorite knows, then its executable.
    assert!(h.query_by_label("Override tool: Choose a tool").is_some());
    assert!(h.query_by_label("Choose Executable…").is_some());
    // Below the page's fold where fonts are larger (the macOS runner):
    // brought into view first, as a user scrolls to it.
    h.get_by_label("Open Settings File").scroll_to_me();
    // The scroll animates: click once the button has stopped moving.
    let mut at = h.get_by_label("Open Settings File").rect();
    for _ in 0..60 {
        frames(&mut h, 1);
        let now = h.get_by_label("Open Settings File").rect();
        if now == at {
            break;
        }
        at = now;
    }
    // Pressed through its accessibility action: on the macOS runner a
    // pointer click after the scroll could still land beside the button
    // (CI 49744105375); the button's own action is what this test checks.
    h.get_by_label("Open Settings File").click_accesskit();
    // Opening the file goes through the core, which takes longer on a
    // loaded runner than a fixed number of frames.
    wait_until(&mut h, "the dialog to make way for the file", |app| {
        !is_open(app)
    });
}

/// Settings appear in Search Everywhere and open the dialog on their page.
#[test]
fn search_everywhere_opens_a_setting() {
    let (mut h, _ws) = launch();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("search.everywhere", &ctx);
    frames(&mut h, 3);
    type_text(&mut h, "colour theme");
    frames(&mut h, 4);
    h.get_by_label("Colour theme").click();
    frames(&mut h, 4);
    let Some(Dialog::Settings(s)) = &h.state().dialog else {
        panic!("the dialog opens");
    };
    assert_eq!(s.category.title(), "Appearance");
    assert!(h.query_by_label_contains("Colour theme:").is_some());
}

/// Editor settings from the core's catalogue: a number waits for Apply,
/// can be set for one language, and the core's refusal is shown.
/// Who answers a language feature is chosen on the Languages page once a
/// language is the scope, and the page says who answers now.
#[test]
fn who_answers_a_language_is_chosen_on_the_languages_page() {
    let (mut h, _ws) = launch();
    open(&mut h);
    h.get_by_label("Languages and Frameworks").click();
    frames(&mut h, 3);
    assert!(
        h.query_by_label_contains("Choose a language in Scope")
            .is_some()
    );
    assert!(h.query_by_label_contains("Outline:").is_none());
    let sql = ide_core::settings_catalogue::SettingScope::Language("sql".into());
    let key = ide_core::feature_owners::LanguageFeature::Outline.key();
    {
        let app = h.state_mut();
        let Some(Dialog::Settings(s)) = &mut app.dialog else {
            panic!("open");
        };
        s.set_scope(&app.ide, sql.clone());
    }
    frames(&mut h, 3);
    assert!(
        h.query_by_role_and_label(Role::ComboBox, "Outline: Automatic")
            .is_some()
    );
    // No file of the language is open: nothing is claimed.
    assert!(
        h.query_all_by_label_contains("Open a file of this language")
            .next()
            .is_some()
    );
    {
        let app = h.state_mut();
        let Some(Dialog::Settings(s)) = &mut app.dialog else {
            panic!("open");
        };
        s.set(
            &mut app.ide,
            key,
            ide_workbench::model::settings::Set::Choice("native".into()),
        );
    }
    frames(&mut h, 3);
    assert!(
        h.query_by_role_and_label(Role::ComboBox, "Outline: Sorite only")
            .is_some()
    );
    h.get_by_label("Apply").click();
    frames(&mut h, 3);
    assert_eq!(
        h.state().ide.setting(key, &sql).unwrap().effective,
        "native"
    );
}

#[test]
fn catalogued_editor_settings_apply_per_language() {
    let (mut h, _ws) = launch();
    open(&mut h);
    h.get_by_label("Editor").click();
    frames(&mut h, 3);
    assert!(
        h.query_by_role_and_label(Role::SpinButton, "Tab size")
            .is_some()
    );
    assert!(
        h.query_by_label_contains("Settings scope: All languages")
            .is_some()
    );
    // The language list is longer than its popup: choose the scope as the
    // combo box's entry does.
    {
        let app = h.state_mut();
        let Some(Dialog::Settings(s)) = &mut app.dialog else {
            panic!("open");
        };
        let rust = ide_core::settings_catalogue::SettingScope::Language("rust".into());
        assert!(
            s.languages
                .iter()
                .any(|(scope, name)| *scope == rust && name == "Rust")
        );
        s.set_scope(&app.ide, rust);
    }
    frames(&mut h, 3);
    assert!(h.query_by_label_contains("Settings scope: Rust").is_some());
    {
        let app = h.state_mut();
        let Some(Dialog::Settings(s)) = &mut app.dialog else {
            panic!("open");
        };
        s.set(
            &mut app.ide,
            "editor.tab_size",
            ide_workbench::model::settings::Set::number(2.0, true),
        );
    }
    frames(&mut h, 3);
    assert!(h.query_by_label_contains("not applied yet").is_some());
    h.get_by_label("Apply").click();
    frames(&mut h, 3);
    {
        let app = h.state();
        let Some(Dialog::Settings(s)) = &app.dialog else {
            panic!("open");
        };
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        let tab = s
            .page(&app.ide)
            .into_iter()
            .find(|f| f.id == "editor.tab_size");
        assert_eq!(tab.unwrap().origin, "Language settings (rust)");
    }
    assert_eq!(h.state().ide.settings().editor.tab_size, 4);
    assert_every_control_named(h.root().accesskit_node());
}

/// The colours the dialog is drawn with, read back from egui's visuals
/// after a theme is applied, pass WCAG contrast in both themes: text,
/// muted text, links, warnings and errors on the dialog's fill, and each
/// control's text on its own fill at rest, hovered and pressed.
/// A provider with its key in the store, and one with it in a variable that
/// Cargo always sets.
const KEYS: &str = "[ai]\n[[ai.providers]]\nid = \"stored\"\nbase_url = \"http://127.0.0.1:9/v1\"\n\
     models = [\"m\"]\napi_key_store = true\n\
     [[ai.providers]]\nid = \"variable\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"n\"]\n\
     api_key_env = \"CARGO_MANIFEST_DIR\"\n\n[ai.routes]\nchat = \"stored/m\"\n";

#[test]
fn an_ai_key_is_typed_moved_and_removed_in_the_settings() {
    let ws = Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .settings(KEYS);
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Ai));
    frames(&mut h, 4);
    assert_every_control_named(h.root().accesskit_node());

    into_view(
        &mut h,
        egui_kittest::kittest::By::new().label("Set Key… stored"),
    );
    h.get_by_label("Set Key… stored").click();
    frames(&mut h, 4);
    type_text(&mut h, "plum-pudding");
    frames(&mut h, 2);
    let shown = h.query_by(|n| n.value().is_some_and(|v| v.contains("plum")));
    assert!(shown.is_none(), "a key is not shown");
    into_view(&mut h, egui_kittest::kittest::By::new().label("Save Key"));
    h.get_by_label("Save Key").click();
    wait_until(&mut h, "the key", |app| {
        app.ide.ai_key_names() == ["stored"] && app.ide.credential_status().saving == 0
    });
    frames(&mut h, 2);
    into_view(
        &mut h,
        egui_kittest::kittest::By::new().label("Remove Key stored"),
    );
    h.get_by_label("Remove Key stored").click();
    wait_until(&mut h, "the key to go", |app| {
        app.ide.ai_key_names().is_empty()
    });

    into_view(
        &mut h,
        egui_kittest::kittest::By::new().label("Move to Credential Store variable"),
    );
    h.get_by_label("Move to Credential Store variable").click();
    wait_until(&mut h, "the key to move", |app| {
        let keys = app.ide.ai_keys();
        keys[1].place == ide_core::ai_models::AiKeyPlace::Store { saved: true }
    });
    frames(&mut h, 2);
    assert!(
        h.query_by_label("Move to Credential Store variable")
            .is_none()
    );
}

#[test]
fn the_dialog_colours_pass_contrast_in_both_themes() {
    use ide_core::theme::Rgba;
    use ide_workbench::model::tokens::{contrast, over};
    let rgba = |c: eframe::egui::Color32| {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        Rgba([r, g, b, a])
    };
    let mut failures = Vec::new();
    for theme in [
        ide_core::theme::builtin_dark(),
        ide_core::theme::builtin_light(),
    ] {
        let ctx = eframe::egui::Context::default();
        crate::style::apply(&ctx, &theme, Default::default());
        let v = ctx.global_style().visuals.clone();
        let fill = rgba(v.window_fill);
        let w = &v.widgets;
        let pairs = [
            ("text on the dialog", v.text_color(), v.window_fill),
            (
                "muted text on the dialog",
                v.weak_text_color(),
                v.window_fill,
            ),
            ("links on the dialog", v.hyperlink_color, v.window_fill),
            ("warnings on the dialog", v.warn_fg_color, v.window_fill),
            ("errors on the dialog", v.error_fg_color, v.window_fill),
            (
                "button text at rest",
                w.inactive.text_color(),
                w.inactive.weak_bg_fill,
            ),
            (
                "field text at rest",
                w.inactive.text_color(),
                w.inactive.bg_fill,
            ),
            (
                "text in a text field",
                v.text_color(),
                v.text_edit_bg_color(),
            ),
            (
                "hovered control text",
                w.hovered.text_color(),
                w.hovered.weak_bg_fill,
            ),
            (
                "pressed control text",
                w.active.text_color(),
                w.active.weak_bg_fill,
            ),
            ("selected text", v.strong_text_color(), v.selection.bg_fill),
        ];
        for (name, fg, bg) in pairs {
            let ratio = contrast(over(rgba(fg), fill), over(rgba(bg), fill));
            if ratio < 4.5 {
                failures.push(format!("{} {name}: {ratio:.2} < 4.5", theme.id));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The Appearance page in both themes as a scene summary (roles, names
/// and fills; text runs left out). After an intended change:
/// `UPDATE_SNAPSHOTS=1 xvfb-run -a cargo test -p sorite-desktop settings::the_settings_scene`.
#[test]
fn the_settings_scene_in_both_themes() {
    for theme in ["dark", "light"] {
        let ws = Workspace::new()
            .file("src/main.rs", "fn main() {}\n")
            .settings(&format!("theme = \"builtin.{theme}\"\n"));
        let mut h = ws.open();
        wait_until(&mut h, "the folder to open", |app| {
            app.ide.workspace().is_some()
        });
        open(&mut h);
        h.get_by_label("Appearance").click();
        frames(&mut h, 4);
        let scene: String = super::shell::scene_summary(&h, &ws)
            .lines()
            .filter(|l| !l.trim_start().starts_with("TextRun "))
            .map(|l| format!("{l}\n"))
            .collect();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("snapshots")
            .join(format!("settings-{theme}-appearance.scene"));
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &scene).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
        });
        if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
            panic!(
                "the {theme} settings dialog differs from {}:\n{diff}",
                path.display()
            );
        }
    }
}

/// P4-038: the folder's development container is explained in the summary,
/// says that it is not started, and its file opens.
#[test]
fn a_development_container_is_explained_in_the_settings() {
    use egui_kittest::kittest::by;
    let ws = Workspace::new().file(
        ".devcontainer/devcontainer.json",
        "{\"name\": \"Shop\", \"image\": \"rust:1\", \"forwardPorts\": [8080],\n\"initializeCommand\": \"make keys\"}",
    );
    let mut h = ws.open();
    h.state_mut().ide.request_projects().unwrap();
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    wait_until(&mut h, "the definition", |app| match &app.dialog {
        Some(Dialog::Settings(s)) => !s.toolchains.setup.containers.is_empty(),
        _ => false,
    });
    frames(&mut h, 2);
    h.get_by_label("Development container · Shop");
    h.get_by_label_contains("made from the image rust:1");
    h.get_by_label_contains("8080");
    h.get_by_label_contains("outside the container");
    h.get_by_label_contains("can't build or start the container yet");
    into_view(&mut h, by().label("Open the definition of Shop"));
    h.get_by_label("Open the definition of Shop").click();
    wait_until(&mut h, "the file", |app| {
        app.dialog.is_none() && app.ide.documents().next().is_some()
    });
}

/// The Performance page switches the text index off for this workspace and
/// shows what the indexes take.
#[test]
fn the_text_index_is_switched_off_for_one_workspace() {
    use ide_core::indexing::TextIndexState;
    let (mut h, _ws) = launch();
    wait_until(&mut h, "the index", |app| {
        app.ide.indexing_idle() && app.ide.index_store().is_some()
    });
    assert_eq!(h.state().ide.text_index_state(), TextIndexState::On);
    open(&mut h);
    h.get_by_label("Performance").click();
    frames(&mut h, 4);
    wait_until(&mut h, "the sizes", |app| app.ide.index_usage().is_some());
    frames(&mut h, 2);
    h.get_by_label_contains("symbols and file lists");
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Text search index in this workspace")
        .click();
    frames(&mut h, 2);
    h.get_by_label("Apply").click();
    wait_until(&mut h, "the index to go", |app| {
        app.ide.text_index_state() == TextIndexState::OffHere
            && app.ide.indexing_idle()
            && app.ide.index_usage().is_some_and(|u| u.text == 0)
    });
    assert!(h.state().ide.settings().search.text_index);
}
