//! Memory by budget scope (NF-009): the specification splits budgets into
//! frontend overhead, core documents, each language service and the whole
//! workspace. This divides one process-tree sample into those scopes. The
//! application takes the sample (`ide_core::metrics`) and reports it.
//!
//! Boundaries, stated because they are estimates:
//! - *Whole tree* is the sum over the application and all its descendants.
//! - *Language service* is each server's own process; processes a server
//!   starts (build scripts, proc-macro servers) are in *other processes*.
//! - *Core documents* is the bytes of the open documents' text: a lower
//!   bound (undo history, syntax trees and indexes are not counted).
//! - *Frontend overhead* is the application process minus the core
//!   documents figure: an upper bound, since the core's other state lives
//!   in the same process.

use ide_core::metrics::ProcessTreeMemory;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub pid: u32,
    pub name: String,
    pub kib: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scopes {
    /// `"pss"` when every process reported PSS, else `"rss"` (shared pages
    /// then count once per process).
    pub measure: &'static str,
    pub whole_tree_kib: u64,
    pub application_kib: u64,
    pub document_text_kib: u64,
    pub frontend_overhead_kib: u64,
    pub services: Vec<Service>,
    pub other_processes_kib: u64,
}

/// Split `tree` (whose first process is the application) into scopes.
pub fn split(
    tree: &ProcessTreeMemory,
    service_pids: &[u32],
    document_bytes: u64,
) -> Option<Scopes> {
    let app = tree.processes.first()?;
    let pss = tree.total_pss_kib().is_some();
    let kib = |p: &ide_core::metrics::ProcessMemory| {
        if pss {
            p.pss_kib.unwrap_or(p.rss_kib)
        } else {
            p.rss_kib
        }
    };
    let whole: u64 = tree.processes.iter().map(kib).sum();
    let application = kib(app);
    let services: Vec<Service> = tree
        .processes
        .iter()
        .skip(1)
        .filter(|p| service_pids.contains(&p.pid))
        .map(|p| Service {
            pid: p.pid,
            name: p.name.clone(),
            kib: kib(p),
        })
        .collect();
    let in_services: u64 = services.iter().map(|s| s.kib).sum();
    let document_text_kib = document_bytes.div_ceil(1024);
    Some(Scopes {
        measure: if pss { "pss" } else { "rss" },
        whole_tree_kib: whole,
        application_kib: application,
        document_text_kib,
        frontend_overhead_kib: application.saturating_sub(document_text_kib),
        other_processes_kib: whole - application - in_services,
        services,
    })
}

impl Scopes {
    /// One JSON object, the shape the measurement kit reads.
    pub fn to_json(&self) -> String {
        let services: Vec<String> = self
            .services
            .iter()
            .map(|s| {
                format!(
                    "{{\"pid\":{},\"name\":{:?},\"kib\":{}}}",
                    s.pid, s.name, s.kib
                )
            })
            .collect();
        format!(
            "{{\"metric\":\"memory_scopes\",\"measure\":\"{}\",\"whole_tree_kib\":{},\"application_kib\":{},\"frontend_overhead_kib\":{},\"document_text_kib\":{},\"language_services\":[{}],\"other_processes_kib\":{}}}",
            self.measure,
            self.whole_tree_kib,
            self.application_kib,
            self.frontend_overhead_kib,
            self.document_text_kib,
            services.join(","),
            self.other_processes_kib
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::metrics::ProcessMemory;

    fn p(pid: u32, name: &str, rss: u64, pss: Option<u64>) -> ProcessMemory {
        ProcessMemory {
            pid,
            name: name.into(),
            rss_kib: rss,
            pss_kib: pss,
        }
    }

    #[test]
    fn splits_a_tree_into_budget_scopes() {
        let tree = ProcessTreeMemory {
            processes: vec![
                p(1, "sorite", 120_000, Some(100_000)),
                p(2, "rust-analyzer", 60_000, Some(50_000)),
                p(3, "proc-macro-srv", 9_000, Some(8_000)),
                p(4, "bash", 4_000, Some(3_000)),
            ],
        };
        let s = split(&tree, &[2, 99], 2 * 1024 * 1024).unwrap();
        assert_eq!(s.measure, "pss");
        assert_eq!(s.whole_tree_kib, 161_000);
        assert_eq!(s.document_text_kib, 2048);
        assert_eq!(s.frontend_overhead_kib, 100_000 - 2048);
        assert_eq!(s.services.len(), 1);
        assert_eq!(s.services[0].kib, 50_000);
        assert_eq!(s.other_processes_kib, 11_000);
        let json = s.to_json();
        assert!(
            json.contains(
                "\"language_services\":[{\"pid\":2,\"name\":\"rust-analyzer\",\"kib\":50000}]"
            ),
            "{json}"
        );
    }

    #[test]
    fn falls_back_to_rss_when_a_process_has_no_pss() {
        let tree = ProcessTreeMemory {
            processes: vec![p(1, "sorite", 100, Some(90)), p(2, "x", 50, None)],
        };
        let s = split(&tree, &[], 0).unwrap();
        assert_eq!((s.measure, s.whole_tree_kib), ("rss", 150));
        assert!(split(&ProcessTreeMemory::default(), &[], 0).is_none());
    }
}
