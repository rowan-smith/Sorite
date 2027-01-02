//! The Profiles page's model against a real core (P4-035): suggestions
//! with their reasons, a choice that becomes a workspace preference, what
//! was put away, and a person's own profile files.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::extension_scopes::EnablementScope;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::extension_profiles::{ProfilesPage, banner};
use ide_workbench::model::extensions::Pane;

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.EntityFrameworkCore.Sqlite" Version="10.0.0" />
  </ItemGroup>
</Project>
"#;

struct Rig {
    ide: Ide,
    base: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig(open: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("Shop.csproj"), PROJECT).unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "disabled_extensions = [\"sorite.sql\"]\n",
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(config));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    if open {
        ide.open_workspace(&root).unwrap();
        ide.request_projects().unwrap();
    }
    Rig {
        ide,
        base,
        _dir: dir,
    }
}

fn wait(ide: &mut Ide) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        let now = ide.extension_suggestions();
        if now.ready && !now.reading {
            return;
        }
        assert!(Instant::now() < deadline, "no suggestions");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn suggested(page: &ProfilesPage) -> Vec<&str> {
    page.view.suggested.iter().map(|s| s.id.as_str()).collect()
}

#[test]
fn a_ticked_suggestion_becomes_a_workspace_preference() {
    let mut r = rig(true);
    wait(&mut r.ide);
    assert_eq!(
        banner(&r.ide).as_deref(),
        Some("2 extensions suit this workspace and are not on.")
    );
    let mut pane = Pane::default();
    pane.refresh(&r.ide);
    assert_eq!(pane.banner, banner(&r.ide));
    pane.open_profiles(&mut r.ide);
    pane.refresh(&r.ide);
    let crumbs: Vec<String> = pane.breadcrumb().into_iter().map(|c| c.text).collect();
    assert_eq!(crumbs, ["Extensions", "Profiles"]);

    let page = &pane.profiles;
    assert_eq!(suggested(page), ["sorite.dotnet.efcore", "sorite.sql"]);
    let sql = &page.view.suggested[1];
    assert_eq!(sql.id, "sorite.sql");
    assert_eq!(sql.summary, "Off \u{00b7} Recommended");
    assert!(sql.reasons[0].starts_with("Entity Framework Core: "));
    assert!(sql.can_turn_on);
    assert!(
        page.view
            .found
            .iter()
            .any(|l| l.contains("Microsoft.EntityFrameworkCore.Sqlite")),
        "{:?}",
        page.view.found
    );
    // Nothing is ticked for the person, and nothing ticked does nothing.
    assert!(page.chosen.is_empty());
    pane.turn_on_profiles(&mut r.ide);
    assert!(pane.profiles.message.is_none());

    pane.profiles.choose("sorite.sql", true);
    assert_eq!(pane.profiles.confirm_label(), "Turn On Selected (1)");
    pane.turn_on_profiles(&mut r.ide);
    pane.refresh(&r.ide);
    assert_eq!(
        pane.profiles.message,
        Some(("Turned on in this workspace: SQL.".into(), false))
    );
    // The other one stays a suggestion and was not turned on with it.
    assert_eq!(suggested(&pane.profiles), ["sorite.dotnet.efcore"]);
    assert!(pane.profiles.chosen.is_empty());
    assert_eq!(
        pane.banner.as_deref(),
        Some("Sorite EF Core suits this workspace and is not on.")
    );
    let e = r.ide.extension_enablement("sorite.sql").unwrap();
    assert_eq!((e.workspace, e.global), (Some(true), Some(false)));
}

#[test]
fn put_away_suggestions_are_listed_and_come_back() {
    let mut r = rig(true);
    wait(&mut r.ide);
    let mut page = ProfilesPage::default();
    page.refresh(&r.ide);
    page.choose("sorite.sql", true);
    page.put_away(&mut r.ide, "sorite.sql", true);
    page.refresh(&r.ide);
    assert_eq!(suggested(&page), ["sorite.dotnet.efcore"]);
    assert!(page.chosen.is_empty());
    assert_eq!(page.view.put_away[0].id, "sorite.sql");
    page.put_away(&mut r.ide, "sorite.dotnet.efcore", true);
    page.refresh(&r.ide);
    assert!(page.view.suggested.is_empty());
    assert_eq!(banner(&r.ide), None);
    page.show_again(&mut r.ide);
    page.refresh(&r.ide);
    assert_eq!(suggested(&page), ["sorite.dotnet.efcore", "sorite.sql"]);
}

/// Without a folder the profiles are still there to read and import; an
/// imported file is shown first and turns nothing on.
#[test]
fn a_persons_profile_is_reviewed_kept_and_exported_again() {
    let mut r = rig(false);
    let mut pane = Pane::default();
    pane.open_profiles(&mut r.ide);
    wait(&mut r.ide);
    pane.stale();
    pane.refresh(&r.ide);
    assert!(!pane.profiles.view.has_workspace);
    assert_eq!(pane.profiles.scope, EnablementScope::Global);
    assert!(
        pane.profiles
            .view
            .groups
            .iter()
            .any(|(k, _)| *k == "Language")
    );

    let file = r.base.join("team.toml");
    fs::write(
        &file,
        "format = 1\n[[profile]]\nid = \"acme.team\"\nname = \"Acme Team\"\nkind = \"user\"\nrecommended = [{ id = \"sorite.sql\", reason = \"reports\" }, { id = \"acme.lint\" }]\n",
    )
    .unwrap();
    pane.profiles.check_import(&r.ide, &file);
    let (_, prompt) = pane.profiles.import.clone().unwrap();
    assert_eq!(prompt.title, "Add Acme Team?");
    assert_eq!(
        prompt.sections[0].1,
        ["SQL (Off): reports", "acme.lint (Not installed)"]
    );
    pane.profiles.answer_import(&mut r.ide, false);
    assert!(pane.profiles.message.is_none());
    pane.profiles.check_import(&r.ide, &file);
    pane.profiles.answer_import(&mut r.ide, true);
    assert_eq!(
        pane.profiles.message,
        Some(("Added Acme Team. Nothing was turned on.".into(), false))
    );
    wait(&mut r.ide);
    pane.stale();
    pane.refresh(&r.ide);
    let (_, own) = pane
        .profiles
        .view
        .groups
        .iter()
        .find(|(k, _)| *k == "Your profile")
        .unwrap();
    assert!(own[0].summary.starts_with("0 of 2 on, from your file "));
    let missing = own[0].rows.iter().find(|x| x.id == "acme.lint").unwrap();
    assert!(!missing.can_turn_on);
    assert!(!r.ide.extensions().get("sorite.sql").unwrap().is_enabled());

    // Broken and foreign files change nothing.
    fs::write(&file, "format = 1\nrun = \"x\"\n").unwrap();
    pane.profiles.check_import(&r.ide, &file);
    assert!(pane.profiles.import.is_none());
    assert!(matches!(&pane.profiles.message, Some((_, true))));

    // Turned on for every workspace; exported as names only.
    pane.profiles.choose("sorite.rainbow-brackets", true);
    pane.turn_on_profiles(&mut r.ide);
    let out = r.base.join("Mine.toml");
    pane.profiles.export(&r.ide, &out);
    assert!(matches!(&pane.profiles.message, Some((_, false))));
    let text = fs::read_to_string(&out).unwrap();
    assert!(text.contains("name = \"Mine\"") && text.contains("sorite.rainbow-brackets"));
}
