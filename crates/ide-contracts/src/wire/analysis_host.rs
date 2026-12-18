//! The analysis host protocol (P4-002, ADR 0099): messages between Sorite
//! and an optional out-of-process host that knows more about a language
//! than its language server (for example one built on Roslyn or JDT).
//!
//! The protocol is versioned and negotiated like every other contract: the
//! client says which versions it accepts ([`HostRequest::Hello`]); the host
//! answers with one version, its [`FactSource`] and its [`ProviderTiers`]
//! ([`HostReply::Welcome`]). After that the client asks for facts by
//! request id, may cancel any request, and drops answers for older
//! generations. Every message has a size bound; the transport (framing,
//! process supervision) is not part of this contract and no real host
//! exists yet: this build ships the contract and a fake host only.

use serde::{Deserialize, Serialize};

use super::{
    ContractError, ContractVersion, Fact, FactSource, Generations, ProviderTiers, Relation,
    SymbolId, VersionRange, WorkspacePath,
};

/// The contract id an analysis host implements.
pub const ANALYSIS_HOST_CONTRACT: &str = "sorite.language.analysisHost";
/// The version this build implements.
pub const ANALYSIS_HOST_VERSION: ContractVersion = ContractVersion::new(1, 0);
/// Largest encoded message either side accepts, in bytes; a longer one
/// ends the connection.
pub const MAX_HOST_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
/// Most facts in one reply; a host with more marks the reply incomplete.
pub const MAX_HOST_FACTS: usize = 5_000;
/// Most requests in flight on one connection; more are refused with
/// [`ContractError::Limit`] rather than queued.
pub const MAX_HOST_IN_FLIGHT: usize = 16;

/// What facts to return: one relation, about a symbol, within a file, or
/// both. A query with neither is refused (no whole-workspace dumps here;
/// indexing is P4-003).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FactQuery {
    pub relation: Relation,
    #[serde(default)]
    pub subject: Option<SymbolId>,
    #[serde(default)]
    pub path: Option<WorkspacePath>,
    /// Most facts wanted; at most [`MAX_HOST_FACTS`].
    pub limit: u32,
}

impl FactQuery {
    pub fn check(&self) -> Result<(), ContractError> {
        if self.subject.is_none() && self.path.is_none() {
            return Err(ContractError::invalid(
                "fact query",
                "a query names a symbol, a file or both",
            ));
        }
        if self.limit == 0 || self.limit as usize > MAX_HOST_FACTS {
            return Err(ContractError::invalid(
                "fact query",
                "the limit is between 1 and 5000",
            ));
        }
        Ok(())
    }
}

/// Client to host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum HostRequest {
    /// The first message: the versions the client accepts.
    Hello { accepts: VersionRange },
    /// Facts for `query`, computed under `generations`.
    Facts {
        id: u64,
        generations: Generations,
        query: FactQuery,
    },
    /// Stop work on request `id`; its answer, if one still comes, is
    /// dropped.
    Cancel { id: u64 },
    /// End the connection.
    Shutdown,
}

/// Host to client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum HostReply {
    /// The answer to [`HostRequest::Hello`].
    Welcome {
        version: ContractVersion,
        source: FactSource,
        tiers: ProviderTiers,
    },
    /// The answer to a [`HostRequest::Facts`]: the generations it was
    /// computed under, and whether it is complete.
    Facts {
        id: u64,
        generations: Generations,
        facts: Vec<Fact>,
        complete: bool,
    },
    /// Request `id` failed (cancelled, stale, unsupported...).
    Error { id: u64, error: ContractError },
}

impl HostReply {
    /// Check a decoded reply against the protocol bounds.
    pub fn check(&self) -> Result<(), ContractError> {
        match self {
            HostReply::Facts { facts, .. } if facts.len() > MAX_HOST_FACTS => {
                Err(ContractError::limit("facts in one reply"))
            }
            _ => Ok(()),
        }
    }
}

/// Decode one message, refusing it when it is larger than
/// [`MAX_HOST_MESSAGE_BYTES`] or malformed.
pub fn decode_host_message<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
) -> Result<T, ContractError> {
    if bytes.len() > MAX_HOST_MESSAGE_BYTES {
        return Err(ContractError::limit("analysis host message size"));
    }
    serde_json::from_slice(bytes)
        .map_err(|e| ContractError::invalid("analysis host message", e.to_string()))
}

/// Encode one message, refusing one that would be too large to decode.
pub fn encode_host_message<T: Serialize>(message: &T) -> Result<Vec<u8>, ContractError> {
    let bytes = serde_json::to_vec(message)
        .map_err(|e| ContractError::invalid("analysis host message", e.to_string()))?;
    if bytes.len() > MAX_HOST_MESSAGE_BYTES {
        return Err(ContractError::limit("analysis host message size"));
    }
    Ok(bytes)
}
