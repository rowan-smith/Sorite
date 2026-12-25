//! Installing and removing local packages (P4-035, ADR 0113) in a running
//! session: the review comes first, the disable contract runs before files
//! are touched, no restart, no inherited permissions, and a failure leaves
//! the extension as it was.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::extension_disable::{DisableChoice, DisableError};
use ide_core::extension_packages::{PackageReview, PackageState, check_report, pack_report};
use ide_core::extensions::{Status, package};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

const ALL: DisableChoice = DisableChoice {
    disable_dependents: true,
    stop_operations: true,
};

fn manifest(id: &str, version: &str, extra: &str) -> String {
    format!(
        "manifest_version = 5\nid = \"{id}\"\nname = \"Zig\"\nversion = \"{version}\"\npublisher = \"acme\"\ncategories = [\"languages\"]\n{extra}\nhost = {{ api = \"^0.1\" }}\n\n[[contributes.languages]]\nid = \"{}\"\nname = \"Zig\"\nextensions = [\"{}\"]\n",
        id.replace('.', "-"),
        id.split('.').next_back().unwrap()
    )
}

const ASKS: &str = "permissions = [{ name = \"vcs.read\", reason = \"Shows branch names\" }]";

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("main.zig"), "one\n").unwrap();
        Self {
            root: ide_core::workspace::canonicalize(&root).unwrap(),
            dir,
        }
    }

    fn ide(&self) -> Ide {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(
            self.dir.path().join("config"),
        )));
        ide.open_workspace(&self.root).unwrap();
        ide
    }

    fn source(&self, name: &str, text: &str) -> PathBuf {
        let folder = self.dir.path().join("src").join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("extension.toml"), text).unwrap();
        folder
    }

    /// A package of `text`, in its own folder.
    fn package(&self, name: &str, text: &str) -> PathBuf {
        let source = self.source(name, text);
        let out = self.dir.path().join("out").join(name);
        fs::create_dir_all(&out).unwrap();
        package::build(&source, &out).unwrap().0
    }

    fn installed(&self, id: &str) -> PathBuf {
        self.dir.path().join("config/extensions").join(id)
    }
}

fn settle(ide: &mut Ide) -> PackageState {
    let deadline = Instant::now() + Duration::from_secs(20);
    while ide.extension_package().is_busy() {
        ide.poll(Instant::now());
        assert!(
            Instant::now() < deadline,
            "still {:?}",
            ide.extension_package()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    ide.extension_package().clone()
}

fn review(ide: &mut Ide, path: &Path) -> PackageReview {
    ide.check_extension_package(path).unwrap();
    match settle(ide) {
        PackageState::Review(review) => *review,
        other => panic!("{other:?}"),
    }
}

fn install(ide: &mut Ide, path: &Path) -> String {
    review(ide, path);
    ide.install_extension_package(ALL).unwrap();
    match settle(ide) {
        PackageState::Done(text) => text,
        other => panic!("{other:?}"),
    }
}

fn status(ide: &Ide, id: &str) -> Status {
    ide.extensions().get(id).unwrap().status().status
}

#[test]
fn a_package_is_reviewed_installed_replaced_and_removed_without_a_restart() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let doc = ide.open_file(&f.root.join("main.zig")).unwrap();
    let language = |ide: &Ide| ide.document(doc).unwrap().language.to_string();
    assert_eq!(language(&ide), "plaintext");

    let first = f.package("one", &manifest("acme.zig", "1.0.0", ""));
    let asked = review(&mut ide, &first);
    assert_eq!(
        (asked.id.as_str(), asked.version.as_str()),
        ("acme.zig", "1.0.0")
    );
    assert_eq!(asked.contributions, [("languages", vec!["Zig".to_owned()])]);
    assert_eq!((&asked.replaces, &asked.refused), (&None, &None));
    assert!(!asked.stays_off);
    // Nothing happened yet.
    assert!(ide.extensions().get("acme.zig").is_none());
    assert!(!f.installed("acme.zig").exists());

    ide.install_extension_package(DisableChoice::default())
        .unwrap();
    assert!(matches!(settle(&mut ide), PackageState::Done(_)));
    assert_eq!(language(&ide), "acme-zig");
    assert_eq!(status(&ide, "acme.zig"), Status::Active);

    // A newer one replaces it, and the open file keeps its edits.
    ide.edit(doc, EditCommand::Insert("edited ".into()));
    let second = f.package("two", &manifest("acme.zig", "1.1.0", ""));
    let asked = review(&mut ide, &second);
    let replaced = asked.replaces.unwrap();
    assert_eq!(replaced.version, "1.0.0");
    assert!(!replaced.same && !replaced.downgrade);
    ide.install_extension_package(ALL).unwrap();
    assert!(matches!(settle(&mut ide), PackageState::Done(_)));
    let record = ide.extensions().get("acme.zig").unwrap();
    assert_eq!(record.manifest.as_ref().unwrap().version, "1.1.0");
    assert_eq!(language(&ide), "acme-zig");
    assert_eq!(ide.document(doc).unwrap().text.text(), "edited one\n");
    assert!(review(&mut ide, &first).replaces.unwrap().downgrade);

    // The next start reads the same state, and where it came from.
    drop(ide);
    let mut ide = f.ide();
    let details = ide.extension_details("acme.zig").unwrap();
    let ide_core::extensions::view::Origin::Folder {
        package: Some(origin),
        ..
    } = &details.origin
    else {
        panic!("{:?}", details.origin)
    };
    assert_eq!(origin.file, "acme.zig-1.1.0.sorite-extension");

    let doc = ide.open_file(&f.root.join("main.zig")).unwrap();
    assert_eq!(ide.document(doc).unwrap().language.to_string(), "acme-zig");
    ide.remove_extension("acme.zig", ALL).unwrap();
    assert!(matches!(settle(&mut ide), PackageState::Done(_)));
    assert!(ide.extensions().get("acme.zig").is_none());
    assert_eq!(ide.document(doc).unwrap().language.to_string(), "plaintext");
    assert!(!f.installed("acme.zig").exists());
    assert!(ide.extensions().installations().records().is_empty());
}

#[test]
fn permissions_are_never_inherited_by_name_and_kept_by_the_same_package() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let grant = |ide: &mut Ide| {
        ide.grant_extension("acme.zig", true).unwrap();
        assert!(ide.extensions().get("acme.zig").unwrap().is_enabled());
    };
    let first = f.package("one", &manifest("acme.zig", "1.0.0", ASKS));
    install(&mut ide, &first);
    assert_eq!(status(&ide, "acme.zig"), Status::AwaitingPermissions);
    grant(&mut ide);
    // Exactly the same package again: its permissions stay.
    assert!(review(&mut ide, &first).replaces.unwrap().same);
    install(&mut ide, &first);
    assert!(ide.extensions().get("acme.zig").unwrap().is_enabled());
    // Another package of the same name asks again, though it asks for
    // nothing new: nobody vouches that it is the same author's.
    let second = f.package("two", &manifest("acme.zig", "1.0.1", ASKS));
    install(&mut ide, &second);
    assert_eq!(status(&ide, "acme.zig"), Status::AwaitingPermissions);
    // Removing forgets them as well.
    grant(&mut ide);
    ide.remove_extension("acme.zig", ALL).unwrap();
    settle(&mut ide);
    install(&mut ide, &second);
    assert_eq!(status(&ide, "acme.zig"), Status::AwaitingPermissions);
}

#[test]
fn dependents_are_named_first_and_come_back_with_a_version_that_suits_them() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let base = |v: &str| manifest("acme.zig", v, "");
    let needs = manifest(
        "acme.tools",
        "1.0.0",
        "requires = [{ id = \"acme.zig\", version = \"^1\" }]",
    );
    let tools = f.package("tools", &needs);
    assert_eq!(review(&mut ide, &tools).missing, ["acme.zig ^1"]);
    let one = f.package("one", &base("1.0.0"));
    install(&mut ide, &one);
    install(&mut ide, &tools);
    assert!(ide.extensions().get("acme.tools").unwrap().is_enabled());

    let two = f.package("two", &base("1.5.0"));
    review(&mut ide, &two);
    assert_eq!(
        ide.extension_package_plan().unwrap().dependents,
        ["acme.tools"]
    );
    let refused = ide.install_extension_package(DisableChoice::default());
    assert!(matches!(refused, Err(DisableError::NeedsConfirmation(_))));
    assert!(ide.extensions().get("acme.zig").unwrap().is_enabled());
    ide.install_extension_package(ALL).unwrap();
    settle(&mut ide);
    assert!(ide.extensions().get("acme.tools").unwrap().is_enabled());

    // One that does not suit them leaves them installed, with the reason.
    let three = f.package("three", &base("2.0.0"));
    install(&mut ide, &three);
    let shown = ide.extensions().get("acme.tools").unwrap().status();
    assert_eq!(shown.status, Status::Failed);
    assert!(
        shown.reason.as_deref().unwrap_or_default().contains("^1"),
        "{shown:?}"
    );
    // No preference was recorded for either.
    assert!(ide.settings().disabled_extensions.is_empty());
}

#[test]
fn a_package_that_changed_since_the_review_leaves_everything_as_it_was() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let one = f.package("one", &manifest("acme.zig", "1.0.0", ""));
    install(&mut ide, &one);
    let two = f.package("two", &manifest("acme.zig", "2.0.0", ""));
    let three = f.package("three", &manifest("acme.zig", "3.0.0", ASKS));
    review(&mut ide, &two);
    fs::copy(&three, &two).unwrap();
    ide.install_extension_package(ALL).unwrap();
    let PackageState::Failed(why) = settle(&mut ide) else {
        panic!("{:?}", ide.extension_package())
    };
    assert!(why.contains("changed after it was checked"), "{why}");
    let record = ide.extensions().get("acme.zig").unwrap();
    assert!(record.is_enabled());
    assert_eq!(record.manifest.as_ref().unwrap().version, "1.0.0");
}

#[test]
fn what_cannot_be_used_is_refused_before_anything_is_written() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let reserved = manifest("sorite.zig", "1.0.0", "");
    let path = f.package("reserved", &reserved);
    let asked = review(&mut ide, &path);
    assert!(asked.refused.unwrap().contains("sorite.*"));
    assert!(ide.install_extension_package(ALL).is_err());
    let newer = manifest("acme.zig", "1.0.0", "").replace("^0.1", "^9.0");
    let path = f.package("newer", &newer);
    let asked = review(&mut ide, &path);
    assert!(asked.refused.unwrap().contains("extension API ^9.0"));
    assert!(ide.install_extension_package(ALL).is_err());
    fs::write(f.root.join("text"), "not a package").unwrap();
    ide.check_extension_package(&f.root.join("text")).unwrap();
    assert!(matches!(settle(&mut ide), PackageState::Failed(_)));
    assert!(!f.dir.path().join("config/extensions").exists());
    assert!(ide.extension_removal_plan("sorite.rust").is_err());
    assert!(ide.remove_extension("sorite.rust", ALL).is_err());
}

#[test]
fn a_folder_a_person_made_is_kept_when_it_is_removed_or_replaced() {
    let f = Fixture::new();
    let own = f.installed("my-zig");
    fs::create_dir_all(&own).unwrap();
    fs::write(
        own.join("extension.toml"),
        manifest("acme.zig", "0.1.0", ""),
    )
    .unwrap();
    fs::write(own.join("notes.txt"), "mine").unwrap();
    let mut ide = f.ide();
    let one = f.package("one", &manifest("acme.zig", "1.0.0", ""));
    let done = install(&mut ide, &one);
    assert!(done.contains("removed-extensions"), "{done}");
    let kept = f
        .dir
        .path()
        .join("config/removed-extensions/my-zig-1/my-zig/notes.txt");
    assert_eq!(fs::read_to_string(kept).unwrap(), "mine");
    assert!(!own.exists() && f.installed("acme.zig").is_dir());
    assert_eq!(
        ide.extensions()
            .records()
            .iter()
            .filter(|r| r.id == "acme.zig")
            .count(),
        1
    );
}

/// The preference decides whether a reinstalled extension is on.
#[test]
fn an_extension_turned_off_stays_off_when_it_is_installed_again() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let one = f.package("one", &manifest("acme.zig", "1.0.0", ""));
    install(&mut ide, &one);
    ide.disable_extension("acme.zig", ALL).unwrap();
    ide.remove_extension("acme.zig", ALL).unwrap();
    settle(&mut ide);
    assert!(review(&mut ide, &one).stays_off);
    ide.install_extension_package(ALL).unwrap();
    settle(&mut ide);
    assert_eq!(status(&ide, "acme.zig"), Status::Disabled);
}

/// Every manifest format this build reads can be packed and installed;
/// the ones before and after it are named.
#[test]
fn every_supported_manifest_format_installs() {
    let f = Fixture::new();
    let mut ide = f.ide();
    for format in 0..=7u32 {
        let head = format!(
            "manifest_version = {format}\nid = \"acme.f{format}\"\nname = \"F\"\nversion = \"1.0.0\"\n"
        );
        let text = if format < 4 {
            format!("{head}engine = \"^0.1\"\n")
        } else {
            format!("{head}host = {{ api = \"^0.1\" }}\n")
        };
        let source = f.source(&format!("f{format}"), &text);
        let (report, passed) = pack_report(&source, f.dir.path());
        assert_eq!(passed, (1..=6).contains(&format), "{format}: {report}");
        if passed {
            let path = f
                .dir
                .path()
                .join(format!("acme.f{format}-1.0.0.sorite-extension"));
            install(&mut ide, &path);
            assert!(
                ide.extensions()
                    .get(&format!("acme.f{format}"))
                    .unwrap()
                    .is_enabled()
            );
        } else {
            assert!(report.contains("versions 1 to 6"), "{report}");
        }
    }
}

/// The example of the authoring guide is a working extension.
#[test]
fn the_guides_example_packs_installs_and_works() {
    let f = Fixture::new();
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/docs-workspaces/extension");
    let (report, passed) = pack_report(&example, f.dir.path());
    assert!(passed && !report.contains("warning"), "{report}");
    let mut ide = f.ide();
    install(
        &mut ide,
        &f.dir
            .path()
            .join("example.release-notes-1.0.0.sorite-extension"),
    );
    fs::write(f.root.join("2.0.notes"), "BREAKING: x\n").unwrap();
    let doc = ide.open_file(&f.root.join("2.0.notes")).unwrap();
    assert_eq!(
        ide.document(doc).unwrap().language.to_string(),
        "release-notes"
    );
    assert_eq!(status(&ide, "example.release-notes"), Status::Active);
}

#[test]
fn the_author_check_names_every_problem_with_its_place() {
    let f = Fixture::new();
    let text = manifest("acme.zig", "one", "")
        + "\n[[contributes.commands]]\nid = \"Bad Id\"\ntitle = \"\"\naction = { insert_text = \"x\" }\n";
    let folder = f.source("bad", &text);
    let (report, passed) = check_report(&folder);
    assert!(!passed);
    assert!(
        report.contains("extension.toml:4:11: error: version"),
        "{report}"
    );
    assert!(report.contains("commands"), "{report}");
    let good = f.source("good", &manifest("acme.zig", "1.0.0", ASKS));
    let (report, passed) = check_report(&good);
    assert!(passed, "{report}");
    assert!(
        report.contains("languages: Zig") && report.contains("asks for vcs.read"),
        "{report}"
    );
    // A folder that is not an extension, and a name no package may hold.
    assert!(!check_report(&f.root).1);
    fs::write(good.join("caf\u{e9}.txt"), "x").unwrap();
    assert!(!check_report(&good).1);
}

/// The example themes for the whole window: they install, one can be
/// chosen, and the choice survives turning the extension off and on.
#[test]
fn a_colour_theme_is_chosen_and_gives_way_when_its_extension_is_off() {
    let f = Fixture::new();
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/docs-workspaces/color-themes");
    let (report, passed) = pack_report(&example, f.dir.path());
    assert!(passed && !report.contains("warning"), "{report}");
    let mut ide = f.ide();
    install(
        &mut ide,
        &f.dir
            .path()
            .join("example.harbour-themes-1.0.0.sorite-extension"),
    );
    ide.set_theme("example.harbour-themes/night").unwrap();
    let own = ide.theme().own.clone().expect("colours of the window");
    assert!(own.workbench.contains_key("panel"));
    ide.set_extension_enabled("example.harbour-themes", false)
        .unwrap();
    assert!(ide.theme().own.is_none(), "{}", ide.theme().id);
    ide.set_extension_enabled("example.harbour-themes", true)
        .unwrap();
    assert_eq!(ide.theme().id, "example.harbour-themes/night");
}

#[test]
fn a_bundle_chooses_theme_and_fonts_and_gives_way_when_its_extension_is_off() {
    let f = Fixture::new();
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/docs-workspaces/color-themes");
    let (report, passed) = pack_report(&example, f.dir.path());
    assert!(passed, "{report}");
    let mut ide = f.ide();
    install(
        &mut ide,
        &f.dir
            .path()
            .join("example.harbour-themes-1.0.0.sorite-extension"),
    );
    let plain = ide.fonts();
    let mut settings = ide.appearance().settings().clone();
    settings.editor_font = Some("Hack".into());
    ide.set_appearance(settings.clone()).unwrap();
    assert_eq!(ide.fonts().editor_family.as_deref(), Some("Hack"));

    let id = "example.harbour-themes/harbour";
    let (settings, missing) = ide.with_appearance_bundle(id, &settings).unwrap();
    assert_eq!(missing, Vec::<String>::new());
    ide.set_appearance(settings.clone()).unwrap();
    assert_eq!(ide.theme().id, "example.harbour-themes/night");
    let deck = ide.fonts();
    // The profile's font is seen: choosing it cleared the person's own.
    assert_eq!(deck.editor_family.as_deref(), Some("DejaVu Sans Mono"));
    assert_eq!((deck.editor_size, deck.line_height), (15.0, 1.6));
    let chosen = |ide: &ide_core::Ide| {
        let a = ide.appearance();
        a.bundles()
            .iter()
            .find(|b| b.is_chosen(a.settings()))
            .map(|b| b.id.clone())
    };
    assert_eq!(chosen(&ide).as_deref(), Some(id));

    // Off: Sorite's fonts and theme, said once, and the choice is kept.
    ide.take_notices();
    ide.set_extension_enabled("example.harbour-themes", false)
        .unwrap();
    assert_eq!(ide.fonts(), plain);
    let told = |ide: &mut ide_core::Ide| {
        ide.poll(std::time::Instant::now())
            .iter()
            .filter(|n| format!("{n:?}").contains("Font profile"))
            .count()
    };
    assert_eq!(told(&mut ide), 1);
    // Another change is not refused because the kept theme is away.
    let mut other = settings.clone();
    other.icon_size = ide_core::appearance::IconSize::Large;
    ide.set_appearance(other).unwrap();
    assert_eq!(told(&mut ide), 0);
    // Choosing a theme that is not there is still refused.
    let mut wrong = settings.clone();
    wrong.color_theme = Some("acme.gone/night".into());
    assert!(ide.set_appearance(wrong).is_err());

    ide.set_extension_enabled("example.harbour-themes", true)
        .unwrap();
    assert_eq!(ide.theme().id, "example.harbour-themes/night");
    assert_eq!(ide.fonts(), deck);

    // Sorite's own bundle undoes all of it.
    let (settings, _) = ide
        .with_appearance_bundle(ide_core::fonts::SORITE_BUNDLE, ide.appearance().settings())
        .unwrap();
    ide.set_appearance(settings).unwrap();
    assert_eq!(ide.fonts(), plain);
    assert!(ide.theme().own.is_none());
}
