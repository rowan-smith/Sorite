//! Extension profiles (P4-035, ADR 0114): the strict reader, composition
//! and what fits a project.

use std::collections::{BTreeMap, BTreeSet};

use ide_extensions::profiles::{
    Catalogue, ExtensionProfile, Fit, Known, Level, MAX_CONDITIONS, MAX_INCLUDE_DEPTH,
    MAX_PROFILE_EXTENSIONS, MAX_PROFILES, MAX_PROFILES_BYTES, ProfileOrigin, ProjectFacts,
    UsedFact, fit, loose_version, parse_advice, parse_profiles, write_profiles,
};

fn user(name: &str) -> ProfileOrigin {
    ProfileOrigin::User(name.into())
}

fn profile(id: &str, rest: &str) -> String {
    format!("[[profile]]\nid = \"{id}\"\nname = \"{id}\"\nkind = \"framework\"\n{rest}\n")
}

fn parse(profiles: &str) -> Vec<ExtensionProfile> {
    parse_profiles(&format!("format = 1\n{profiles}")).unwrap()
}

fn refused(profiles: &str) -> String {
    parse_profiles(&format!("format = 1\n{profiles}"))
        .unwrap_err()
        .to_string()
}

fn facts(language: &str) -> ProjectFacts {
    ProjectFacts {
        language: language.into(),
        frameworks: Known::All(Vec::new()),
        possible: BTreeMap::new(),
        packages: Known::All(Vec::new()),
        files: BTreeSet::new(),
    }
}

fn package(name: &str, version: Option<&str>) -> UsedFact {
    UsedFact {
        id: name.into(),
        name: name.into(),
        version: version.map(str::to_owned),
        evidence: format!("{name} {}", version.unwrap_or_default()),
    }
}

/// Everything the bundled catalogue names is an extension that ships.
#[test]
fn the_bundled_catalogue_names_only_extensions_that_ship() {
    let catalogue = Catalogue::bundled();
    let mut shipped = BTreeSet::new();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    let mut folders = vec![root];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.ends_with("extension.toml") {
                let text = std::fs::read_to_string(path).unwrap();
                let id = text.lines().find_map(|l| l.strip_prefix("id = ")).unwrap();
                shipped.insert(id.trim_matches('"').to_owned());
            }
        }
    }
    let mut named = 0;
    for profile in catalogue.profiles() {
        assert!(!profile.purpose.is_empty(), "{}", profile.id);
        for (_, choice) in profile.choices() {
            named += 1;
            assert!(
                shipped.contains(&choice.id),
                "{}: {}",
                profile.id,
                choice.id
            );
            assert!(!choice.reason.is_empty(), "{}: {}", profile.id, choice.id);
        }
    }
    assert!(named > 10);
}

#[test]
fn malformed_and_oversized_files_are_refused_whole() {
    assert!(
        parse_profiles("format = 9\nsurprise = true\n")
            .unwrap_err()
            .to_string()
            .contains("format 9"),
        "a newer format is named first"
    );
    assert!(
        parse_profiles("")
            .unwrap_err()
            .to_string()
            .contains("format")
    );
    assert!(parse_profiles(&" ".repeat(MAX_PROFILES_BYTES + 1)).is_err());
    let one = |rest: &str| refused(&profile("a.b", rest));
    for (rest, what) in [
        ("surprise = 1", "surprise"),
        ("baseline = [{ id = \"a.x\", trusted = true }]", "trusted"),
        ("baseline = [{ id = \"no good\" }]", "no good"),
        (
            "baseline = [{ id = \"a.x\" }]\noptional = [{ id = \"a.x\" }]",
            "twice",
        ),
        ("when = { any = [{}] }", "exactly one"),
        (
            "when = { any = [{ language = \"rust\", file = \"x\" }] }",
            "exactly one",
        ),
        ("when = { any = [{ dependency = \"*\" }] }", "empty"),
        ("when = { any = [{ dependency = \"a*b\" }] }", "end"),
        (
            "when = { any = [{ language = \"rust\", version = \"1\" }] }",
            "belongs",
        ),
        (
            "when = { any = [{ dependency = \"a\", version = \"soon\" }] }",
            "soon",
        ),
        ("when = { any = [{ file = \"../up\" }] }", "below"),
        ("when = { any = [{ file = \"/etc/passwd\" }] }", "below"),
        ("when = { any = [{ file = \"C:\\\\x\" }] }", "below"),
        ("when = { any = [{ file = \"*/x\" }] }", "below"),
        ("purpose = \"a\\u0007b\"", "control"),
    ] {
        let why = one(rest);
        assert!(why.contains(what), "{rest}: {why}");
    }
    let many: String = (0..=MAX_CONDITIONS)
        .map(|i| format!("{{ file = \"f{i}\" }},"))
        .collect();
    assert!(one(&format!("when = {{ any = [{many}] }}")).contains("conditions"));
    let many: String = (0..=MAX_PROFILE_EXTENSIONS)
        .map(|i| format!("{{ id = \"a.x{i}\" }},"))
        .collect();
    assert!(one(&format!("optional = [{many}]")).contains("extensions"));
    let many: String = (0..=MAX_PROFILES)
        .map(|i| profile(&format!("a.p{i}"), ""))
        .collect();
    assert!(refused(&many).contains("profiles"));
    let twice = profile("a.b", "") + &profile("a.b", "");
    assert!(refused(&twice).contains("twice"));
}

#[test]
fn includes_compose_once_and_cycles_are_left_out() {
    let mut catalogue = Catalogue::bundled();
    let before = catalogue.profiles().count();
    let text = profile(
        "me.top",
        "includes = [\"me.left\", \"me.right\"]\noptional = [{ id = \"x.shared\", reason = \"top\" }]",
    ) + &profile(
        "me.left",
        "includes = [\"me.base\"]\nrecommended = [{ id = \"x.shared\", reason = \"left\" }]",
    ) + &profile("me.right", "includes = [\"me.base\"]")
        + &profile("me.base", "baseline = [{ id = \"x.base\" }]")
        + &profile("me.loop", "includes = [\"me.pool\"]")
        + &profile("me.pool", "includes = [\"me.loop\"]")
        + &profile("me.user", "includes = [\"me.pool\"]")
        + &profile("me.lost", "includes = [\"me.nowhere\"]")
        + &profile("sorite.fake", "")
        + &profile("sorite.rust", "");
    let problems = catalogue.add(parse(&text), &user("mine.toml"));
    let about = |id: &str| {
        problems
            .iter()
            .filter(|p| p.profile.as_deref() == Some(id))
            .map(ToString::to_string)
            .collect::<String>()
    };
    assert!(about("me.loop").contains("includes itself"), "{problems:?}");
    assert!(about("me.pool").contains("includes itself"));
    assert!(!about("me.user").is_empty(), "it includes a loop");
    assert!(about("me.lost").contains("me.nowhere"));
    assert!(about("sorite.fake").contains("belong to Sorite"));
    assert!(about("sorite.rust").contains("already used"));
    assert_eq!(catalogue.profiles().count(), before + 4);

    let entries = catalogue.compose(["me.top"]);
    let shown: Vec<(&str, Level, usize)> = entries
        .iter()
        .map(|e| (e.extension.as_str(), e.level, e.reasons.len()))
        .collect();
    assert_eq!(
        shown,
        [
            ("x.base", Level::Baseline, 1),
            ("x.shared", Level::Recommended, 2),
        ],
        "each once, at the highest level, with every reason"
    );
    assert_eq!(entries, catalogue.compose(["me.top", "me.left", "me.top"]));
}

#[test]
fn includes_that_nest_too_deep_are_left_out() {
    let text: String = (0..MAX_INCLUDE_DEPTH + 4)
        .map(|i| {
            profile(
                &format!("d.p{i}"),
                &format!("includes = [\"d.p{}\"]", i + 1),
            )
        })
        .collect::<String>()
        + &profile(&format!("d.p{}", MAX_INCLUDE_DEPTH + 4), "");
    let mut catalogue = Catalogue::default();
    let problems = catalogue.add(parse(&text), &user("deep.toml"));
    assert!(
        problems.iter().any(|p| p.message.contains("deeper")),
        "{problems:?}"
    );
    for p in catalogue.profiles() {
        assert!(catalogue.compose([p.id.as_str()]).is_empty());
    }
}

#[test]
fn minecraft_and_ef_core_fit_by_their_packages() {
    let catalogue = Catalogue::bundled();
    let fits = |facts: &ProjectFacts| -> Vec<String> {
        catalogue
            .profiles()
            .filter(|p| matches!(fit(p, facts), Fit::Fits { .. }))
            .map(|p| p.id.clone())
            .collect()
    };
    let mut plugin = facts("java");
    plugin.packages = Known::All(vec![package(
        "io.papermc.paper:paper-api",
        Some("1.21.4-R0.1-SNAPSHOT"),
    )]);
    assert_eq!(fits(&plugin), ["sorite.java", "sorite.minecraft"]);
    // The same name in another ecosystem is not a Minecraft plugin.
    let mut other = plugin.clone();
    other.language = "javascript".into();
    assert_eq!(fits(&other), ["sorite.javascript"]);
    // Nor is a Java project without it.
    assert_eq!(fits(&facts("java")), ["sorite.java"]);

    let mut shop = facts("csharp");
    shop.packages = Known::All(vec![package(
        "Microsoft.EntityFrameworkCore.Sqlite",
        Some("10.0.0"),
    )]);
    assert_eq!(fits(&shop), ["sorite.dotnet", "sorite.efcore"]);
}

/// What could not be read is unknown, never absent; a stated version
/// decides; an unstated one does not.
#[test]
fn partial_facts_and_versions_are_not_guessed() {
    let p = &parse(&profile(
        "a.paper",
        "when = { all = [{ language = \"java\" }], any = [{ dependency = \"paper\", version = \">=1.20, <1.22\" }] }",
    ))[0];
    let with = |packages| {
        let mut f = facts("java");
        f.packages = packages;
        fit(p, &f)
    };
    let fits = |f: Fit| matches!(f, Fit::Fits { weak: false, .. });
    assert!(fits(with(Known::All(vec![package(
        "paper",
        Some("1.21.4-R0.1")
    )]))));
    assert_eq!(
        with(Known::All(vec![package("paper", Some("1.19.2"))])),
        Fit::No
    );
    assert_eq!(with(Known::All(Vec::new())), Fit::No);
    for unknown in [
        with(Known::Unknown("no manifest".into())),
        with(Known::Partial(Vec::new(), "too many".into())),
        with(Known::All(vec![package("paper", None)])),
        with(Known::All(vec![package("paper", Some("${paper.version}"))])),
    ] {
        assert!(matches!(unknown, Fit::Unknown(_)), "{unknown:?}");
    }
    assert!(fits(with(Known::Partial(
        vec![package("paper", Some("1.20"))],
        "too many".into()
    ))));
    // A condition that is plainly false decides, whatever is unknown.
    let mut python = facts("python");
    python.packages = Known::Unknown("no manifest".into());
    assert_eq!(fit(p, &python), Fit::No);

    // A framework only its sources could confirm.
    let blazor = Catalogue::bundled().get("sorite.blazor").unwrap().clone();
    let mut web = facts("csharp");
    web.possible.insert(
        "sorite.dotnet.razor".into(),
        "only its files can tell".into(),
    );
    assert!(matches!(fit(&blazor, &web), Fit::Unknown(_)));

    // Names alone are weak.
    let rust = Catalogue::bundled().get("sorite.rust").unwrap().clone();
    let mut folder = facts("");
    folder.files.insert("Cargo.toml".into());
    assert!(matches!(fit(&rust, &folder), Fit::Fits { weak: true, .. }));
    for (text, version) in [
        ("v1.2", Some((1, 2, 0))),
        ("1.20.4-R0.1-SNAPSHOT", Some((1, 20, 4))),
        ("10.0.0-rc.1", Some((10, 0, 0))),
        ("latest", None),
        ("99999999999999999999999", None),
        ("", None),
    ] {
        assert_eq!(
            loose_version(text).map(|v| (v.major, v.minor, v.patch)),
            version,
            "{text}"
        );
    }
}

#[test]
fn a_written_file_reads_back_and_advice_only_names_things() {
    let profiles = parse(&profile(
        "me.set",
        "purpose = \"Mine\"\nrecommended = [{ id = \"a.b\", reason = \"why\" }]\nwhen = { any = [{ dependency = \"x\", in = \"java\", version = \"1\" }] }",
    ));
    assert_eq!(
        parse_profiles(&write_profiles(&profiles).unwrap()).unwrap(),
        profiles
    );

    let advice =
        parse_advice("format = 1\nprofiles = [\"sorite.git\"]\nexclude = [\"a.b\"]\n").unwrap();
    assert_eq!(advice.profiles, ["sorite.git"]);
    for hostile in [
        "format = 1\nenable = [\"a.b\"]\n",
        "format = 1\nrecommend = [{ id = \"a.b\", permissions = [\"all\"] }]\n",
        "format = 1\nrecommend = [\"https://example.com/x\"]\n",
        "format = 1\nrecommend = [\"../../x.y\"]\n",
        "format = 1\n[[profile]]\nid = \"a.b\"\n",
        "format = 2\n",
    ] {
        assert!(parse_advice(hostile).is_err(), "{hostile}");
    }
}
