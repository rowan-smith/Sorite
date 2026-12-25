//! Configured AI providers, their models and per-purpose routing.
//!
//! The registry is built from global user settings only. It never contacts
//! a provider: clients are created on first dispatch and dropped when the
//! configuration changes. A purpose without a route is not configured;
//! nothing falls back to another provider or model.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::endpoint::{Endpoint, Secret, SecretSource};
use crate::model::{ModelCapabilities, Pricing};
use crate::providers::{ModelProviders, ProviderKindId};
use crate::{AiError, AiProvider};
use ide_contracts::wire::Origin;

/// What a request is for. Each purpose is routed separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Purpose {
    Chat,
    Inline,
    Edit,
    Agent,
}

impl Purpose {
    pub const ALL: [Purpose; 4] = [
        Purpose::Chat,
        Purpose::Inline,
        Purpose::Edit,
        Purpose::Agent,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Purpose::Chat => "chat",
            Purpose::Inline => "inline",
            Purpose::Edit => "edit",
            Purpose::Agent => "agent",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.label() == label)
    }
}

/// Lowercase letters, digits, `-`, `_`, `.`; at most 64 bytes.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AiProviderId(String);

impl AiProviderId {
    pub fn new(id: &str) -> Result<Self, AiError> {
        if valid_id(id) {
            Ok(Self(id.to_owned()))
        } else {
            Err(AiError::NotConfigured(format!(
                "invalid provider id `{id}`"
            )))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AiProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Model names are chosen by providers (`gpt-4o-mini`, `llama3.1:8b`), so
/// only length and control characters are checked.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModelId(String);

impl ModelId {
    pub fn new(id: &str) -> Result<Self, AiError> {
        if !id.trim().is_empty() && id.len() <= 128 && !id.chars().any(char::is_control) {
            Ok(Self(id.to_owned()))
        } else {
            Err(AiError::NotConfigured(format!("invalid model id `{id}`")))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ModelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Limits a model accepts; requests are checked against them before
/// dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelLimits {
    pub max_context_chars: usize,
    pub max_output_bytes: usize,
}

impl Default for ModelLimits {
    fn default() -> Self {
        Self {
            max_context_chars: crate::MAX_CONTEXT_CHARS * 2,
            max_output_bytes: 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelConfig {
    pub id: ModelId,
    pub limits: ModelLimits,
    /// What the user configured (or accepted from discovery) for this
    /// model. Nothing is assumed from its name.
    pub capabilities: ModelCapabilities,
    /// Only with prices the user configured; otherwise cost is not shown.
    pub pricing: Option<Pricing>,
}

impl ModelConfig {
    pub fn new(id: ModelId) -> Self {
        Self {
            id,
            limits: ModelLimits::default(),
            capabilities: ModelCapabilities::default(),
            pricing: None,
        }
    }
}

/// The wire kinds of the built-in model-provider entries
/// ([`crate::providers`]). Configuration names a kind by its registered
/// id ([`ProviderKindId`]); this enum is only how the built-in entries
/// tell their own dialects apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    /// The official OpenAI API (Chat Completions streaming).
    OpenAi,
    /// The Anthropic Messages API (streaming).
    Anthropic,
    /// Any server implementing OpenAI Chat Completions streaming.
    OpenAiCompatible,
    /// An OpenAI-compatible server on this machine (Ollama, LM Studio).
    /// Loopback addresses only; Sorite never starts it.
    Local,
}

impl ProviderKind {
    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::OpenAi => "openai",
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::OpenAiCompatible => "openai-compatible",
            ProviderKind::Local => "local",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        [
            ProviderKind::OpenAi,
            ProviderKind::Anthropic,
            ProviderKind::OpenAiCompatible,
            ProviderKind::Local,
        ]
        .into_iter()
        .find(|k| k.label() == label)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub id: AiProviderId,
    /// The registered model-provider kind.
    pub kind: ProviderKindId,
    pub endpoint: Endpoint,
    pub secret: Option<SecretSource>,
    /// Anthropic only: the `anthropic-version` header.
    pub api_version: Option<String>,
    pub models: Vec<ModelConfig>,
}

/// Global AI configuration (never from a workspace).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AiConfig {
    /// The global switch. Off: no request is prepared or sent.
    pub enabled: bool,
    pub providers: Vec<ProviderConfig>,
    pub routes: BTreeMap<Purpose, Route>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Route {
    pub provider: AiProviderId,
    pub model: ModelId,
}

impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.provider, self.model)
    }
}

/// A route after validation, with what the preview and grants need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRoute {
    pub purpose: Purpose,
    pub route: Route,
    pub endpoint: Endpoint,
    pub kind: ProviderKindId,
    /// Where the provider entry came from (built in or an adapter).
    pub origin: Origin,
    pub limits: ModelLimits,
    pub capabilities: ModelCapabilities,
    pub pricing: Option<Pricing>,
    /// The configuration generation this route came from.
    pub generation: u64,
}

/// Creates a provider client. Production uses [`default_factory`]; tests
/// inject mocks and count calls to prove laziness.
pub type ClientFactory = Arc<
    dyn Fn(&ProviderConfig, &ModelId, Option<Secret>) -> Result<Arc<dyn AiProvider>, AiError>
        + Send
        + Sync,
>;

pub fn default_factory() -> ClientFactory {
    factory_for(ModelProviders::built_in())
}

/// A factory that creates clients through the registered entries.
pub fn factory_for(providers: ModelProviders) -> ClientFactory {
    Arc::new(move |config, model, secret| {
        providers.entry(&config.kind)?.create(config, model, secret)
    })
}

/// Looks up a secret by its source name (for example an environment
/// variable). Injected so tests never touch the process environment.
pub type SecretLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct AiRegistry {
    config: AiConfig,
    generation: u64,
    factory: ClientFactory,
    secrets: SecretLookup,
    providers: ModelProviders,
    clients: BTreeMap<Route, Arc<dyn AiProvider>>,
}

impl fmt::Debug for AiRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiRegistry")
            .field("config", &self.config)
            .field("generation", &self.generation)
            .field("clients", &self.clients.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl AiRegistry {
    /// Validate `config`. Creates no client.
    pub fn new(
        config: AiConfig,
        factory: ClientFactory,
        secrets: SecretLookup,
    ) -> Result<Self, AiError> {
        Self::with_providers(config, factory, secrets, ModelProviders::built_in())
    }

    /// With a model-provider registry beyond the built-in kinds.
    pub fn with_providers(
        config: AiConfig,
        factory: ClientFactory,
        secrets: SecretLookup,
        providers: ModelProviders,
    ) -> Result<Self, AiError> {
        validate(&config, &providers)?;
        Ok(Self {
            config,
            generation: 1,
            factory,
            secrets,
            providers,
            clients: BTreeMap::new(),
        })
    }

    /// The registered model-provider kinds.
    pub fn providers(&self) -> &ModelProviders {
        &self.providers
    }

    /// The exact body for `request` on `route`: what the preview shows.
    pub fn body(
        &self,
        route: &ResolvedRoute,
        request: &crate::model::ModelRequest,
    ) -> Result<String, AiError> {
        self.providers.entry(&route.kind)?.body(
            route.route.model.as_str(),
            &route.capabilities,
            request,
        )
    }

    pub fn config(&self) -> &AiConfig {
        &self.config
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    /// Replace the configuration. Clients are dropped and every earlier
    /// route, preview and grant becomes stale.
    pub fn set_config(&mut self, config: AiConfig) -> Result<(), AiError> {
        validate(&config, &self.providers)?;
        self.config = config;
        self.generation += 1;
        self.clients.clear();
        Ok(())
    }

    /// Replace the provider kinds, with the factory that serves them. The
    /// configuration and its generation stay, so routes and previews of
    /// the kinds that did not change stay valid. Returns the kinds that
    /// went off, with the reason; their clients are dropped. A kind that
    /// came back whose configuration is not valid stays off with that
    /// reason instead of failing the others.
    pub fn set_providers(
        &mut self,
        mut providers: ModelProviders,
        factory: ClientFactory,
    ) -> Vec<(ProviderKindId, String)> {
        for config in &self.config.providers {
            if self.providers.get(&config.kind).is_some() {
                continue;
            }
            if let Some(entry) = providers.get(&config.kind)
                && let Err(why) = entry.validate(config)
            {
                providers.set_off(&config.kind, Some(why.to_string()));
            }
        }
        let gone: Vec<_> = self
            .providers
            .kinds()
            .into_iter()
            .filter(|kind| self.providers.get(kind).is_some())
            .filter_map(|kind| {
                let why = match (providers.off_reason(&kind), providers.get(&kind)) {
                    (Some(why), _) => why.to_owned(),
                    (None, None) => "it is no longer registered".to_owned(),
                    (None, Some(_)) => return None,
                };
                Some((kind, why))
            })
            .collect();
        self.providers = providers;
        self.factory = factory;
        let kept: Vec<Route> = self
            .clients
            .keys()
            .filter(|route| {
                self.provider(&route.provider)
                    .is_some_and(|p| self.providers.get(&p.kind).is_some())
            })
            .cloned()
            .collect();
        self.clients.retain(|route, _| kept.contains(route));
        gone
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.config.enabled != enabled {
            self.config.enabled = enabled;
            self.generation += 1;
            self.clients.clear();
        }
    }

    /// The route for `purpose`, without contacting anything.
    pub fn route(&self, purpose: Purpose) -> Result<ResolvedRoute, AiError> {
        self.route_to(purpose, None)
    }

    /// The route for `purpose` to `chosen`, a configured model the person
    /// picked (a conversation's model), or the purpose's route when `None`.
    /// Only configured models resolve; nothing falls back to another one.
    pub fn route_to(
        &self,
        purpose: Purpose,
        chosen: Option<&Route>,
    ) -> Result<ResolvedRoute, AiError> {
        if !self.config.enabled {
            return Err(AiError::Disabled);
        }
        let route = match chosen {
            Some(route) => route,
            None => self.config.routes.get(&purpose).ok_or_else(|| {
                AiError::NotConfigured(format!("no model is configured for {}", purpose.label()))
            })?,
        };
        let (provider, model) = self
            .lookup(route)
            .ok_or_else(|| AiError::NotConfigured(format!("{route} is not a configured model")))?;
        if purpose == Purpose::Agent && !model.capabilities.tools {
            return Err(AiError::NotConfigured(format!(
                "{route} is routed to agent but is not configured for tool calls"
            )));
        }
        Ok(ResolvedRoute {
            purpose,
            route: route.clone(),
            endpoint: provider.endpoint.clone(),
            kind: provider.kind.clone(),
            origin: self
                .providers
                .get(&provider.kind)
                .map_or(Origin::BuiltIn, |e| e.origin()),
            limits: model.limits,
            capabilities: model.capabilities,
            pricing: model.pricing.clone(),
            generation: self.generation,
        })
    }

    /// The client for a route, created on first use.
    pub fn client(&mut self, route: &ResolvedRoute) -> Result<Arc<dyn AiProvider>, AiError> {
        if !self.config.enabled {
            return Err(AiError::Disabled);
        }
        if route.generation != self.generation {
            return Err(AiError::Stale("the AI configuration changed".into()));
        }
        self.providers.entry(&route.kind)?;
        if let Some(client) = self.clients.get(&route.route) {
            return Ok(Arc::clone(client));
        }
        let (provider, model) = self.lookup(&route.route).expect("validated");
        let secret = provider
            .secret
            .as_ref()
            .map(|source| source.resolve(&*self.secrets))
            .transpose()?;
        let client = (self.factory)(provider, &model.id, secret)?;
        self.clients
            .insert(route.route.clone(), Arc::clone(&client));
        Ok(client)
    }

    /// The provider configuration, for an explicit model-catalog request.
    pub fn provider(&self, id: &AiProviderId) -> Option<&ProviderConfig> {
        self.config.providers.iter().find(|p| p.id == *id)
    }

    /// Resolve a provider's secret (for an explicit catalog request).
    pub fn provider_secret(&self, provider: &ProviderConfig) -> Result<Option<Secret>, AiError> {
        provider
            .secret
            .as_ref()
            .map(|source| source.resolve(&*self.secrets))
            .transpose()
    }

    /// Clients created so far (tests: nothing is created eagerly).
    pub fn client_count(&self) -> usize {
        self.clients.len()
    }

    fn lookup(&self, route: &Route) -> Option<(&ProviderConfig, &ModelConfig)> {
        let provider = self
            .config
            .providers
            .iter()
            .find(|p| p.id == route.provider)?;
        let model = provider.models.iter().find(|m| m.id == route.model)?;
        Some((provider, model))
    }
}

fn validate(config: &AiConfig, providers: &ModelProviders) -> Result<(), AiError> {
    for (i, provider) in config.providers.iter().enumerate() {
        if config.providers[..i].iter().any(|p| p.id == provider.id) {
            return Err(AiError::NotConfigured(format!(
                "provider `{}` is listed twice",
                provider.id
            )));
        }
        if provider.models.is_empty() {
            return Err(AiError::NotConfigured(format!(
                "provider `{}` lists no models",
                provider.id
            )));
        }
        // A kind that is turned off (EM-011) keeps its configuration; its
        // routes are refused when used, and the other providers work.
        if providers.off_reason(&provider.kind).is_some() {
            continue;
        }
        providers
            .entry(&provider.kind)
            .map_err(|e| AiError::NotConfigured(format!("provider `{}`: {e}", provider.id)))?
            .validate(provider)?;
    }
    for (purpose, route) in &config.routes {
        let provider = config
            .providers
            .iter()
            .find(|p| p.id == route.provider)
            .ok_or_else(|| {
                AiError::NotConfigured(format!(
                    "{} route names unknown provider `{}`",
                    purpose.label(),
                    route.provider
                ))
            })?;
        if !provider.models.iter().any(|m| m.id == route.model) {
            return Err(AiError::NotConfigured(format!(
                "{} route names model `{}`, which `{}` does not list",
                purpose.label(),
                route.model,
                route.provider
            )));
        }
    }
    Ok(())
}
