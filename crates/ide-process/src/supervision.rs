//! The supervised-service policy shared by long-lived helper processes
//! (language servers, debug adapters, later declared adapters): when a
//! crashed service is started again, how long it waits, when it gives up,
//! and what happens while its execution target is disconnected.
//!
//! This is bookkeeping only. It owns no process and no thread: the owner
//! of a service (the language-service manager, the debug subsystem) asks
//! it what to do and acts. Every decision takes the current time, so the
//! policy is tested without sleeping.
//!
//! Rules (ADR 0057, PF-011):
//! - **Crash budget.** A crash counts against [`ServicePolicy::max_restarts`].
//!   A service that ran for [`ServicePolicy::stable_run`] before crashing
//!   gets a fresh budget; one that crashes right after starting does not.
//! - **Capped backoff.** The n-th restart waits `restart_backoff * n`, at
//!   most [`ServicePolicy::max_backoff`].
//! - **No restart without demand.** A service nobody needs (no open
//!   document, no live session) is not restarted.
//! - **Launch failures are not crashes.** A process that ended on its own
//!   before it finished starting would fail the same way again; it is
//!   retried on request or when its tools change, never on a timer.
//! - **Targets.** While a service's execution target is disconnected it is
//!   suspended: no restart is due, whatever the budget. Reconnection makes
//!   it startable again with a fresh budget.

use std::time::{Duration, Instant};

/// Restart and lifetime limits of one kind of supervised service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServicePolicy {
    /// Automatic restarts after crashes before giving up (0: never).
    pub max_restarts: u32,
    /// The first restart waits this long, the n-th `n` times as long.
    pub restart_backoff: Duration,
    /// The longest wait before a restart.
    pub max_backoff: Duration,
    /// Uptime after which a crash no longer counts towards the budget.
    pub stable_run: Duration,
}

impl ServicePolicy {
    /// Language servers: three restarts, 2 s, 4 s, 6 s apart.
    pub const LANGUAGE_SERVER: ServicePolicy = ServicePolicy {
        max_restarts: 3,
        restart_backoff: Duration::from_secs(2),
        max_backoff: Duration::from_secs(60),
        stable_run: Duration::from_secs(120),
    };

    /// Debug adapters: a session's adapter is never restarted behind the
    /// person's back (the debuggee's state would be lost); a crash ends the
    /// session and the next session starts a new adapter on demand.
    pub const DEBUG_ADAPTER: ServicePolicy = ServicePolicy {
        max_restarts: 0,
        restart_backoff: Duration::from_secs(2),
        max_backoff: Duration::from_secs(60),
        stable_run: Duration::from_secs(120),
    };

    /// The wait before restart number `restart` (1-based).
    pub fn backoff(&self, restart: u32) -> Duration {
        self.restart_backoff
            .saturating_mul(restart)
            .min(self.max_backoff)
    }
}

/// What to do about a service that stopped unexpectedly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Start it again at this time.
    Restart { at: Instant },
    /// Leave it stopped until asked (budget spent, not needed, or a launch
    /// failure).
    GiveUp,
}

/// Why a service stopped unexpectedly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The process died or its connection broke while it was running.
    Crash,
    /// The process ended on its own before it finished starting: a launch
    /// problem (wrong runtime, bad arguments), not a crash.
    LaunchFailure,
    /// The service fell out of step (a refused message broke ordered
    /// synchronisation) and must be started again at once.
    LostSync,
}

/// Restart bookkeeping of one supervised service.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Supervision {
    restarts: u32,
    restart_at: Option<Instant>,
    started_at: Option<Instant>,
    suspended: bool,
}

impl Supervision {
    pub fn new() -> Self {
        Self::default()
    }

    /// A process for the service was started.
    pub fn started(&mut self, now: Instant) {
        self.started_at = Some(now);
        self.restart_at = None;
    }

    /// Restarts counted against the current budget.
    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// When the service last started.
    pub fn started_at(&self) -> Option<Instant> {
        self.started_at
    }

    /// The service stopped unexpectedly. `wanted`: something still needs
    /// it (open documents, a live session).
    pub fn stopped(
        &mut self,
        policy: &ServicePolicy,
        stop: Stop,
        wanted: bool,
        now: Instant,
    ) -> Decision {
        if stop == Stop::Crash
            && self
                .started_at
                .is_some_and(|t| now.duration_since(t) >= policy.stable_run)
        {
            self.restarts = 0;
        }
        self.restarts += 1;
        self.restart_at = None;
        let retry = stop != Stop::LaunchFailure
            && wanted
            && self.restarts <= policy.max_restarts
            && !self.suspended;
        if !retry {
            return Decision::GiveUp;
        }
        let at = match stop {
            Stop::LostSync => now,
            _ => now + policy.backoff(self.restarts),
        };
        self.restart_at = Some(at);
        Decision::Restart { at }
    }

    /// Whether a scheduled restart is due.
    pub fn restart_due(&self, now: Instant) -> bool {
        !self.suspended && self.restart_at.is_some_and(|t| now >= t)
    }

    /// The scheduled restart, for the owner's next wake-up.
    pub fn restart_at(&self) -> Option<Instant> {
        if self.suspended {
            None
        } else {
            self.restart_at
        }
    }

    /// An explicit restart by the person: a fresh budget.
    pub fn reset(&mut self) {
        self.restarts = 0;
        self.restart_at = None;
    }

    /// The service's execution target disconnected: nothing restarts until
    /// it is back.
    pub fn suspend(&mut self) {
        self.suspended = true;
        self.restart_at = None;
    }

    /// The target reconnected: startable again with a fresh budget. Returns
    /// whether the service was suspended.
    pub fn resume(&mut self) -> bool {
        let was = self.suspended;
        self.suspended = false;
        if was {
            self.restarts = 0;
        }
        was
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: ServicePolicy = ServicePolicy::LANGUAGE_SERVER;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn crashes_back_off_then_give_up() {
        let t0 = Instant::now();
        let mut s = Supervision::new();
        let mut now = t0;
        for n in 1..=3 {
            s.started(now);
            now += secs(1);
            let decision = s.stopped(&P, Stop::Crash, true, now);
            assert_eq!(
                decision,
                Decision::Restart {
                    at: now + secs(2 * n)
                }
            );
            assert!(!s.restart_due(now));
            now += secs(2 * n);
            assert!(s.restart_due(now));
        }
        s.started(now);
        assert_eq!(
            s.stopped(&P, Stop::Crash, true, now + secs(1)),
            Decision::GiveUp
        );
        assert_eq!(s.restart_at(), None);
    }

    #[test]
    fn a_stable_run_earns_a_fresh_budget() {
        let t0 = Instant::now();
        let mut s = Supervision::new();
        s.started(t0);
        s.stopped(&P, Stop::Crash, true, t0 + secs(1));
        s.started(t0 + secs(3));
        s.stopped(&P, Stop::Crash, true, t0 + secs(4));
        assert_eq!(s.restarts(), 2);
        s.started(t0 + secs(10));
        let late = t0 + secs(10) + P.stable_run;
        assert_eq!(
            s.stopped(&P, Stop::Crash, true, late),
            Decision::Restart { at: late + secs(2) }
        );
        assert_eq!(s.restarts(), 1);
    }

    #[test]
    fn launch_failures_and_unneeded_services_are_not_restarted() {
        let now = Instant::now();
        let mut s = Supervision::new();
        s.started(now);
        assert_eq!(
            s.stopped(&P, Stop::LaunchFailure, true, now),
            Decision::GiveUp
        );
        let mut s = Supervision::new();
        s.started(now);
        assert_eq!(s.stopped(&P, Stop::Crash, false, now), Decision::GiveUp);
        let mut s = Supervision::new();
        s.started(now);
        assert_eq!(
            s.stopped(&P, Stop::LostSync, true, now),
            Decision::Restart { at: now },
            "lost sync restarts at once"
        );
        // Debug adapters are never restarted automatically.
        let mut s = Supervision::new();
        s.started(now);
        assert_eq!(
            s.stopped(&ServicePolicy::DEBUG_ADAPTER, Stop::Crash, true, now),
            Decision::GiveUp
        );
    }

    #[test]
    fn backoff_is_capped() {
        let policy = ServicePolicy {
            max_restarts: 100,
            ..P
        };
        assert_eq!(policy.backoff(1), secs(2));
        assert_eq!(policy.backoff(29), secs(58));
        assert_eq!(policy.backoff(31), secs(60));
        assert_eq!(policy.backoff(u32::MAX), secs(60));
    }

    #[test]
    fn a_disconnected_target_suspends_restarts_until_it_returns() {
        let now = Instant::now();
        let mut s = Supervision::new();
        s.started(now);
        s.stopped(&P, Stop::Crash, true, now);
        s.suspend();
        assert!(
            !s.restart_due(now + secs(3600)),
            "no restart loop while away"
        );
        assert_eq!(s.restart_at(), None);
        // A crash while suspended is never scheduled.
        assert_eq!(s.stopped(&P, Stop::Crash, true, now), Decision::GiveUp);
        assert!(s.resume());
        assert_eq!(s.restarts(), 0, "fresh budget after reconnection");
        assert!(!s.resume());
    }
}
