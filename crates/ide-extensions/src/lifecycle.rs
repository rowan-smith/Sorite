//! Extension lifecycle states and their typed transitions (PF-013).
//!
//! ```text
//! Installed ─▶ Resolved ─▶ Inactive ─▶ Activating ─▶ Active
//!     │            │          │  ▲          │            │
//!     ▼            ▼          │  └──────────┼── Deactivating ◀┘
//!  Disabled ◀── Failed ◀──────┴─────────────┘        │
//!     ▲                                               │
//!     └───────────────────────────────────────────────┘
//! ```
//!
//! A Tier 0 (declarative) extension runs no code: activating it registers
//! its behaviour contributions, deactivating it removes everything it
//! registered. Every move goes through [`Lifecycle::step`], which refuses
//! transitions the model does not allow.

/// Where an installed extension is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lifecycle {
    /// Found and its manifest read; not resolved yet (or waiting for
    /// consent).
    Installed,
    /// Host range, dependencies, contracts and id passed; nothing
    /// registered yet.
    Resolved,
    /// Listed (languages, commands, settings, themes), waiting for an
    /// activation event.
    Inactive,
    Activating,
    /// Behaviour contributions registered.
    Active,
    Deactivating,
    /// Could not be resolved or activated; the record says why.
    Failed,
    /// Turned off by the user or a profile.
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("an extension cannot go from {from:?} to {to:?}")]
pub struct TransitionError {
    pub from: Lifecycle,
    pub to: Lifecycle,
}

impl Lifecycle {
    /// Whether `self → to` is one allowed step.
    pub fn allows(self, to: Lifecycle) -> bool {
        use Lifecycle::*;
        matches!(
            (self, to),
            (Installed, Resolved | Failed | Disabled)
                | (Resolved, Inactive | Failed)
                | (Inactive, Activating | Installed | Failed | Disabled)
                | (Activating, Active | Failed)
                | (Active, Deactivating)
                | (Deactivating, Inactive | Installed | Failed | Disabled)
                | (Failed | Disabled, Installed)
        )
    }

    /// One step, or an error naming the refused move.
    pub fn step(self, to: Lifecycle) -> Result<Lifecycle, TransitionError> {
        if self.allows(to) {
            Ok(to)
        } else {
            Err(TransitionError { from: self, to })
        }
    }

    /// The steps from `self` to `to` (empty when already there): leave
    /// Active through Deactivating, restart Failed and Disabled through
    /// Installed and Resolved, reach Active through Activating.
    pub fn route(self, to: Lifecycle) -> Vec<Lifecycle> {
        use Lifecycle::*;
        let mut steps = Vec::new();
        let mut at = self;
        let mut push = |next: Lifecycle, at: &mut Lifecycle| {
            debug_assert!(at.allows(next), "{at:?} -> {next:?}");
            steps.push(next);
            *at = next;
        };
        if at == to {
            return steps;
        }
        if at == Active {
            push(Deactivating, &mut at);
        }
        if at == Activating {
            push(Failed, &mut at);
        }
        if at == to {
            return steps;
        }
        match to {
            Failed | Disabled => {
                if at == Resolved {
                    push(Failed, &mut at);
                }
                if at != to {
                    if !at.allows(to) {
                        push(Installed, &mut at);
                    }
                    push(to, &mut at);
                }
            }
            Installed => {
                if at == Resolved {
                    push(Failed, &mut at);
                }
                push(Installed, &mut at);
            }
            Resolved | Inactive | Activating | Active => {
                if matches!(at, Failed | Disabled | Deactivating)
                    || (to == Resolved && at == Inactive)
                {
                    push(Installed, &mut at);
                }
                if at == Installed {
                    push(Resolved, &mut at);
                }
                if at == Resolved && to != Resolved {
                    push(Inactive, &mut at);
                }
                if matches!(to, Activating | Active) {
                    push(Activating, &mut at);
                }
                if to == Active {
                    push(Active, &mut at);
                }
            }
            Deactivating => unreachable!("handled above"),
        }
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::Lifecycle::{self, *};

    const ALL: [Lifecycle; 8] = [
        Installed,
        Resolved,
        Inactive,
        Activating,
        Active,
        Deactivating,
        Failed,
        Disabled,
    ];

    #[test]
    fn steps_follow_the_model() {
        assert_eq!(Installed.step(Resolved), Ok(Resolved));
        assert!(Installed.step(Active).is_err());
        assert!(Active.step(Disabled).is_err());
        assert!(Resolved.step(Active).is_err());
        assert!(Disabled.step(Active).is_err());
        assert!(Failed.step(Inactive).is_err());
    }

    #[test]
    fn every_route_uses_allowed_steps() {
        for from in ALL {
            for to in ALL {
                if to == Deactivating {
                    continue;
                }
                let route = from.route(to);
                let mut at = from;
                for step in &route {
                    assert!(at.allows(*step), "{from:?} -> {to:?}: {at:?} -> {step:?}");
                    at = *step;
                }
                assert_eq!(at, to, "{from:?} -> {to:?}: {route:?}");
            }
        }
        assert_eq!(Active.route(Disabled), [Deactivating, Disabled]);
        assert_eq!(
            Disabled.route(Active),
            [Installed, Resolved, Inactive, Activating, Active]
        );
    }
}
