//! What an extension did and what it runs now (EM-014): its bounded
//! history from the registry, the work and processes it owns, and how
//! often its programs were started.
//!
//! Built when a details page asks and never kept, so nothing is computed
//! while no page is open. Ownership comes from the core's own records
//! (which provider a run belongs to, which languages use a server), never
//! from what a manifest says about itself. A language server several
//! extensions' languages use is listed for each with the others named:
//! its cost belongs to none of them alone.

use std::collections::{BTreeMap, BTreeSet};

use ide_extensions::ExtensionEvent;
use ide_extensions::query::{Measured, Usage};
use ide_process::ProviderCounts;

use super::Ide;
use crate::extension_disable::OperationKind;
use crate::invalidations::Invalidation;
use crate::resource_monitor::{MemoryMeasure, OwnedProcess, ResourceKind};

/// Processes listed for one extension.
pub const MAX_LISTED_PROCESSES: usize = 32;

/// A program an extension's features started, running now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionProcess {
    pub pid: u32,
    pub kind: ResourceKind,
    pub label: String,
    /// The other extensions that use the same process.
    pub shared_with: Vec<String>,
}

/// Measured use of one process tree an extension's features started.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessUsage {
    pub label: String,
    /// Processes in the tree.
    pub processes: usize,
    /// The platform's first measure it has, named for what it is.
    pub memory: Option<(MemoryMeasure, u64)>,
    /// Percent of one CPU; `None` on the first sample and where the
    /// system gives none.
    pub cpu_percent: Option<f64>,
    /// Other extensions using it: its figures belong to none of them
    /// alone and are left out of every extension's total.
    pub shared_with: Vec<String>,
}

/// What the system measures of one extension's processes (EM-015). Its
/// data and work inside the Sorite process are not here: they share that
/// process's memory and CPU and are not measured apart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtensionUsage {
    pub processes: Vec<ProcessUsage>,
    /// The sum over the processes only it uses, when every one of them
    /// was measured by a measure that can be summed.
    pub own_memory: Option<(MemoryMeasure, u64)>,
    pub own_cpu_percent: Option<f64>,
    /// What the sample could not measure, in words.
    pub limitations: Vec<String>,
}

/// Lines of an extension's record in its diagnostics.
pub const MAX_CODE_LINES: usize = 100;

/// How the code of an extension is (EM-017).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtensionCode {
    /// Its process runs now. It starts with a call and ends when unused.
    pub running: bool,
    /// Since it was last turned on.
    pub starts: u64,
    pub calls: u64,
    /// It failed too often and is not started again until the extension is
    /// turned off and on. Why, as Sorite says it.
    pub stays_off: Option<String>,
    /// What was noted last, oldest first, at most [`MAX_CODE_LINES`]. The
    /// flag: Sorite says it; everything else is the extension's own words.
    pub record: Vec<(bool, String)>,
}

/// One extension's diagnostics, read now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtensionDiagnostics {
    pub extension: String,
    /// Newest first, at most [`ide_extensions::history::MAX_EVENTS`].
    pub history: Vec<ExtensionEvent>,
    /// Older events no longer kept.
    pub dropped: u64,
    /// Work it owns now, by kind (kinds with none are left out).
    pub operations: Vec<(OperationKind, usize)>,
    /// At most [`MAX_LISTED_PROCESSES`].
    pub processes: Vec<ExtensionProcess>,
    /// How many run, listed or not.
    pub processes_running: usize,
    /// Starts and failures since Sorite started of the language servers
    /// and version control programs it uses.
    pub launches: Vec<(String, ProviderCounts)>,
    /// `None` while nothing is sampled
    /// ([`Ide::set_extension_resources_visible`]) and before the first
    /// sample.
    pub usage: Option<ExtensionUsage>,
    /// `None` without code of its own, and where none can run.
    pub code: Option<ExtensionCode>,
}

/// Who owns what, from the enabled extensions: built once for a pass over
/// the processes.
#[derive(Debug, Default)]
pub(crate) struct Owners {
    /// Provider id -> extension.
    providers: BTreeMap<String, BTreeSet<String>>,
    /// Language server id -> the extensions whose languages use it.
    servers: BTreeMap<String, BTreeSet<String>>,
    /// Version control process owner (`vcs.<provider>`) -> extension.
    vcs: BTreeMap<String, BTreeSet<String>>,
}

impl Owners {
    fn get(map: &BTreeMap<String, BTreeSet<String>>, key: &str) -> Vec<String> {
        map.get(key)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub(crate) fn of_provider(&self, provider: &str) -> Vec<String> {
        Self::get(&self.providers, provider)
    }

    pub(crate) fn of_server(&self, server: &str) -> Vec<String> {
        Self::get(&self.servers, server)
    }

    pub(crate) fn of_vcs(&self, owner: &str) -> Vec<String> {
        Self::get(&self.vcs, owner)
    }
}

impl Ide {
    pub(crate) fn extension_owners(&self) -> Owners {
        let mut owners = Owners::default();
        for binding in self.extensions.active_contributions().capabilities {
            owners
                .providers
                .entry(binding.item.provider)
                .or_default()
                .insert(binding.extension_id);
        }
        for language in self.languages.iter() {
            if let ide_languages::DefinitionSource::Extension(id) = &language.source
                && let Some(server) = &language.server
            {
                owners
                    .servers
                    .entry(server.id.clone())
                    .or_default()
                    .insert(id.clone());
            }
        }
        for record in self.extensions.records().iter().filter(|r| r.is_enabled()) {
            for provider in self.vcs_providers_of(&record.id) {
                owners
                    .vcs
                    .entry(format!("vcs.{provider}"))
                    .or_default()
                    .insert(record.id.clone());
            }
        }
        owners
    }

    /// `id`'s diagnostics now, or `None` for an unknown id.
    pub fn extension_diagnostics(&self, id: &str) -> Option<ExtensionDiagnostics> {
        let record = self.extensions.get(id)?;
        let mut operations: Vec<(OperationKind, usize)> = Vec::new();
        for op in self.owned_operations(id) {
            match operations.iter_mut().find(|(k, _)| *k == op.kind) {
                Some((_, n)) => *n += 1,
                None => operations.push((op.kind, 1)),
            }
        }
        let owned: Vec<OwnedProcess> = self
            .owned_processes()
            .into_iter()
            .filter(|p| p.extensions.iter().any(|e| e == id))
            .collect();
        let owners = self.extension_owners();
        let counts = ide_process::launch_stats().by_provider;
        let launches = owners
            .servers
            .iter()
            .chain(&owners.vcs)
            .filter(|(_, extensions)| extensions.contains(id))
            .filter_map(|(provider, _)| Some((provider.clone(), *counts.get(provider)?)))
            .collect();
        Some(ExtensionDiagnostics {
            extension: id.to_owned(),
            history: record.history.iter().rev().cloned().collect(),
            dropped: record.history.dropped(),
            operations,
            processes_running: owned.len(),
            processes: owned
                .into_iter()
                .take(MAX_LISTED_PROCESSES)
                .map(|p| ExtensionProcess {
                    pid: p.pid,
                    kind: p.kind,
                    label: p.label,
                    shared_with: p.extensions.into_iter().filter(|e| e != id).collect(),
                })
                .collect(),
            launches,
            usage: self.extension_usage(id),
            code: self.module_code(id),
        })
    }

    fn extension_usage(&self, id: &str) -> Option<ExtensionUsage> {
        let sample = self.current_resource_sample()?;
        if sample.unavailable.is_some() {
            return Some(ExtensionUsage {
                limitations: sample.unavailable.iter().cloned().collect(),
                ..ExtensionUsage::default()
            });
        }
        let processes: Vec<ProcessUsage> = sample
            .rows
            .iter()
            .filter(|r| r.extensions.iter().any(|e| e == id))
            .map(|r| ProcessUsage {
                label: r.label.clone(),
                processes: r.processes,
                memory: sample
                    .measures
                    .iter()
                    .find_map(|m| Some((*m, r.memory.get(*m)?))),
                cpu_percent: r.cpu_percent,
                shared_with: r.extensions.iter().filter(|e| *e != id).cloned().collect(),
            })
            .collect();
        let own: Vec<&ProcessUsage> = processes
            .iter()
            .filter(|p| p.shared_with.is_empty())
            .collect();
        let own_memory = match own.as_slice() {
            [] => None,
            [one] => one.memory,
            [first, rest @ ..] => first.memory.filter(|(m, _)| m.sums()).and_then(|first| {
                rest.iter().try_fold(first, |(measure, sum), p| {
                    p.memory
                        .filter(|(m, _)| *m == measure)
                        .map(|(_, kib)| (measure, sum + kib))
                })
            }),
        };
        let own_cpu_percent = (!own.is_empty())
            .then(|| own.iter().map(|p| p.cpu_percent).sum::<Option<f64>>())
            .flatten();
        Some(ExtensionUsage {
            processes,
            own_memory,
            own_cpu_percent,
            limitations: sample.limitations.clone(),
        })
    }

    /// Every extension's own measured use, for the memory and CPU sorts;
    /// `None` while nothing is sampled.
    pub(crate) fn extensions_measured(&self) -> Option<Measured> {
        let sample = self.current_resource_sample()?;
        let owners: BTreeSet<&String> = sample.rows.iter().flat_map(|r| &r.extensions).collect();
        Some(
            owners
                .into_iter()
                .filter_map(|id| {
                    let usage = self.extension_usage(id)?;
                    Some((
                        id.clone(),
                        Usage {
                            memory_kib: usage.own_memory.map(|(_, kib)| kib),
                            cpu_percent: usage.own_cpu_percent,
                        },
                    ))
                })
                .collect(),
        )
    }

    /// A language server crashed or could not run: an error of every
    /// extension whose languages use it. The message is redacted like any
    /// other process output Sorite logs.
    pub(crate) fn note_server_error(&mut self, server: &str, message: &str) {
        let extensions = self.extension_owners().of_server(server);
        if extensions.is_empty() {
            return;
        }
        let first = message.lines().next().unwrap_or_default();
        let reason = format!("{server}: {}", ide_process::redact(first));
        for id in extensions {
            self.extensions.note_error(&id, &reason);
        }
        self.mark(Invalidation::Extensions);
    }
}
