//! Manifest format 5 (EM-002, ADR 0070): discovery metadata, its format
//! gate and bounds, hostile values, platform compatibility, and trust that
//! only the host derives.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use ide_extensions::metadata::{AuthorKind, Platform};
use ide_extensions::{
    ExtensionRegistry, ExtensionSource, ExtensionState, Installations, Manifest, ManifestError,
    Trust, check,
};

const HEAD5: &str = "manifest_version = 5\nid = \"acme.go\"\nname = \"Go\"\nversion = \"1.0.0\"\n";
const HOST: &str = "\n[host]\napi = \"^0.1\"\n";

/// A format 5 manifest; `top` goes before the first table, `tables` after
/// `[host]`.
fn v5(top: &str, tables: &str) -> String {
    format!("{HEAD5}{top}\n{HOST}{tables}")
}

fn errors(text: &str) -> Vec<ManifestError> {
    check(text)
        .1
        .into_iter()
        .filter(|p| !p.warning)
        .map(|p| p.error)
        .collect()
}

fn none() -> BTreeSet<String> {
    BTreeSet::new()
}

const FIELDS: &[(&str, &str, &str)] = &[
    ("authors", "", "[[authors]]\nname = \"Ada\"\n"),
    ("categories", "categories = [\"languages\"]", ""),
    ("tags", "tags = [\"go\"]", ""),
    ("license", "license = \"MIT\"", ""),
    ("repository", "repository = \"https://example.org/go\"", ""),
    ("homepage", "homepage = \"https://example.org\"", ""),
    (
        "compatibility",
        "",
        "[compatibility]\nplatforms = [\"linux\"]\n",
    ),
];

#[test]
fn every_format_5_field_needs_format_5() {
    for (field, top, table) in FIELDS {
        for format in 1..=5u32 {
            // Formats 1 to 3 name the API with top-level `engine`; 4 and 5
            // with `[host]`, after the top-level keys.
            let head = format!(
                "manifest_version = {format}\nid = \"acme.go\"\nname = \"Go\"\nversion = \"1.0.0\"\n"
            );
            let text = if format >= 4 {
                format!("{head}{top}\n{HOST}{table}")
            } else {
                format!("{head}engine = \"^0.1\"\n{top}\n{table}")
            };
            let errors = errors(&text);
            if format == 5 {
                assert_eq!(errors, [], "{field} in format 5");
            } else {
                assert!(
                    errors.contains(&ManifestError::NeedsFormat5(field)),
                    "{field} in format {format}: {errors:?}"
                );
            }
        }
    }
}

#[test]
fn format_5_reads_every_field() {
    let text = v5(
        "categories = [\"languages\", \"debuggers\", \"languages\"]\ntags = [\"go\", \"gopls\", \"go\"]\nlicense = \"MIT OR Apache-2.0\"\nrepository = \"https://example.org/go\"\nhomepage = \"https://example.org\"",
        "[[authors]]\nname = \"Ada\"\n\n[[authors]]\nname = \"Acme Ltd\"\nkind = \"organisation\"\nurl = \"https://acme.example\"\n\n[compatibility]\nplatforms = [\"linux\", \"windows\", \"linux\"]\n",
    );
    let manifest = Manifest::parse(&text).unwrap();
    let m = &manifest.metadata;
    assert_eq!(manifest.manifest_version, 5);
    assert_eq!(m.categories, ["languages", "debuggers"]);
    assert_eq!(m.tags, ["go", "gopls"]);
    assert_eq!(m.license.as_deref(), Some("MIT OR Apache-2.0"));
    assert_eq!(m.repository.as_deref(), Some("https://example.org/go"));
    assert_eq!(m.homepage.as_deref(), Some("https://example.org"));
    assert_eq!(m.authors.len(), 2);
    assert_eq!(m.authors[0].kind, AuthorKind::Person);
    assert_eq!(m.authors[1].kind, AuthorKind::Organisation);
    assert_eq!(m.authors[1].url.as_deref(), Some("https://acme.example"));
    assert_eq!(
        m.platforms,
        Some(BTreeSet::from([Platform::Linux, Platform::Windows]))
    );
    // Existing fields keep their meaning.
    assert_eq!(manifest.publisher, "");
    assert_eq!(manifest.version, "1.0.0");
}

#[test]
fn format_5_still_needs_host_and_refuses_engine() {
    let text = format!("{HEAD5}engine = \"^0.1\"\n");
    assert!(!errors(&text).is_empty());
    assert!(!errors(HEAD5).is_empty());
}

#[test]
fn hostile_and_malformed_metadata_is_refused() {
    let cases: &[(&str, &str, &str)] = &[
        ("javascript url", "homepage = \"javascript:alert(1)\"", ""),
        ("http url", "repository = \"http://example.org\"", ""),
        (
            "user info",
            "homepage = \"https://user:pw@example.org\"",
            "",
        ),
        ("no host", "homepage = \"https:///path\"", ""),
        ("space in url", "homepage = \"https://example.org/a b\"", ""),
        ("long url", "", ""),
        ("bad spdx", "license = \"MIT AND\"", ""),
        ("unknown spdx", "license = \"Not-A-Licence\"", ""),
        ("long license", "", ""),
        ("upper-case tag", "tags = [\"Go\"]", ""),
        ("tag with space", "tags = [\"go lang\"]", ""),
        ("empty tag", "tags = [\"\"]", ""),
        (
            "too many categories",
            "categories = [\"languages\", \"debuggers\", \"testing\", \"themes\", \"ai\"]",
            "",
        ),
        ("empty platforms", "", "[compatibility]\nplatforms = []\n"),
        (
            "unknown platform",
            "",
            "[compatibility]\nplatforms = [\"beos\"]\n",
        ),
        (
            "email author",
            "",
            "[[authors]]\nname = \"ada@example.org\"\n",
        ),
        ("empty author", "", "[[authors]]\nname = \"  \"\n"),
        (
            "control in author",
            "",
            "[[authors]]\nname = \"a\\u0007b\"\n",
        ),
        (
            "author url",
            "",
            "[[authors]]\nname = \"Ada\"\nurl = \"ftp://x\"\n",
        ),
        (
            "unknown author key",
            "",
            "[[authors]]\nname = \"Ada\"\nemail = \"a@b\"\n",
        ),
        ("self-declared trust", "trust = \"bundled\"", ""),
        ("self-declared verified", "verified = true", ""),
    ];
    for (name, top, table) in cases {
        let top = match *name {
            "long url" => format!("homepage = \"https://example.org/{}\"", "a".repeat(600)),
            "long license" => format!("license = \"{}\"", "MIT AND ".repeat(30) + "MIT"),
            _ => (*top).to_owned(),
        };
        let text = v5(&top, table);
        let (manifest, problems) = check(&text);
        assert!(
            manifest.is_none() && problems.iter().any(|p| !p.warning),
            "{name} was accepted: {problems:?}"
        );
    }
    // Lists beyond their bound.
    let tags: Vec<String> = (0..40).map(|i| format!("\"t{i}\"")).collect();
    assert!(!errors(&v5(&format!("tags = [{}]", tags.join(", ")), "")).is_empty());
    let authors = "[[authors]]\nname = \"A\"\n".repeat(20);
    assert!(!errors(&v5("", &authors)).is_empty());
}

#[test]
fn spdx_special_values_are_accepted() {
    for license in [
        "NOASSERTION",
        "LicenseRef-Acme-Proprietary",
        "AGPL-3.0-or-later",
        "Apache-2.0 WITH LLVM-exception",
        "(MIT OR Apache-2.0) AND BSD-3-Clause",
    ] {
        let text = v5(&format!("license = \"{license}\""), "");
        assert_eq!(errors(&text), [], "{license}");
    }
}

#[test]
fn unknown_categories_warn_and_are_ignored() {
    let text = v5("categories = [\"languages\", \"games\"]", "");
    let (manifest, problems) = check(&text);
    let manifest = manifest.expect("a warning only");
    assert_eq!(manifest.metadata.categories, ["languages"]);
    assert!(
        problems
            .iter()
            .any(|p| p.warning && p.path == "categories.1"),
        "{problems:?}"
    );
}

#[test]
fn a_platform_mismatch_is_incompatible_with_the_reason() {
    let current = Platform::current().expect("tests run on linux, macos or windows");
    let others: Vec<&str> = [Platform::Linux, Platform::Macos, Platform::Windows]
        .into_iter()
        .filter(|p| *p != current)
        .map(Platform::name)
        .collect();
    let elsewhere = v5(
        "",
        &format!(
            "[compatibility]\nplatforms = [\"{}\"]\n",
            others.join("\", \"")
        ),
    );
    let here = v5(
        "",
        &format!("[compatibility]\nplatforms = [\"{}\"]\n", current.name()),
    );
    let mut registry = ExtensionRegistry::new();
    let state = registry
        .add(
            ExtensionSource::Bundled,
            &elsewhere.replace("acme.go", "sorite.go"),
            &none(),
        )
        .state
        .clone();
    match state {
        ExtensionState::Incompatible(reason) => {
            assert!(reason.contains(current.name()), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    let mut registry = ExtensionRegistry::new();
    let state = registry
        .add(
            ExtensionSource::Bundled,
            &here.replace("acme.go", "sorite.go"),
            &none(),
        )
        .state
        .clone();
    assert_eq!(state, ExtensionState::Enabled);
}

#[test]
fn trust_comes_from_provenance_never_the_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let mut registry = ExtensionRegistry::new();
    let bundled = v5("", "").replace("acme.go", "sorite.go");
    assert_eq!(
        registry
            .add(ExtensionSource::Bundled, &bundled, &none())
            .trust(),
        Trust::Bundled
    );
    // Claiming to be Sorite in a user folder: refused, and third party.
    let folder = dir.path().join("fake");
    fs::create_dir_all(&folder).unwrap();
    let record = registry.add(
        ExtensionSource::User(folder),
        &v5(
            "publisher = \"sorite\"\nlicense = \"AGPL-3.0-or-later\"",
            "[[authors]]\nname = \"Sorite\"\nkind = \"organisation\"\n",
        )
        .replace("acme.go", "sorite.fake"),
        &none(),
    );
    assert!(
        matches!(record.state, ExtensionState::Invalid(_)),
        "{:?}",
        record.state
    );
    assert_eq!(record.trust(), Trust::ThirdParty);
    assert!(!record.trust().is_official());
    // An ordinary user extension, even one naming Sorite as its author.
    let folder = dir.path().join("go");
    fs::create_dir_all(&folder).unwrap();
    let record = registry.add(
        ExtensionSource::User(folder),
        &v5(
            "",
            "[[authors]]\nname = \"Sorite\"\nkind = \"organisation\"\n",
        ),
        &none(),
    );
    assert_eq!(record.trust(), Trust::ThirdParty);
    // A manifest that cannot be read is classified by where it was found.
    let folder = dir.path().join("broken");
    fs::create_dir_all(&folder).unwrap();
    let record = registry.add(ExtensionSource::User(folder), "not = [toml", &none());
    assert_eq!(record.trust(), Trust::ThirdParty);
    assert!(!Trust::Bundled.is_verified());
    assert!(Trust::Bundled.is_official());
}

#[test]
fn installations_record_when_they_were_seen_and_changed() {
    let mut installs = Installations::default();
    let location = Path::new("/ext/go");
    let first = installs.identify(location, "acme.go", "sha256:1", &none());
    let record = installs.get(&first.key).unwrap().clone();
    assert!(record.first_seen.is_some());
    assert_eq!(record.first_seen, record.last_changed);
    // Unchanged content changes nothing.
    installs.identify(location, "acme.go", "sha256:1", &none());
    assert_eq!(installs.get(&first.key).unwrap(), &record);
    // Records written before EM-002 load without the times.
    let old: Installations =
        toml::from_str("next = 1\n[[install]]\nkey = \"local-1\"\nextension = \"acme.go\"\nlocation = \"/ext/go\"\ndigest = \"sha256:1\"\n").unwrap();
    let old_record = old.get("local-1").unwrap();
    assert_eq!(old_record.first_seen, None);
    assert_eq!(old_record.last_changed, None);
}

/// The format 4 copies of the bundled manifests (as they were before
/// EM-002) load with the same ids, settings and contributions as the
/// format 5 manifests now bundled (apart from the nesting roles that
/// EM-005A added to the themes).
#[test]
fn format_4_bundled_manifests_load_like_their_format_5_successors() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut seen = 0;
    for entry in fs::read_dir(crate_dir.join("tests/corpus4")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let old = Manifest::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        let new = Manifest::parse(
            &fs::read_to_string(common::bundled_manifest_with_id(&old.id)).unwrap(),
        )
        .unwrap();
        assert_eq!(old.manifest_version, 4);
        // TODO Highlights became the TODO Explorer (P4E-035): a provider
        // and settings in place of its pattern, and another insert action.
        let todo = old.id == "sorite.todo-highlights";
        assert_eq!(new.manifest_version, if todo { 7 } else { 5 });
        assert_eq!(old.id, new.id, "{name}");
        assert_eq!(old.version, new.version, "{name}");
        assert_eq!(old.publisher, new.publisher, "{name}");
        assert_eq!(old.permissions, new.permissions, "{name}");
        // EM-007 made the bundled languages lazy: the format 4 copies
        // started at start-up.
        if new.contributes.languages.is_empty() {
            assert_eq!(old.activation, new.activation, "{name}");
        } else {
            assert!(old.activates_at_startup(), "{name}");
            assert!(!new.activates_at_startup(), "{name}");
        }
        // EM-005A added the nesting colour roles to the bundled themes
        // after the format 4 copies were taken; everything else matches.
        if todo {
            let of = |m: &Manifest| m.contributes.commands[0].id.clone();
            assert_eq!(of(&old), of(&new), "the command keeps its id");
            seen += 1;
            continue;
        }
        let mut contributes = new.contributes.clone();
        for theme in &mut contributes.themes {
            theme.editor.retain(|key, _| {
                !key.starts_with("bracketNesting.") && !key.starts_with("indentNesting.")
            });
        }
        // Phase 3 026 added the tests role to the bundled languages, 028
        // the dependencies role, 031 the profiling role, ADR 0096 the
        // literals role, and P4-023 the comment tokens.
        for language in &mut contributes.languages {
            language.comments = None;
            language.providers.tests = None;
            language.providers.dependencies = None;
            language.providers.profiling = None;
            language.providers.literals = None;
        }
        assert_eq!(old.contributes, contributes, "{name}");
        assert_eq!(old.metadata, Default::default());
        assert!(!new.metadata.categories.is_empty(), "{name}");
        seen += 1;
    }
    assert!(seen >= 9);
}

#[test]
fn a_language_without_files_needs_an_analyser_for_embedded_use() {
    let bare = v5(
        "",
        "[[contributes.languages]]\nid = \"re\"\nname = \"Re\"\n",
    );
    assert!(
        errors(&bare)
            .iter()
            .any(|e| e.to_string().contains("analysis provider for embedded use")),
        "{:?}",
        errors(&bare)
    );
    let embedded = v5(
        "",
        "[[contributes.languages]]\nid = \"re\"\nname = \"Re\"\n\
         [contributes.languages.providers]\nanalysis = \"acme.go/analysis\"\n",
    );
    assert!(errors(&embedded).is_empty(), "{:?}", errors(&embedded));
}

#[test]
fn icon_packs_need_format_6_and_are_checked_before_their_mapping_is_read() {
    let pack = |change: &dyn Fn(String) -> String| {
        change(
            "[[contributes.icon_packs]]\nid = \"files\"\nlabel = \"Files\"\nslots = [\"file-icons\"]\nmapping = \"icons/files.toml\"\nlicense = \"MIT\"\n"
                .into(),
        )
    };
    let v6 = |tables: &str| v5("", tables).replace("manifest_version = 5", "manifest_version = 6");
    let good = pack(&|p| p);
    assert_eq!(errors(&v6(&good)), []);
    assert!(
        errors(&v5("", &good)).contains(&ManifestError::NeedsFormat6("contributes.icon_packs"))
    );
    for (from, to) in [
        ("[\"file-icons\"]", "[]"),
        ("[\"file-icons\"]", "[\"file-icons\", \"file-icons\"]"),
        ("[\"file-icons\"]", "[\"safety-icons\"]"),
        ("icons/files.toml", "../files.toml"),
        ("icons/files.toml", "/etc/files.toml"),
        ("icons/files.toml", "icons/files.svg"),
        ("\"MIT\"", "\"free for all\""),
        ("\"MIT\"", "\"MIT\"\nregistry = 0"),
        ("\"MIT\"", "\"MIT\"\nextends = \"files\""),
        ("\"Files\"", "\"two\\nlines\""),
    ] {
        let bad = pack(&|p| p.replace(from, to));
        assert!(!errors(&v6(&bad)).is_empty(), "{to}");
    }
    let twice = format!("{good}{good}");
    assert!(!errors(&v6(&twice)).is_empty(), "an id names one pack");
}

#[test]
fn colour_themes_need_format_6_and_name_colours() {
    let v6 = |tables: &str| v5("", tables).replace("manifest_version = 5", "manifest_version = 6");
    let good = "[[contributes.color_themes]]\nid = \"night\"\nlabel = \"Night\"\nkind = \"high-contrast-dark\"\neditor = { background = \"#000000\" }\nworkbench = { panel = \"#101010\", hover = \"#ffffff20\" }\n";
    assert_eq!(errors(&v6(good)), []);
    assert!(
        errors(&v5("", good)).contains(&ManifestError::NeedsFormat6("contributes.color_themes"))
    );
    for (from, to) in [
        ("\"#101010\"", "\"black\""),
        ("\"#101010\"", "\"#fff\""),
        ("high-contrast-dark", "sepia"),
        ("\"Night\"", "\"\""),
        ("\"Night\"", "\"a\\u202Eb\""),
        ("\"night\"", "\"Night!\""),
    ] {
        assert!(!errors(&v6(&good.replace(from, to))).is_empty(), "{to}");
    }
    // One setting chooses both kinds of theme.
    let editor_only =
        "[[contributes.themes]]\nid = \"night\"\nlabel = \"Night\"\nkind = \"dark\"\n";
    assert!(!errors(&v6(&format!("{good}{editor_only}"))).is_empty());
}

#[test]
fn font_profiles_and_bundles_need_format_6_and_stay_in_range() {
    let v6 = |tables: &str| v5("", tables).replace("manifest_version = 5", "manifest_version = 6");
    let font = "[[contributes.typography]]\nid = \"deck\"\nlabel = \"Deck\"\ninterface = { family = \"Inter\", size = 12 }\neditor = { family = \"JetBrains Mono\", size = 13, line_height = 1.4, ligatures = true }\n";
    let bundle = "[[contributes.appearance_bundles]]\nid = \"all\"\nlabel = \"All\"\ncolor-theme = \"acme.other/night\"\ntypography = \"deck\"\n";
    assert_eq!(errors(&v6(&format!("{font}{bundle}"))), []);
    assert!(errors(&v5("", font)).contains(&ManifestError::NeedsFormat6("contributes.typography")));
    assert!(
        errors(&v5("", bundle)).contains(&ManifestError::NeedsFormat6(
            "contributes.appearance_bundles"
        ))
    );
    for (from, to) in [
        // A list would bring in fonts the person did not choose.
        ("\"Inter\"", "\"Inter, Arial\""),
        ("\"Inter\"", "\"\""),
        ("\"Inter\"", "\"fonts/inter.ttf\""),
        ("size = 12", "size = 40"),
        ("size = 12", "size = nan"),
        ("size = 13", "size = 1"),
        ("line_height = 1.4", "line_height = 0.2"),
        ("ligatures = true", "ligatures = 1"),
        ("\"Deck\"", "\"a\\u202Eb\""),
    ] {
        assert!(!errors(&v6(&font.replace(from, to))).is_empty(), "{to}");
    }
    for (from, to) in [
        ("color-theme", "colour-theme"),
        ("acme.other/night", "../night me"),
        (
            "color-theme = \"acme.other/night\"\ntypography = \"deck\"\n",
            "",
        ),
    ] {
        assert!(!errors(&v6(&bundle.replace(from, to))).is_empty(), "{to}");
    }
}

/// Views, tabs and status items (P4-035): the surface tables are checked
/// before anything is shown.
#[test]
fn surfaces_need_format_6_and_are_checked() {
    let v6 = |tables: &str| v5("", tables).replace("manifest_version = 5", "manifest_version = 6");
    let command = "[[contributes.commands]]\nid = \"open-steps\"\ntitle = \"Steps\"\naction = { open_view = \"steps\" }\nmenu_group = \"Desk\"\n";
    let view = "[[contributes.views]]\nid = \"steps\"\ntitle = \"Steps\"\nicon = \"list\"\ndock = \"bottom\"\nbadge = \"sorite.problem_counts\"\nrefresh_on = [\"diagnostics\"]\n[contributes.views.content]\ntree = [{ id = \"a\", label = \"A\" }, { id = \"b\", label = \"B\", parent = \"a\", cells = [\"x\"], commands = [\"open-steps\", \"file.saveAll\"] }]\n";
    let tab = "[[contributes.tabs]]\nid = \"owners\"\ntitle = \"Owners\"\n[contributes.tabs.content.table]\ncolumns = [\"Area\", \"Owner\"]\nrows = [{ id = \"ui\", label = \"UI\", cells = [\"Kim\"] }]\n";
    let status = "[[contributes.status_items]]\nid = \"count\"\ntext = \"Problems\"\nquery = \"sorite.problem_counts\"\ncommand = \"open-steps\"\n";
    let all = format!("{command}{view}{tab}{status}");
    assert_eq!(errors(&v6(&all)), []);
    for field in [
        "contributes.views",
        "contributes.tabs",
        "contributes.status_items",
        "menu_group, open_view and open_tab",
    ] {
        assert!(errors(&v5("", &all)).contains(&ManifestError::NeedsFormat6(field)));
    }
    for (from, to) in [
        // Rows: order, depth of trust in names, and what they may run.
        ("parent = \"a\"", "parent = \"b\""),
        ("parent = \"a\"", "parent = \"later\""),
        ("id = \"b\"", "id = \"a\""),
        ("commands = [\"open-steps\"", "commands = [\"gone\""),
        ("label = \"A\"", "label = \"a\\u202Eb\""),
        ("cells = [\"Kim\"]", "cells = [\"Kim\", \"Lee\"]"),
        ("cells = [\"Kim\"]", "parent = \"ui\""),
        // Surfaces.
        ("open_view = \"steps\"", "open_view = \"owners\""),
        ("icon = \"list\"", "icon = \"../x.svg\""),
        ("tree = [", "html = ["),
        ("sorite.problem_counts", "acme.other/run"),
        ("[\"diagnostics\"]", "[\"everySecond\"]"),
        ("id = \"owners\"", "id = \"steps\""),
        ("command = \"open-steps\"\n", "command = \"gone\"\n"),
        (
            "text = \"Problems\"\nquery = \"sorite.problem_counts\"\n",
            "",
        ),
        ("text = \"Problems\"", "text = \"two\\nlines\""),
    ] {
        assert!(all.contains(from), "{from}");
        assert!(!errors(&v6(&all.replacen(from, to, 1))).is_empty(), "{to}");
    }
    // A subject menu needs an action that can take its subject.
    let subject = all.replace("menu_group = \"Desk\"\n", "menus = [\"symbolContext\"]\n");
    assert!(!errors(&v6(&subject)).is_empty());
    // Depth is bounded.
    let deep: String = (0..9)
        .map(|i| {
            if i == 0 {
                "{ id = \"r0\", label = \"r\" }".to_owned()
            } else {
                format!(
                    ", {{ id = \"r{i}\", label = \"r\", parent = \"r{}\" }}",
                    i - 1
                )
            }
        })
        .collect();
    let deep = format!(
        "[[contributes.views]]\nid = \"d\"\ntitle = \"D\"\ncontent = {{ tree = [{deep}] }}\n"
    );
    assert_eq!(errors(&v6(&deep)).len(), 1);
}

/// Schemas and run templates (P4-035): what an extension may claim about
/// a project's files, and what it may offer to run.
#[test]
fn schemas_and_run_templates_need_format_6_and_are_checked() {
    let v6 = |tables: &str| v5("", tables).replace("manifest_version = 5", "manifest_version = 6");
    let schema = "[[contributes.schemas]]\nid = \"release\"\nlabel = \"Release\"\nfiles = [\"release.yaml\", \"**/desk/*.json\", \"*.desk.json\"]\nschema = { file = \"schemas/release.json\" }\n";
    let run = "[[contributes.run_templates]]\nid = \"serve\"\ntitle = \"Serve\"\ntype = \"custom\"\nprogram = \"npm\"\nargs = [\"start\"]\nenv = [{ name = \"KEY\", secret = \"desk-key\" }]\n";
    let all = format!("{schema}{run}");
    assert_eq!(errors(&v6(&all)), []);
    for field in ["contributes.schemas", "contributes.run_templates"] {
        assert!(errors(&v5("", &all)).contains(&ManifestError::NeedsFormat6(field)));
    }
    for (from, to) in [
        // A pattern names something of the extension's own.
        ("release.yaml", "*.yaml"),
        ("release.yaml", "**/*"),
        ("release.yaml", "**/*.json"),
        ("release.yaml", "../release.yaml"),
        ("release.yaml", "/etc/release.yaml"),
        ("release.yaml", "desk\\\\release.yaml"),
        // A schema is a file of the package, never an address.
        ("schemas/release.json", "https://acme.test/release.json"),
        ("schemas/release.json", "../release.json"),
        ("schemas/release.json", "schemas/release.toml"),
        ("{ file =", "{ url ="),
        (
            "{ file = \"schemas/release.json\" }",
            "{ bundled = \"https://acme.test/x\" }",
        ),
        // What a template shows is what it would run.
        ("\"npm\"", "\"np\\u202Em\""),
        ("[\"start\"]", "[\"a\\nb\"]"),
        ("type = \"custom\"", "type = \"compound\""),
        (
            "secret = \"desk-key\"",
            "secret = \"desk-key\", value = \"x\"",
        ),
        (", secret = \"desk-key\"", ""),
        ("title = \"Serve\"", "title = \"Serve\"\nrun = true"),
    ] {
        assert!(all.contains(from), "{from}");
        assert!(!errors(&v6(&all.replacen(from, to, 1))).is_empty(), "{to}");
    }
}
