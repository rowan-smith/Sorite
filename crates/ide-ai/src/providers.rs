//! The model-provider registry (PF-015, ADR 0056).
//!
//! A model provider is a registered entry keyed by its kind id
//! (`openai`, `anthropic`, `openai-compatible`, `local` are built in). An
//! entry validates a configured provider, renders the exact request body
//! the preview shows, creates the client on first dispatch and, if it can,
//! lists the models the provider offers. Nothing in the service or the
//! core branches on which kind a provider is; a new wire format is a
//! registration, never an edit to a factory.
//!
//! An entry registered by an interoperability adapter carries
//! [`Origin::External`]. It is held to the same rules as a built-in entry:
//! configured only from global settings, previewed and sealed before any
//! request, sent only under a grant for its endpoint.

use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use ide_contracts::wire::Origin;

use crate::catalog::Catalog;
use crate::endpoint::Secret;
use crate::model::{ModelCapabilities, ModelRequest};
use crate::openai::Timeouts;
use crate::registry::{ModelId, ProviderConfig, ProviderKind};
use crate::{AiError, AiProvider, AnthropicProvider, CancelToken, OpenAiCompatibleProvider};

/// Most model-provider entries, built-in ones included.
pub const MAX_MODEL_PROVIDERS: usize = 32;

/// The id a provider entry is registered under; what `kind` names in the
/// settings. Lowercase letters, digits, `-`, `_`, `.`; at most 64 bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProviderKindId(Cow<'static, str>);

impl ProviderKindId {
    pub fn new(id: &str) -> Result<Self, AiError> {
        let valid = !id.is_empty()
            && id.len() <= 64
            && id.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.')
            });
        if valid {
            Ok(Self(Cow::Owned(id.to_owned())))
        } else {
            Err(AiError::NotConfigured(format!(
                "invalid provider kind `{id}`"
            )))
        }
    }

    pub const fn built_in(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The same as [`ProviderKindId::as_str`]; the settings word.
    pub fn label(&self) -> &str {
        &self.0
    }

    /// The built-in wire kind this id names, if it names one.
    pub fn built_in_kind(&self) -> Option<ProviderKind> {
        ProviderKind::from_label(self.as_str())
    }
}

impl fmt::Display for ProviderKindId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<ProviderKind> for ProviderKindId {
    fn from(kind: ProviderKind) -> Self {
        Self::built_in(kind.label())
    }
}

impl PartialEq<ProviderKind> for ProviderKindId {
    fn eq(&self, other: &ProviderKind) -> bool {
        self.as_str() == other.label()
    }
}

/// One registered model-provider kind.
pub trait ModelProviderEntry: Send + Sync {
    fn kind(&self) -> ProviderKindId;

    /// Shown in settings and previews.
    fn display_name(&self) -> &str;

    fn origin(&self) -> Origin {
        Origin::BuiltIn
    }

    /// Checks a configured provider of this kind (endpoint rules, secret,
    /// required model limits). Runs when the configuration is loaded.
    fn validate(&self, config: &ProviderConfig) -> Result<(), AiError>;

    /// The exact request body for `request` to `model`: what the preview
    /// shows and the approval seals.
    fn body(
        &self,
        model: &str,
        capabilities: &ModelCapabilities,
        request: &ModelRequest,
    ) -> Result<String, AiError>;

    /// The client, created on the first dispatch of a route.
    fn create(
        &self,
        config: &ProviderConfig,
        model: &ModelId,
        secret: Option<Secret>,
    ) -> Result<Arc<dyn AiProvider>, AiError>;

    /// The models the provider offers, on an explicit user request.
    fn list_models(
        &self,
        _config: &ProviderConfig,
        _secret: Option<&Secret>,
        _timeouts: Timeouts,
        _cancel: &CancelToken,
    ) -> Result<Catalog, AiError> {
        Err(AiError::NotConfigured(format!(
            "{} does not list its models",
            self.display_name()
        )))
    }
}

/// Why an entry was not registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderRegisterError {
    Duplicate(String),
    /// Only built-in entries may use the built-in kind words.
    Reserved(String),
    Full,
}

impl fmt::Display for ProviderRegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderRegisterError::Duplicate(k) => write!(f, "provider kind `{k}` is registered"),
            ProviderRegisterError::Reserved(k) => write!(f, "provider kind `{k}` is reserved"),
            ProviderRegisterError::Full => {
                write!(f, "more than {MAX_MODEL_PROVIDERS} provider kinds")
            }
        }
    }
}

/// The registry. Cheap to clone (entries are shared).
#[derive(Clone)]
pub struct ModelProviders {
    entries: Vec<Arc<dyn ModelProviderEntry>>,
    /// Kinds that are registered but turned off (their extension is
    /// disabled, EM-011), with the reason. A turned-off kind serves
    /// nothing: no body, no client, no request.
    off: Vec<(ProviderKindId, String)>,
}

impl fmt::Debug for ModelProviders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.entries.iter().map(|e| e.kind()))
            .finish()
    }
}

impl Default for ModelProviders {
    fn default() -> Self {
        Self::built_in()
    }
}

impl ModelProviders {
    /// The four built-in kinds.
    pub fn built_in() -> Self {
        Self {
            entries: [
                ProviderKind::OpenAi,
                ProviderKind::Anthropic,
                ProviderKind::OpenAiCompatible,
                ProviderKind::Local,
            ]
            .into_iter()
            .map(|kind| Arc::new(BuiltIn(kind)) as Arc<dyn ModelProviderEntry>)
            .collect(),
            off: Vec::new(),
        }
    }

    /// Turn `kind` off with `reason`, or back on with `None`. Returns
    /// whether anything changed.
    pub fn set_off(&mut self, kind: &ProviderKindId, reason: Option<String>) -> bool {
        let before = self.off.clone();
        self.off.retain(|(k, _)| k != kind);
        if let Some(reason) = reason {
            self.off.push((kind.clone(), reason));
        }
        self.off != before
    }

    /// Why `kind` is turned off, if it is.
    pub fn off_reason(&self, kind: &ProviderKindId) -> Option<&str> {
        self.off
            .iter()
            .find(|(k, _)| k == kind)
            .map(|(_, why)| why.as_str())
    }

    pub fn register(
        &mut self,
        entry: Arc<dyn ModelProviderEntry>,
    ) -> Result<(), ProviderRegisterError> {
        let kind = entry.kind();
        if kind.built_in_kind().is_some() && entry.origin() != Origin::BuiltIn {
            return Err(ProviderRegisterError::Reserved(kind.to_string()));
        }
        if self.entries.iter().any(|e| e.kind() == kind) {
            return Err(ProviderRegisterError::Duplicate(kind.to_string()));
        }
        if self.entries.len() >= MAX_MODEL_PROVIDERS {
            return Err(ProviderRegisterError::Full);
        }
        self.entries.push(entry);
        Ok(())
    }

    /// Remove an entry that is not built in.
    pub fn unregister(&mut self, kind: &ProviderKindId) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|e| e.kind() != *kind || e.origin() == Origin::BuiltIn);
        self.entries.len() != before
    }

    /// The entry for `kind`; none while it is turned off.
    pub fn get(&self, kind: &ProviderKindId) -> Option<&Arc<dyn ModelProviderEntry>> {
        if self.off_reason(kind).is_some() {
            return None;
        }
        self.entries.iter().find(|e| e.kind() == *kind)
    }

    /// The entry for `kind`, or why there is none.
    pub fn entry(&self, kind: &ProviderKindId) -> Result<&Arc<dyn ModelProviderEntry>, AiError> {
        if let Some(why) = self.off_reason(kind) {
            return Err(AiError::NotConfigured(format!(
                "provider kind `{kind}` is off: {why}"
            )));
        }
        self.get(kind).ok_or_else(|| {
            AiError::NotConfigured(format!(
                "unknown kind `{kind}` (registered: {})",
                self.kinds()
                    .iter()
                    .map(ProviderKindId::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
    }

    pub fn kinds(&self) -> Vec<ProviderKindId> {
        self.entries.iter().map(|e| e.kind()).collect()
    }
}

/// The built-in kinds: the existing OpenAI-compatible and Anthropic
/// clients, unchanged.
struct BuiltIn(ProviderKind);

impl ModelProviderEntry for BuiltIn {
    fn kind(&self) -> ProviderKindId {
        self.0.into()
    }

    fn display_name(&self) -> &str {
        match self.0 {
            ProviderKind::OpenAi => "OpenAI",
            ProviderKind::Anthropic => "Anthropic",
            ProviderKind::OpenAiCompatible => "OpenAI-compatible",
            ProviderKind::Local => "Local server",
        }
    }

    fn validate(&self, provider: &ProviderConfig) -> Result<(), AiError> {
        match self.0 {
            ProviderKind::Local if !provider.endpoint.is_loopback() => {
                return Err(AiError::NotConfigured(format!(
                    "provider `{}` is local but `{}` is not a loopback address",
                    provider.id, provider.endpoint
                )));
            }
            ProviderKind::OpenAi | ProviderKind::Anthropic if provider.secret.is_none() => {
                return Err(AiError::NotConfigured(format!(
                    "provider `{}` ({}) needs api_key_env or api_key_store",
                    provider.id,
                    self.0.label()
                )));
            }
            ProviderKind::Anthropic => {
                if let Some(model) = provider
                    .models
                    .iter()
                    .find(|m| m.capabilities.output_tokens.is_none())
                {
                    return Err(AiError::NotConfigured(format!(
                        "model `{}` of `{}` needs max_output_tokens (Anthropic requires an output limit)",
                        model.id, provider.id
                    )));
                }
            }
            _ => {}
        }
        if provider.api_version.is_some() && self.0 != ProviderKind::Anthropic {
            return Err(AiError::NotConfigured(format!(
                "provider `{}`: api_version applies to anthropic providers only",
                provider.id
            )));
        }
        Ok(())
    }

    fn body(
        &self,
        model: &str,
        capabilities: &ModelCapabilities,
        request: &ModelRequest,
    ) -> Result<String, AiError> {
        crate::wire::body(self.0, model, capabilities, request)
    }

    fn create(
        &self,
        config: &ProviderConfig,
        model: &ModelId,
        secret: Option<Secret>,
    ) -> Result<Arc<dyn AiProvider>, AiError> {
        let capabilities = config
            .models
            .iter()
            .find(|m| m.id == *model)
            .map(|m| m.capabilities)
            .unwrap_or_default();
        match self.0 {
            ProviderKind::Anthropic => Ok(Arc::new(AnthropicProvider::new(
                config.endpoint.clone(),
                model.as_str(),
                secret,
                config.api_version.as_deref(),
                capabilities,
            )?) as Arc<dyn AiProvider>),
            kind => Ok(Arc::new(
                OpenAiCompatibleProvider::new(config.endpoint.clone(), model.as_str(), secret)?
                    .with_kind(kind, capabilities)?,
            ) as Arc<dyn AiProvider>),
        }
    }

    fn list_models(
        &self,
        config: &ProviderConfig,
        secret: Option<&Secret>,
        timeouts: Timeouts,
        cancel: &CancelToken,
    ) -> Result<Catalog, AiError> {
        crate::catalog::list_models(self.0, config, secret, timeouts, cancel)
    }
}
