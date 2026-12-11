//! The artifact provider registry: providers admitted by contract id and
//! version, whatever their origin. Built-in providers register through
//! the same path as any other.

use std::sync::Arc;

use ide_contracts::{
    ContractError, ContractId, ExecutionTarget, Origin, ProviderHeader, QualifiedId,
};

use crate::ArtifactProvider;
use crate::model::{BUILT_IN_EXTENSION, CONTRACT_ID, CONTRACT_VERSION, Probe};

/// A provider offered for registration, with where it comes from.
#[derive(Debug, Clone)]
pub struct Registration {
    pub provider: Arc<dyn ArtifactProvider>,
    pub origin: Origin,
}

impl Registration {
    pub fn built_in(provider: Arc<dyn ArtifactProvider>) -> Self {
        Self {
            provider,
            origin: Origin::BuiltIn,
        }
    }
}

/// A provider that was not admitted, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub provider: String,
    pub reason: String,
    pub error: Option<ContractError>,
}

/// Admitted providers in registration order: the first whose `sniff`
/// accepts an artifact reads it.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    providers: Vec<(ProviderHeader, Arc<dyn ArtifactProvider>)>,
    refused: Vec<Refusal>,
}

fn header(registration: &Registration) -> Result<ProviderHeader, ContractError> {
    let owner = match &registration.origin {
        Origin::BuiltIn => BUILT_IN_EXTENSION.to_owned(),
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
    pub fn new(registrations: Vec<Registration>) -> Self {
        let mut registry = Self::default();
        for registration in registrations {
            registry.register(registration);
        }
        registry
    }

    /// Admit one provider; a duplicate id or an unsupported contract
    /// version is refused and recorded.
    pub fn register(&mut self, registration: Registration) -> bool {
        let label = registration.provider.label().to_owned();
        match header(&registration) {
            Err(error) => {
                let reason = match &error {
                    ContractError::Version { offered, .. } => format!(
                        "{label} needs artifact contract version {offered}; this build implements {CONTRACT_VERSION}"
                    ),
                    e => format!("{label} has an invalid id: {e}"),
                };
                self.refused.push(Refusal {
                    provider: registration.provider.id().to_owned(),
                    reason,
                    error: Some(error),
                });
                false
            }
            Ok(header) if self.providers.iter().any(|(h, _)| h.id == header.id) => {
                self.refused.push(Refusal {
                    provider: header.id.to_string(),
                    reason: format!("another provider already has the id `{}`", header.id),
                    error: None,
                });
                false
            }
            Ok(header) => {
                self.providers.push((header, registration.provider));
                true
            }
        }
    }

    /// Remove every provider of `origin` (an extension disabled).
    pub fn unregister_origin(&mut self, origin: &Origin) -> usize {
        let before = self.providers.len();
        self.providers.retain(|(h, _)| &h.origin != origin);
        before - self.providers.len()
    }

    pub fn headers(&self) -> impl Iterator<Item = &ProviderHeader> {
        self.providers.iter().map(|(h, _)| h)
    }

    pub fn refused(&self) -> &[Refusal] {
        &self.refused
    }

    /// The first provider that reads this artifact.
    pub fn pick(&self, probe: &Probe<'_>) -> Option<(&ProviderHeader, &Arc<dyn ArtifactProvider>)> {
        self.providers
            .iter()
            .find(|(_, p)| p.sniff(probe))
            .map(|(h, p)| (h, p))
    }

    pub fn get(&self, id: &QualifiedId) -> Option<&Arc<dyn ArtifactProvider>> {
        self.providers
            .iter()
            .find(|(h, _)| &h.id == id)
            .map(|(_, p)| p)
    }
}
