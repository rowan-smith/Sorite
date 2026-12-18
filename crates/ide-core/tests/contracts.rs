//! Phase 3 task 005: versioned capability contracts, manifest migration,
//! unavailable roles, bad ids, disabling an extension with work in flight,
//! and contributed commands' contexts, keys and permissions.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ide_core::commands::CommandState;
use ide_core::config::ConfigPaths;
use ide_core::extensions::ExtensionState;
use ide_core::extensions::contracts::{BindingStatus, LANGUAGE_CONTRACT_VERSION};
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    CancelToken, LanguageProvider, PROVIDER_CONTRACT_VERSION, ProjectDescriptor, ProviderError,
    ProviderId, ProviderRole, WorkspaceSnapshot,
};
use ide_core::{Ide, IdeOptions, ProjectsState};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("a.slow"), "x\n").unwrap();
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn ide_with(f: &Fixture, extra: Vec<String>, providers: Vec<Arc<dyn LanguageProvider>>) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.extra_extensions = extra;
    options.providers = providers;
    Ide::new(options)
}

fn manifest(format: u32, id: &str, body: &str) -> String {
    format!(
        "manifest_version = {format}\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n{body}"
    )
}

/// A project provider that blocks until cancelled (or 30 s).
#[derive(Debug)]
struct Slow {
    id: ProviderId,
    started: Arc<AtomicBool>,
    saw_cancel: Arc<AtomicBool>,
}

impl LanguageProvider for Slow {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn discover_projects(
        &self,
        _: &WorkspaceSnapshot,
        cancel: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        self.started.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if cancel.is_cancelled() {
                self.saw_cancel.store(true, Ordering::SeqCst);
                return Err(ProviderError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(Vec::new())
    }
}

#[test]
fn language_role_contracts_track_the_provider_contract() {
    assert_eq!(LANGUAGE_CONTRACT_VERSION, PROVIDER_CONTRACT_VERSION);
}

#[test]
fn format_3_bindings_and_migrated_format_2_references_reach_the_same_model() {
    let f = fixture();
    let v2 = manifest(
        2,
        "test.old",
        "[[contributes.languages]]\nid = \"oldlang\"\nname = \"Old\"\nextensions = [\"old\"]\nproviders = { project = \"sorite.rust/project\" }\n",
    );
    let v3 = manifest(
        3,
        "test.new",
        "[[contributes.languages]]\nid = \"newlang\"\nname = \"New\"\nextensions = [\"new\"]\n\
         [[contributes.capabilities]]\ncontract = \"sorite.language.project\"\nversion = 3\nprovider = \"sorite.rust/project\"\nlanguages = [\"newlang\"]\n\
         [[contributes.capabilities]]\ncontract = \"sorite.testing\"\nversion = 1\nprovider = \"test.new/tests\"\n\
         [[contributes.capabilities]]\ncontract = \"sorite.future.thing\"\nversion = 1\nprovider = \"test.new/x\"\n",
    );
    // Unusable language bindings drop that language only (as a bad
    // format 2 reference always did), with the reason listed.
    let bad = manifest(
        3,
        "test.bad",
        "[[contributes.languages]]\nid = \"newer\"\nname = \"Newer\"\nextensions = [\"nw\"]\n\
         [[contributes.languages]]\nid = \"missing\"\nname = \"Missing\"\nextensions = [\"ms\"]\n\
         [[contributes.capabilities]]\ncontract = \"sorite.language.debug\"\nversion = 9\nprovider = \"sorite.rust/project\"\nlanguages = [\"newer\"]\n\
         [[contributes.capabilities]]\ncontract = \"sorite.language.tasks\"\nversion = 1\nprovider = \"test.bad/missing\"\nlanguages = [\"missing\"]\n\
         [[contributes.capabilities]]\ncontract = \"sorite.language.project\"\nversion = 1\nprovider = \"sorite.rust/project\"\nlanguages = [\"nobody\"]\n",
    );
    let ide = ide_with(&f, vec![v2, v3, bad], Vec::new());
    for lang in ["newer", "missing"] {
        assert!(
            ide.languages().get(&LanguageId::new(lang)).is_none(),
            "{lang}"
        );
    }
    for id in ["test.old", "test.new"] {
        assert!(ide.extensions().get(id).unwrap().is_active(), "{id}");
    }
    // The old reference and the new binding both give the language its
    // project provider.
    for lang in ["oldlang", "newlang"] {
        let def = ide.languages().get(&LanguageId::new(lang)).expect(lang);
        assert_eq!(
            def.providers.get(ProviderRole::Project).map(|p| p.as_str()),
            Some("sorite.rust/project"),
            "{lang}"
        );
    }
    let status = |contract: &str| {
        ide.capability_states()
            .iter()
            .find(|s| s.binding.contract == contract && s.extension.starts_with("test."))
            .map(|s| s.status.clone())
            .unwrap_or_else(|| panic!("{contract} listed"))
    };
    assert_eq!(status("sorite.language.project"), BindingStatus::Available);
    // An unavailable role is explicit, not an error that drops the extension.
    assert!(
        matches!(status("sorite.testing"), BindingStatus::Unsupported(why) if why.contains("026"))
    );
    assert!(matches!(
        status("sorite.language.debug"),
        BindingStatus::Incompatible(_)
    ));
    assert!(
        matches!(status("sorite.language.tasks"), BindingStatus::Unsupported(why) if why.contains("unknown provider"))
    );
    assert!(
        ide.capability_states().iter().any(|s| s.binding.languages == ["nobody"]
            && matches!(&s.status, BindingStatus::Unsupported(why) if why.contains("same extension"))),
        "a role for a language the extension does not contribute"
    );
    assert!(matches!(
        status("sorite.future.thing"),
        BindingStatus::Unsupported(_)
    ));
    // Migrated format 2 references are listed like format 3 bindings.
    assert!(
        ide.capability_states()
            .iter()
            .any(|s| s.extension == "test.old" && s.binding.languages == ["oldlang"])
    );
}

#[test]
fn duplicate_and_wrong_ids_are_refused_with_a_reason() {
    let f = fixture();
    let cases = [
        (
            "test.dup",
            "[[contributes.commands]]\nid = \"a\"\ntitle = \"A\"\naction = { insert_text = \"a\" }\n[[contributes.commands]]\nid = \"a\"\ntitle = \"B\"\naction = { insert_text = \"b\" }\n",
        ),
        (
            "test.badcontract",
            "[[contributes.capabilities]]\ncontract = \"Testing\"\nversion = 1\nprovider = \"test.x/y\"\n",
        ),
        (
            "test.badprovider",
            "[[contributes.capabilities]]\ncontract = \"sorite.testing\"\nversion = 1\nprovider = \"/usr/bin/run\"\n",
        ),
        (
            "test.badcommand",
            "[[contributes.commands]]\nid = \"Bad Id\"\ntitle = \"A\"\naction = { insert_text = \"a\" }\n",
        ),
    ];
    let manifests: Vec<String> = cases
        .iter()
        .map(|(id, body)| manifest(3, id, body))
        .collect();
    let mut extra = manifests.clone();
    // The same extension twice: the second copy is refused.
    extra.push(manifest(3, "test.ok", ""));
    extra.push(manifest(3, "test.ok", ""));
    let ide = ide_with(&f, extra, Vec::new());
    for record in ide.extensions().records() {
        if record.id.starts_with("test.ok") {
            continue;
        }
        if cases.iter().any(|(id, _)| *id == record.id) || record.id == "bundled" {
            assert!(
                matches!(record.state, ExtensionState::Invalid(_)),
                "{}: {:?}",
                record.id,
                record.state
            );
        }
    }
    let ok: Vec<_> = ide
        .extensions()
        .records()
        .iter()
        .filter(|r| r.id == "test.ok")
        .collect();
    assert_eq!(ok.len(), 2);
    assert!(ok[0].is_active());
    assert!(
        matches!(&ok[1].state, ExtensionState::Invalid(why) if why.contains("already installed"))
    );
}

#[test]
fn disabling_an_extension_cancels_its_work_in_flight_and_drops_its_results() {
    let f = fixture();
    let started = Arc::new(AtomicBool::new(false));
    let saw_cancel = Arc::new(AtomicBool::new(false));
    let slow = Arc::new(Slow {
        id: ProviderId::parse("test.slow/project").unwrap(),
        started: started.clone(),
        saw_cancel: saw_cancel.clone(),
    });
    let extra = vec![manifest(
        3,
        "test.slow",
        "[[contributes.languages]]\nid = \"slow\"\nname = \"Slow\"\nextensions = [\"slow\"]\n\
         [[contributes.capabilities]]\ncontract = \"sorite.language.project\"\nversion = 3\nprovider = \"test.slow/project\"\nlanguages = [\"slow\"]\n",
    )];
    let mut ide = ide_with(&f, extra, vec![slow]);
    ide.open_workspace(&f.root).unwrap();
    ide.request_projects().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !started.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the provider never started");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    // Disable while the provider is running: its call is cancelled and
    // discovery starts again without it.
    let disabled_at = Instant::now();
    ide.set_extension_enabled("test.slow", false).unwrap();
    assert!(
        ide.languages().get(&LanguageId::new("slow")).is_none(),
        "unregistered"
    );
    loop {
        ide.poll(Instant::now());
        let _ = ide.wait_for_background(Duration::from_millis(10));
        if matches!(ide.projects(), ProjectsState::Ready(_)) && saw_cancel.load(Ordering::SeqCst) {
            break;
        }
        assert!(
            disabled_at.elapsed() < Duration::from_secs(10),
            "work in flight was not cancelled: {:?}",
            ide.projects()
        );
    }
    let ProjectsState::Ready(report) = ide.projects().clone() else {
        unreachable!()
    };
    assert!(
        report
            .projects
            .iter()
            .all(|p| p.language.as_str() != "slow")
    );
    assert!(
        ide.capability_states()
            .iter()
            .all(|s| s.extension != "test.slow"),
        "its bindings are gone"
    );
}

#[test]
fn contributed_commands_have_contexts_default_keys_and_permissions() {
    let f = fixture();
    let extra = vec![manifest(
        3,
        "test.cmd",
        "[[contributes.commands]]\nid = \"wrap\"\ntitle = \"Wrap Selection\"\naction = { insert_text = \"[]\" }\n\
         description = \"Wraps the selection.\"\ncategory = \"Edit\"\nicon = \"edit\"\nkey = \"Ctrl+Alt+W\"\n\
         when = [\"selection\"]\nmenus = [\"palette\", \"editorContext\"]\n\
         [[contributes.commands]]\nid = \"clash\"\ntitle = \"Clash\"\naction = { insert_text = \"x\" }\nkey = \"Ctrl+S\"\n",
    )];
    let mut ide = ide_with(&f, extra, Vec::new());
    ide.open_workspace(&f.root).unwrap();
    let command = ide.commands().get("test.cmd/wrap").unwrap().clone();
    assert_eq!(command.meta.category, "Edit");
    assert_eq!(command.meta.description, "Wraps the selection.");
    // `Ctrl` in a manifest is the primary modifier: shown as Cmd on macOS.
    let primary = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    assert_eq!(command.shortcut, Some(format!("{primary}+Alt+W")));
    // A default key that a built-in already uses gives way.
    assert_eq!(ide.commands().get("test.cmd/clash").unwrap().shortcut, None);
    assert_eq!(
        ide.commands().get("file.save").unwrap().shortcut,
        Some(format!("{primary}+S"))
    );

    let doc = ide.open_file(&f.root.join("a.slow")).unwrap();
    let no_selection = CommandState::default();
    let err = ide
        .execute_command_in("test.cmd/wrap", Some(doc), no_selection)
        .unwrap_err();
    assert!(err.contains("select"), "{err}");
    // Without an editor, even a reported selection does not count.
    let selection = CommandState {
        selection: true,
        ..CommandState::default()
    };
    assert!(
        ide.execute_command_in("test.cmd/wrap", None, selection)
            .is_err()
    );
    ide.execute_command_in("test.cmd/wrap", Some(doc), selection)
        .unwrap();
    assert!(ide.document(doc).unwrap().text.text().contains("[]"));

    // Tool commands need trust; the caller cannot claim it.
    let claimed = CommandState {
        trusted: true,
        workspace: true,
        ..CommandState::default()
    };
    let err = ide
        .execute_command_in("tasks.build", None, claimed)
        .unwrap_err();
    assert!(err.contains("trust"), "{err}");
}

/// PF-011: one merged list of provider headers across the language,
/// version control and toolchain probe registries.
#[test]
fn every_provider_family_has_headers() {
    let f = fixture();
    let ide = ide_with(&f, Vec::new(), Vec::new());
    let headers = ide.provider_headers();
    let contracts: std::collections::BTreeSet<String> =
        headers.iter().map(|h| h.contract.to_string()).collect();
    for contract in [
        "sorite.language.provider",
        "sorite.toolchain.probes",
        "sorite.vcs.provider",
    ] {
        assert!(contracts.contains(contract), "{contract}: {contracts:?}");
    }
    let ids: Vec<String> = headers.iter().map(|h| h.id.to_string()).collect();
    assert!(ids.contains(&"sorite.vcs/git".to_owned()), "{ids:?}");
    assert!(ids.contains(&"sorite.toolchains/git".to_owned()), "{ids:?}");
    assert!(ids.contains(&"sorite.rust/project".to_owned()), "{ids:?}");
    assert!(
        headers
            .iter()
            .all(|h| h.target == ide_contracts::wire::ExecutionTarget::Local)
    );
}
