//! Language servers that give way when memory is short (P4H-010).
//!
//! A server without open files stops after its grace period and one with
//! open files never does, however long they stay hidden. When the machine
//! runs out of memory that costs more than it gives:
//!
//! - **Memory is getting short** (under a quarter is free): a server
//!   without open files stops without waiting for its grace period.
//! - **Memory is short** (under a tenth): the server whose files have been
//!   hidden longest stops as well, one at each reading. It starts again
//!   when one of its files is shown.
//!
//! Never stopped here: a server with a file on screen, one that somebody
//! waits for (a request, a debug session, an analysis of an agent), and one
//! that became ready less than [`MIN_RESIDENCE`] ago or whose files were on
//! screen less than [`MIN_HIDDEN`] ago, so that switching back and forth
//! does not start servers again and again. Text and undo belong to the core
//! and are untouched.
//!
//! In the mode **Economy** ([`IntelligenceMode`]) memory need not be short:
//! a server stops once its files have been hidden for [`ECONOMY_HIDDEN`],
//! on every system (P4E-072).
//!
//! Memory is read only while a server could give way, once every
//! [`SAMPLE_EVERY`]. Only Linux tells how much is free
//! ([`crate::indexing`]); elsewhere nothing is read and nothing stops here.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_languages::lsp::{ServiceKey, ServiceUse};

use crate::Ide;
use crate::Notice;
use crate::config::IntelligenceMode;
use crate::indexing::governor::MemoryPressure;

/// Between two readings of the memory.
const SAMPLE_EVERY: Duration = Duration::from_secs(30);
/// How long a server runs before it may give way.
const MIN_RESIDENCE: Duration = Duration::from_secs(120);
/// How long all files of a server must have been hidden.
const MIN_HIDDEN: Duration = Duration::from_secs(300);

/// The same in Economy, where memory is not short.
const ECONOMY_HIDDEN: Duration = Duration::from_secs(600);
/// How long a server without files stays in Full.
const FULL_GRACE: Duration = Duration::from_secs(1800);

/// Between two looks at which servers are in use, while none is not.
const LOOK_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
pub(super) struct Reclaim {
    /// Files on screen; `None` until a frontend says so, and then no server
    /// with open files gives way.
    shown: Option<BTreeSet<PathBuf>>,
    /// Since when all files of a server are hidden.
    hidden: HashMap<ServiceKey, Instant>,
    /// The next reading, while some server could give way.
    next: Option<Instant>,
    looked: Option<Instant>,
    /// The readings of a test, in place of the machine's.
    #[cfg(any(test, feature = "testing"))]
    pretend: Option<MemoryPressure>,
    /// Servers the person was told about in Economy: once each.
    told: BTreeSet<String>,
}

impl Reclaim {
    fn pressure(&self) -> Option<MemoryPressure> {
        #[cfg(any(test, feature = "testing"))]
        if self.pretend.is_some() {
            return self.pretend;
        }
        crate::indexing::platform::memory()
    }

    /// The servers to stop now, of those that are quiet.
    fn choose(
        &self,
        quiet: &[ServiceUse],
        pressure: MemoryPressure,
        now: Instant,
    ) -> Vec<ServiceKey> {
        if pressure == MemoryPressure::Normal {
            return Vec::new();
        }
        let old = |since: Instant, least: Duration| now.saturating_duration_since(since) >= least;
        let settled = quiet.iter().filter(|q| old(q.ready_since, MIN_RESIDENCE));
        let (with_files, without): (Vec<_>, Vec<_>) = settled.partition(|q| q.has_documents);
        let mut stop: Vec<ServiceKey> = without.into_iter().map(|q| q.key.clone()).collect();
        if stop.is_empty() && pressure == MemoryPressure::Critical {
            stop.extend(
                with_files
                    .into_iter()
                    .filter_map(|q| Some((self.hidden.get(&q.key)?, &q.key)))
                    .filter(|(since, _)| old(**since, MIN_HIDDEN))
                    .min_by_key(|(since, _)| **since)
                    .map(|(_, key)| key.clone()),
            );
        }
        stop
    }
}

/// What the profile and the mode say about servers without files.
pub(crate) fn service_policy(
    profile: &crate::profile::Profile,
    mode: IntelligenceMode,
) -> ide_languages::lsp::ResourcePolicy {
    let mut policy = profile.resources.policy();
    if mode == IntelligenceMode::Full {
        policy.idle_grace = policy.idle_grace.max(FULL_GRACE);
    }
    policy
}

impl Ide {
    /// The files on screen, from the frontend. A file whose server gave way
    /// gets it back when it is shown.
    pub(crate) fn set_shown_files(&mut self, visible: &[PathBuf]) {
        let shown: BTreeSet<PathBuf> = visible.iter().cloned().collect();
        let reclaim = &mut self.resource_monitor.reclaim;
        if reclaim.shown.as_ref() == Some(&shown) {
            return;
        }
        reclaim.shown = Some(shown);
        reclaim.next = None;
        reclaim.looked = None;
        self.return_reclaimed();
    }

    fn return_reclaimed(&mut self) {
        let Some(shown) = &self.resource_monitor.reclaim.shown else {
            return;
        };
        let back: Vec<_> = self
            .documents
            .values_mut()
            .filter(|d| d.reclaimed && shown.contains(&d.path))
            .map(|d| {
                d.reclaimed = false;
                d.id
            })
            .collect();
        for id in back {
            self.attach_service(id);
        }
    }

    pub(crate) fn reclaim_tick(&mut self, now: Instant) {
        let reclaim = &mut self.resource_monitor.reclaim;
        let due = match (reclaim.next, reclaim.looked) {
            (Some(at), _) => now >= at,
            (None, Some(at)) => now >= at + LOOK_EVERY,
            (None, None) => true,
        };
        if !due {
            return;
        }
        reclaim.next = None;
        reclaim.looked = Some(now);
        let mut unseen = self.services.uses();
        let shown = self.resource_monitor.reclaim.shown.as_ref();
        for doc in self.documents.values() {
            if let Some(key) = &doc.service
                && (self.is_analysis_only(doc.id) || shown.is_none_or(|s| s.contains(&doc.path)))
            {
                unseen.retain(|s| &s.key != key);
            }
        }
        let reclaim = &mut self.resource_monitor.reclaim;
        reclaim
            .hidden
            .retain(|key, _| unseen.iter().any(|s| &s.key == key));
        for s in &unseen {
            reclaim.hidden.entry(s.key.clone()).or_insert(now);
        }
        if unseen.is_empty() {
            return;
        }
        let economy = self.settings.language_servers.mode == IntelligenceMode::Economy;
        let pressure = reclaim.pressure();
        // Where nothing can be read there is nothing to wake up for.
        if pressure.is_none() && !economy {
            return;
        }
        reclaim.next = Some(now + SAMPLE_EVERY);
        unseen.retain(|s| !s.waited_for);
        let short = pressure.map_or_else(Vec::new, |p| reclaim.choose(&unseen, p, now));
        let rested: Vec<ServiceKey> = unseen
            .iter()
            .filter(|s| economy && s.has_documents && !short.contains(&s.key))
            .filter(|s| now.saturating_duration_since(s.ready_since) >= MIN_RESIDENCE)
            .filter(|s| {
                let since = reclaim.hidden.get(&s.key);
                since.is_some_and(|t| now.saturating_duration_since(*t) >= ECONOMY_HIDDEN)
            })
            .map(|s| s.key.clone())
            .collect();
        for key in short {
            self.reclaim_service(&key, true);
        }
        for key in rested {
            self.reclaim_service(&key, false);
        }
    }

    /// Stop the server at `key`, because memory is short (`short`) or to
    /// save it in Economy.
    fn reclaim_service(&mut self, key: &ServiceKey, short: bool) {
        let mut files = 0;
        for doc in self.documents.values_mut() {
            if doc.service.as_ref() == Some(key) {
                doc.service = None;
                doc.reclaimed = true;
                doc.diagnostics.clear();
                doc.inactive.clear();
                files += 1;
            }
        }
        if files > 0 {
            self.reset_semantics();
            self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
            let told = &mut self.resource_monitor.reclaim.told;
            if short {
                self.notices.push(Notice::Info(format!(
                    "Memory is short: {} was stopped, because none of its open files is on \
                     screen. It starts again when you show one.",
                    key.server_id
                )));
            } else if told.insert(key.server_id.clone()) {
                self.notices.push(Notice::Info(format!(
                    "Economy: {} was stopped, because none of its open files was on screen for \
                     10 minutes. It starts again when you show one.",
                    key.server_id
                )));
            } else {
                log::info!("economy: {} was stopped", key.server_id);
            }
        } else {
            log::info!("memory is short: {} was stopped early", key.server_id);
        }
        self.services.stop(key);
    }

    pub(crate) fn reclaim_deadline(&self) -> Option<Instant> {
        self.resource_monitor.reclaim.next
    }

    /// Pretend that the machine reports `pressure`.
    #[cfg(any(test, feature = "testing"))]
    pub fn pretend_memory_pressure(&mut self, pressure: MemoryPressure) {
        self.resource_monitor.reclaim.pretend = Some(pressure);
    }

    /// The same as [`poll`](Self::poll) would do at `now` for the servers
    /// that may give way.
    #[cfg(any(test, feature = "testing"))]
    pub fn reclaim_at(&mut self, now: Instant) {
        self.resource_monitor.reclaim.next = None;
        self.resource_monitor.reclaim.looked = None;
        self.reclaim_tick(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> ServiceKey {
        ServiceKey {
            root: "/w".into(),
            server_id: name.into(),
            target: ide_languages::lsp::ExecutionTarget::Local,
        }
    }

    #[test]
    fn servers_give_way_in_order_and_only_after_a_while() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let quiet = |name: &str, has_documents: bool| ServiceUse {
            key: key(name),
            ready_since: start,
            has_documents,
            waited_for: false,
        };
        let all = [quiet("a", true), quiet("b", true), quiet("empty", false)];
        let mut r = Reclaim::default();
        r.hidden.insert(key("a"), at(200));
        r.hidden.insert(key("b"), at(100));
        use MemoryPressure::{Critical, Elevated, Normal};
        assert!(r.choose(&all, Normal, at(9_000)).is_empty());
        assert!(r.choose(&all, Critical, at(119)).is_empty());
        // The one without files first, whatever the pressure.
        assert_eq!(r.choose(&all, Elevated, at(120)), [key("empty")]);
        assert_eq!(r.choose(&all, Critical, at(900)), [key("empty")]);
        // Then the one hidden longest, only when memory is short.
        assert!(r.choose(&all[..2], Elevated, at(900)).is_empty());
        assert!(r.choose(&all[..2], Critical, at(399)).is_empty());
        assert_eq!(r.choose(&all[..2], Critical, at(400)), [key("b")]);
        assert_eq!(r.choose(&all[..1], Critical, at(500)), [key("a")]);
    }
}
