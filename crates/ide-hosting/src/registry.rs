//! Admitted hosting providers, by contract id and version (ADR 0051).

use std::sync::Arc;

use ide_contracts::{
    ContractError, ContractId, ExecutionTarget, Origin, ProviderHeader, QualifiedId,
};

use crate::model::{HostedRepo, Instance};
use crate::provider::HostingProvider;
use crate::{BUILT_IN_EXTENSION, CONTRACT_ID, CONTRACT_VERSION};

/// Most instances one provider may contribute or be configured with.
pub const MAX_INSTANCES: usize = 32;

/// One provider to admit.
#[derive(Debug, Clone)]
pub struct Registration {
    pub provider: Arc<dyn HostingProvider>,
    pub origin: Origin,
    /// The extension a built-in provider belongs to; `None` is
    /// [`BUILT_IN_EXTENSION`].
    pub owner: Option<String>,
}

impl Registration {
    pub fn built_in(provider: Arc<dyn HostingProvider>) -> Self {
        Self {
            provider,
            origin: Origin::BuiltIn,
            owner: None,
        }
    }
}

/// A provider that was not admitted, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub provider: String,
    pub reason: String,
}

/// An admitted provider.
#[derive(Debug, Clone)]
pub struct Admitted {
    pub header: ProviderHeader,
    pub provider: Arc<dyn HostingProvider>,
}

#[derive(Debug, Clone, Default)]
pub struct Registry {
    providers: Vec<Admitted>,
    refused: Vec<Refusal>,
}

fn header(registration: &Registration) -> Result<ProviderHeader, ContractError> {
    let owner = match &registration.origin {
        Origin::BuiltIn => registration
            .owner
            .clone()
            .unwrap_or_else(|| BUILT_IN_EXTENSION.to_owned()),
        Origin::Extension { id } => id.to_string(),
        Origin::External { adapter, .. } => adapter.extension().to_owned(),
        other => {
            return Err(ContractError::Invalid {
                what: "origin".into(),
                reason: format!("unknown provider origin {other:?}"),
            });
        }
    };
    let header = ProviderHeader {
        id: QualifiedId::parse(&format!("{owner}/{}", registration.provider.id()))?,
        contract: ContractId::parse(CONTRACT_ID)?,
        version: registration.provider.contract_version(),
        origin: registration.origin.clone(),
        target: ExecutionTarget::Local,
    };
    header.admit(&ContractId::parse(CONTRACT_ID)?, CONTRACT_VERSION)?;
    Ok(header)
}

impl Registry {
    /// Admit one provider; a duplicate local id or an unsupported contract
    /// version is refused and recorded.
    pub fn register(&mut self, registration: Registration) -> bool {
        let label = registration.provider.label().to_owned();
        let local = registration.provider.id().to_owned();
        match header(&registration) {
            Err(error) => {
                let reason = match &error {
                    ContractError::Version { offered, .. } => format!(
                        "{label} needs hosting contract version {offered}; this build implements {CONTRACT_VERSION}"
                    ),
                    e => format!("{label} has an invalid id: {e}"),
                };
                self.refused.push(Refusal {
                    provider: local,
                    reason,
                });
                false
            }
            // Instances name providers by local id, so it must be unique.
            Ok(header) if self.provider(&local).is_some() => {
                self.refused.push(Refusal {
                    provider: header.id.to_string(),
                    reason: format!("another provider already has the id `{local}`"),
                });
                false
            }
            Ok(header) => {
                self.providers.push(Admitted {
                    header,
                    provider: registration.provider,
                });
                true
            }
        }
    }

    /// Remove every provider of `origin` (an extension disabled).
    pub fn unregister_origin(&mut self, origin: &Origin) -> usize {
        let before = self.providers.len();
        self.providers.retain(|a| &a.header.origin != origin);
        before - self.providers.len()
    }

    pub fn admitted(&self) -> &[Admitted] {
        &self.providers
    }

    pub fn refused(&self) -> &[Refusal] {
        &self.refused
    }

    /// The provider with local id `id`.
    pub fn provider(&self, id: &str) -> Option<&Arc<dyn HostingProvider>> {
        self.providers
            .iter()
            .find(|a| a.provider.id() == id)
            .map(|a| &a.provider)
    }

    /// Every provider's default instances, then `configured` ones whose
    /// provider is admitted (at most [`MAX_INSTANCES`] each), first of a
    /// repeated web address.
    pub fn instances(&self, configured: &[Instance]) -> Vec<Instance> {
        let mut out: Vec<Instance> = Vec::new();
        for admitted in &self.providers {
            let p = &admitted.provider;
            let own = p.default_instances().into_iter().take(MAX_INSTANCES);
            let extra = configured
                .iter()
                .filter(|i| i.provider == p.id())
                .take(MAX_INSTANCES)
                .cloned();
            for instance in own.chain(extra) {
                if instance.provider == p.id() && !out.iter().any(|i| i.web == instance.web) {
                    out.push(instance);
                }
            }
        }
        out
    }

    /// The repository a remote address names on an admitted service, if
    /// the address matches an instance and the provider accepts its path.
    pub fn match_remote(&self, address: &str, configured: &[Instance]) -> Option<HostedRepo> {
        let repo = crate::remote::match_instance(address, &self.instances(configured))?;
        let provider = self.provider(&repo.instance.provider)?;
        provider.valid_path(&repo.path).then_some(repo)
    }
}
