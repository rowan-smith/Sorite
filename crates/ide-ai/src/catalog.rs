//! Model discovery, only when the user asks for it.
//!
//! Lists what a configured provider offers so the user can pick models to
//! add to the configuration. Discovery never changes the configuration
//! and never runs at startup; a discovered model is not used until the
//! user lists it.
//!
//! - OpenAI and OpenAI-compatible servers (Ollama, LM Studio):
//!   `GET {base}/models`, `data[].id`.
//! - Anthropic: `GET {base}/models?limit=…&after_id=…`, paged with
//!   `has_more` / `last_id`; entries carry `display_name`,
//!   `max_input_tokens` and `max_tokens`.

use serde_json::Value;

use crate::anthropic::DEFAULT_API_VERSION;
use crate::endpoint::Secret;
use crate::http;
use crate::openai::Timeouts;
use crate::registry::{ProviderConfig, ProviderKind};
use crate::{AiError, CancelToken};

/// Pages fetched at most, and models kept at most.
pub const MAX_PAGES: usize = 10;
pub const MAX_MODELS: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredModel {
    pub id: String,
    pub display_name: Option<String>,
    /// Reported by the provider, if it reports limits.
    pub context_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Catalog {
    pub models: Vec<DiscoveredModel>,
    /// More models exist than were fetched.
    pub truncated: bool,
}

/// Fetch the provider's model list. Blocking; run it off the UI thread.
pub fn list_models(
    provider: &ProviderConfig,
    secret: Option<&Secret>,
    timeouts: Timeouts,
    cancel: &CancelToken,
) -> Result<Catalog, AiError> {
    let agent = http::agent(&provider.endpoint, timeouts);
    http::close_on_cancel(&agent, cancel);
    let mut catalog = Catalog::default();
    let mut after: Option<String> = None;
    for _ in 0..MAX_PAGES {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let url = match (provider.kind, &after) {
            (ProviderKind::Anthropic, Some(after)) => {
                // Ids come from the provider; keep them URL-safe.
                if !after
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                {
                    return Err(AiError::Protocol("unexpected model id in paging".into()));
                }
                provider
                    .endpoint
                    .join(&format!("models?limit=100&after_id={after}"))
            }
            (ProviderKind::Anthropic, None) => provider.endpoint.join("models?limit=100"),
            _ => provider.endpoint.join("models"),
        };
        let mut call = agent.get(&url).header("Accept", "application/json");
        match (provider.kind, secret) {
            (ProviderKind::Anthropic, Some(secret)) => {
                call = call.header("x-api-key", secret.expose()).header(
                    "anthropic-version",
                    provider
                        .api_version
                        .as_deref()
                        .unwrap_or(DEFAULT_API_VERSION),
                );
            }
            (_, Some(secret)) => {
                call = call.header("Authorization", format!("Bearer {}", secret.expose()));
            }
            (_, None) => {}
        }
        let response = call
            .call()
            .map_err(|err| http::network_error(&err, cancel, secret))?;
        let status = response.status().as_u16();
        let mut reader = response.into_body().into_reader();
        if !(200..300).contains(&status) {
            let text = http::read_error_body(&mut reader);
            return Err(http::status_error(status, &text, secret));
        }
        let text = http::read_body(&mut reader, http::MAX_BODY_BYTES)
            .map_err(|err| http::io_error(&err, cancel, secret))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| AiError::Protocol(format!("invalid model list: {e}")))?;
        let data = value["data"]
            .as_array()
            .ok_or_else(|| AiError::Protocol("the model list has no `data` array".into()))?;
        for entry in data {
            let Some(id) = entry["id"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 128)
            else {
                continue;
            };
            if catalog.models.len() >= MAX_MODELS {
                catalog.truncated = true;
                return Ok(catalog);
            }
            catalog.models.push(DiscoveredModel {
                id: id.to_owned(),
                display_name: entry["display_name"].as_str().map(str::to_owned),
                context_tokens: entry["max_input_tokens"].as_u64(),
                output_tokens: entry["max_tokens"].as_u64(),
            });
        }
        let more =
            provider.kind == ProviderKind::Anthropic && value["has_more"].as_bool() == Some(true);
        if !more {
            return Ok(catalog);
        }
        after = value["last_id"].as_str().map(str::to_owned);
        if after.is_none() {
            return Ok(catalog);
        }
    }
    catalog.truncated = true;
    Ok(catalog)
}
