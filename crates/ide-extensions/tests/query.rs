//! The extension query (EM-003): golden queries over the bundled
//! extensions and a set of user ones, derived categories and statuses,
//! bounds, and a no-panic property check.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::Instant;

use ide_extensions::query::{MAX_QUERY_TERMS, SortKey, StatusFilter, TrustFilter};
use ide_extensions::{ExtensionQuery, ExtensionRegistry, ExtensionSource, Status, categories};

fn user(id: &str, top: &str, tables: &str) -> String {
    format!(
        "manifest_version = 5\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n{top}\n\n[host]\napi = \"^0.1\"\n{tables}"
    )
}

/// The bundled extensions plus user ones covering every status.
fn registry(dir: &Path) -> ExtensionRegistry {
    let mut registry = ExtensionRegistry::new();
    let disabled = BTreeSet::from(["acme.off".to_owned()]);
    for path in common::bundled_manifests() {
        let text = fs::read_to_string(path).unwrap();
        registry.add(ExtensionSource::Bundled, &text, &disabled);
    }
    let users = [
        (
            "acme.midnight",
            "publisher = \"acme\"\ndescription = \"A dark theme.\"\ncategories = [\"themes\"]\ntags = [\"dark\"]\nversion_note = 0",
            "\n[[authors]]\nname = \"Acme Ltd\"\nkind = \"organisation\"\n\n[[contributes.themes]]\nid = \"midnight\"\nlabel = \"Midnight\"\nkind = \"dark\"\n",
        ),
        (
            "acme.off",
            "publisher = \"acme\"\ntags = [\"markers\"]",
            "\n[[contributes.decorations]]\nid = \"m\"\npattern = \"XX\"\nstyle = \"info\"\n",
        ),
        (
            "acme.elsewhere",
            "publisher = \"acme\"",
            "\n[compatibility]\nplatforms = [\"PLATFORM\"]\n",
        ),
        (
            "acme.asks",
            "publisher = \"acme\"\npermissions = [{ name = \"vcs.read\", reason = \"blame\" }]",
            "",
        ),
        ("acme.broken", "", ""),
    ];
    let current = ide_extensions::metadata::Platform::current().unwrap();
    let other = [
        ide_extensions::metadata::Platform::Linux,
        ide_extensions::metadata::Platform::Windows,
    ]
    .into_iter()
    .find(|p| *p != current)
    .unwrap();
    for (id, top, tables) in users {
        let folder = dir.join(id);
        fs::create_dir_all(&folder).unwrap();
        let mut text = user(id, &top.replace("version_note = 0", ""), tables)
            .replace("PLATFORM", other.name());
        if id == "acme.broken" {
            text = "manifest_version = 5\nid = \"acme.broken\"".into();
        }
        registry.add(ExtensionSource::User(folder), &text, &disabled);
    }
    // An older format with no metadata: categories are derived.
    let folder = dir.join("old");
    fs::create_dir_all(&folder).unwrap();
    let old = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus/format3-tools.toml"),
    )
    .unwrap();
    registry.add(ExtensionSource::User(folder), &old, &disabled);
    registry
}

fn ids(registry: &ExtensionRegistry, text: &str) -> Vec<String> {
    let query = ExtensionQuery::parse(text);
    query
        .run(registry.records())
        .into_iter()
        .map(|i| registry.records()[i].id.clone())
        .collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

const LANGUAGES: &[&str] = &[
    "sorite.container-files",
    "sorite.cpp",
    "sorite.csharp",
    "sorite.java",
    "sorite.javascript",
    "sorite.json-schema",
    "sorite.python",
    "sorite.regex",
    "sorite.rust",
    "sorite.sql",
    "sorite.web-files",
];

#[test]
fn statuses_cover_every_state() {
    let dir = tempfile::tempdir().unwrap();
    let registry = registry(dir.path());
    let status = |id: &str| registry.get(id).unwrap().status();
    assert_eq!(status("sorite.rust").status, Status::Active);
    // No activation event has fired for a theme-only extension.
    assert_eq!(status("acme.midnight").status, Status::Inactive);
    assert_eq!(status("acme.off").status, Status::Disabled);
    let incompatible = status("acme.elsewhere");
    assert_eq!(incompatible.status, Status::Incompatible);
    assert!(incompatible.reason.unwrap().contains("supports"));
    let asks = status("acme.asks");
    assert_eq!(asks.status, Status::AwaitingPermissions);
    assert!(asks.reason.unwrap().contains("vcs.read"));
    assert_eq!(status("acme.broken").status, Status::Failed);
}

#[test]
fn golden_queries() {
    let dir = tempfile::tempdir().unwrap();
    let r = registry(dir.path());
    assert_eq!(sorted(ids(&r, "@bundled @tag:languages")), LANGUAGES);
    assert_eq!(sorted(ids(&r, "@bundled @category:languages")), LANGUAGES);
    let sorite = ids(&r, "@author:Sorite");
    assert_eq!(sorite.len(), 56, "{sorite:?}");
    assert!(sorite.iter().all(|id| id.starts_with("sorite.")));
    assert_eq!(ids(&r, "@author:\"acme ltd\""), ["acme.midnight"]);
    let themes = ids(&r, "@category:languages @category:themes");
    // The ten languages, JSON Schema Studio, two themes, and the format 3
    // language extension.
    assert_eq!(themes.len(), 14, "{themes:?}");
    assert!(themes.contains(&"example.tools".to_owned()));
    assert!(themes.contains(&"sorite.solarized".to_owned()));
    assert!(themes.contains(&"acme.midnight".to_owned()));
    assert_eq!(
        sorted(ids(&r, "@thirdparty")),
        [
            "acme.asks",
            "acme.broken",
            "acme.elsewhere",
            "acme.midnight",
            "acme.off",
            "example.tools"
        ]
    );
    assert_eq!(ids(&r, "@official").len(), 56);
    // Sorite AI and the four model provider kinds (EM-011).
    assert_eq!(
        sorted(ids(&r, "@category:ai")),
        [
            "sorite.ai",
            "sorite.anthropic",
            "sorite.local-models",
            "sorite.openai",
            "sorite.openai-compatible"
        ]
    );
    assert_eq!(ids(&r, "@verified"), Vec::<String>::new());
    assert_eq!(ids(&r, "@disabled"), ["acme.off"]);
    assert_eq!(ids(&r, "@incompatible"), ["acme.elsewhere"]);
    assert_eq!(ids(&r, "@permissions"), ["acme.asks"]);
    assert_eq!(ids(&r, "@failed"), ["acme.broken"]);
    assert_eq!(ids(&r, "@installed").len(), r.records().len());
    assert!(!ids(&r, "@enabled").contains(&"acme.off".to_owned()));
    // OR within a key, AND across keys.
    assert_eq!(
        sorted(ids(&r, "@disabled @incompatible @publisher:acme")),
        ["acme.elsewhere", "acme.off"]
    );
    assert_eq!(ids(&r, "@disabled @bundled"), Vec::<String>::new());
    // Free text: every word must match somewhere.
    assert_eq!(ids(&r, "Cargo rust-analyzer"), ["sorite.rust"]);
    assert_eq!(ids(&r, "@tag:dark"), ["acme.midnight"]);
    assert_eq!(ids(&r, "@tag:keymaps"), ["sorite.keymap-intellij"]);
    assert_eq!(ids(&r, "@category:keymaps"), ["sorite.keymap-intellij"]);
    assert_eq!(
        sorted(ids(&r, "@category:editor @bundled")),
        [
            "sorite.colour-preview",
            "sorite.dependency-version-lens",
            "sorite.error-lens",
            "sorite.hex-editor",
            "sorite.icon-preview",
            "sorite.literal-hints",
            "sorite.rainbow-brackets",
            "sorite.rainbow-csv",
            "sorite.rainbow-indents",
            "sorite.smart-paste",
            "sorite.todo-highlights",
            "sorite.unicode-inspector"
        ]
    );
    assert_eq!(
        sorted(ids(&r, "@tag:appearance")),
        ["sorite.rainbow-brackets", "sorite.rainbow-indents"]
    );
}

#[test]
fn sorting() {
    let dir = tempfile::tempdir().unwrap();
    let r = registry(dir.path());
    let by_name = ids(&r, "@bundled");
    let names: Vec<String> = by_name
        .iter()
        .map(|id| {
            r.get(id)
                .unwrap()
                .manifest
                .as_ref()
                .unwrap()
                .name
                .to_lowercase()
        })
        .collect();
    let mut expected = names.clone();
    expected.sort();
    assert_eq!(names, expected);
    // Publisher: records without one go last.
    let by_publisher = ids(&r, "@sort:publisher");
    let last = by_publisher.last().unwrap();
    assert!(
        r.get(last)
            .unwrap()
            .manifest
            .as_ref()
            .is_none_or(|m| m.publisher.is_empty()),
        "{by_publisher:?}"
    );
    assert_eq!(by_publisher[0].split('.').next(), Some("acme"));
    // Status: active first, disabled last.
    let by_status = ids(&r, "@sort:status");
    assert_eq!(by_status.last().unwrap(), "acme.off");
    assert_eq!(
        r.get(&by_status[0]).unwrap().status().status,
        Status::Active
    );
    // Version: newest first.
    let by_version = ids(&r, "@sort:version @bundled");
    let first = r.get(&by_version[0]).unwrap().manifest.as_ref().unwrap();
    assert_eq!(first.version, "0.3.0", "{by_version:?}");
    // Category order follows the vocabulary.
    let by_category = ids(&r, "@sort:category @bundled");
    assert!(
        LANGUAGES.contains(&by_category[0].as_str()),
        "{by_category:?}"
    );
    // Author: records without authors last.
    let by_author = ids(&r, "@sort:author");
    assert_eq!(by_author[0], "acme.midnight");
    // A resource sort without a measurement orders by name.
    let query = ExtensionQuery::parse("@sort:memory @bundled");
    assert_eq!(query.sort, SortKey::Memory);
    assert!(query.sort.is_measured() && query.problems.is_empty());
    assert_eq!(ids(&r, "@sort:memory @bundled"), by_name);
}

#[test]
fn parsing_reports_and_bounds() {
    let q = ExtensionQuery::parse("@foo @category:games @sort:size @tag: rust");
    assert_eq!(q.problems.len(), 4, "{:?}", q.problems);
    assert_eq!(q.words, ["rust"]);
    assert_eq!(q.categories, ["games"]);
    let q = ExtensionQuery::parse("@BUNDLED @Category:Languages RUST");
    assert_eq!(q.trust, [TrustFilter::Bundled]);
    assert_eq!(q.categories, ["languages"]);
    assert_eq!(q.words, ["rust"]);
    let many = (0..40)
        .map(|i| format!("w{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let q = ExtensionQuery::parse(&many);
    assert_eq!(q.words.len(), MAX_QUERY_TERMS);
    assert!(!q.problems.is_empty());
    let long = format!("{}é", "a".repeat(255));
    let q = ExtensionQuery::parse(&long);
    assert!(q.problems[0].contains("longer"));
    assert_eq!(q.words[0].len(), 255);
    // Chips and text are one state.
    let q = ExtensionQuery::parse("@disabled @bundled @author:\"acme ltd\" @sort:status rust");
    assert_eq!(q.status, [StatusFilter::Disabled]);
    let again = ExtensionQuery::parse(&q.to_text());
    assert_eq!(again, q);
    assert!(ExtensionQuery::parse("  ").is_empty());
}

#[test]
fn categories_are_derived_for_older_formats() {
    let dir = tempfile::tempdir().unwrap();
    let r = registry(dir.path());
    let old = r.get("example.tools").unwrap().manifest.as_ref().unwrap();
    assert!(old.metadata.categories.is_empty());
    let derived = categories::effective(old);
    assert!(!derived.is_empty());
    assert!(derived.iter().all(|c| categories::is_known(c)));
    // The bundled format 4 copies derive what their successors declare,
    // or a subset of it.
    let corpus4 = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus4");
    for entry in fs::read_dir(corpus4).unwrap() {
        let path = entry.unwrap().path();
        let old = ide_extensions::Manifest::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        let new = ide_extensions::Manifest::parse(
            &fs::read_to_string(common::bundled_manifest_with_id(&old.id)).unwrap(),
        )
        .unwrap();
        let derived = categories::derived(&old);
        let declared = categories::effective(&new);
        assert!(
            derived.iter().all(|c| declared.contains(c)),
            "{}: derived {derived:?}, declared {declared:?}",
            old.id
        );
    }
}

#[test]
fn parsing_never_panics_and_stays_bounded() {
    let alphabet: Vec<char> = "@:\" \t\nabcAZ09-_é\u{0}\u{1F600}".chars().collect();
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..20_000 {
        let mut text = String::new();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let len = (state % 400) as usize;
        for _ in 0..len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            text.push(alphabet[(state % alphabet.len() as u64) as usize]);
        }
        let q = ExtensionQuery::parse(&text);
        let terms = q.words.len()
            + q.trust.len()
            + q.status.len()
            + q.categories.len()
            + q.tags.len()
            + q.authors.len()
            + q.publishers.len();
        assert!(terms <= MAX_QUERY_TERMS, "{text:?}");
        assert!(q.problems.len() <= MAX_QUERY_TERMS + 2, "{text:?}");
        let _ = ExtensionQuery::parse(&q.to_text());
    }
}

/// Advisory: a query over 256 records (printed, never asserted).
#[test]
fn a_query_over_256_records() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = ExtensionRegistry::new();
    for i in 0..256 {
        let folder = dir.path().join(format!("e{i}"));
        fs::create_dir_all(&folder).unwrap();
        r.add(
            ExtensionSource::User(folder),
            &user(
                &format!("acme.e{i:03}"),
                &format!("publisher = \"acme\"\ndescription = \"Extension {i}\"\ntags = [\"t{}\"]\ncategories = [\"themes\"]", i % 7),
                "\n[[authors]]\nname = \"Ada\"\n",
            ),
            &BTreeSet::new(),
        );
    }
    let query =
        ExtensionQuery::parse("@thirdparty @category:themes @tag:t3 extension @sort:author");
    let started = Instant::now();
    let hits = query.run(r.records());
    let elapsed = started.elapsed();
    assert_eq!(hits.len(), 37);
    println!("query over 256 records: {elapsed:?} (advisory)");
}
