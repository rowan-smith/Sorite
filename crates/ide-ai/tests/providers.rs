//! PF-015: model providers are a registry. A synthetic adapter in the
//! model-provider role registers a new wire format with origin External;
//! it is configured only from settings, previews its exact body, gets its
//! client only on dispatch, and never sees anything but its own endpoint
//! and secret.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ide_ai::model::{ModelCapabilities, ModelRequest};
use ide_ai::providers::{
    ModelProviderEntry, ModelProviders, ProviderKindId, ProviderRegisterError,
};
use ide_ai::registry::{
    AiConfig, AiProviderId, AiRegistry, ModelConfig, ModelId, ProviderConfig, ProviderKind,
    Purpose, Route, factory_for,
};
use ide_ai::{
    AiError, AiProvider, CancelToken, ChatMessage, Endpoint, ProviderDescription, Secret,
    SecretSource,
};
use ide_contracts::wire::{Origin, QualifiedId};

struct Client;

impl AiProvider for Client {
    fn describe(&self) -> ProviderDescription {
        ProviderDescription {
            name: "acme".into(),
            endpoint: String::new(),
            model: String::new(),
        }
    }
    fn stream(
        &self,
        _: &[ChatMessage],
        _: &CancelToken,
        _: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        Ok(())
    }
}

#[derive(Default)]
struct Seen {
    created: AtomicUsize,
    endpoints: Mutex<Vec<String>>,
    secrets: Mutex<Vec<Option<String>>>,
}

struct Acme(Arc<Seen>, &'static str, Origin);

impl ModelProviderEntry for Acme {
    fn kind(&self) -> ProviderKindId {
        ProviderKindId::new(self.1).unwrap()
    }
    fn display_name(&self) -> &str {
        "Acme wire"
    }
    fn origin(&self) -> Origin {
        self.2.clone()
    }
    fn validate(&self, config: &ProviderConfig) -> Result<(), AiError> {
        if config.endpoint.is_loopback() {
            Ok(())
        } else {
            Err(AiError::NotConfigured(
                "acme runs on this machine only".into(),
            ))
        }
    }
    fn body(
        &self,
        model: &str,
        _: &ModelCapabilities,
        request: &ModelRequest,
    ) -> Result<String, AiError> {
        Ok(serde_json::json!({"acme_model": model, "turns": request.messages.len()}).to_string())
    }
    fn create(
        &self,
        config: &ProviderConfig,
        _: &ModelId,
        secret: Option<Secret>,
    ) -> Result<Arc<dyn AiProvider>, AiError> {
        self.0.created.fetch_add(1, Ordering::SeqCst);
        self.0
            .endpoints
            .lock()
            .unwrap()
            .push(config.endpoint.as_str().to_owned());
        self.0
            .secrets
            .lock()
            .unwrap()
            .push(secret.map(|s| s.expose().to_owned()));
        Ok(Arc::new(Client))
    }
}

fn external() -> Origin {
    Origin::External {
        adapter: QualifiedId::parse("acme.wire/provider").unwrap(),
        name: "acme-wire".into(),
    }
}

fn config(kind: &str, url: &str) -> AiConfig {
    let provider = AiProviderId::new("mine").unwrap();
    let model = ModelId::new("m").unwrap();
    AiConfig {
        enabled: true,
        providers: vec![ProviderConfig {
            id: provider.clone(),
            kind: ProviderKindId::new(kind).unwrap(),
            endpoint: Endpoint::parse(url).unwrap(),
            secret: Some(SecretSource::Env("ACME_KEY".into())),
            api_version: None,
            models: vec![ModelConfig::new(model.clone())],
        }],
        routes: BTreeMap::from([(Purpose::Chat, Route { provider, model })]),
    }
}

fn registry(providers: ModelProviders, config: AiConfig) -> Result<AiRegistry, AiError> {
    AiRegistry::with_providers(
        config,
        factory_for(providers.clone()),
        Arc::new(|name| (name == "ACME_KEY").then(|| "k-1".to_owned())),
        providers,
    )
}

#[test]
fn built_in_kinds_are_entries_and_adapters_cannot_take_their_names() {
    let mut providers = ModelProviders::built_in();
    assert_eq!(
        providers
            .kinds()
            .iter()
            .map(ProviderKindId::as_str)
            .collect::<Vec<_>>(),
        ["openai", "anthropic", "openai-compatible", "local"]
    );
    let seen = Arc::new(Seen::default());
    assert_eq!(
        providers.register(Arc::new(Acme(Arc::clone(&seen), "openai", external()))),
        Err(ProviderRegisterError::Reserved("openai".into()))
    );
    providers
        .register(Arc::new(Acme(Arc::clone(&seen), "acme-wire", external())))
        .unwrap();
    assert_eq!(
        providers.register(Arc::new(Acme(seen, "acme-wire", external()))),
        Err(ProviderRegisterError::Duplicate("acme-wire".into()))
    );
    // Only adapter entries can be removed.
    assert!(!providers.unregister(&ProviderKind::Local.into()));
    assert!(providers.unregister(&ProviderKindId::new("acme-wire").unwrap()));
}

#[test]
fn an_adapter_kind_is_used_only_as_configured_and_only_on_dispatch() {
    let seen = Arc::new(Seen::default());
    let url = "http://127.0.0.1:9/acme";
    // Unknown until registered.
    let err = registry(ModelProviders::built_in(), config("acme-wire", url)).unwrap_err();
    assert!(err.to_string().contains("unknown kind"), "{err}");

    let mut providers = ModelProviders::built_in();
    providers
        .register(Arc::new(Acme(Arc::clone(&seen), "acme-wire", external())))
        .unwrap();
    // The entry's own rules apply to the configuration.
    assert!(
        registry(
            providers.clone(),
            config("acme-wire", "https://a.example/v1")
        )
        .is_err()
    );

    let mut registry = registry(providers, config("acme-wire", url)).unwrap();
    let route = registry.route(Purpose::Chat).unwrap();
    assert_eq!(route.origin, external());
    assert_eq!(route.kind.as_str(), "acme-wire");
    // The preview body is the entry's, and building it creates no client.
    let request = ModelRequest {
        system: None,
        messages: vec![ChatMessage {
            role: "user",
            content: "hi".into(),
        }],
        tools: Vec::new(),
        max_output_tokens: None,
        exchanges: Vec::new(),
    };
    assert_eq!(
        registry.body(&route, &request).unwrap(),
        r#"{"acme_model":"m","turns":1}"#
    );
    assert_eq!(seen.created.load(Ordering::SeqCst), 0);
    assert_eq!(registry.client_count(), 0);

    // Dispatch: the client gets the configured endpoint and secret only.
    registry.client(&route).unwrap();
    registry.client(&route).unwrap();
    assert_eq!(seen.created.load(Ordering::SeqCst), 1);
    assert_eq!(*seen.endpoints.lock().unwrap(), [url]);
    assert_eq!(*seen.secrets.lock().unwrap(), [Some("k-1".to_owned())]);

    // A configuration change makes the route stale: nothing is sent on it.
    registry
        .set_config(config("acme-wire", "http://127.0.0.1:10/other"))
        .unwrap();
    assert!(matches!(registry.client(&route), Err(AiError::Stale(_))));
    registry.set_enabled(false);
    assert!(matches!(
        registry.route(Purpose::Chat),
        Err(AiError::Disabled)
    ));
    assert_eq!(seen.created.load(Ordering::SeqCst), 1);
}
