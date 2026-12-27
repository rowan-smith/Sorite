//! The native Extensions tool window's model against a real core (EM-005):
//! chips and pickers write the core's query, the core filters and sorts,
//! an extension's settings replace the list in the same frame and
//! returning restores query, selection and scroll anchor, settings are
//! written per scope with refusals kept beside the field, reset all asks
//! first, and permissions are granted only through the native prompt,
//! re-checked against what it showed.

use std::fs;
use std::path::{Path, PathBuf};

use ide_core::config::ConfigPaths;
use ide_core::extensions::Status;
use ide_core::extensions::query::{SortKey, StatusFilter, TrustFilter};
use ide_core::extensions::settings::{SettingData, SettingLayer};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::extensions::{ChipKind, Pane, grant};

struct Rig {
    ide: Ide,
    config: PathBuf,
    _dir: tempfile::TempDir,
}

fn install(config: &Path, folder: &str, text: &str) {
    let dir = config.join("extensions").join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("extension.toml"), text).unwrap();
}

const BLAME: &str = r#"manifest_version = 5
id = "acme.blame"
name = "Blame Lens"
version = "1.2.0"
publisher = "Acme"
categories = ["version-control"]
permissions = [{ name = "vcs.read", reason = "Shows who changed each line" }]

[host]
api = "^0.1"
"#;

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    let config = base.join("config");
    install(&config, "blame", BLAME);
    let mut options = IdeOptions::new(ConfigPaths::at(config.clone()));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Rig {
        ide,
        config,
        _dir: dir,
    }
}

fn ids(pane: &Pane) -> Vec<String> {
    pane.rows().iter().map(|r| r.id.clone()).collect()
}

#[test]
fn chips_pickers_and_sort_filter_through_the_core() {
    let r = rig();
    let mut pane = Pane::default();
    pane.refresh(&r.ide);
    let all = ids(&pane);
    assert!(all.contains(&"acme.blame".to_owned()));
    assert!(all.contains(&"sorite.rainbow-brackets".to_owned()));
    assert!(pane.authors.iter().any(|a| a == "Sorite"));
    assert!(pane.publishers.iter().any(|p| p == "Acme"));

    let third = ChipKind::Trust(TrustFilter::ThirdParty);
    let chip = pane.chips().into_iter().find(|c| c.kind == third).unwrap();
    assert_eq!((chip.count, chip.on), (1, false));
    pane.toggle(&third);
    pane.refresh(&r.ide);
    assert_eq!(ids(&pane), ["acme.blame"]);
    assert!(pane.chips().iter().any(|c| c.kind == third && c.on));

    // The waiting extension shows the awaiting permissions chip.
    assert!(
        pane.chips()
            .iter()
            .any(|c| c.kind == ChipKind::Status(StatusFilter::Permissions) && c.count == 1)
    );

    pane.clear_filters();
    pane.toggle_publisher("Acme");
    pane.refresh(&r.ide);
    assert_eq!(ids(&pane), ["acme.blame"]);
    pane.clear_filters();
    pane.toggle(&ChipKind::Category("editor"));
    pane.set_sort(SortKey::Status);
    pane.refresh(&r.ide);
    assert!(ids(&pane).contains(&"sorite.rainbow-indents".to_owned()));
    assert!(!ids(&pane).contains(&"acme.blame".to_owned()));
    assert_eq!(pane.sort(), SortKey::Status);
}

#[test]
fn settings_replace_the_list_and_returning_restores_it() {
    let mut r = rig();
    let mut pane = Pane::default();
    pane.set_query("rainbow");
    pane.refresh(&r.ide);
    pane.select("sorite.rainbow-indents");
    pane.set_anchor(Some("sorite.rainbow-indents"));
    pane.refresh(&r.ide);
    assert_eq!(
        pane.details.as_ref().unwrap().row.id,
        "sorite.rainbow-indents"
    );

    // Extensions without settings have no settings page.
    pane.open_settings(&r.ide, "acme.blame");
    assert!(pane.settings_extension().is_none());

    pane.open_settings(&r.ide, "sorite.rainbow-brackets");
    let crumbs: Vec<String> = pane.breadcrumb().into_iter().map(|c| c.text).collect();
    assert_eq!(crumbs, ["Extensions", "Rainbow Brackets", "Settings"]);
    let view = pane.settings.view.clone().unwrap();
    assert!(view.groups.len() >= 2 && view.total > 0);
    assert!(pane.settings.preview.is_some(), "the provider previews");

    // Search filters the page.
    pane.set_settings_search(&r.ide, "unmatched");
    assert_eq!(pane.settings.view.as_ref().unwrap().matched, 1);
    pane.set_settings_search(&r.ide, "");

    // A refused write keeps its message and changes nothing.
    let field = view
        .fields()
        .find(|f| matches!(f.value, SettingData::List(_)))
        .unwrap()
        .id
        .clone();
    pane.set_setting(&mut r.ide, &field, SettingData::List(vec!["red".into()]));
    assert!(pane.settings.messages.contains_key(&field));

    // A scope the field accepts is written there and can be reset.
    {
        let toggle = "round";
        assert!(pane.scopes().contains(&SettingLayer::User));
        pane.settings.scope = Some(SettingLayer::User);
        pane.set_setting(&mut r.ide, toggle, SettingData::Bool(false));
        let shown = pane.settings.view.as_ref().unwrap().field(toggle).unwrap();
        assert_eq!(
            (&shown.value, &shown.source),
            (&SettingData::Bool(false), &SettingLayer::User)
        );
        pane.reset_setting(&mut r.ide, toggle);
        let shown = pane.settings.view.as_ref().unwrap().field(toggle).unwrap();
        assert_eq!(shown.source, SettingLayer::Default);
    }

    // Reset all asks first; declining changes nothing.
    pane.ask_reset_all();
    assert_eq!(
        pane.settings.confirm.as_ref().unwrap().name,
        "Rainbow Brackets"
    );
    pane.answer_reset_all(&mut r.ide, false);
    assert!(pane.settings.confirm.is_none());

    // Back to the list: the query, selection and anchor are as they were.
    pane.back_to(0);
    pane.refresh(&r.ide);
    assert_eq!(pane.list.query, "rainbow");
    assert_eq!(
        pane.selected_row().map(|r| r.id.as_str()),
        Some("sorite.rainbow-indents")
    );
    assert_eq!(
        pane.anchor_row().map(|r| r.id.as_str()),
        Some("sorite.rainbow-indents")
    );
    assert!(pane.settings_extension().is_none());
}

#[test]
fn permissions_are_granted_only_through_the_prompt_it_showed() {
    let mut r = rig();
    let mut pane = Pane::default();
    pane.refresh(&r.ide);
    pane.select("acme.blame");
    pane.refresh(&r.ide);
    assert_eq!(
        pane.details.as_ref().unwrap().row.status.status,
        Status::AwaitingPermissions
    );

    pane.review_permissions(&r.ide, "acme.blame");
    let prompt = pane.consent.clone().unwrap();
    assert_eq!(prompt.title, "Allow Blame Lens?");
    assert_eq!(prompt.permissions[0].0, "vcs.read");
    assert_eq!(prompt.permissions[0].2, "Shows who changed each line");

    // Declining leaves it waiting.
    pane.answer_consent(&mut r.ide, false);
    pane.refresh(&r.ide);
    assert_eq!(
        pane.details.as_ref().unwrap().row.status.status,
        Status::AwaitingPermissions
    );

    // A prompt whose extension changed since it was shown grants nothing.
    let mut stale = prompt.clone();
    stale.key.push_str(":changed");
    assert!(grant(&mut r.ide, &stale).is_err());
    assert!(r.ide.extension_consent("acme.blame").is_some());

    // Turning it off and on asks again; allowing grants and enables it.
    pane.set_enabled(&mut r.ide, "acme.blame", false);
    assert!(pane.consent.is_none() && pane.error.is_none());
    pane.set_enabled(&mut r.ide, "acme.blame", true);
    assert!(pane.consent.is_some());
    pane.answer_consent(&mut r.ide, true);
    assert!(pane.error.is_none(), "{:?}", pane.error);
    pane.refresh(&r.ide);
    assert!(
        pane.details
            .as_ref()
            .unwrap()
            .row
            .status
            .status
            .is_enabled()
    );
    assert!(r.config.join("extensions").exists());
}

/// A built-in extension's program is offered on its page and nowhere else
/// (DS-014): turning the extension on asks nothing.
#[test]
fn an_optional_program_is_allowed_and_withdrawn_on_the_extensions_page() {
    const ID: &str = "sorite.container-files";
    let mut r = rig();
    let mut pane = Pane::default();
    pane.select("sorite.rust");
    pane.refresh(&r.ide);
    assert_eq!(pane.programs, None, "it has none");

    let tool = r.config.join("docker-language-server");
    fs::write(&tool, "").unwrap();
    r.ide
        .set_tool_override("docker-language-server", Some(&tool))
        .unwrap();
    pane.select(ID);
    pane.set_enabled(&mut r.ide, ID, false);
    pane.refresh(&r.ide);
    assert_eq!(pane.programs, None, "nothing to allow while it is off");
    pane.set_enabled(&mut r.ide, ID, true);
    assert_eq!(pane.consent, None);
    pane.refresh(&r.ide);
    let programs = pane.programs.clone().unwrap();
    assert!(programs.found && !programs.allowed, "{programs:?}");
    assert!(programs.lines[0].contains("not sandboxed"));

    pane.review_permissions(&r.ide, ID);
    let prompt = pane.consent.clone().unwrap();
    assert!(prompt.optional);
    assert_eq!(prompt.permissions[0].0, "process.languageServer");
    pane.answer_consent(&mut r.ide, false);
    pane.refresh(&r.ide);
    assert!(!pane.programs.as_ref().unwrap().allowed);

    pane.review_permissions(&r.ide, ID);
    pane.answer_consent(&mut r.ide, true);
    pane.refresh(&r.ide);
    assert_eq!(pane.error, None);
    assert!(pane.programs.as_ref().unwrap().allowed);
    pane.withdraw(&mut r.ide, ID);
    pane.refresh(&r.ide);
    assert!(!pane.programs.as_ref().unwrap().allowed);
    let status = &pane.details.as_ref().unwrap().row.status;
    assert!(status.status.is_enabled());
}
