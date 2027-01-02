//! The platform host's side of extensions (PF-013): installation records
//! and grants in the user's configuration, the workspace grants are read
//! for, consent, and activation events.
//!
//! Extensions are declarative (Tier 0): activating one registers its
//! behaviour into the core's registries ([`Ide::rebuild_contributions`]),
//! deactivating it (disable, lost consent, a failed update) removes
//! everything it registered. Activation runs on opening a document, a
//! change of workspace folders, invoking an extension's command or asking
//! for a view's data: never on the typing path.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

use ide_extensions::{ActivationEvent, ConsentRequest};

use super::Ide;
use crate::access::{AccessClass, CallContext, Caller, Confirmation, Request, reason};
use crate::invalidations::{Invalidation, RegistryKind};

/// Names a `*` pattern is compared with, per folder.
const MAX_LISTED: usize = 512;

/// Project kinds one discovery report wakes or reports (EM-007).
pub const MAX_PROJECT_KINDS: usize = 64;

/// Activation facts for recommendations (EM-007 amendment, read by
/// P4-035): data only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivationFacts {
    /// Project kinds (language ids) the last discovery reported.
    pub project_kinds: BTreeSet<String>,
    /// Full ids of the service kinds that answered in this session.
    pub service_kinds: BTreeSet<String>,
    /// Extensions that declare an event for one of those kinds.
    pub declared: Vec<ActivationFact>,
}

/// One extension declaring an event a present kind fires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationFact {
    pub event: String,
    pub extension: String,
    pub status: ide_extensions::Status,
}

/// What a service kind's first answer fires: its full id, then its name.
fn service_events(kind: &str) -> impl Iterator<Item = ActivationEvent> + use<> {
    let name = kind.split_once('/').map(|(_, n)| n.to_owned());
    std::iter::once(kind.to_owned())
        .chain(name)
        .map(ActivationEvent::ServiceKind)
}

impl Ide {
    /// The Extensions view for `query` (EM-004): rows, chip counts and the
    /// parsed query, built now from the registry and never kept, so
    /// nothing is computed while no view is open. Frontends refetch on
    /// `Invalidation::Extensions` and render it as is.
    pub fn extensions_view(&self, query: &str) -> ide_extensions::ExtensionsView {
        let measured = ide_extensions::ExtensionQuery::parse(query)
            .sort
            .is_measured()
            .then(|| self.extensions_measured())
            .flatten();
        ide_extensions::ExtensionsView::build_measured(&self.extensions, query, measured.as_ref())
    }

    /// One extension's details (EM-004), or `None` for an unknown id.
    pub fn extension_details(&self, id: &str) -> Option<ide_extensions::ExtensionDetails> {
        ide_extensions::ExtensionDetails::build(&self.extensions, id)
    }

    /// The key grants are stored under for the open workspace: its saved
    /// definition, else its first folder; empty with no folder.
    pub(crate) fn extension_workspace_key(&self) -> String {
        self.definition
            .as_deref()
            .or_else(|| self.roots.first().map(|r| r.root()))
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    }

    /// Persist installation records and grants after they changed.
    pub(crate) fn save_extension_identity(&mut self) {
        let installs = self.paths.extension_installs();
        let grants = self.paths.extension_grants();
        if let Err(err) = self.extensions.installations_mut().save(&installs) {
            self.notices.push(crate::Notice::Warning(format!(
                "could not save extension installations: {err}"
            )));
        }
        if let Err(err) = self.extensions.grants_mut().save(&grants) {
            self.notices.push(crate::Notice::Warning(format!(
                "could not save extension permissions: {err}"
            )));
        }
    }

    /// Inspectors and listing providers of disabled modules go (EM-008).
    pub(crate) fn artifacts_follow_extensions(&mut self) {
        let disabled: BTreeSet<String> = self
            .extensions
            .records()
            .iter()
            .filter(|r| !r.is_enabled())
            .map(|r| r.id.clone())
            .collect();
        self.artifacts.set_disabled_modules(disabled);
    }

    /// Everything listed or registered from extensions changed: rebuild and
    /// tell frontends.
    pub(crate) fn extensions_changed(&mut self) {
        let started = Instant::now();
        self.rebuild_contributions();
        self.artifacts_follow_extensions();
        // Version control providers of extensions that are off go, and
        // those of enabled ones come back (EM-009).
        self.vcs_bind_providers();
        // So do the services they declare (DS-002).
        self.services_follow_extensions();
        // Model provider kinds follow their extensions, and the AI switch
        // follows Sorite AI (EM-011).
        self.ai_bind_model_providers();
        self.ai_follow_enablement();
        self.ai_workbench_sync();
        self.markers_sync();
        self.api_contracts_sync();
        self.architecture_sync();
        self.injection_sync();
        self.components_sync();
        self.test_lab_sync();
        self.data_tools_sync();
        self.regex_play_sync();
        self.binary_explorer_sync();
        self.memory_layout_sync();
        self.crash_lab_sync();
        self.code_health_sync();
        self.documentation_checks_sync();
        self.css_explorer_sync();
        self.accessibility_sync();
        self.gherkin_sync();
        self.localization_sync();
        self.migrations_sync();
        self.snapshots_sync();
        self.build_detective_sync();
        self.generated_code_sync();
        self.hex_view_sync();
        self.json_schema_sync();
        self.schedules_sync();
        self.smart_paste_sync();
        self.scratchpads_sync();
        self.clipboard_history_sync();
        self.ignore_files_sync();
        self.image_files_sync();
        self.font_files_sync();
        self.file_templates_sync();
        self.tables_sync();
        self.bookmarks_sync();
        self.toolchains_deactivate_unowned();
        // What a disabled, invalid or ungranted extension registered on
        // screen goes with it (its views, tab types and status items).
        let gone: Vec<String> = self
            .extensions
            .records()
            .iter()
            .filter(|r| !r.is_enabled())
            .map(|r| r.id.clone())
            .collect();
        for id in gone {
            if let Ok(id) = ide_contracts::ExtensionId::parse(&id) {
                self.unregister_presentation_of(&ide_contracts::Origin::Extension { id });
            }
        }
        // A language that just became available may be one an open
        // document already uses: wake its extension as opening it would.
        let open: std::collections::BTreeSet<String> = self
            .documents
            .values()
            .map(|d| d.language.to_string())
            .collect();
        let before = self.behaviour_snapshot();
        for language in open {
            self.extensions
                .activate(&ActivationEvent::Language(language), None);
        }
        // Only behaviour needs registering again (EM-007): languages and
        // their providers are already registered from detection data.
        if self.extensions.active_behaviour() != before {
            self.rebuild_contributions();
        }
        self.extensions.time_activations(started.elapsed());
        self.mark(Invalidation::Extensions);
        self.mark(Invalidation::Registry {
            registry: RegistryKind::Capabilities,
        });
    }

    /// Wake the inactive extensions `event` names (with their
    /// requirements) and register their behaviour. `only` limits it to one
    /// extension. Returns whether any woke.
    pub(crate) fn activate_extensions(
        &mut self,
        event: &ActivationEvent,
        only: Option<&str>,
    ) -> bool {
        let started = Instant::now();
        let before = self.behaviour_snapshot();
        let woke = self.extensions.activate(event, only);
        if woke.is_empty() {
            return false;
        }
        log::info!("activated {} on {}", woke.join(", "), event.name());
        if self.only_model_bindings(&woke) {
            // Model provider kinds (EM-011) register nothing the full
            // rebuild owns (no languages, adapters, decorations, commands
            // or themes): refresh only the capability states, so the AI
            // workbench's first use restarts no discovery and rebuilds no
            // registries.
            let contributions = self.extensions.active_contributions();
            self.capability_states = self.capability_states_of(&contributions);
            self.ai_bind_model_providers();
            self.extensions.time_activations(started.elapsed());
            self.mark(Invalidation::Extensions);
            self.mark(Invalidation::Registry {
                registry: RegistryKind::Capabilities,
            });
            return true;
        }
        self.extensions_woke(&before, started);
        true
    }

    /// Every woken extension's behaviour is `sorite.ai.models` bindings
    /// (or none).
    fn only_model_bindings(&self, woke: &[String]) -> bool {
        woke.iter().all(|id| {
            self.extensions
                .get(id)
                .and_then(|r| r.manifest.as_ref())
                .is_some_and(|m| {
                    m.contributes.adapters.is_empty()
                        && m.contributes.decorations.is_empty()
                        && m.contributes.commands.is_empty()
                        && m.contributes.languages.is_empty()
                        && m.contributes.themes.is_empty()
                        && m.contributes.keymaps.is_empty()
                        && m.contributes.settings.is_empty()
                        && m.contributes
                            .capabilities
                            .iter()
                            .all(|c| c.contract == crate::ai_providers::MODELS_CONTRACT)
                })
        })
    }

    fn behaviour_snapshot(&self) -> Vec<String> {
        self.extensions
            .active_behaviour()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// After an activation: rebuild the registries only when it registered
    /// behaviour. A language extension's languages and providers are
    /// detection data, already registered while it was inactive, so
    /// waking one only changes its status (EM-007: no start-up work moved
    /// onto the first file).
    fn extensions_woke(&mut self, before: &[String], started: Instant) {
        if self.extensions.active_behaviour() != before {
            self.extensions_changed();
        } else {
            self.extensions.time_activations(started.elapsed());
            self.mark(Invalidation::Extensions);
        }
    }

    /// Project discovery reported projects of these kinds (their language
    /// ids): wake the enabled, inactive extensions that declare
    /// `onProject:<kind>` (EM-007). The kinds come from providers that are
    /// detection data (language bindings, registered whether or not their
    /// extension is active), so an activation never changes what
    /// discovery reports and cannot trigger itself; the registry still
    /// refuses an extension caused by its own requirement's activation.
    /// Disabled extensions are never woken. Bounded: one pass over the
    /// records per kind, at most [`MAX_PROJECT_KINDS`] kinds.
    pub(crate) fn extensions_projects_found(&mut self, kinds: &BTreeSet<String>) {
        self.extensions_wake(
            kinds
                .iter()
                .take(MAX_PROJECT_KINDS)
                .map(|k| ActivationEvent::Project(k.clone())),
            "project discovery",
        );
    }

    /// Services of these kinds answered for the first time: wake the
    /// extensions that declare `onServiceKind` for one, by its full id or
    /// its name (DS-002).
    pub(crate) fn extensions_services_found(&mut self, kinds: &[String]) {
        let events: Vec<ActivationEvent> = kinds
            .iter()
            .take(MAX_PROJECT_KINDS)
            .flat_map(|k| service_events(k))
            .collect();
        self.extensions_wake(events, "a service");
    }

    fn extensions_wake(&mut self, events: impl IntoIterator<Item = ActivationEvent>, on: &str) {
        let started = Instant::now();
        let before = self.behaviour_snapshot();
        let mut woke = Vec::new();
        for event in events {
            let (now, refused) = self
                .extensions
                .activate_caused(&event, None, &BTreeSet::new());
            for id in refused {
                self.notices.push(crate::Notice::Warning(format!(
                    "{id}: not activated on {}: it would activate itself",
                    event.name()
                )));
            }
            woke.extend(now);
        }
        if !woke.is_empty() {
            log::info!("activated {} on {on}", woke.join(", "));
            self.extensions_woke(&before, started);
        }
    }

    /// The bounded activation facts P4-035 recommendations read (EM-007
    /// amendment): the project kinds discovery reported and, for each,
    /// the extensions whose manifests declare `onProject` for it, with
    /// their status. Reading them activates nothing and grants nothing.
    pub fn extension_activation_facts(&self) -> ActivationFacts {
        let mut project_kinds = BTreeSet::new();
        if let crate::ProjectsState::Ready(report) = &self.projects {
            project_kinds.extend(
                report
                    .projects
                    .iter()
                    .map(|p| p.language.as_str().to_owned())
                    .take(MAX_PROJECT_KINDS),
            );
        }
        let service_kinds = self.services_reported().clone();
        let mut declared = Vec::new();
        let events = project_kinds
            .iter()
            .map(|k| ActivationEvent::Project(k.clone()))
            .chain(service_kinds.iter().flat_map(|k| service_events(k)));
        for event in events {
            for record in self.extensions.records() {
                if record
                    .manifest
                    .as_ref()
                    .is_some_and(|m| m.activation.contains(&event))
                {
                    declared.push(ActivationFact {
                        event: event.name(),
                        extension: record.id.clone(),
                        status: record.status().status,
                    });
                }
            }
        }
        ActivationFacts {
            project_kinds,
            service_kinds,
            declared,
        }
    }

    /// The workspace folders changed: read grants for the new workspace
    /// and wake extensions whose `onWorkspaceContains` path now exists
    /// (a bounded check of names, not a scan).
    pub(crate) fn extensions_roots_changed(&mut self) {
        let key = self.extension_workspace_key();
        let generation = self.extensions.generation();
        self.extensions.set_workspace(&key);
        self.suggestions_roots_changed();
        self.guidance_roots_changed();
        // The new workspace's enablement preferences (EM-012).
        self.apply_enablement_scopes();
        let regranted = self.extensions.generation() != generation;
        let started = Instant::now();
        let before = self.behaviour_snapshot();
        let mut changed = false;
        for path in self.extensions.pending_workspace_paths() {
            let found = self.roots.iter().any(|r| contains(r.root(), &path));
            if found {
                let woke = self
                    .extensions
                    .activate(&ActivationEvent::WorkspaceContains(path.clone()), None);
                changed |= !woke.is_empty();
            }
        }
        if regranted {
            self.extensions_changed();
        } else if changed {
            self.extensions_woke(&before, started);
        }
    }

    /// What enabling `id` asks the user to approve in this workspace, if
    /// anything (its permissions with the manifest's reasons).
    pub fn extension_consent(&self, id: &str) -> Option<ConsentRequest> {
        self.extensions.consent_request(id)
    }

    /// What a built-in extension asks before it may start the programs it
    /// declares, when they are installed. It works without them, so only
    /// the person's own wish leads here, never enabling it.
    pub fn extension_program_consent(&self, id: &str) -> Option<ConsentRequest> {
        let request = self.extensions.program_request(id)?;
        let mut found = self.extension_adapters(id).into_iter();
        found.any(|a| a.program.is_ok()).then_some(request)
    }

    fn asked_of(&self, id: &str) -> Option<ConsentRequest> {
        self.extension_consent(id)
            .or_else(|| self.extension_program_consent(id))
    }

    /// The operation a confirmation of granting `id`'s permissions names:
    /// the installation and, when it declares adapters, the programs and
    /// launch configurations the prompt showed, so approving one program
    /// never approves another that replaced it meanwhile (PF-014).
    pub fn extension_grant_key(&self, request: &ConsentRequest) -> String {
        let adapters: Vec<String> = self
            .extension_adapters(&request.extension)
            .iter()
            .map(|d| {
                format!(
                    "{}={}|{}|{}",
                    d.adapter,
                    d.program
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                    d.identity.as_deref().unwrap_or(""),
                    d.launch
                )
            })
            .collect();
        if adapters.is_empty() {
            format!("extension.grant:{}", request.install.key())
        } else {
            format!(
                "extension.grant:{}:{}",
                request.install.key(),
                adapters.join(";")
            )
        }
    }

    /// Grant `id` what it asks for in this workspace. `confirmed` is the
    /// frontend host's flag that the user approved [`Ide::extension_consent`]
    /// in its own native prompt (never web content).
    pub fn grant_extension(&mut self, id: &str, confirmed: bool) -> Result<(), String> {
        let cx = crate::access::user();
        let confirmation = match (confirmed, self.asked_of(id)) {
            (true, Some(request)) => {
                let key = self.extension_grant_key(&request);
                Some(self.confirm_for_user(&cx, &key, None))
            }
            _ => None,
        };
        self.grant_extension_as(&cx, id, confirmation)
    }

    /// [`Ide::grant_extension`] for `cx` with the user's confirmation. Only
    /// the person can grant: an extension or agent in the chain cannot,
    /// whatever it holds.
    pub fn grant_extension_as(
        &mut self,
        cx: &CallContext,
        id: &str,
        confirmation: Option<Confirmation>,
    ) -> Result<(), String> {
        let request = self
            .asked_of(id)
            .ok_or_else(|| format!("`{id}` asks for nothing that is not granted"))?;
        if cx.chain().any(|c| *c != Caller::User) {
            return Err("only you can grant an extension's permissions".into());
        }
        if confirmation.is_none() {
            return Err(format!(
                "enabling {} needs your approval of its permissions",
                request.name
            ));
        }
        // The programs are resolved again: what is approved is what the
        // confirmation named, or nothing.
        let disclosures = self.extension_adapters(&request.extension);
        let key = self.extension_grant_key(&request);
        self.check_confirmed(cx, Request::new(AccessClass::Command), &key, confirmation)
            .map_err(|e| reason(&e))?;
        self.extensions.grant(&request.install)?;
        self.approve_adapters(&request.install, &disclosures);
        self.save_extension_identity();
        self.extensions_changed();
        Ok(())
    }

    /// Withdraw what `id` was granted in this workspace; it stops until
    /// the user approves again. A built-in extension only stops using the
    /// programs it declares.
    pub fn revoke_extension(&mut self, id: &str) -> Result<(), String> {
        let install = self
            .extensions
            .records()
            .iter()
            .find(|r| r.id == id && (!r.is_built_in() || !self.extension_adapters(id).is_empty()))
            .and_then(|r| r.install.clone())
            .ok_or_else(|| format!("`{id}` is not an installed extension"))?;
        self.extensions.revoke(&install);
        self.save_extension_identity();
        self.extensions_changed();
        Ok(())
    }
}

/// Whether `root` contains `path` (its last segment may use `*`).
pub(crate) fn contains(root: &Path, path: &str) -> bool {
    let (parent, name) = match path.rsplit_once('/') {
        Some((parent, name)) => (root.join(parent), name),
        None => (root.to_path_buf(), path),
    };
    if !name.contains('*') {
        return parent.join(name).exists();
    }
    let Ok(entries) = std::fs::read_dir(&parent) else {
        return false;
    };
    entries
        .filter_map(Result::ok)
        .take(MAX_LISTED)
        .any(|e| ide_extensions::activation::name_matches(name, &e.file_name().to_string_lossy()))
}
