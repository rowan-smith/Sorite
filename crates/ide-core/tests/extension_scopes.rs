//! Global and workspace enablement (EM-012, ADR 0072): the precedence
//! matrix, restrictions that no preference overrides, a cloned repository
//! that cannot enable anything, dependencies across scopes, bounds, and
//! switching workspaces without a restart.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ide_core::config::{ConfigPaths, MAX_WORKSPACE_PREFERENCES, Settings};
use ide_core::extension_disable::{DisableChoice, DisableError};
use ide_core::extension_scopes::{EnablementLayer, EnablementScope};
use ide_core::extensions::{ExtensionState, Status};
use ide_core::trust::Permission;
use ide_core::{Ide, IdeOptions};

const RAINBOW: &str = "sorite.rainbow-brackets";

struct Fixture {
    _dir: tempfile::TempDir,
    a: PathBuf,
    b: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut made = Vec::new();
    for name in ["a", "b"] {
        let work = dir.path().join(name);
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("main.zz"), "text\n").unwrap();
        made.push(ide_core::workspace::canonicalize(&work).unwrap());
    }
    let b = made.pop().unwrap();
    let a = made.pop().unwrap();
    Fixture {
        a,
        b,
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn install(config: &Path, folder: &str, text: &str) {
    let dir = config.join("extensions").join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("extension.toml"), text).unwrap();
}

/// A data-only extension; `extra` goes before the first table.
fn ext(id: &str, extra: &str) -> String {
    format!(
        "manifest_version = 4\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n{extra}\n\n[host]\napi = \"^0.1\"\n\n[[contributes.commands]]\nid = \"stamp\"\ntitle = \"Stamp\"\naction = {{ insert_text = \"stamp\" }}\n"
    )
}

fn ide(f: &Fixture) -> Ide {
    Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)))
}

fn saved(f: &Fixture) -> Settings {
    toml::from_str(&fs::read_to_string(f.config.join("settings.toml")).unwrap()).unwrap()
}

fn decided(ide: &Ide, id: &str) -> (bool, EnablementLayer) {
    let e = ide.extension_enablement(id).unwrap();
    (e.wanted, e.decided_by)
}

fn enabled(ide: &Ide, id: &str) -> bool {
    ide.extensions().get(id).unwrap().is_enabled()
}

const CONFIRMED: DisableChoice = DisableChoice {
    disable_dependents: true,
    stop_operations: true,
};
const PLAIN: DisableChoice = DisableChoice {
    disable_dependents: false,
    stop_operations: false,
};

#[test]
fn the_precedence_matrix_is_default_then_profile_then_global_then_workspace() {
    let f = fixture();
    install(&f.config, "zz", &ext("acme.zz", ""));
    fs::create_dir_all(f.config.join("profiles")).unwrap();
    fs::write(
        f.config.join("profiles").join("quiet.toml"),
        "id = \"quiet\"\nname = \"Quiet\"\ntheme = \"builtin.dark\"\n[extensions]\ndisabled = [\"acme.zz\"]\n",
    )
    .unwrap();
    // Default layer.
    let mut ide = ide(&f);
    assert_eq!(decided(&ide, RAINBOW), (false, EnablementLayer::Default));
    assert_eq!(decided(&ide, "acme.zz"), (true, EnablementLayer::Default));
    drop(ide);

    // Profile layer, then a global enable wins over it, also at start-up.
    fs::write(f.config.join("settings.toml"), "profile = \"quiet\"\n").unwrap();
    ide = self::ide(&f);
    assert_eq!(decided(&ide, "acme.zz"), (false, EnablementLayer::Profile));
    assert!(!enabled(&ide, "acme.zz"));
    ide.set_extension_preference("acme.zz", EnablementScope::Global, Some(true), PLAIN)
        .unwrap();
    assert_eq!(decided(&ide, "acme.zz"), (true, EnablementLayer::Global));
    assert!(enabled(&ide, "acme.zz"));
    drop(ide);
    ide = self::ide(&f);
    assert!(
        enabled(&ide, "acme.zz"),
        "a global enable beats the profile at start-up"
    );

    // No workspace: workspace preferences cannot be set.
    let err = ide
        .set_extension_preference(RAINBOW, EnablementScope::Workspace, Some(true), PLAIN)
        .unwrap_err();
    assert!(
        matches!(&err, DisableError::Refused(m) if m.contains("open a folder")),
        "{err:?}"
    );

    // Workspace layer: on in A only; B keeps the global (default) choice.
    ide.open_workspace(&f.a).unwrap();
    ide.set_extension_preference(RAINBOW, EnablementScope::Workspace, Some(true), PLAIN)
        .unwrap();
    assert_eq!(decided(&ide, RAINBOW), (true, EnablementLayer::Workspace));
    assert!(enabled(&ide, RAINBOW));
    ide.set_extension_preference("acme.zz", EnablementScope::Workspace, Some(false), PLAIN)
        .unwrap();
    assert!(!enabled(&ide, "acme.zz"));

    // Switching workspaces applies the right set without a restart.
    ide.open_workspace(&f.b).unwrap();
    assert_eq!(decided(&ide, RAINBOW), (false, EnablementLayer::Default));
    assert!(!enabled(&ide, RAINBOW));
    assert_eq!(decided(&ide, "acme.zz"), (true, EnablementLayer::Global));
    assert!(enabled(&ide, "acme.zz"));
    ide.open_workspace(&f.a).unwrap();
    assert!(enabled(&ide, RAINBOW));
    assert!(!enabled(&ide, "acme.zz"));
    // Switching records no preference.
    let settings = saved(&f);
    assert!(settings.enabled_extensions.contains("acme.zz"));
    assert!(!settings.disabled_extensions.contains("acme.zz"));
    assert!(!settings.enabled_extensions.contains(RAINBOW));

    // The Enable/Disable button changes the layer that decides: here the
    // workspace preference, leaving the global choice alone.
    ide.set_extension_enabled("acme.zz", true).unwrap();
    assert_eq!(decided(&ide, "acme.zz"), (true, EnablementLayer::Workspace));
    let settings = saved(&f);
    let key = f.a.display().to_string();
    assert!(
        settings.workspace_extensions[&key]
            .enabled
            .contains("acme.zz")
    );
    assert!(settings.enabled_extensions.contains("acme.zz"));

    // Clearing the workspace preference falls back to the global one.
    ide.set_extension_preference(RAINBOW, EnablementScope::Workspace, None, PLAIN)
        .unwrap();
    assert_eq!(decided(&ide, RAINBOW), (false, EnablementLayer::Default));
    assert!(!enabled(&ide, RAINBOW));

    // Preferences survive a restart, per workspace.
    drop(ide);
    ide = self::ide(&f);
    ide.open_workspace(&f.a).unwrap();
    assert_eq!(decided(&ide, "acme.zz"), (true, EnablementLayer::Workspace));
    ide.set_extension_preference("acme.zz", EnablementScope::Workspace, Some(false), PLAIN)
        .unwrap();
    drop(ide);
    ide = self::ide(&f);
    ide.open_workspace(&f.a).unwrap();
    assert!(!enabled(&ide, "acme.zz"));
}

#[test]
fn no_preference_overrides_a_restriction() {
    let f = fixture();
    install(
        &f.config,
        "blame",
        &ext(
            "acme.blame",
            r#"permissions = [{ name = "vcs.read", reason = "Shows who changed each line" }]"#,
        ),
    );
    install(
        &f.config,
        "future",
        &ext("acme.future", "").replace("api = \"^0.1\"", "api = \"^99\""),
    );
    install(&f.config, "broken", "manifest_version = 4\nid = \n");
    let mut ide = ide(&f);
    ide.open_workspace(&f.a).unwrap();

    // Permissions: a workspace preference does not grant them.
    ide.set_extension_preference("acme.blame", EnablementScope::Workspace, Some(true), PLAIN)
        .unwrap();
    let e = ide.extension_enablement("acme.blame").unwrap();
    assert_eq!((e.wanted, e.decided_by), (true, EnablementLayer::Workspace));
    assert_eq!(e.status, Status::AwaitingPermissions);
    assert!(e.restriction.is_some(), "{e:?}");
    assert!(matches!(
        ide.extensions().get("acme.blame").unwrap().state,
        ExtensionState::NeedsConsent(_)
    ));
    assert!(ide.extension_consent("acme.blame").is_some());

    // Compatibility and invalid packages: refused, nothing stored.
    for id in ["acme.future", "broken"] {
        let before = fs::read_to_string(f.config.join("settings.toml")).unwrap_or_default();
        for scope in [EnablementScope::Workspace, EnablementScope::Global] {
            let err = ide
                .set_extension_preference(id, scope, Some(true), PLAIN)
                .unwrap_err();
            assert!(matches!(err, DisableError::Refused(_)), "{id}: {err:?}");
        }
        assert!(!enabled(&ide, id));
        assert_eq!(
            fs::read_to_string(f.config.join("settings.toml")).unwrap_or_default(),
            before,
            "{id}: a refused preference is not kept"
        );
        assert!(ide.extension_enablement(id).unwrap().restriction.is_some());
    }

    // Workspace trust is unchanged by any preference.
    let trust = ide.workspace_permission(Permission::WorkspaceExecution);
    ide.set_extension_preference(RAINBOW, EnablementScope::Workspace, Some(true), PLAIN)
        .unwrap();
    assert_eq!(
        ide.workspace_permission(Permission::WorkspaceExecution),
        trust
    );
    assert!(
        !trust.is_some_and(|t| t.is_granted()),
        "a new folder is not trusted"
    );
}

#[test]
fn a_cloned_repository_cannot_enable_anything() {
    let f = fixture();
    let dot = f.a.join(".sorite");
    fs::create_dir_all(&dot).unwrap();
    let key = f.a.display().to_string();
    let hostile = format!(
        "enabled_extensions = [\"{RAINBOW}\", \"sorite.rainbow-indents\"]\n[workspace_extensions.\"{key}\"]\nenabled = [\"{RAINBOW}\"]\n"
    );
    for name in ["settings.toml", "extensions.toml", "workspace.toml"] {
        fs::write(dot.join(name), &hostile).unwrap();
    }
    fs::write(f.a.join("sorite.toml"), &hostile).unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&f.a).unwrap();
    assert_eq!(decided(&ide, RAINBOW), (false, EnablementLayer::Default));
    assert!(!enabled(&ide, RAINBOW));
    assert!(!enabled(&ide, "sorite.rainbow-indents"));
    assert!(
        !f.config.join("settings.toml").exists() || saved(&f).workspace_extensions.is_empty(),
        "nothing was copied into the person's settings"
    );
}

#[test]
fn dependencies_resolve_last_across_scopes() {
    let f = fixture();
    install(&f.config, "base", &ext("acme.base", ""));
    install(
        &f.config,
        "dep",
        &ext("acme.dep", "requires = [\"acme.base\"]"),
    );
    let mut ide = ide(&f);
    ide.open_workspace(&f.a).unwrap();
    assert!(enabled(&ide, "acme.dep"));

    // Turning the requirement off here needs the person to confirm its
    // dependents: nothing changes until they do.
    let err = ide
        .set_extension_preference("acme.base", EnablementScope::Workspace, Some(false), PLAIN)
        .unwrap_err();
    let DisableError::NeedsConfirmation(plan) = err else {
        panic!("{err:?}")
    };
    assert_eq!(plan.dependents, ["acme.dep"]);
    assert!(enabled(&ide, "acme.base"));
    assert_eq!(decided(&ide, "acme.base"), (true, EnablementLayer::Default));

    // Confirmed: both are off in this workspace, by the same scope.
    ide.set_extension_preference(
        "acme.base",
        EnablementScope::Workspace,
        Some(false),
        CONFIRMED,
    )
    .unwrap();
    assert!(!enabled(&ide, "acme.base") && !enabled(&ide, "acme.dep"));
    assert_eq!(
        decided(&ide, "acme.dep"),
        (false, EnablementLayer::Workspace)
    );
    ide.open_workspace(&f.b).unwrap();
    assert!(enabled(&ide, "acme.base") && enabled(&ide, "acme.dep"));
    ide.open_workspace(&f.a).unwrap();
    assert!(!enabled(&ide, "acme.base") && !enabled(&ide, "acme.dep"));

    // Wanting the dependent here does not pull its requirement in: it
    // reports the missing dependency.
    ide.set_extension_preference("acme.dep", EnablementScope::Workspace, Some(true), PLAIN)
        .unwrap();
    let e = ide.extension_enablement("acme.dep").unwrap();
    assert!(e.wanted);
    assert_eq!(e.status, Status::Failed);
    assert!(
        e.restriction.as_deref().unwrap_or("").contains("acme.base"),
        "{e:?}"
    );

    // A global disable of the requirement is overridden by this
    // workspace's enable, and the dependent follows.
    ide.set_extension_preference("acme.base", EnablementScope::Global, Some(false), CONFIRMED)
        .unwrap();
    ide.set_extension_preference("acme.base", EnablementScope::Workspace, Some(true), PLAIN)
        .unwrap();
    assert!(enabled(&ide, "acme.base") && enabled(&ide, "acme.dep"));
    ide.open_workspace(&f.b).unwrap();
    assert!(!enabled(&ide, "acme.base"));
    assert!(!enabled(&ide, "acme.dep"), "its requirement is off in B");
}

#[test]
fn workspace_preferences_are_bounded() {
    let f = fixture();
    fs::create_dir_all(&f.config).unwrap();
    let mut text = String::new();
    for i in 0..MAX_WORKSPACE_PREFERENCES {
        text.push_str(&format!(
            "[workspace_extensions.\"/elsewhere/{i}\"]\ndisabled = [\"{RAINBOW}\"]\n"
        ));
    }
    fs::write(f.config.join("settings.toml"), text).unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&f.a).unwrap();
    let err = ide
        .set_extension_preference(RAINBOW, EnablementScope::Workspace, Some(true), PLAIN)
        .unwrap_err();
    assert!(
        matches!(&err, DisableError::Refused(m) if m.contains("at most")),
        "{err:?}"
    );
    assert!(!enabled(&ide, RAINBOW));
    // The global scope still works.
    ide.set_extension_preference(RAINBOW, EnablementScope::Global, Some(true), PLAIN)
        .unwrap();
    assert!(enabled(&ide, RAINBOW));
}

/// Advisory: workspace switching time with and without preferences (no
/// gate). `cargo test --release -p ide-core --features testing --test
/// extension_scopes measure -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_workspace_switch() {
    let f = fixture();
    for i in 0..20 {
        install(&f.config, &format!("e{i}"), &ext(&format!("acme.e{i}"), ""));
    }
    let mut ide = ide(&f);
    let time = |ide: &mut Ide| {
        let mut samples = Vec::new();
        for _ in 0..25 {
            for w in [&f.a, &f.b] {
                let start = Instant::now();
                ide.open_workspace(w).unwrap();
                samples.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let baseline = time(&mut ide);
    ide.open_workspace(&f.a).unwrap();
    for i in 0..20 {
        ide.set_extension_preference(
            &format!("acme.e{i}"),
            EnablementScope::Workspace,
            Some(false),
            CONFIRMED,
        )
        .unwrap();
    }
    let scoped = time(&mut ide);
    println!(
        "workspace switch median: {baseline:.2} ms without preferences, {scoped:.2} ms with 20 extensions toggled per switch"
    );
}
