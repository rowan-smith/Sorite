//! Icon packs that extensions contribute (P4-035, ADR 0065): chosen like
//! any setting, read on a worker, asked tier by tier before the built-in
//! pack, and never used in part. What a pack cannot do is tested with
//! packs that try.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::appearance::{AppearanceSettings, Item};
use ide_core::config::ConfigPaths;
use ide_core::contracts::IconTone;
use ide_core::contracts::appearance::{AssetRef, Glyph, IconRef, Tint};
use ide_core::extension_disable::DisableChoice;
use ide_core::extension_packages::{PackageState, check_report};
use ide_core::extensions::package;
use ide_core::icon_images::IconImage;
use ide_core::icon_packs::Variant;
use ide_core::{Ide, IdeEvent, IdeOptions, Notice};

const ALL: DisableChoice = DisableChoice {
    disable_dependents: true,
    stop_operations: true,
};
const RED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="#c00" d="M2 1h8l4 4v10H2z"/></svg>"##;
const BLUE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6" fill="#00c"/></svg>"##;

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
}

/// A manifest with one pack, `files`, and whatever `extra` adds to it.
fn manifest(id: &str, version: &str, extra: &str) -> String {
    format!(
        "manifest_version = 6\nid = \"{id}\"\nname = \"Icons\"\nversion = \"{version}\"\n\n[host]\napi = \"^0.1\"\n\n[[contributes.icon_packs]]\nid = \"files\"\nlabel = \"Test Files\"\nslots = [\"file-icons\"]\nmapping = \"icons/files.toml\"\n{extra}\n"
    )
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        for path in [
            "src/main.rs",
            "Cargo.toml",
            "tests/smoke.rs",
            "a.zz",
            "b.ZZ",
            "c.d.zz",
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "x\n").unwrap();
        }
        Self {
            root: ide_core::workspace::canonicalize(&root).unwrap(),
            dir,
        }
    }

    fn ide(&self) -> Session {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(
            self.dir.path().join("config"),
        )));
        ide.open_workspace(&self.root).unwrap();
        Session {
            ide,
            told: Vec::new(),
        }
    }

    /// An extension's folder with these files.
    fn source(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let folder = self.dir.path().join("src").join(name);
        for (path, text) in files {
            let file = folder.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        folder
    }

    fn package(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let source = self.source(name, files);
        let out = self.dir.path().join("out").join(name);
        fs::create_dir_all(&out).unwrap();
        package::build(&source, &out).unwrap().0
    }

    /// Copied into the configuration by hand, as before packages.
    fn copied(&self, id: &str, files: &[(&str, &str)]) -> PathBuf {
        let folder = self.dir.path().join("config/extensions").join(id);
        for (path, text) in files {
            let file = folder.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        folder
    }
}

/// A session, and the warnings about icon packs it gave.
struct Session {
    ide: Ide,
    told: Vec<String>,
}

impl std::ops::Deref for Session {
    type Target = Ide;
    fn deref(&self) -> &Ide {
        &self.ide
    }
}

impl std::ops::DerefMut for Session {
    fn deref_mut(&mut self) -> &mut Ide {
        &mut self.ide
    }
}

impl Session {
    fn turn(&mut self) {
        for event in self.ide.poll(Instant::now()) {
            if let IdeEvent::Notice(Notice::Warning(text)) = event
                && text.starts_with("Icon pack")
            {
                self.told.push(text);
            }
        }
    }

    /// What was said since the last question.
    fn warnings(&mut self) -> Vec<String> {
        self.turn();
        std::mem::take(&mut self.told)
    }
}

fn wait(ide: &mut Session, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.turn();
        if done(ide) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: {:?}",
            ide.appearance().diagnostics()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Install `path`; what the review noted.
fn install(ide: &mut Session, path: &Path) -> Vec<String> {
    ide.check_extension_package(path).unwrap();
    wait(ide, "review", |i| !i.extension_package().is_busy());
    let PackageState::Review(review) = ide.extension_package().clone() else {
        panic!("{:?}", ide.extension_package());
    };
    ide.install_extension_package(ALL).unwrap();
    wait(ide, "install", |i| !i.extension_package().is_busy());
    assert!(
        matches!(ide.extension_package(), PackageState::Done(_)),
        "{:?}",
        ide.extension_package()
    );
    review.notes
}

fn choose(ide: &mut Session, pack: &str) {
    let settings = AppearanceSettings {
        file_icons: pack.into(),
        ..ide.appearance().settings().clone()
    };
    ide.set_appearance(settings).unwrap();
    wait(ide, "pack", |i| !i.appearance().is_loading());
}

fn icon(ide: &Ide, f: &Fixture, path: &str) -> IconRef {
    let path = f.root.join(path);
    let class = ide.classify_path(&path, path.is_dir());
    ide.appearance().resolve(
        &class,
        &Item {
            name: path.file_name().unwrap().to_str().unwrap(),
            parent: path.parent().unwrap().file_name().unwrap().to_str(),
            ..Item::default()
        },
    )
}

fn is_file(icon: &IconRef) -> bool {
    matches!(icon.base, AssetRef::Pack(_))
}

fn glyph(icon: &IconRef) -> Option<(Glyph, Tint)> {
    match icon.base {
        AssetRef::Builtin { glyph, badge: None } => Some((glyph, icon.tint)),
        _ => None,
    }
}

#[test]
fn a_chosen_pack_answers_until_its_extension_goes_and_again_when_it_returns() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let mapping = "[assets]\nzz = { svg = \"icons/zz.svg\" }\ngear = { glyph = \"settings\", tint = \"teal\" }\n[names]\n\"Cargo.toml\" = \"gear\"\n[extensions]\nzz = \"zz\"\n";
    let path = f.package(
        "one",
        &[
            ("extension.toml", &manifest("acme.icons", "1.0.0", "")),
            ("icons/files.toml", mapping),
            ("icons/zz.svg", RED),
        ],
    );
    assert_eq!(install(&mut ide, &path), Vec::<String>::new());
    let offer = &ide.appearance().icon_packs()[0];
    assert_eq!(
        (offer.id.as_str(), offer.label.as_str()),
        ("acme.icons/files", "Test Files")
    );
    // Installing chooses nothing, and an unchosen pack is not read.
    let before = icon(&ide, &f, "a.zz");
    assert!(!is_file(&before));
    assert_eq!(ide.appearance().pack_bytes(), 0);

    choose(&mut ide, "acme.icons/files");
    assert_eq!(ide.appearance().diagnostics(), &[] as &[String]);
    let own = icon(&ide, &f, "a.zz");
    assert!(is_file(&own));
    assert_eq!(own.tint, Tint::Original);
    // The built-in icon stands in until the file is drawn.
    assert_eq!(own.placeholder, Some((before.base, before.tint)));
    // Names compare without case.
    assert_eq!(icon(&ide, &f, "b.ZZ").base, own.base);
    assert_eq!(
        glyph(&icon(&ide, &f, "Cargo.toml")),
        Some((Glyph::Settings, Tint::Tone(IconTone::Teal)))
    );
    // What it does not map is Sorite's.
    assert!(!is_file(&icon(&ide, &f, "src/main.rs")));
    assert!(ide.appearance().pack_bytes() > 0);
    assert_eq!(ide.warnings(), Vec::<String>::new());

    // Off: the built-in icon, said once, and the choice is kept.
    ide.disable_extension("acme.icons", ALL).unwrap();
    wait(&mut ide, "off", |i| i.appearance().icon_packs().is_empty());
    assert_eq!(icon(&ide, &f, "a.zz"), before);
    let told = ide.warnings();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("its extension is off"), "{told:?}");
    assert_eq!(ide.warnings(), Vec::<String>::new());
    assert_eq!(ide.appearance().settings().file_icons, "acme.icons/files");
    assert_eq!(ide.appearance().pack_bytes(), 0);

    ide.set_extension_enabled("acme.icons", true).unwrap();
    wait(&mut ide, "on again", |i| {
        !i.appearance().icon_packs().is_empty() && !i.appearance().is_loading()
    });
    let again = icon(&ide, &f, "a.zz");
    assert!(is_file(&again));
    // Another load: a handle from the first finds nothing.
    assert_ne!(again.base, own.base);

    // A newer package of the same extension is read again.
    let path = f.package(
        "two",
        &[
            ("extension.toml", &manifest("acme.icons", "1.1.0", "")),
            (
                "icons/files.toml",
                "[assets]\nzz = { glyph = \"box\" }\n[extensions]\nzz = \"zz\"\n",
            ),
        ],
    );
    install(&mut ide, &path);
    wait(&mut ide, "new version", |i| !i.appearance().is_loading());
    assert_eq!(
        glyph(&icon(&ide, &f, "a.zz")),
        Some((Glyph::Box, Tint::Text))
    );
}

#[test]
fn every_tier_asks_the_pack_then_the_one_it_extends_before_the_next() {
    let f = Fixture::new();
    f.copied(
        "acme.base",
        &[
            ("extension.toml", &manifest("acme.base", "1.0.0", "")),
            (
                "icons/files.toml",
                "[defaults]\nfile = \"generic\"\n[assets]\ntest = { glyph = \"check\" }\nd = { glyph = \"box\" }\nlang = { glyph = \"terminal\" }\ngeneric = { glyph = \"table\" }\n[extensions]\n\"d.zz\" = \"d\"\n[map]\n\"role.test\" = \"test\"\n\"language.rust\" = \"lang\"\n",
            ),
        ],
    );
    f.copied(
        "acme.top",
        &[
            (
                "extension.toml",
                &manifest("acme.top", "1.0.0", "extends = \"acme.base/files\""),
            ),
            (
                "icons/files.toml",
                "[assets]\next = { glyph = \"database\" }\nmark = { glyph = \"bell\" }\n[extensions]\nrs = \"ext\"\nzz = \"ext\"\n[overlays]\n\"role.generated\" = \"mark\"\n",
            ),
        ],
    );
    let mut ide = f.ide();
    choose(&mut ide, "acme.top/files");
    assert_eq!(ide.appearance().diagnostics(), &[] as &[String]);
    let of = |path: &str| glyph(&icon(&ide, &f, path)).map(|(g, _)| g);
    // A role of the extended pack beats an extension of the chosen one.
    assert_eq!(of("tests/smoke.rs"), Some(Glyph::Check));
    // So does its longer extension.
    assert_eq!(of("c.d.zz"), Some(Glyph::Box));
    // Within a tier the chosen pack is first, and an extension beats a
    // language wherever it is mapped.
    assert_eq!(of("src/main.rs"), Some(Glyph::Database));
    // Its generic icon answers before anything built in.
    assert_eq!(of("Cargo.toml"), Some(Glyph::Table));

    // Without the extended pack the chosen one goes on alone.
    ide.disable_extension("acme.base", ALL).unwrap();
    wait(&mut ide, "off", |i| i.appearance().icon_packs().len() == 1);
    assert!(
        ide.appearance().diagnostics()[0].contains("which `acme.top/files` extends"),
        "{:?}",
        ide.appearance().diagnostics()
    );
    assert_eq!(
        glyph(&icon(&ide, &f, "tests/smoke.rs")).map(|i| i.0),
        Some(Glyph::Database)
    );
    assert_eq!(ide.warnings(), Vec::<String>::new());
}

#[test]
fn high_contrast_takes_only_what_was_made_for_it() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let path = f.package(
        "one",
        &[
            ("extension.toml", &manifest("acme.icons", "1.0.0", "")),
            (
                "icons/files.toml",
                "[assets]\ncolour = { svg = \"i/a.svg\" }\nboth = { svg = \"i/a.svg\", high_contrast = \"i/b.svg\" }\nmask = { svg = \"i/a.svg\", tint = \"orange\" }\n[names]\n\"a.zz\" = \"colour\"\n\"b.zz\" = \"both\"\n\"c.d.zz\" = \"mask\"\n",
            ),
            ("i/a.svg", RED),
            ("i/b.svg", BLUE),
        ],
    );
    install(&mut ide, &path);
    choose(&mut ide, "acme.icons/files");
    assert!(is_file(&icon(&ide, &f, "a.zz")));
    let mut settings = ide.appearance().settings().clone();
    settings.high_contrast = true;
    ide.set_appearance(settings).unwrap();
    // No high-contrast file: Sorite's icon.
    assert!(!is_file(&icon(&ide, &f, "a.zz")));
    assert!(is_file(&icon(&ide, &f, "b.ZZ")));
    // A shape is drawn in the text role.
    let mask = icon(&ide, &f, "c.d.zz");
    assert!(is_file(&mask));
    assert_eq!(mask.tint, Tint::Text);
}

/// Each pack is refused whole, with a reason an author can act on.
#[test]
fn a_pack_with_a_mistake_is_not_used_in_part() {
    let f = Fixture::new();
    let good = "[extensions]\nzz = \"ok\"\n[assets]\nok = { glyph = \"box\" }\n";
    let long = format!("{good}{}", "x".repeat(400));
    let many: String = (0..9000).map(|n| format!("e{n} = \"ok\"\n")).collect();
    let many = format!("[assets]\nok = {{ glyph = \"box\" }}\n[extensions]\n{many}");
    let zero = "0".repeat(64);
    let cases = [
        ("syntax", "[assets", "files.toml: "),
        ("text", long.as_str(), "files.toml: "),
        ("entries", many.as_str(), "more than 8192 entries"),
        (
            "missing",
            "[names]\na = \"nothing\"\n",
            "`nothing` is not an asset",
        ),
        (
            "digest",
            &format!("{good}bad = {{ svg = \"icons/zz.svg\" }}\n"),
            "has no digest",
        ),
        (
            "short digest",
            &format!("{good}bad = {{ svg = \"icons/zz.svg\", sha256 = \"abc\" }}\n"),
            "64 hexadecimal digits",
        ),
        (
            "parent",
            &format!("{good}bad = {{ svg = \"../zz.svg\", sha256 = \"{zero}\" }}\n"),
            "not an `.svg` file in the extension's folder",
        ),
        (
            "absolute",
            &format!("{good}bad = {{ svg = \"/etc/zz.svg\", sha256 = \"{zero}\" }}\n"),
            "not an `.svg` file in the extension's folder",
        ),
        (
            "other file",
            &format!("{good}bad = {{ svg = \"icons/zz.png\", sha256 = \"{zero}\" }}\n"),
            "not an `.svg` file in the extension's folder",
        ),
        (
            "both",
            &format!("{good}bad = {{ svg = \"zz.svg\", glyph = \"box\", sha256 = \"{zero}\" }}\n"),
            "cannot have `glyph`",
        ),
        (
            "safety",
            &format!("{good}[map]\n\"safety.trust\" = \"ok\"\n"),
            "reserved",
        ),
        (
            "warning icon",
            &format!("{good}[map]\n\"workbench.alert\" = \"ok\"\n"),
            "Sorite warns",
        ),
        (
            "case",
            "[assets]\nok = { glyph = \"box\" }\n[names]\nA = \"ok\"\na = \"ok\"\n",
            "mapped twice",
        ),
        (
            "twice",
            "[defaults]\nfile = \"ok\"\n[assets]\nok = { glyph = \"box\" }\n[map]\n\"resource.file\" = \"ok\"\n",
            "also set in `defaults`",
        ),
    ];
    for (n, (_, mapping, _)) in cases.iter().enumerate() {
        let id = format!("acme.p{n}");
        f.copied(
            &id,
            &[
                ("extension.toml", &manifest(&id, "1.0.0", "")),
                ("icons/files.toml", mapping),
                ("icons/zz.svg", RED),
            ],
        );
    }
    let mut ide = f.ide();
    let before = icon(&ide, &f, "a.zz");
    for (n, (name, _, expect)) in cases.iter().enumerate() {
        choose(&mut ide, &format!("acme.p{n}/files"));
        let diagnostics = ide.appearance().diagnostics().join("\n");
        assert!(diagnostics.contains(expect), "{name}: {diagnostics}");
        assert!(diagnostics.len() < 8000, "{name}");
        assert_eq!(icon(&ide, &f, "a.zz"), before, "{name}");
        assert_eq!(ide.warnings().len(), 1, "{name}");
    }
    // A key of a newer registry is not a mistake: it is left out.
    f.copied(
        "acme.new",
        &[
            (
                "extension.toml",
                &manifest("acme.new", "1.0.0", "registry = 9"),
            ),
            (
                "icons/files.toml",
                &format!("{good}[map]\n\"role.hologram\" = \"ok\"\n"),
            ),
        ],
    );
    let mut ide = f.ide();
    choose(&mut ide, "acme.new/files");
    assert!(ide.appearance().diagnostics()[0].contains("written for a newer Sorite"));
    assert_eq!(
        glyph(&icon(&ide, &f, "a.zz")).map(|i| i.0),
        Some(Glyph::Box)
    );
}

#[test]
fn packages_say_what_is_wrong_with_their_icons_before_they_are_installed() {
    let f = Fixture::new();
    let script = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><script/></svg>"#;
    let files = [
        ("extension.toml", &*manifest("acme.icons", "1.0.0", "")),
        (
            "icons/files.toml",
            "[assets]\na = { svg = \"i/a.svg\" }\nb = { svg = \"i/b.svg\" }\n[extensions]\nzz = \"a\"\n",
        ),
        ("i/a.svg", RED),
        ("i/b.svg", script),
    ];
    let source = f.source("bad", &files);
    let (report, passed) = check_report(&source);
    assert!(!passed);
    assert!(report.contains("icon pack `files`: i/b.svg: "), "{report}");
    assert!(report.contains("script"), "{report}");
    // Without the script it passes, and no digest has to be written.
    fs::write(source.join("i/b.svg"), BLUE).unwrap();
    let (report, passed) = check_report(&source);
    assert!(passed, "{report}");
    assert!(report.contains("icon packs: Test Files"), "{report}");
    fs::remove_file(source.join("i/b.svg")).unwrap();
    let (report, passed) = check_report(&source);
    assert!(!passed && report.contains("has no digest"), "{report}");

    // The person sees the same before installing.
    let mut ide = f.ide();
    let notes = install(&mut ide, &f.package("noted", &files));
    assert!(notes.iter().any(|n| n.contains("i/b.svg")), "{notes:?}");
}

/// The example of the authoring guide: every icon draws.
#[test]
fn the_example_pack_is_drawn() {
    let f = Fixture::new();
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/docs-workspaces/icon-pack");
    let (report, passed) = check_report(&example);
    assert!(passed, "{report}");
    let (path, _) = package::build(&example, f.dir.path()).unwrap();
    let mut ide = f.ide();
    assert_eq!(install(&mut ide, &path), Vec::<String>::new());
    choose(&mut ide, "example.paper-icons/files");
    assert_eq!(ide.appearance().diagnostics(), &[] as &[String]);
    let mut seen = std::collections::HashSet::new();
    for path in [
        "src/main.rs",
        "Cargo.toml",
        "tests/smoke.rs",
        "a.zz",
        "src",
        "tests",
    ] {
        let AssetRef::Pack(asset) = icon(&ide, &f, path).base else {
            panic!("{path}");
        };
        assert!(seen.insert(asset), "{path}");
        wait(&mut ide, path, |i| {
            match i.icon_images().get(asset, 32, Variant::Dark) {
                IconImage::Ready(raster) => {
                    assert!(raster.rgba.iter().any(|b| *b > 0), "{path} is empty");
                    true
                }
                IconImage::Pending => false,
                IconImage::Failed => panic!("{:?}", i.icon_images().problems()),
            }
        });
    }
}

#[cfg(unix)]
#[test]
fn links_out_of_the_extension_are_not_followed() {
    let f = Fixture::new();
    let outside = f.dir.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("files.toml"), "").unwrap();
    for (id, link_file) in [("acme.dir", false), ("acme.file", true)] {
        let folder = f.copied(id, &[("extension.toml", &manifest(id, "1.0.0", ""))]);
        if link_file {
            fs::create_dir_all(folder.join("icons")).unwrap();
            std::os::unix::fs::symlink(outside.join("files.toml"), folder.join("icons/files.toml"))
                .unwrap();
        } else {
            std::os::unix::fs::symlink(&outside, folder.join("icons")).unwrap();
        }
    }
    let mut ide = f.ide();
    for id in ["acme.dir/files", "acme.file/files"] {
        choose(&mut ide, id);
        assert_eq!(ide.warnings().len(), 1, "{id}");
    }
}

fn pss_kib() -> usize {
    fs::read_to_string("/proc/self/smaps_rollup")
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("Pss:"))
                .and_then(|v| v.trim().trim_end_matches(" kB").trim().parse().ok())
        })
        .unwrap_or(0)
}

/// Figures for section 12 of the specification; they are printed and
/// never judged. Run it alone, in a release build, with `--nocapture`.
#[test]
#[ignore = "a measurement: cargo test --release -p ide-core --test icon_packs measure -- --ignored --nocapture"]
fn measure_a_pack_at_its_limits() {
    let f = Fixture::new();
    let mut mapping = String::from("[defaults]\nfile = \"i0\"\nfolder = \"i0\"\n[assets]\n");
    let mut files = vec![(
        "extension.toml".to_owned(),
        manifest("acme.icons", "1.0.0", ""),
    )];
    for i in 0..1000 {
        mapping.push_str(&format!("i{i} = {{ svg = \"icons/{i}.svg\" }}\n"));
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><path fill=\"#{i:06x}\" d=\"M3 1h7l3 3v11H3z\"/><path fill=\"none\" stroke=\"#ffffff\" d=\"M10 1v3h3M5 7c2-2 4 2 6 0M5 10h6M5 12.5h4\"/><circle cx=\"8\" cy=\"8\" r=\"2.5\" fill=\"#cf8e6d\"/></svg>"
        );
        files.push((format!("icons/{i}.svg"), svg));
    }
    mapping.push_str("[extensions]\n");
    for i in 0..8190 {
        mapping.push_str(&format!("e{i} = \"i{}\"\n", i % 1000));
    }
    files.push(("icons/files.toml".to_owned(), mapping));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let package = f.package("big", &files);
    let mut ide = f.ide();
    install(&mut ide, &package);
    for _ in 0..200 {
        ide.turn();
        std::thread::sleep(Duration::from_millis(2));
    }
    let names: Vec<String> = (0..1000).map(|i| format!("a.e{i}")).collect();
    let resolve = |ide: &Ide| {
        let classes: Vec<_> = names
            .iter()
            .map(|n| ide.classify_path(&f.root.join(n), false))
            .collect();
        let started = Instant::now();
        let mut icons = Vec::with_capacity(names.len());
        for _ in 0..100 {
            icons.clear();
            for (name, class) in names.iter().zip(&classes) {
                let item = Item {
                    name,
                    ..Item::default()
                };
                icons.push(ide.appearance().resolve(class, &item));
            }
        }
        (icons, started.elapsed() / 100_000)
    };
    let (_, builtin) = resolve(&ide);
    let before = pss_kib();
    let started = Instant::now();
    choose(&mut ide, "acme.icons/files");
    let ready = started.elapsed();
    let (icons, own) = resolve(&ide);
    let tables = pss_kib();
    let images = ide.icon_images().clone();
    let started = Instant::now();
    let mut left: Vec<_> = icons
        .iter()
        .filter_map(|i| match i.base {
            AssetRef::Pack(asset) => Some(asset),
            _ => None,
        })
        .collect();
    assert_eq!(left.len(), 1000);
    while !left.is_empty() {
        images.begin_frame();
        left.retain(|a| matches!(images.get(*a, 32, Variant::Dark), IconImage::Pending));
        assert!(started.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(1));
    }
    let drawn = started.elapsed();
    println!("resolution, one item: built-in {builtin:?}, pack {own:?}");
    println!("8,192 entries and 1,000 files chosen to ready: {ready:?}");
    println!("1,000 icons read, checked and drawn at 32 px: {drawn:?}");
    println!(
        "tables {} KiB; {:?}",
        ide.appearance().pack_bytes() / 1024,
        images.stats()
    );
    println!(
        "process: {before} KiB before, +{} with tables, +{} with images",
        tables.saturating_sub(before),
        pss_kib().saturating_sub(before)
    );
}
