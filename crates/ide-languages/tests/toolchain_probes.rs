//! The bundled ecosystems' probes on a synthetic machine: `PATH` holds
//! only a system folder, as after a desktop launch, and the tools live
//! where their version managers put them.

// The bundled ecosystems are all compiled in (the default features).
#![cfg(all(feature = "rust", feature = "dotnet", feature = "python"))]
// Some tests describe a Unix PATH and run on Unix only.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::collections::BTreeMap;
use std::path::Path;

use ide_languages::provider::toolchain_probes;
use ide_toolchains::{Arch, Choice, Host, Options, Origin, Os, discover};

fn tool(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[cfg(unix)] // a Unix PATH holding a temporary folder
#[test]
fn desktop_launch_still_finds_rustup_pyenv_nvm_and_user_dotnet() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let system = dir.path().join("usr/bin");
    std::fs::create_dir_all(&system).unwrap();
    tool(&home.join(".cargo/bin/rustc"));
    tool(&home.join(".cargo/bin/cargo"));
    tool(&home.join(".cargo/bin/rustup"));
    tool(&home.join(".rustup/toolchains/1.83.0-x86_64-unknown-linux-gnu/bin/rustc"));
    tool(&home.join(".rustup/toolchains/1.83.0-x86_64-unknown-linux-gnu/bin/rust-analyzer"));
    tool(&home.join(".pyenv/versions/3.12.1/bin/python3"));
    tool(&home.join(".nvm/versions/node/v20.11.0/bin/node"));
    tool(&home.join(".nvm/versions/node/v20.11.0/bin/npm"));
    tool(&home.join(".dotnet/dotnet"));
    std::fs::create_dir_all(home.join(".dotnet/sdk/8.0.404")).unwrap();
    std::fs::create_dir_all(home.join(".dotnet/shared/Microsoft.NETCore.App/8.0.11")).unwrap();
    tool(&home.join(".sdkman/candidates/java/21.0.2-tem/bin/java"));
    std::fs::write(
        home.join(".sdkman/candidates/java/21.0.2-tem/release"),
        "JAVA_VERSION=\"21.0.2\"\n",
    )
    .unwrap();

    let env = BTreeMap::from([("PATH".to_owned(), system.display().to_string())]);
    let mut host = Host::new(Os::Linux, Some(Arch::X86_64), Some(home.clone()), env);
    // The machine running the test (a CI runner with .NET in /usr/share,
    // say) stays out of the synthetic one.
    host.system_root = Some(dir.path().join("system-root"));
    let probes: Vec<_> = toolchain_probes().iter().collect();
    let snap = discover(&probes, &host, &Options::default());

    let version = |tool: &str| match snap.choice(tool) {
        Choice::One(i) => (i.version.clone(), i.origin.clone()),
        other => panic!("{tool}: {other:?}\n{snap:#?}"),
    };
    let rustup = Origin::VersionManager("rustup".into());
    assert_eq!(version("rustc"), (Some("1.83.0".into()), rustup.clone()));
    assert_eq!(
        version("rust-analyzer"),
        (Some("1.83.0".into()), rustup.clone())
    );
    assert_eq!(
        version("python"),
        (
            Some("3.12.1".into()),
            Origin::VersionManager("pyenv".into())
        )
    );
    assert_eq!(
        version("node"),
        (Some("20.11.0".into()), Origin::VersionManager("nvm".into()))
    );
    assert_eq!(
        version("dotnet-sdk"),
        (Some("8.0.404".into()), Origin::System)
    );
    assert_eq!(
        version("dotnet-runtime"),
        (Some("8.0.11".into()), Origin::System)
    );
    assert_eq!(
        version("java"),
        (
            Some("21.0.2".into()),
            Origin::VersionManager("sdkman".into())
        )
    );
    assert!(matches!(snap.choice("dotnet"), Choice::One(_)));
    // Nothing was run to find them, and tools that are absent say where
    // they were looked for.
    assert_eq!(snap.stats.spawned, 0);
    let clangd = snap
        .diagnostics
        .iter()
        .find(|d| d.tool == "clangd")
        .unwrap();
    assert!(clangd.message().contains(&system.display().to_string()));
}

#[test]
fn ecosystems_activate_by_language() {
    let probes = toolchain_probes();
    let names = |langs: &[&str]| {
        let mut v: Vec<&str> = ide_toolchains::discover::ecosystems_for(probes, langs)
            .iter()
            .map(|p| p.ecosystem())
            .collect();
        v.sort();
        v
    };
    assert_eq!(names(&["rust"]), ["native-debug", "rust"]);
    assert_eq!(names(&["python"]), ["python"]);
    assert_eq!(names(&["typescript"]), ["javascript"]);
    assert!(names(&["markdown"]).is_empty());
}

/// A monorepo with two Node lines: each project's nearest `.nvmrc`
/// resolves to a different nvm installation; nothing is run.
#[test]
fn nested_nvmrc_files_resolve_per_project() {
    use ide_languages::provider::requirements::read_project;
    use ide_toolchains::requirements::resolve;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    for v in ["v18.19.0", "v20.11.0", "v22.1.0"] {
        tool(&home.join(format!(".nvm/versions/node/{v}/bin/node")));
    }
    let ws = dir.path().join("ws");
    let web = ws.join("apps/web");
    let api = ws.join("apps/api");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::create_dir_all(&api).unwrap();
    std::fs::write(ws.join(".nvmrc"), "20\n").unwrap();
    std::fs::write(api.join(".nvmrc"), "lts/hydrogen\n").unwrap();
    std::fs::write(api.join("package.json"), r#"{"engines":{"node":"^18.17"}}"#).unwrap();
    let env = BTreeMap::from([("PATH".to_owned(), String::new())]);
    let mut host = Host::new(Os::Linux, Some(Arch::X86_64), Some(home), env);
    host.system_root = Some(dir.path().join("system-root"));
    let probes: Vec<_> = toolchain_probes().iter().collect();
    let snap = discover(&probes, &host, &Options::default());
    assert_eq!(snap.stats.spawned, 0);

    let web_req = read_project(&web, &ws, &["javascript"]);
    let r = resolve(&web_req.requirements[0], &snap, None);
    assert_eq!(
        r.chosen().unwrap().version.as_deref(),
        Some("20.11.0"),
        "{r:#?}"
    );

    // The api's alias needs release data: unresolved, explained, and the
    // manifest range is still listed for the user.
    let api_req = read_project(&api, &ws, &["javascript"]);
    let alias = resolve(&api_req.requirements[0], &snap, None);
    assert!(alias.chosen().is_none());
    assert!(
        alias.explanation.contains("release data"),
        "{}",
        alias.explanation
    );
    let engines = resolve(&api_req.requirements[1], &snap, None);
    assert_eq!(
        engines.chosen().unwrap().version.as_deref(),
        Some("18.19.0")
    );
}
