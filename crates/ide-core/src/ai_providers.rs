//! AI as extensions (EM-011, ADR 0082).
//!
//! - **Sorite AI** (`sorite.ai`) is a bundled, data-only extension whose
//!   enablement is the global AI switch. The AI engine, host, agent
//!   sessions and store stay compiled in; with the extension disabled none
//!   of them is reachable, and the AI host unregisters what it contributed
//!   under that id (AW-004). The old `[ai] enabled` key is migrated once
//!   into the extension's enablement and then kept equal to it for readers.
//! - **Model provider kinds** are bundled extensions binding
//!   `sorite.ai.models` to a compiled-in wire format named after
//!   themselves. A kind whose extension is disabled is turned off in the
//!   model provider registry: its providers keep their settings and stored
//!   keys, and a request routed to one is refused before any client is
//!   built, so nothing is sent. Trust comes from the host (bundled source,
//!   own namespace, the table below), never from the manifest.

use ide_ai::providers::ProviderKindId;
use ide_ai::registry::ProviderKind;
use ide_extensions::ExtensionSource;
use ide_extensions::contracts::BindingStatus;

use crate::Ide;

/// The Sorite AI extension.
pub use crate::config::SORITE_AI;
/// The contract model provider kinds bind.
pub const MODELS_CONTRACT: &str = "sorite.ai.models";
/// The surface whose first use wakes Sorite AI and the provider kinds.
pub const AI_SURFACE: &str = "sorite.ai/workbench";

/// Compiled-in wire formats, by the provider id their bundled extension
/// binds.
pub const BOUND_KINDS: &[(&str, ProviderKind)] = &[
    ("sorite.openai/openai", ProviderKind::OpenAi),
    ("sorite.anthropic/anthropic", ProviderKind::Anthropic),
    (
        "sorite.openai-compatible/openai-compatible",
        ProviderKind::OpenAiCompatible,
    ),
    ("sorite.local-models/local", ProviderKind::Local),
];

impl Ide {
    /// Whether the Sorite AI extension is enabled (the AI switch).
    pub(crate) fn sorite_ai_enabled(&self) -> bool {
        self.extensions
            .get(SORITE_AI)
            .is_some_and(|r| r.is_enabled())
    }

    /// The wire formats `extension` binds: a bundled extension binding
    /// `sorite.ai.models` to a compiled-in kind named after itself.
    pub(crate) fn ai_kinds_of(&self, extension: &str) -> Vec<ProviderKind> {
        let Some(record) = self.extensions.get(extension) else {
            return Vec::new();
        };
        let Some(manifest) = record.manifest.as_ref() else {
            return Vec::new();
        };
        if record.source != ExtensionSource::Bundled {
            return Vec::new();
        }
        manifest
            .declared_capability_bindings()
            .into_iter()
            .filter(|b| b.contract == MODELS_CONTRACT && b.status() == BindingStatus::Available)
            .filter(|b| {
                b.provider
                    .split_once('/')
                    .is_some_and(|(owner, _)| owner == extension)
            })
            .filter_map(|b| {
                BOUND_KINDS
                    .iter()
                    .find(|(bound, _)| *bound == b.provider)
                    .map(|(_, kind)| *kind)
            })
            .collect()
    }

    /// Why the binding of `provider` by `extension` to `sorite.ai.models`
    /// is unavailable, if it is.
    pub(crate) fn ai_models_binding_problem(
        &self,
        extension: &str,
        provider: &str,
    ) -> Option<String> {
        let own = provider
            .split_once('/')
            .is_some_and(|(owner, _)| owner == extension);
        if !own {
            return Some("a model provider kind is bound by its own extension".into());
        }
        if !BOUND_KINDS.iter().any(|(bound, _)| *bound == provider) {
            return Some(format!("unknown model provider kind `{provider}`"));
        }
        None
    }

    /// Admit the kinds whose extension is enabled (and requirement met)
    /// and turn the rest off, from [`Ide::extensions_changed`] and at
    /// start-up. A change drops the AI service (running requests are
    /// cancelled) so the next request is built from the new set.
    pub(crate) fn ai_bind_model_providers(&mut self) {
        let mut admitted = Vec::new();
        for record in self.extensions.records() {
            if record.is_enabled() {
                admitted.extend(self.ai_kinds_of(&record.id));
            }
        }
        let off: Vec<(ProviderKind, String)> = BOUND_KINDS
            .iter()
            .filter(|(_, kind)| !admitted.contains(kind))
            .map(|(bound, kind)| {
                let extension = bound.split_once('/').map_or(*bound, |(e, _)| e);
                (*kind, format!("its extension `{extension}` is disabled"))
            })
            .collect();
        if self.ai.is_none() {
            return;
        }
        self.with_ai(|ai, _| ai.set_kinds_off(&off));
    }

    /// Keep the deprecated `[ai] enabled` equal to Sorite AI's enablement
    /// and, when AI just went off, end everything AI was doing. From
    /// [`Ide::extensions_changed`].
    pub(crate) fn ai_follow_enablement(&mut self) {
        let now = self.sorite_ai_enabled();
        let Some(settings) = self.settings.ai.as_mut() else {
            return;
        };
        if settings.enabled == now {
            return;
        }
        settings.enabled = now;
        if let Some(ai) = self.ai.as_deref_mut() {
            ai.follow_enabled(now);
        }
        if !now {
            self.ai_turned_off();
        }
    }
}

/// The kind id a built-in wire format is registered under.
pub(crate) fn kind_id(kind: ProviderKind) -> ProviderKindId {
    ProviderKindId::from(kind)
}
