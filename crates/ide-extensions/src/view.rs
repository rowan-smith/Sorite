//! The Extensions view model (EM-004, ADR 0070): one snapshot both
//! frontends render, built from the registry when asked and never kept.
//!
//! Rows, chip counts and the parsed query come from
//! [`ExtensionsView::build`]; one extension's details from
//! [`ExtensionDetails::build`]. Frontends render them and never filter,
//! sort or track lifecycle themselves (owner amendment 7).

use crate::categories;
use crate::metadata::{Author, Platform};
use crate::query::{ExtensionQuery, SortKey};
use crate::status::{DisplayStatus, Status};
use crate::{
    ActivationEvent, ExtensionRecord, ExtensionRegistry, ExtensionSource, Manifest, PackageOrigin,
    Provenance, Trust,
};

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionRow {
    pub id: String,
    pub name: String,
    /// Empty when the manifest could not be read.
    pub version: String,
    pub authors: Vec<String>,
    pub publisher: String,
    pub categories: Vec<&'static str>,
    pub tags: Vec<String>,
    pub trust: Trust,
    pub status: DisplayStatus,
    /// The extension declares at least one setting, so the row shows a
    /// settings button (whatever its status: a disabled extension can be
    /// configured).
    pub has_settings: bool,
}

/// How many records each chip would add, over every installed record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facets {
    pub installed: usize,
    pub bundled: usize,
    pub official: usize,
    pub third_party: usize,
    /// Always 0 until signing exists; frontends do not show the chip.
    pub verified: usize,
    pub enabled: usize,
    pub disabled: usize,
    pub active: usize,
    pub inactive: usize,
    pub failed: usize,
    pub incompatible: usize,
    pub awaiting_permissions: usize,
    /// Every category in vocabulary order, with its count (zeros included,
    /// so the chip row is stable).
    pub categories: Vec<(&'static str, usize)>,
}

/// The list as one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionsView {
    /// Matching rows in the query's order.
    pub rows: Vec<ExtensionRow>,
    pub facets: Facets,
    /// The parsed query (its canonical text is `query.to_text()`).
    pub query: ExtensionQuery,
    /// Problems with the query, to show beside the search field.
    pub problems: Vec<String>,
    /// Whether the query's sort applies (a resource sort needs a
    /// measurement; without one the order is by name).
    pub sort_available: bool,
    /// The registry generation this snapshot was built from.
    pub generation: u64,
}

/// What a frontend keeps to restore the list after leaving it (for an
/// extension's settings, for example). Plain data; the core keeps none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListState {
    pub query: String,
    pub selected: Option<String>,
    /// The id of the first visible row, for the scroll position.
    pub anchor: Option<String>,
}

impl ExtensionsView {
    /// Build the list for `query_text`. Cost: one pass over the records
    /// plus the sort; nothing is cached.
    pub fn build(registry: &ExtensionRegistry, query_text: &str) -> Self {
        Self::build_measured(registry, query_text, None)
    }

    /// [`Self::build`] with what the host measures now, if it does.
    pub fn build_measured(
        registry: &ExtensionRegistry,
        query_text: &str,
        measured: Option<&crate::query::Measured>,
    ) -> Self {
        let query = ExtensionQuery::parse(query_text);
        let records = registry.records();
        let none = crate::query::Measured::new();
        let rows = query
            .run_measured(records, measured.unwrap_or(&none))
            .into_iter()
            .map(|i| row(&records[i]))
            .collect();
        Self {
            rows,
            facets: facets(records),
            problems: query.problems.clone(),
            sort_available: !query.sort.is_measured() || measured.is_some(),
            query,
            generation: registry.generation(),
        }
    }

    /// Where a restored list state lands: the selection if it is still
    /// listed, and the anchor if it is (else the first row).
    pub fn restore(&self, state: &ListState) -> (Option<&ExtensionRow>, Option<&ExtensionRow>) {
        let find = |id: &Option<String>| {
            id.as_ref()
                .and_then(|id| self.rows.iter().find(|r| &r.id == id))
        };
        (
            find(&state.selected),
            find(&state.anchor).or(self.rows.first()),
        )
    }
}

fn row(record: &ExtensionRecord) -> ExtensionRow {
    let manifest = record.manifest.as_ref();
    ExtensionRow {
        id: record.id.clone(),
        name: manifest.map_or_else(|| record.id.clone(), |m| m.name.clone()),
        version: manifest.map_or_else(String::new, |m| m.version.clone()),
        authors: manifest.map_or_else(Vec::new, |m| {
            m.metadata.authors.iter().map(|a| a.name.clone()).collect()
        }),
        publisher: manifest.map_or_else(String::new, |m| m.publisher.clone()),
        categories: manifest.map_or_else(|| vec!["other"], categories::effective),
        tags: manifest.map_or_else(Vec::new, |m| m.metadata.tags.clone()),
        trust: record.trust(),
        status: record.status(),
        has_settings: manifest.is_some_and(|m| !m.contributes.settings.is_empty()),
    }
}

fn facets(records: &[ExtensionRecord]) -> Facets {
    let mut f = Facets {
        installed: records.len(),
        categories: categories::CATEGORIES.iter().map(|c| (*c, 0)).collect(),
        ..Facets::default()
    };
    for record in records {
        let trust = record.trust();
        f.bundled += usize::from(trust == Trust::Bundled);
        f.official += usize::from(trust.is_official());
        f.third_party += usize::from(trust == Trust::ThirdParty);
        f.verified += usize::from(trust.is_verified());
        let status = record.status().status;
        f.enabled += usize::from(status.is_enabled());
        match status {
            Status::Active => f.active += 1,
            Status::Inactive => f.inactive += 1,
            Status::AwaitingPermissions => f.awaiting_permissions += 1,
            Status::Failed => f.failed += 1,
            Status::Incompatible => f.incompatible += 1,
            Status::Disabled => f.disabled += 1,
        }
        let listed = record
            .manifest
            .as_ref()
            .map_or_else(|| vec!["other"], categories::effective);
        for category in listed {
            if let Some(slot) = f.categories.iter_mut().find(|(c, _)| *c == category) {
                slot.1 += 1;
            }
        }
    }
    f
}

/// A dependency and whether it is satisfied now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyView {
    pub id: String,
    pub version: Option<String>,
    /// Installed and enabled (inactive or active).
    pub satisfied: bool,
}

/// Where the record came from, as the host recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// Compiled into this build.
    BuiltIn,
    /// A folder in the user's extension directory.
    Folder {
        location: std::path::PathBuf,
        digest: String,
        /// Unix seconds; `None` for records older than EM-002.
        first_seen: Option<u64>,
        last_changed: Option<u64>,
        /// The package it was installed from (P4-035).
        package: Option<PackageOrigin>,
    },
    /// Found, but its manifest could not be read.
    Unreadable {
        location: Option<std::path::PathBuf>,
    },
}

/// One extension's details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionDetails {
    pub row: ExtensionRow,
    pub description: String,
    pub authors: Vec<Author>,
    pub license: Option<String>,
    pub repository: Option<String>,
    pub homepage: Option<String>,
    /// `None`: every platform.
    pub platforms: Option<Vec<Platform>>,
    pub manifest_version: Option<u32>,
    pub requires: Vec<DependencyView>,
    /// Installed extensions that require this one.
    pub dependents: Vec<String>,
    pub conflicts: Vec<String>,
    /// `(kind, count)` for each contribution kind it has.
    pub contributions: Vec<(&'static str, usize)>,
    /// It has code of its own.
    pub has_code: bool,
    /// Requested permissions with the reasons the manifest gives.
    pub permissions: Vec<(String, String)>,
    /// What is granted, per workspace key (the open workspace first).
    pub granted: Vec<(String, Vec<String>)>,
    pub origin: Origin,
    /// Always `None`: signing is deferred.
    pub signer: Option<String>,
    /// Declared and implicit activation events, as manifest text.
    pub activation: Vec<String>,
    /// Problems accepted when loading (old ids, ignored categories).
    pub notes: Vec<String>,
}

impl ExtensionDetails {
    /// Details of `id` (the enabled record first, as the registry finds
    /// it), or `None` when nothing has that id.
    pub fn build(registry: &ExtensionRegistry, id: &str) -> Option<Self> {
        let record = registry.get(id)?;
        let manifest = record.manifest.as_ref();
        let enabled = |dep: &str| {
            registry
                .records()
                .iter()
                .any(|r| r.id == dep && r.status().status.is_enabled())
        };
        let requires = manifest.map_or_else(Vec::new, |m| {
            m.requires
                .iter()
                .map(|d| DependencyView {
                    id: d.id.clone(),
                    version: d.version.clone(),
                    satisfied: enabled(&d.id),
                })
                .collect()
        });
        let mut dependents: Vec<String> = registry
            .records()
            .iter()
            .filter(|r| {
                r.manifest
                    .as_ref()
                    .is_some_and(|m| m.requires.iter().any(|d| d.id == record.id))
            })
            .map(|r| r.id.clone())
            .collect();
        dependents.sort();
        dependents.dedup();
        let contributions = manifest.map_or_else(Vec::new, |m| {
            contributed(m)
                .into_iter()
                .map(|(kind, names)| (kind, names.len()))
                .collect()
        });
        let permissions = manifest.map_or_else(Vec::new, |m| {
            m.permissions
                .iter()
                .map(|p| (p.permission.to_string(), p.reason.clone()))
                .collect()
        });
        let mut granted: Vec<(String, Vec<String>)> = record
            .install
            .as_ref()
            .map(|install| {
                registry
                    .grants()
                    .granted_everywhere(install.key())
                    .into_iter()
                    .map(|(w, p)| (w.to_owned(), p.iter().cloned().collect()))
                    .collect()
            })
            .unwrap_or_default();
        let current = registry.workspace();
        granted.sort_by(|a, b| (a.0 != current).cmp(&(b.0 != current)).then(a.0.cmp(&b.0)));
        let origin = match (&record.provenance, &record.source) {
            (Some(Provenance::BuiltIn), _) => Origin::BuiltIn,
            (
                Some(Provenance::Folder {
                    location, digest, ..
                }),
                _,
            ) => {
                let times = record
                    .install
                    .as_ref()
                    .and_then(|i| registry.installations().get(i.key()));
                Origin::Folder {
                    location: location.clone(),
                    digest: digest.clone(),
                    first_seen: times.and_then(|r| r.first_seen),
                    last_changed: times.and_then(|r| r.last_changed),
                    package: times.and_then(|r| r.package.clone()),
                }
            }
            (None, ExtensionSource::User(path)) => Origin::Unreadable {
                location: Some(path.clone()),
            },
            (None, ExtensionSource::Bundled) => Origin::Unreadable { location: None },
        };
        let activation = manifest.map_or_else(Vec::new, |m| {
            m.activation_events().iter().map(event_text).collect()
        });
        Some(Self {
            row: row(record),
            description: manifest.map_or_else(String::new, |m| m.description.clone()),
            authors: manifest.map_or_else(Vec::new, |m| m.metadata.authors.clone()),
            license: manifest.and_then(|m| m.metadata.license.clone()),
            repository: manifest.and_then(|m| m.metadata.repository.clone()),
            homepage: manifest.and_then(|m| m.metadata.homepage.clone()),
            platforms: manifest
                .and_then(|m| m.metadata.platforms.as_ref())
                .map(|p| p.iter().copied().collect()),
            manifest_version: manifest.map(|m| m.manifest_version),
            requires,
            dependents,
            conflicts: manifest.map_or_else(Vec::new, |m| m.conflicts.clone()),
            contributions,
            has_code: manifest.is_some_and(|m| m.code.is_some()),
            permissions,
            granted,
            origin,
            signer: None,
            activation,
            notes: record.notes.clone(),
        })
    }
}

/// `(kind, names)` for each contribution kind a manifest has, in the
/// details' order: what installing it would add.
pub fn contributed(m: &Manifest) -> Vec<(&'static str, Vec<String>)> {
    let c = &m.contributes;
    fn names<T>(items: &[T], name: impl Fn(&T) -> &str) -> Vec<String> {
        items.iter().map(|i| name(i).to_owned()).collect()
    }
    [
        ("languages", names(&c.languages, |l| &l.name)),
        ("themes", names(&c.themes, |t| &t.label)),
        ("colour themes", names(&c.color_themes, |t| &t.label)),
        ("font profiles", names(&c.typography, |t| &t.label)),
        (
            "appearance bundles",
            names(&c.appearance_bundles, |b| &b.label),
        ),
        ("icon packs", names(&c.icon_packs, |p| &p.label)),
        ("commands", names(&c.commands, |t| &t.title)),
        ("views", names(&c.views, |v| &v.title)),
        ("tabs", names(&c.tabs, |t| &t.title)),
        ("status items", names(&c.status_items, |s| &s.id)),
        ("schemas", names(&c.schemas, |s| &s.label)),
        ("run templates", names(&c.run_templates, |t| &t.title)),
        ("references", names(&c.references, |r| &r.id)),
        ("templates", names(&c.templates, |t| &t.prefix)),
        ("services", names(&c.services, |s| &s.title)),
        ("settings", names(&c.settings, |s| &s.id)),
        ("decorations", names(&c.decorations, |d| &d.id)),
        ("keymaps", names(&c.keymaps, |k| &k.id)),
        (
            "capabilities",
            names(&m.capability_bindings(), |b| &b.contract),
        ),
        ("adapters", names(&c.adapters, |a| &a.id)),
    ]
    .into_iter()
    .filter(|(_, names)| !names.is_empty())
    .collect()
}

fn event_text(event: &ActivationEvent) -> String {
    event.name()
}

/// The sort a view applies (for a frontend's sort menu).
pub fn sort_keys() -> [SortKey; 9] {
    [
        SortKey::Name,
        SortKey::Author,
        SortKey::Publisher,
        SortKey::Category,
        SortKey::Status,
        SortKey::Version,
        SortKey::Memory,
        SortKey::Cpu,
        SortKey::Activation,
    ]
}
