//! A synthetic, non-Git provider (tests only, never shipped) proves the
//! contract is not Git-shaped: discovery and ownership in a mixed
//! workspace (a synthetic repository inside a Git one and the reverse),
//! status, capability negotiation without any Git capability, a contract
//! version this build does not implement, and turning a provider off.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::{ctx, repo, temp, write};
use ide_contracts::ContractVersion;
use ide_vcs::git::{GitProvider, GlobalExcludes};
use ide_vcs::model::capabilities;
use ide_vcs::{
    CONTRACT_VERSION, Capability, Change, FileStatus, Label, Limits, Offer, Registry, Repository,
    StatusContext, StatusReport, VcsError, VcsProvider,
};

/// Repositories are folders holding `.synthetic/`; status is read from
/// `.synthetic/status`, one `<M|A|D|?> <relative path>` per line.
#[derive(Debug)]
struct Synthetic {
    contract: ContractVersion,
}

impl VcsProvider for Synthetic {
    fn id(&self) -> &str {
        "synthetic"
    }
    fn label(&self) -> &str {
        "Synthetic"
    }
    fn offer(&self) -> Offer {
        Offer {
            contract: self.contract,
            capabilities: capabilities(&[Capability::Status]),
            provider_capabilities: Vec::new(),
        }
    }
    fn metadata_names(&self) -> &[&str] {
        &[".synthetic"]
    }
    fn probe(&self, dir: &Path) -> Vec<Repository> {
        let storage = dir.join(".synthetic");
        if !storage.is_dir() {
            return Vec::new();
        }
        vec![Repository {
            provider: "synthetic".into(),
            root: dir.to_path_buf(),
            storage: storage.clone(),
            common_storage: storage,
            working_tree: true,
            initialised: true,
            read_only: false,
            labels: vec![Label::new("synthetic.depot", "Depot")],
            revision: Some("change 42".into()),
        }]
    }
    fn status(&self, repo: &Repository, ctx: &StatusContext) -> Result<StatusReport, VcsError> {
        if ctx.cancel.is_cancelled() {
            return Err(VcsError::Cancelled);
        }
        let text = fs::read_to_string(repo.storage.join("status")).unwrap_or_default();
        let mut report = StatusReport {
            revision: repo.revision.clone(),
            ..StatusReport::default()
        };
        for line in text.lines() {
            let Some((code, path)) = line.split_once(' ') else {
                continue;
            };
            let change = match code {
                "M" => Change::Modified,
                "A" => Change::Added,
                "D" => Change::Deleted,
                _ => Change::Untracked,
            };
            if report.files.len() >= ctx.max_files {
                report.truncated = true;
                break;
            }
            report.files.push(FileStatus {
                path: repo.root.join(path),
                is_dir: false,
                change,
                states: vec![Label::new("synthetic.pending", "Pending submit")],
            });
        }
        Ok(report)
    }
}

fn synthetic(path: &Path, status: &str) {
    write(&path.join(".synthetic").join("status"), status);
}

fn providers(version: ContractVersion) -> Vec<Arc<dyn VcsProvider>> {
    vec![
        Arc::new(GitProvider::discovered(GlobalExcludes::None)),
        Arc::new(Synthetic { contract: version }),
    ]
}

#[test]
fn a_mixed_workspace_has_one_owner_per_path_across_providers() {
    let (_t, base) = temp();
    // Root 1: Git, with a synthetic repository inside, which holds a Git
    // repository of its own.
    let git_root = base.join("app");
    repo(&git_root);
    let depot = git_root.join("depot");
    synthetic(&depot, "M main.c\nA new.c\n");
    let inner = depot.join("third_party");
    repo(&inner);
    // Root 2: synthetic only.
    let other = base.join("assets");
    synthetic(&other, "D old.png\n");

    let mut registry = Registry::new(providers(CONTRACT_VERSION));
    assert!(registry.refused().is_empty());
    // Every enabled provider has the shared provider header.
    let headers: Vec<String> = registry
        .headers()
        .iter()
        .map(|h| h.id.to_string())
        .collect();
    assert_eq!(headers, ["sorite.vcs/git", "sorite.vcs/synthetic"]);
    for header in registry.headers() {
        assert_eq!(header.contract.as_str(), ide_vcs::CONTRACT_ID);
        assert_eq!(header.version, CONTRACT_VERSION);
        assert_eq!(header.origin, ide_contracts::Origin::BuiltIn);
        assert_eq!(header.target, ide_contracts::ExecutionTarget::Local);
    }
    let found = registry.discover(
        &[git_root.clone(), other.clone()],
        Limits::default(),
        &|_| false,
        &ide_vcs::Cancel::new(),
    );
    registry.apply(found);
    let owner = |p: &Path| {
        registry
            .owner(p)
            .map(|r| (r.provider.clone(), r.root.clone()))
    };
    assert_eq!(
        owner(&git_root.join("README.md")),
        Some(("git".into(), git_root.clone()))
    );
    assert_eq!(
        owner(&depot.join("main.c")),
        Some(("synthetic".into(), depot.clone()))
    );
    assert_eq!(
        owner(&inner.join("README.md")),
        Some(("git".into(), inner.clone()))
    );
    assert_eq!(
        owner(&other.join("old.png")),
        Some(("synthetic".into(), other.clone()))
    );
    // Deepest first.
    assert_eq!(registry.repositories()[0].root, inner);

    // Status comes from each owner's provider through the same contract.
    let depot_repo = registry.owner(&depot).unwrap().clone();
    let provider = registry.provider(&depot_repo.provider).unwrap().clone();
    let report = provider.status(&depot_repo, &ctx(&base)).unwrap();
    let changes: Vec<_> = report.files.iter().map(|f| f.change.id()).collect();
    assert_eq!(changes, ["modified", "added"]);
    assert_eq!(report.revision.as_deref(), Some("change 42"));

    // Capability negotiation: no ignore rules, no Git capability.
    let offer = provider.offer();
    assert!(offer.has(Capability::Status));
    assert!(!offer.has(Capability::IgnoreRules));
    assert!(offer.provider_capabilities.is_empty());
    assert!(provider.ignore_rules().is_none());

    // Git's status of the outer repository does not list what the nested
    // synthetic repository owns as Git's: the consumer filters by owner.
    let git_repo = registry.owner(&git_root).unwrap().clone();
    let git = registry.provider("git").unwrap().clone();
    let outer = git.status(&git_repo, &ctx(&base)).unwrap();
    assert!(outer.files.iter().any(|f| f.path == depot), "{outer:?}");
    let owned: Vec<_> = outer
        .files
        .iter()
        .filter(|f| registry.owns(&git_repo, &f.path))
        .collect();
    assert!(
        owned.iter().all(|f| !f.path.starts_with(&depot)),
        "{owned:?}"
    );

    // Removing a root forgets only what it needed.
    registry.retain_roots(std::slice::from_ref(&git_root));
    assert!(registry.repositories().iter().all(|r| r.root != other));
    assert!(registry.repositories().iter().any(|r| r.root == depot));
}

#[test]
fn a_newer_contract_is_refused_and_a_provider_can_be_turned_off() {
    let (_t, base) = temp();
    let depot = base.join("depot");
    synthetic(&depot, "M a\n");

    let registry = Registry::new(providers(ContractVersion::new(
        CONTRACT_VERSION.major + 1,
        0,
    )));
    assert_eq!(registry.refused().len(), 1);
    assert_eq!(registry.refused()[0].provider, "synthetic");
    assert!(registry.refused()[0].reason.contains("contract version"));
    assert!(matches!(
        registry.refused()[0].error,
        Some(ide_contracts::ContractError::Version { .. })
    ));
    assert!(
        registry
            .headers()
            .iter()
            .all(|h| h.id.local() != "synthetic")
    );
    assert!(registry.provider("synthetic").is_none());
    let found = registry.discover(
        std::slice::from_ref(&depot),
        Limits::default(),
        &|_| false,
        &ide_vcs::Cancel::new(),
    );
    assert!(found.repositories.is_empty(), "{found:?}");

    // An older contract version is accepted.
    let older = Registry::new(providers(ContractVersion::new(0, 0)));
    assert!(older.provider("synthetic").is_some());

    // Turned off: a registry without it finds nothing there, and applying
    // a discovery drops repositories of providers no longer enabled.
    let mut both = Registry::new(providers(CONTRACT_VERSION));
    let found = both.discover(
        std::slice::from_ref(&depot),
        Limits::default(),
        &|_| false,
        &ide_vcs::Cancel::new(),
    );
    assert_eq!(found.repositories.len(), 1);
    let mut git_only = Registry::new(vec![Arc::new(GitProvider::discovered(
        GlobalExcludes::None,
    ))]);
    git_only.apply(found.clone());
    assert!(git_only.repositories().is_empty());
    both.apply(found);
    assert_eq!(both.repositories().len(), 1);
    both.clear();
    assert!(both.repositories().is_empty());

    // Two providers with one id: the second is refused.
    let twice = Registry::new(vec![
        Arc::new(Synthetic {
            contract: CONTRACT_VERSION,
        }),
        Arc::new(Synthetic {
            contract: CONTRACT_VERSION,
        }),
    ]);
    assert_eq!(twice.providers().len(), 1);
    assert_eq!(twice.refused().len(), 1);
}
