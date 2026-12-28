//! How many extensions run at once. One that nobody uses at the moment
//! makes room for another; one that works does not.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::lock;

/// Room for a number of processes, shared by all extensions.
#[derive(Debug, Clone)]
pub struct Slots(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    most: usize,
    state: Mutex<State>,
    freed: Condvar,
}

#[derive(Debug, Default)]
struct State {
    held: Vec<Held>,
    next: u64,
    waiting: usize,
}

#[derive(Debug)]
struct Held {
    id: u64,
    /// Since when nobody uses it.
    idle: Option<Instant>,
    leave: bool,
}

impl Default for Slots {
    /// Eight, as planned.
    fn default() -> Self {
        Self::new(8)
    }
}

impl Slots {
    pub fn new(most: usize) -> Self {
        Self(Arc::new(Inner {
            most,
            state: Mutex::default(),
            freed: Condvar::new(),
        }))
    }

    /// Room for one more, in use from the start. Waits until `give_up`
    /// says so.
    pub(crate) fn take(&self, mut give_up: impl FnMut() -> bool) -> Option<Slot> {
        lock(&self.0.state).waiting += 1;
        let id = loop {
            // Asked while nothing is held: what it looks at may be here.
            let over = give_up();
            let mut state = lock(&self.0.state);
            if state.held.len() < self.0.most {
                state.next += 1;
                let id = state.next;
                state.held.push(Held {
                    id,
                    idle: None,
                    leave: false,
                });
                break Some(id);
            }
            if over {
                break None;
            }
            // One leaves for each that waits: the one idle longest.
            if state.held.iter().filter(|h| h.leave).count() < state.waiting
                && let Some(one) = state
                    .held
                    .iter_mut()
                    .filter(|h| h.idle.is_some() && !h.leave)
                    .min_by_key(|h| h.idle)
            {
                one.leave = true;
            }
            drop(self.0.freed.wait_timeout(state, Duration::from_millis(20)));
        };
        lock(&self.0.state).waiting -= 1;
        id.map(|id| Slot {
            slots: self.clone(),
            id,
        })
    }
}

/// Room for one process, until it is dropped.
#[derive(Debug)]
pub(crate) struct Slot {
    slots: Slots,
    id: u64,
}

impl Slot {
    pub(crate) fn used(&self) {
        self.with(|h| {
            h.idle = None;
            h.leave = false;
        });
    }

    pub(crate) fn idle(&self) {
        self.with(|h| h.idle = Some(Instant::now()));
    }

    /// Whether another extension waits for this room.
    pub(crate) fn wanted(&self) -> bool {
        self.with(|h| h.leave)
    }

    fn with<R>(&self, f: impl FnOnce(&mut Held) -> R) -> R {
        let mut state = lock(&self.slots.0.state);
        let held = state.held.iter_mut().find(|h| h.id == self.id);
        f(held.expect("held until it is dropped"))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        lock(&self.slots.0.state).held.retain(|h| h.id != self.id);
        self.slots.0.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_idle_longest_leaves_and_one_that_works_does_not() {
        let slots = Slots::new(3);
        let works = slots.take(|| true).unwrap();
        let first = slots.take(|| true).unwrap();
        let second = slots.take(|| true).unwrap();
        assert!(slots.take(|| true).is_none());
        first.idle();
        std::thread::sleep(Duration::from_millis(2));
        second.idle();
        let mut first = Some(first);
        let fourth = slots.take(|| {
            if first.as_ref().is_some_and(Slot::wanted) {
                first = None;
            }
            false
        });
        assert!(fourth.is_some());
        assert!(first.is_none());
        assert!(!second.wanted() && !works.wanted());
    }

    #[test]
    fn one_that_is_used_again_stays() {
        let slots = Slots::new(1);
        let one = slots.take(|| true).unwrap();
        one.idle();
        let mut looked = 0;
        let other = slots.take(|| {
            looked += 1;
            if one.wanted() {
                one.used();
            }
            looked > 3
        });
        assert!(other.is_none());
        assert!(!one.wanted());
    }
}
