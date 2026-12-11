use std::fmt;

use serde::{Deserialize, Serialize};

use super::{ContractError, ContractId, ExecutionTarget, ExtensionId, QualifiedId};

/// A contract version. A new major version may break callers; a minor
/// version only adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ContractVersion {
    pub major: u16,
    pub minor: u16,
}

impl ContractVersion {
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    /// `1` or `1.2`.
    pub fn parse(text: &str) -> Result<Self, ContractError> {
        let bad = || ContractError::invalid("contract version", "must be `major` or `major.minor`");
        let number = |s: &str| {
            if s.is_empty() || s.len() > 5 || !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            s.parse::<u16>().map_err(|_| bad())
        };
        match text.split_once('.') {
            Some((major, minor)) => Ok(Self::new(number(major)?, number(minor)?)),
            None => Ok(Self::new(number(text)?, 0)),
        }
    }
}

impl fmt::Display for ContractVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// The versions a host accepts: at least `min`, and a major version below
/// `below_major` (`>=1.2, <3`). The upper bound is exclusive and counts
/// whole major versions, because a new major version may break callers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RangeData", into = "RangeData")]
pub struct VersionRange {
    min: ContractVersion,
    below_major: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RangeData {
    min: ContractVersion,
    below_major: u16,
}

impl VersionRange {
    /// A range; empty ranges are refused.
    pub fn new(min: ContractVersion, below_major: u16) -> Result<Self, ContractError> {
        if min.major < below_major {
            Ok(Self { min, below_major })
        } else {
            Err(ContractError::invalid(
                "version range",
                "the upper major version must be above the minimum",
            ))
        }
    }

    /// Every version of one major version from `min` on (`>=1.2, <2`).
    pub const fn compatible_with(min: ContractVersion) -> Self {
        Self {
            min,
            below_major: min.major.saturating_add(1),
        }
    }

    pub fn min(&self) -> ContractVersion {
        self.min
    }

    pub fn below_major(&self) -> u16 {
        self.below_major
    }

    pub fn contains(&self, version: ContractVersion) -> bool {
        version >= self.min && version.major < self.below_major
    }
}

impl TryFrom<RangeData> for VersionRange {
    type Error = ContractError;
    fn try_from(data: RangeData) -> Result<Self, ContractError> {
        Self::new(data.min, data.below_major)
    }
}

impl From<VersionRange> for RangeData {
    fn from(range: VersionRange) -> Self {
        Self {
            min: range.min,
            below_major: range.below_major,
        }
    }
}

impl fmt::Display for VersionRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, ">={}, <{}", self.min, self.below_major)
    }
}

/// Where a contribution comes from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Origin {
    /// Compiled into Sorite.
    BuiltIn,
    Extension {
        id: ExtensionId,
    },
    /// Reached through an interoperability adapter (for example an external
    /// tool server).
    External {
        adapter: QualifiedId,
        name: String,
    },
}

/// What every provider registration states about itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHeader {
    pub id: QualifiedId,
    pub contract: ContractId,
    /// The contract version the provider was written for.
    pub version: ContractVersion,
    pub origin: Origin,
    pub target: ExecutionTarget,
}

impl ProviderHeader {
    /// Admit this registration against the host's `contract` at version
    /// `implemented`: the same contract, at a version no newer than the
    /// host implements (older providers are accepted, as ADR 0034 and the
    /// language provider contract already did). Every provider registry
    /// calls this, so they refuse in the same way.
    pub fn admit(
        &self,
        contract: &ContractId,
        implemented: ContractVersion,
    ) -> Result<(), ContractError> {
        if &self.contract == contract && self.version <= implemented {
            return Ok(());
        }
        Err(ContractError::Version {
            provider: self.id.to_string(),
            contract: self.contract.to_string(),
            offered: self.version,
            implemented,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission() {
        let header = |contract: &str, major, minor| ProviderHeader {
            id: QualifiedId::parse("acme.x/p").unwrap(),
            contract: ContractId::parse(contract).unwrap(),
            version: ContractVersion::new(major, minor),
            origin: Origin::BuiltIn,
            target: ExecutionTarget::Local,
        };
        let host = ContractId::parse("sorite.vcs.provider").unwrap();
        let v = ContractVersion::new(2, 1);
        assert!(header("sorite.vcs.provider", 2, 0).admit(&host, v).is_ok());
        assert!(header("sorite.vcs.provider", 2, 1).admit(&host, v).is_ok());
        assert!(header("sorite.vcs.provider", 1, 9).admit(&host, v).is_ok());
        for (contract, major, minor) in [
            ("sorite.vcs.provider", 2, 2),
            ("sorite.vcs.provider", 3, 0),
            ("sorite.other", 2, 0),
        ] {
            let err = header(contract, major, minor).admit(&host, v).unwrap_err();
            assert!(
                matches!(&err, ContractError::Version { offered, implemented, .. }
                    if *offered == ContractVersion::new(major, minor) && *implemented == v),
                "{err}"
            );
        }
    }

    #[test]
    fn ranges() {
        let r = VersionRange::new(ContractVersion::new(1, 2), 3).unwrap();
        assert!(!r.contains(ContractVersion::new(1, 1)));
        assert!(r.contains(ContractVersion::new(1, 2)));
        assert!(r.contains(ContractVersion::new(2, 9)));
        assert!(!r.contains(ContractVersion::new(3, 0)));
        assert!(VersionRange::new(ContractVersion::new(3, 0), 3).is_err());
        assert_eq!(r.to_string(), ">=1.2, <3");
        assert_eq!(
            ContractVersion::parse("1").unwrap(),
            ContractVersion::new(1, 0)
        );
        assert_eq!(
            ContractVersion::parse("2.10").unwrap(),
            ContractVersion::new(2, 10)
        );
        for bad in ["", ".", "1.", "a", "1.2.3", "-1", "+1", "70000", "1.70000"] {
            assert!(ContractVersion::parse(bad).is_err(), "{bad}");
        }
        let json = r#"{"min":{"major":2,"minor":0},"belowMajor":1}"#;
        assert!(
            serde_json::from_str::<VersionRange>(json).is_err(),
            "empty range from data"
        );
    }
}
