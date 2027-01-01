//! Capability contracts: the narrow, versioned interfaces through which
//! trusted, compiled-in providers offer one kind of feature each.
//!
//! There is no single provider trait for everything. Each contract has a
//! stable qualified id (`sorite.<area>.<name>`), a major version, the code
//! that owns its host side and the parts of the IDE that consume it. A
//! manifest binds a contract to a provider by id; the provider is code
//! compiled into the IDE, never something the manifest can run.
//!
//! A contract this build does not implement yet is listed with
//! [`ContractStatus::Unsupported`] and the reason, so a binding to it is
//! reported as unsupported instead of silently ignored or failing the whole
//! extension.

/// Whether this build implements a contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContractStatus {
    Implemented,
    /// Not available in this build; the text says why or when.
    Unsupported(&'static str),
}

/// One capability contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContractSpec {
    /// Stable qualified id, `sorite.<area>.<name>`.
    pub id: &'static str,
    /// Major version implemented by this build; bindings written for a
    /// newer version are refused, older ones are accepted.
    pub version: u32,
    pub title: &'static str,
    /// The module that implements the host side.
    pub owner: &'static str,
    /// Who uses the answers.
    pub consumers: &'static [&'static str],
    pub status: ContractStatus,
}

/// Contracts past their first minor version: additions an older binding
/// does not need (P4-032: line-range history in the VCS provider contract,
/// version 1.1, answered through `sorite.vcs.history`; AW-012: the status
/// report's revision identity, version 1.2; P4E-034: where a shallow copy's
/// history ends, version 1.3).
pub const MINOR_VERSIONS: &[(&str, u16)] = &[("sorite.vcs.provider", 4), ("sorite.vcs.history", 1)];

/// The language roles of manifest formats 1 and 2 (`languages.providers`)
/// map one to one onto these contracts. Their version is the language
/// provider contract version (`ide_language_api::provider::PROVIDER_CONTRACT_VERSION`).
pub const LANGUAGE_ROLE_CONTRACTS: &[(&str, &str)] = &[
    ("project", "sorite.language.project"),
    ("toolchain", "sorite.language.toolchain"),
    ("semantic", "sorite.language.semantic"),
    ("tasks", "sorite.language.tasks"),
    ("debug", "sorite.language.debug"),
    ("prediction", "sorite.language.prediction"),
    ("ai_context", "sorite.ai.context"),
    ("tests", "sorite.language.tests"),
    ("dependencies", "sorite.language.dependencies"),
    ("profiling", "sorite.language.profiling"),
    ("analysis", "sorite.language.analysis"),
    ("literals", "sorite.language.literals"),
];

/// Version of the language role contracts (equal to the language provider
/// contract version; a test in `ide-core` keeps them in step).
pub const LANGUAGE_CONTRACT_VERSION: u32 = 3;

const fn planned(task: &'static str) -> ContractStatus {
    ContractStatus::Unsupported(task)
}

/// Every contract this build knows, implemented or not.
pub const CONTRACTS: &[ContractSpec] = &[
    ContractSpec {
        id: "sorite.language.project",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Project discovery",
        owner: "ide-language-api provider (discover_projects)",
        consumers: &["ide-core tasks", "Explorer", "debugger", "AI context"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.toolchain",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Toolchain discovery and selection",
        owner: "ide-language-api provider (discover_toolchain, toolchain_candidates)",
        consumers: &["ide-core toolchains", "tasks", "language servers"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.semantic",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Language server configuration",
        owner: "ide-language-api provider (semantic, server_settings)",
        consumers: &["ide-languages LSP manager", "editor semantics"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.tasks",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Build, run and test tasks with output parsers",
        owner: "ide-language-api provider (tasks, resolve_task)",
        consumers: &["ide-core tasks", "Tasks panel", "Problems"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.debug",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Debug adapter launch plans",
        owner: "ide-language-api provider (debug_plan)",
        consumers: &["ide-debug", "Run and Debug panel"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.prediction",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Predictive debugging",
        owner: "ide-language-api provider (predict, prediction_value)",
        consumers: &["ide-core prediction", "editor decorations"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.tests",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Test discovery and runs",
        owner: "ide-language-api provider (test_files, discover_tests, resolve_tests, debug_tests)",
        consumers: &["ide-core tests", "Tests view", "editor gutter"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.dependencies",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Dependency graphs",
        owner: "ide-language-api provider (dependency_files, read_dependencies, resolve_dependencies, read_resolved)",
        consumers: &[
            "ide-core dependencies",
            "Dependencies view",
            "manifest and lockfile navigation",
        ],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.profiling",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Profiling",
        owner: "ide-language-api provider (profile)",
        consumers: &["ide-core profiling", "Profiler view"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.analysis",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "In-process language analysis",
        owner: "ide-language-api analysis (Analyser: analyse, complete, format)",
        consumers: &[
            "ide-core analysis",
            "Problems",
            "Outline",
            "folding",
            "completion",
            "formatting",
        ],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.language.literals",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "String literals for embedded languages",
        owner: "ide-language-api embedded (LiteralCodec: decode, encode)",
        consumers: &["embedded regions (ADR 0096)"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: ide_contracts::ANALYSIS_HOST_CONTRACT,
        version: ide_contracts::ANALYSIS_HOST_VERSION.major as u32,
        title: "Out-of-process analysis hosts that export semantic facts",
        owner: "ide-language-api analysis_host (HostClient; ADR 0099)",
        consumers: &["semantic fact model", "index (P4-003)"],
        status: planned("contract and fake host only (P4-002); no real host yet"),
    },
    ContractSpec {
        id: "sorite.ai.context",
        version: LANGUAGE_CONTRACT_VERSION,
        title: "Language-specific AI context",
        owner: "ide-language-api provider",
        consumers: &["ide-ai context", "agent"],
        status: planned("no methods yet; Phase 3 task 036"),
    },
    ContractSpec {
        id: "sorite.ai.models",
        version: 1,
        title: "AI model provider kinds (wire formats; the person configures endpoints and keys)",
        owner: "ide-ai providers, admitted by ide-core ai_providers",
        consumers: &["ide-ai registry", "AI service", "AI settings"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: ide_contracts::SERVICES_CONTRACT,
        version: ide_contracts::SERVICES_VERSION.major as u32,
        title: "Services: resources outside the workspace (declared in `contributes.services`)",
        owner: "ide-contracts ServiceProvider, held by ide-core services",
        consumers: &["Services window", "notifications"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.ai.tools",
        version: 1,
        title: "Typed AI agent tools",
        owner: "ide-core ai_tools",
        consumers: &["agent"],
        status: planned("built-in tools only; contributed tools in Phase 3 task 036"),
    },
    ContractSpec {
        id: "sorite.semantic.advanced",
        version: 1,
        title: "Outline, occurrences, folding, inlay hints, semantic tokens, hierarchies, code lenses",
        owner: "ide-languages LSP manager",
        consumers: &["editor", "navigation"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.semantic.inspections",
        version: 1,
        title: "Inspections, severity profiles, suppressions and fixes",
        owner: "ide-languages",
        consumers: &["Problems", "editor"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.semantic.refactor",
        version: 1,
        title: "Refactorings and imports through review",
        owner: "ide-languages",
        consumers: &["review", "resource transactions"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.project.templates",
        version: 1,
        title: "New-project templates",
        owner: "ide-languages",
        consumers: &["Welcome page"],
        status: planned("Phase 3 task 035"),
    },
    ContractSpec {
        id: "sorite.execution.suggestions",
        version: 1,
        title: "Run and debug configuration suggestions",
        owner: "ide-core run configurations (from provider projects and tasks)",
        consumers: &["run profiles", "execution toolbar"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.testing",
        version: 1,
        title: "Test discovery and results",
        owner: "ide-languages",
        consumers: &["Test explorer"],
        status: planned("Phase 3 task 026"),
    },
    ContractSpec {
        id: "sorite.testing.coverage",
        version: 1,
        title: "Coverage",
        owner: "ide-languages",
        consumers: &["editor decorations", "Test explorer"],
        status: planned("Phase 3 task 027"),
    },
    ContractSpec {
        id: "sorite.packages",
        version: 1,
        title: "Dependencies and package management",
        owner: "ide-languages",
        consumers: &["Dependencies view"],
        status: planned("Phase 3 tasks 028 and 029"),
    },
    ContractSpec {
        id: "sorite.artifacts",
        version: 1,
        title: "Compiled artifact viewers",
        owner: "ide-languages",
        consumers: &["virtual documents"],
        status: planned("Phase 3 task 021"),
    },
    ContractSpec {
        id: "sorite.profiler",
        version: 1,
        title: "Profilers",
        owner: "ide-languages",
        consumers: &["Profiler view"],
        status: planned("Phase 3 task 031"),
    },
    ContractSpec {
        id: "sorite.docs",
        version: 1,
        title: "Documentation lookup",
        owner: "ide-languages",
        consumers: &["documentation viewer"],
        status: planned("Phase 3 task 034"),
    },
    ContractSpec {
        id: "sorite.files.format",
        version: 1,
        title: "Supporting-file formats",
        owner: "ide-core",
        consumers: &["editor", "Problems"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.files.embeddedRegions",
        version: 1,
        title: "Embedded language regions",
        owner: "ide-core",
        consumers: &["editor", "language servers"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.files.schema",
        version: 1,
        title: "Schema contributions",
        owner: "ide-core",
        consumers: &["supporting-file validation"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.vcs.provider",
        version: 1,
        title: "Version control provider: discovery, repository ownership, status, ignore",
        owner: "ide-vcs registry and providers (Git), driven by ide-core vcs",
        consumers: &[
            "Explorer",
            "status bar",
            "command registry",
            "watcher",
            "exclusions",
        ],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.vcs.diff",
        version: 1,
        title: "Version control base content and diffs",
        owner: "ide-vcs diff and providers (Git content, staging), driven by ide-core vcs::diff",
        consumers: &[
            "diff view",
            "editor change gutter",
            "provider change actions",
        ],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.vcs.operations",
        version: 1,
        title: "Version control operations (previewed, confirmed, supervised)",
        owner: "ide-vcs operation framework and providers (Git operations), driven by ide-core vcs::ops",
        consumers: &["operations view", "host native confirmation"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.vcs.history",
        version: 1,
        title: "Version control history and per-line annotation",
        owner: "ide-vcs history and providers (Git log, blame, commit graph), driven by ide-core vcs::history",
        consumers: &["history view", "editor annotations", "AI context"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.vcs.conflicts",
        version: 1,
        title: "Version control conflicts and three-way merge",
        owner: "ide-vcs merge and providers (Git index stages), driven by ide-core vcs::merge",
        consumers: &["merge editor"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.theme",
        version: 1,
        title: "Editor themes",
        owner: "ide-core theme",
        consumers: &["WebView theme", "egui"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.decorations",
        version: ide_contracts::decorations::DECORATIONS_VERSION,
        title: "Pattern and computed editor decorations",
        owner: "ide-core decorations (version 1 patterns from the manifest; version 2 compiled-in scan providers; version 3 line decorations from the host's facts)",
        consumers: &["editor"],
        status: ContractStatus::Implemented,
    },
    ContractSpec {
        id: "sorite.commands",
        version: 2,
        title: "Commands with metadata, contexts and menus",
        owner: "ide-core commands",
        consumers: &["palette", "menus", "keys", "toolbar", "context menus"],
        status: ContractStatus::Implemented,
    },
];

/// The contract with this id.
pub fn contract(id: &str) -> Option<&'static ContractSpec> {
    CONTRACTS.iter().find(|c| c.id == id)
}

/// `sorite.<area>[.<name>...]`: lowercase first letter per segment, ASCII
/// letters and digits (camelCase), at most 64 bytes. The grammar is
/// [`ide_contracts::ContractId`]'s.
pub fn valid_contract_id(id: &str) -> bool {
    ide_contracts::ContractId::parse(id).is_ok()
}

impl ContractSpec {
    /// The id as the shared contract type.
    pub fn contract_id(&self) -> ide_contracts::ContractId {
        ide_contracts::ContractId::parse(self.id).expect("contract ids are checked by a test")
    }

    /// The implemented version as the shared type (`major.0`).
    pub fn contract_version(&self) -> ide_contracts::ContractVersion {
        let minor = MINOR_VERSIONS
            .iter()
            .find(|(id, _)| *id == self.id)
            .map_or(0, |(_, m)| *m);
        ide_contracts::ContractVersion::new(
            u16::try_from(self.version).expect("contract versions fit in 16 bits"),
            minor,
        )
    }
}

/// A capability one extension offers through one contract, after
/// validation and migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityBinding {
    pub contract: String,
    /// The contract version the binding was written for.
    pub version: u32,
    /// Qualified id of the compiled-in provider (`publisher.ext/name`).
    pub provider: String,
    /// Language ids the binding applies to (empty: any).
    pub languages: Vec<String>,
}

/// What the host made of a binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingStatus {
    Available,
    /// This build does not offer the contract (yet).
    Unsupported(String),
    /// Written for a newer contract version than this build implements.
    Incompatible(String),
}

impl CapabilityBinding {
    /// Check the binding against this build's contracts.
    pub fn status(&self) -> BindingStatus {
        match contract(&self.contract) {
            None => BindingStatus::Unsupported(format!(
                "`{}` is not a contract this build knows",
                self.contract
            )),
            Some(spec) if self.version > spec.version => BindingStatus::Incompatible(format!(
                "written for {} version {}, this build implements version {}",
                spec.id, self.version, spec.version
            )),
            Some(ContractSpec {
                status: ContractStatus::Unsupported(why),
                ..
            }) => BindingStatus::Unsupported(format!(
                "{} is not available yet ({why})",
                spec_title(&self.contract)
            )),
            Some(_) => BindingStatus::Available,
        }
    }
}

fn spec_title(id: &str) -> &'static str {
    contract(id).map_or("this contract", |c| c.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_ids_are_valid_unique_and_language_roles_map_to_contracts() {
        let mut seen = std::collections::BTreeSet::new();
        for c in CONTRACTS {
            assert!(valid_contract_id(c.id), "{}", c.id);
            assert_eq!(c.contract_id().as_str(), c.id);
            assert_eq!(u32::from(c.contract_version().major), c.version);
            assert!(seen.insert(c.id), "duplicate {}", c.id);
            assert!(c.version >= 1);
            assert!(!c.consumers.is_empty());
        }
        for (_, id) in LANGUAGE_ROLE_CONTRACTS {
            assert!(contract(id).is_some(), "{id}");
        }
        for bad in [
            "sorite",
            "other.x",
            "sorite.Bad",
            "sorite.a-b",
            "sorite..x",
            "sorite.x.",
        ] {
            assert!(!valid_contract_id(bad), "{bad}");
        }
    }

    #[test]
    fn bindings_say_available_unsupported_or_incompatible() {
        let binding = |contract: &str, version| CapabilityBinding {
            contract: contract.into(),
            version,
            provider: "acme.x/p".into(),
            languages: Vec::new(),
        };
        assert_eq!(
            binding("sorite.language.tasks", 2).status(),
            BindingStatus::Available
        );
        assert!(matches!(
            binding("sorite.language.tasks", 9).status(),
            BindingStatus::Incompatible(_)
        ));
        assert!(
            matches!(binding("sorite.testing", 1).status(), BindingStatus::Unsupported(m) if m.contains("026"))
        );
        assert!(matches!(
            binding("sorite.nothing", 1).status(),
            BindingStatus::Unsupported(_)
        ));
    }
}
