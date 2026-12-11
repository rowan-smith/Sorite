//! The provider registry: admission by contract and version, duplicates,
//! origins, choice by sniffing, and result checks against the limits.

use std::sync::Arc;

use ide_artifacts::{
    ArchiveProvider, ArtifactError, ArtifactInput, ArtifactProvider, Budget, Inspection, Limits,
    Mapping, MappingTarget, Probe, Provenance, Registration, Registry, VirtualDocument,
};
use ide_contracts::{ContractVersion, ExtensionId, Origin};

#[derive(Debug)]
struct Synthetic {
    id: &'static str,
    version: ContractVersion,
}

impl ArtifactProvider for Synthetic {
    fn id(&self) -> &str {
        self.id
    }
    fn label(&self) -> &str {
        "Synthetic"
    }
    fn contract_version(&self) -> ContractVersion {
        self.version
    }
    fn sniff(&self, probe: &Probe<'_>) -> bool {
        probe.head.starts_with(b"SYN")
    }
    fn inspect(&self, _: &ArtifactInput, _: &Budget) -> Result<Inspection, ArtifactError> {
        Ok(Inspection::default())
    }
    fn document(
        &self,
        _: &ArtifactInput,
        key: &str,
        _: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        Err(ArtifactError::NotFound(key.into()))
    }
}

#[test]
fn providers_are_admitted_by_contract_and_origin() {
    let ext = ExtensionId::parse("acme.tools").unwrap();
    let mut registry = Registry::new(vec![
        Registration::built_in(Arc::new(ArchiveProvider::new())),
        Registration {
            provider: Arc::new(Synthetic {
                id: "syn",
                version: ContractVersion::new(1, 0),
            }),
            origin: Origin::Extension { id: ext.clone() },
        },
    ]);
    let ids: Vec<String> = registry.headers().map(|h| h.id.to_string()).collect();
    assert_eq!(ids, ["sorite.artifacts/archive", "acme.tools/syn"]);
    // A newer contract, a duplicate and a bad id are refused.
    assert!(
        !registry.register(Registration::built_in(Arc::new(Synthetic {
            id: "future",
            version: ContractVersion::new(2, 0),
        })))
    );
    assert!(!registry.register(Registration::built_in(Arc::new(ArchiveProvider::new()))));
    assert!(
        !registry.register(Registration::built_in(Arc::new(Synthetic {
            id: "Bad Id",
            version: ContractVersion::new(1, 0),
        })))
    );
    assert_eq!(registry.refused().len(), 3);
    assert!(registry.refused()[0].reason.contains("2.0"));
    // The first provider that sniffs the artifact reads it.
    let pick = |r: &Registry, head: &[u8]| {
        r.pick(&Probe { name: "x", head })
            .map(|(h, _)| h.id.to_string())
    };
    assert_eq!(
        pick(&registry, b"PK\x03\x04").as_deref(),
        Some("sorite.artifacts/archive")
    );
    assert_eq!(pick(&registry, b"SYN1").as_deref(), Some("acme.tools/syn"));
    assert_eq!(pick(&registry, b"\x7fELF"), None);
    // Disabling the extension removes its providers.
    assert_eq!(
        registry.unregister_origin(&Origin::Extension { id: ext }),
        1
    );
    assert_eq!(pick(&registry, b"SYN1"), None);
}

#[test]
fn results_out_of_bounds_are_refused() {
    let limits = Limits {
        max_items: 2,
        max_document_bytes: 10,
        max_mappings: 2,
        ..Limits::default()
    };
    let mut big = Inspection::default();
    for n in 0..7 {
        big.symbols.push(ide_artifacts::ArtifactSymbol {
            name: format!("s{n}"),
            kind: "class".into(),
            document: None,
            line: None,
            unmapped: None,
        });
    }
    assert!(matches!(
        big.check(&limits),
        Err(ArtifactError::Provider(_))
    ));
    let doc = |text: &str, lines: &[u32]| VirtualDocument {
        key: "k".into(),
        title: "k".into(),
        language: None,
        text: text.into(),
        provenance: Provenance::Decompiled,
        mappings: lines
            .iter()
            .map(|l| Mapping {
                line: *l,
                target: MappingTarget::Source {
                    path: "a.cs".into(),
                    line: 1,
                },
            })
            .collect(),
        unmapped: None,
        truncated: false,
        addresses: Vec::new(),
    };
    assert!(doc("a\nb\n", &[1, 2]).check(&limits).is_ok());
    // Addresses must name lines of the document, in order.
    let mut addressed = doc("a\nb\n", &[]);
    addressed.addresses = vec![(1, 0x10), (2, 0x14)];
    assert!(addressed.check(&limits).is_ok());
    addressed.addresses = vec![(2, 0x10), (1, 0x14)];
    assert!(addressed.check(&limits).is_err());
    addressed.addresses = vec![(3, 0x10)];
    assert!(addressed.check(&limits).is_err());
    assert!(doc("01234567890", &[]).check(&limits).is_err(), "too long");
    assert!(
        doc("a\nb\n", &[2, 1]).check(&limits).is_err(),
        "out of order"
    );
    assert!(doc("a\nb\n", &[3]).check(&limits).is_err(), "past the end");
    assert!(doc("a\nb\n", &[0]).check(&limits).is_err(), "line 0");
    assert!(
        doc("a\nb\nc\n", &[1, 2, 3]).check(&limits).is_err(),
        "too many"
    );
    let d = doc("a\nb\nc\n", &[1, 3]);
    assert!(d.mapping(3).is_some());
    assert!(d.mapping(2).is_none());
}
