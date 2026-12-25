use super::*;
use crate::model::{Health, OverrideScope, ToolKind};

fn inst(tool: &str, version: Option<&str>, root: &str, origin: Origin) -> Installation {
    Installation {
        tool: tool.into(),
        ecosystem: "e".into(),
        kind: ToolKind::Sdk,
        version: version.map(str::to_owned),
        version_source: None,
        version_note: None,
        archs: Vec::new(),
        root: PathBuf::from(root),
        executable: PathBuf::from(root).join("bin").join(tool),
        origin,
        health: Health::Ok,
        shim: false,
        path_order: None,
        host: None,
        components: Vec::new(),
    }
}

fn snapshot(mut list: Vec<Installation>) -> Snapshot {
    list.sort_by(|a, b| a.tool.cmp(&b.tool).then(a.precedence(b)));
    Snapshot {
        installations: list,
        ..Snapshot::default()
    }
}

fn req(tool: &str, constraint: Constraint) -> Requirement {
    Requirement {
        tool: tool.into(),
        role: Role::Project,
        constraint,
        source: RequirementSource::file("/p/.nvmrc", Some(1), "x"),
        architecture: None,
        components: Vec::new(),
    }
}

fn sdks(versions: &[&str]) -> Snapshot {
    snapshot(
        versions
            .iter()
            .map(|v| {
                inst(
                    "dotnet-sdk",
                    Some(v),
                    &format!("/dotnet/sdk/{v}"),
                    Origin::System,
                )
            })
            .collect(),
    )
}

fn chosen(r: &Resolution) -> &str {
    r.chosen()
        .and_then(|i| i.version.as_deref())
        .unwrap_or_else(|| panic!("{r:#?}"))
}

#[test]
fn roll_forward_follows_the_documented_policies() {
    // Installed SDKs: the examples of the .NET global.json documentation.
    let installed = sdks(&[
        "6.0.100",
        "6.0.202",
        "6.0.205",
        "6.0.300",
        "6.1.100",
        "7.0.100",
        "8.0.100-preview.1",
    ]);
    let rf = |policy, pre| Constraint::RollForward {
        version: "6.0.200".into(),
        policy,
        allow_prerelease: pre,
        band: 100,
    };
    let case = |policy, pre| resolve(&req("dotnet-sdk", rf(policy, pre)), &installed, None);
    assert!(matches!(
        case(RollForward::Disable, true).outcome,
        Outcome::None
    ));
    assert_eq!(chosen(&case(RollForward::Patch, true)), "6.0.205");
    assert_eq!(chosen(&case(RollForward::LatestPatch, true)), "6.0.205");
    assert_eq!(chosen(&case(RollForward::Feature, true)), "6.0.205");
    assert_eq!(chosen(&case(RollForward::LatestFeature, true)), "6.0.300");
    assert_eq!(chosen(&case(RollForward::Minor, true)), "6.0.205");
    assert_eq!(chosen(&case(RollForward::LatestMinor, true)), "6.1.100");
    assert_eq!(chosen(&case(RollForward::LatestMajor, false)), "7.0.100");
    assert_eq!(
        chosen(&case(RollForward::LatestMajor, true)),
        "8.0.100-preview.1"
    );
    // Exact match wins for patch.
    let exact = resolve(
        &req(
            "dotnet-sdk",
            Constraint::RollForward {
                version: "6.0.202".into(),
                policy: RollForward::Patch,
                allow_prerelease: true,
                band: 100,
            },
        ),
        &installed,
        None,
    );
    assert_eq!(chosen(&exact), "6.0.202");
    assert!(
        exact.explanation.contains("rollForward patch"),
        "{}",
        exact.explanation
    );
}

#[test]
fn prefixes_ranges_and_exact_versions_pick_the_newest_that_fits() {
    let nodes = snapshot(vec![
        inst(
            "node",
            Some("18.19.0"),
            "/nvm/v18.19.0",
            Origin::VersionManager("nvm".into()),
        ),
        inst(
            "node",
            Some("20.11.0"),
            "/nvm/v20.11.0",
            Origin::VersionManager("nvm".into()),
        ),
        inst(
            "node",
            Some("20.9.0"),
            "/nvm/v20.9.0",
            Origin::VersionManager("nvm".into()),
        ),
        inst("node", Some("22.1.0"), "/usr", Origin::System),
    ]);
    let r = resolve(&req("node", Constraint::Prefix("20".into())), &nodes, None);
    assert_eq!(chosen(&r), "20.11.0");
    assert!(
        r.explanation.contains("20.x") && r.explanation.contains(".nvmrc:1"),
        "{}",
        r.explanation
    );
    let range = Constraint::Range(vec![vec![
        Comparator::new(Op::Ge, "18"),
        Comparator::new(Op::Lt, "21"),
    ]]);
    assert_eq!(
        chosen(&resolve(&req("node", range), &nodes, None)),
        "20.11.0"
    );
    let either = Constraint::Range(vec![
        vec![Comparator::new(Op::Prefix, "18")],
        vec![Comparator::new(Op::Ge, "22")],
    ]);
    assert_eq!(
        chosen(&resolve(&req("node", either), &nodes, None)),
        "22.1.0"
    );
    assert_eq!(
        chosen(&resolve(
            &req("node", Constraint::Exact("20.9.0".into())),
            &nodes,
            None
        )),
        "20.9.0"
    );
    // Nothing fits: the reason and the nearest candidates.
    let none = resolve(&req("node", Constraint::Prefix("16".into())), &nodes, None);
    assert!(matches!(none.outcome, Outcome::None));
    assert!(none.explanation.contains("no installed node fits"));
    assert_eq!(none.nearest[0].version.as_deref(), Some("18.19.0"));
    assert!(none.nearest.len() <= MAX_NEAREST);
    let missing = resolve(&req("java", Constraint::Any), &nodes, None);
    assert!(missing.explanation.contains("no java is installed"));
}

#[test]
fn overrides_and_selections_win_but_mismatches_are_reported() {
    let pythons = snapshot(vec![
        inst(
            "python",
            Some("3.12.1"),
            "/pyenv/3.12.1",
            Origin::VersionManager("pyenv".into()),
        ),
        inst("python", Some("3.11.7"), "/usr", Origin::System),
    ]);
    let want = req("python", Constraint::Prefix("3.12".into()));
    let selected = resolve(&want, &pythons, Some(Path::new("/usr/bin/python")));
    assert_eq!(chosen(&selected), "3.11.7");
    assert!(selected.problems[0].contains("does not satisfy 3.12.x"));
    let gone = resolve(&want, &pythons, Some(Path::new("/gone/python")));
    assert_eq!(chosen(&gone), "3.12.1");
    assert!(gone.problems[0].contains("no longer installed"));

    let mut with_override = pythons.installations.clone();
    with_override.push(inst(
        "python",
        Some("3.10.0"),
        "/custom",
        Origin::Override(OverrideScope::Project),
    ));
    let r = resolve(
        &want,
        &snapshot(with_override),
        Some(Path::new("/usr/bin/python")),
    );
    assert_eq!(chosen(&r), "3.10.0");
    assert!(r.explanation.contains("override"));
    assert_eq!(r.problems.len(), 1);
}

#[test]
fn equal_candidates_are_not_picked_silently_and_shims_come_last() {
    let twins = snapshot(vec![
        inst("java", Some("21.0.2"), "/a/jdk", Origin::System),
        inst("java", Some("21.0.2"), "/b/jdk", Origin::System),
    ]);
    let r = resolve(&req("java", Constraint::Prefix("21".into())), &twins, None);
    assert!(
        matches!(&r.outcome, Outcome::Ambiguous(list) if list.len() == 2),
        "{r:#?}"
    );
    assert!(r.explanation.contains("select one"));

    let mut shim = inst(
        "rustc",
        None,
        "/home/.cargo",
        Origin::VersionManager("rustup".into()),
    );
    shim.shim = true;
    let rust = snapshot(vec![
        shim,
        inst(
            "rustc",
            Some("1.83.0"),
            "/home/.rustup/toolchains/1.83.0-x86_64-unknown-linux-gnu",
            Origin::VersionManager("rustup".into()),
        ),
        inst(
            "rustc",
            None,
            "/home/.rustup/toolchains/stable-x86_64-unknown-linux-gnu",
            Origin::VersionManager("rustup".into()),
        ),
    ]);
    let channel = resolve(
        &req("rustc", Constraint::Channel("stable".into())),
        &rust,
        None,
    );
    assert!(chosen_root(&channel).ends_with("stable-x86_64-unknown-linux-gnu"));
    let any = resolve(&req("rustc", Constraint::Any), &rust, None);
    assert!(
        !any.chosen().unwrap().shim,
        "a real toolchain before the proxy"
    );

    // `stable` currently is 1.97.0 too: the toolchain named for the
    // version the file pins is the one it means (found by the 013E
    // real-app check), not a tie.
    let toolchains = |names: &[&str]| {
        snapshot(
            names
                .iter()
                .map(|n| {
                    inst(
                        "rustc",
                        Some("1.97.0"),
                        &format!("/home/.rustup/toolchains/{n}-x86_64-unknown-linux-gnu"),
                        Origin::VersionManager("rustup".into()),
                    )
                })
                .collect(),
        )
    };
    let exact = req("rustc", Constraint::Exact("1.97.0".into()));
    let r = resolve(&exact, &toolchains(&["stable", "1.97.0"]), None);
    assert!(
        chosen_root(&r).ends_with("1.97.0-x86_64-unknown-linux-gnu"),
        "{r:#?}"
    );
    // Not a prefix match: `1.97.01` is not named for 1.97.0, and two
    // toolchains named for it are still a real choice.
    let r = resolve(&exact, &toolchains(&["stable", "1.97.01"]), None);
    assert!(matches!(r.outcome, Outcome::Ambiguous(_)), "{r:#?}");
    let twins = snapshot(vec![
        inst("node", Some("22.0.0"), "/a/v22.0.0", Origin::System),
        inst("node", Some("22.0.0"), "/b/v22.0.0", Origin::System),
    ]);
    let r = resolve(
        &req("node", Constraint::Exact("22.0.0".into())),
        &twins,
        None,
    );
    assert!(matches!(r.outcome, Outcome::Ambiguous(_)), "{r:#?}");
}

fn chosen_root(r: &Resolution) -> PathBuf {
    r.chosen().unwrap_or_else(|| panic!("{r:#?}")).root.clone()
}

#[test]
fn unresolved_and_broken_installations_are_explained() {
    let mut broken = inst("dotnet-sdk", Some("8.0.100"), "/x", Origin::System);
    broken.health = Health::Broken("not executable".into());
    let snap = snapshot(vec![broken]);
    let r = resolve(
        &req(
            "dotnet-sdk",
            Constraint::Unresolved("conditional TargetFramework".into()),
        ),
        &snap,
        None,
    );
    assert!(matches!(r.outcome, Outcome::None));
    assert!(r.explanation.contains("conditional TargetFramework"));
    let r = resolve(&req("dotnet-sdk", Constraint::Any), &snap, None);
    assert!(r.explanation.contains("unusable"));
}

#[test]
fn services_get_their_own_environment() {
    let runtime = inst(
        "dotnet-runtime",
        Some("10.0.1"),
        "/opt/dotnet10",
        Origin::Managed,
    );
    let env = service_environment(&runtime, &[("DOTNET_ROOT".into(), "{root}".into())]);
    let bin = std::path::Path::new("/opt/dotnet10").join("bin");
    assert_eq!(env[0], ("PATH".into(), bin.to_string_lossy().into_owned()));
    assert_eq!(env[1], ("DOTNET_ROOT".into(), "/opt/dotnet10".into()));
}

/// Properties of matching, over seeded random versions: a prefix admits
/// exactly the versions that start with it; `Ge a and Lt b` agrees with
/// the version order; roll-forward never admits less than its minimum
/// and `latest*` picks the maximum of what `admits` accepts.
#[test]
fn matching_properties_hold_for_random_versions() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut version = || format!("{}.{}.{}", next(4), next(4), next(4) * 100 + next(3));
    for _ in 0..500 {
        let (v, a, b) = (version(), version(), version());
        let p: Vec<u64> = numbers(&a)[..2].to_vec();
        let prefix = format!("{}.{}", p[0], p[1]);
        assert_eq!(
            Constraint::Prefix(prefix.clone()).admits(Some(&v)),
            numbers(&v)[..2] == p[..],
            "{v} vs {prefix}"
        );
        let range = Constraint::Range(vec![vec![
            Comparator::new(Op::Ge, &a),
            Comparator::new(Op::Lt, &b),
        ]]);
        let expect = compare_versions(Some(&v), Some(&a)) != Ordering::Less
            && compare_versions(Some(&v), Some(&b)) == Ordering::Less;
        assert_eq!(range.admits(Some(&v)), expect);
        for policy in [
            RollForward::LatestPatch,
            RollForward::LatestFeature,
            RollForward::LatestMinor,
            RollForward::LatestMajor,
            RollForward::Feature,
        ] {
            let c = Constraint::RollForward {
                version: a.clone(),
                policy,
                allow_prerelease: true,
                band: 100,
            };
            if c.admits(Some(&v)) {
                assert_ne!(compare_versions(Some(&v), Some(&a)), Ordering::Less);
            }
        }
        let installed: Vec<String> = (0..5).map(|_| version()).collect();
        let refs: Vec<&str> = installed.iter().map(String::as_str).collect();
        let snap = sdks(&refs);
        let c = Constraint::RollForward {
            version: a.clone(),
            policy: RollForward::LatestMinor,
            allow_prerelease: true,
            band: 100,
        };
        let r = resolve(&req("dotnet-sdk", c.clone()), &snap, None);
        let admitted: Vec<&String> = installed.iter().filter(|v| c.admits(Some(v))).collect();
        match admitted
            .iter()
            .max_by(|x, y| compare_versions(Some(x), Some(y)))
        {
            None => assert!(matches!(r.outcome, Outcome::None)),
            Some(max) => match &r.outcome {
                Outcome::Chosen(i) => assert_eq!(i.version.as_deref(), Some(max.as_str())),
                // Two SDK folders with the same version.
                Outcome::Ambiguous(_) => {}
                Outcome::None => panic!("{r:#?}"),
            },
        }
    }
}

#[test]
fn a_tool_for_another_architecture_than_the_target_is_reported() {
    let mut x64 = inst("dotnet-runtime", Some("8.0.11"), "/dotnet", Origin::System);
    x64.archs = vec![crate::model::Arch::X86_64];
    let snap = snapshot(vec![x64]);
    let mut want = req("dotnet-runtime", Constraint::Prefix("8.0".into()));
    want.architecture = Some(crate::model::Arch::Aarch64);
    let r = resolve(&want, &snap, None);
    assert_eq!(chosen(&r), "8.0.11");
    assert!(r.problems[0].contains("targets arm64"), "{:?}", r.problems);
    want.architecture = Some(crate::model::Arch::X86_64);
    assert!(resolve(&want, &snap, None).problems.is_empty());
}

/// Regression (Ubuntu under WSL): `/usr/bin/dotnet` (a link into
/// `/usr/lib/dotnet`) runs SDK 10.0.115, but a newer SDK under another
/// `dotnet` that is not on `PATH` (`~/.dotnet/sdk/10.0.400`) was picked,
/// and tasks then ran that other `dotnet`. Only the installations of the
/// host that would run count; the others are reported.
#[cfg(unix)]
#[test]
fn sdks_count_only_for_the_host_that_runs() {
    let dir = std::env::temp_dir().join(format!("sorite-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let system = dir.join("usr/lib/dotnet");
    let user = dir.join("home/.dotnet");
    let bin = dir.join("usr/bin");
    for d in [&system, &user, &bin] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(system.join("dotnet"), "").unwrap();
    std::fs::write(user.join("dotnet"), "").unwrap();
    std::os::unix::fs::symlink(system.join("dotnet"), bin.join("dotnet")).unwrap();

    let host = |exe: PathBuf, order: Option<u32>| Installation {
        tool: "dotnet".into(),
        version: None,
        executable: exe.clone(),
        root: exe.parent().unwrap().to_path_buf(),
        path_order: order,
        origin: Origin::System,
        ..inst("dotnet", None, "/", Origin::System)
    };
    let sdk = |root: &Path, v: &str| Installation {
        tool: "dotnet-sdk".into(),
        version: Some(v.into()),
        root: root.join("sdk").join(v),
        executable: root.join("dotnet"),
        host: Some("dotnet".into()),
        origin: Origin::System,
        ..inst("dotnet-sdk", Some(v), "/", Origin::System)
    };
    let snap = snapshot(vec![
        host(bin.join("dotnet"), Some(0)),
        host(user.join("dotnet"), None),
        sdk(&system, "10.0.115"),
        sdk(&user, "10.0.400"),
    ]);
    let r = resolve(
        &req(
            "dotnet-sdk",
            Constraint::Range(vec![vec![Comparator::new(Op::Ge, "10.0.100")]]),
        ),
        &snap,
        None,
    );
    let chosen = r.chosen().expect("the system SDK");
    assert_eq!(chosen.version.as_deref(), Some("10.0.115"), "{r:?}");
    assert!(
        r.explanation.contains("of the dotnet that runs"),
        "{}",
        r.explanation
    );
    assert!(
        r.problems
            .iter()
            .any(|p| p.contains("10.0.400") && p.contains("is not used")),
        "{:?}",
        r.problems
    );

    // Nothing the running host owns fits: no SDK of another host is used.
    let r = resolve(
        &req(
            "dotnet-sdk",
            Constraint::Range(vec![vec![Comparator::new(Op::Ge, "10.0.300")]]),
        ),
        &snap,
        None,
    );
    assert!(r.chosen().is_none(), "{r:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
