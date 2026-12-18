//! The AI model picker (Phase 3 036): which configured model each purpose
//! uses, chosen by the person and saved in the global settings.
//!
//! Only models the person configured are offered; a route to anything
//! else is refused, and nothing falls back to another model or provider
//! when the chosen one fails. Changing a route rebuilds the AI clients
//! (running requests are cancelled; open previews become stale).

use ide_ai::registry::Purpose;

use crate::Ide;
use crate::invalidations::Invalidation;

/// A configured model, and the purposes routed to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiModelChoice {
    pub provider: String,
    pub model: String,
    /// Purpose labels (`chat`, `edit`, `inline`…) routed to this model.
    pub purposes: Vec<String>,
    /// The provider's key is in the credential store and saved.
    pub key_saved: bool,
    /// The provider's key comes from the credential store.
    pub key_in_store: bool,
}

impl Ide {
    /// Every configured model, with the purposes routed to it. Nothing is
    /// contacted.
    pub fn ai_models(&self) -> Result<Vec<AiModelChoice>, String> {
        let Some(settings) = self.settings().ai.as_ref() else {
            return Ok(Vec::new());
        };
        let config = settings.to_config().map_err(|e| e.to_string())?;
        let stored = settings.stored_key_providers();
        let saved = self.ai_key_names();
        let mut out = Vec::new();
        for provider in &config.providers {
            for model in &provider.models {
                let purposes = config
                    .routes
                    .iter()
                    .filter(|(_, r)| r.provider == provider.id && r.model == model.id)
                    .map(|(p, _)| p.label().to_owned())
                    .collect();
                let id = provider.id.as_str().to_owned();
                out.push(AiModelChoice {
                    key_in_store: stored.contains(&id),
                    key_saved: saved.contains(&id),
                    provider: id,
                    model: model.id.as_str().to_owned(),
                    purposes,
                });
            }
        }
        Ok(out)
    }

    /// Route `purpose` to a configured `provider`'s `model`, and save it.
    pub fn set_ai_route(
        &mut self,
        purpose: &str,
        provider: &str,
        model: &str,
    ) -> Result<(), String> {
        let label = Purpose::from_label(purpose)
            .ok_or_else(|| format!("unknown AI purpose `{purpose}`"))?
            .label();
        let mut settings = self
            .settings()
            .ai
            .clone()
            .ok_or_else(|| "AI is not configured".to_owned())?;
        let config = settings.to_config().map_err(|e| e.to_string())?;
        let known = config
            .providers
            .iter()
            .any(|p| p.id.as_str() == provider && p.models.iter().any(|m| m.id.as_str() == model));
        if !known {
            return Err(format!(
                "`{provider}/{model}` is not a configured model; add it to the AI settings first"
            ));
        }
        settings
            .routes
            .insert(label.to_owned(), format!("{provider}/{model}"));
        let config = settings.to_config().map_err(|e| e.to_string())?;
        // The registry's own checks (a model for agents must support
        // tools; the provider kind is registered), with nothing contacted.
        let check = ide_ai::registry::AiRegistry::with_providers(
            config.clone(),
            ide_ai::registry::default_factory(),
            std::sync::Arc::new(|_| None),
            self.ai().interop_model_providers(),
        )
        .map_err(|e| e.to_string())?;
        check
            .route(Purpose::from_label(label).expect("checked"))
            .map_err(|e| e.to_string())?;
        let mut next = self.settings().clone();
        next.ai = Some(settings);
        next.save(&self.config_paths().settings())
            .map_err(|e| e.to_string())?;
        self.settings = next;
        if self.ai.as_ref().is_some_and(|ai| ai.has_service())
            && let Some(service) = self.ai_mut().service_mut()
        {
            service.set_config(config).map_err(|e| e.to_string())?;
        }
        self.mark(Invalidation::Ai);
        self.mark(Invalidation::Settings {
            keys: vec!["ai".into()],
        });
        self.ai_workbench_sync();
        Ok(())
    }
}
