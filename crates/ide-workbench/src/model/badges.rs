//! View badges (ADR 0080 decision 5, AW-003): a view whose registry entry
//! names a badge query shows a count on its activity bar entry. Asked
//! through the core as the contributor while the entry is on a bar, again
//! after the registry changes or one of the view's `refresh_on`
//! invalidations; never polled. One request a view at a time.

use std::collections::{BTreeMap, BTreeSet};

use ide_core::Ide;
use ide_core::capabilities::CallTicket;
use ide_core::presentation::{BadgeData, BadgeLevel, ViewBadge};

/// Badges of the views on the activity bars.
#[derive(Debug, Default)]
pub struct Badges {
    views: BTreeMap<String, Entry>,
    /// Requests made (tests count them).
    pub requests: u64,
}

#[derive(Debug, Default)]
struct Entry {
    ticket: Option<CallTicket>,
    /// Asked again while a request was out: ask once more after it.
    again: bool,
    shown: Option<ViewBadge>,
    failed: Option<String>,
}

impl Badges {
    /// Follow the views `on_bar` (ids on an activity bar): forget the
    /// others, ask for new ones and for those `changed` (the registry) or
    /// refreshed by an invalidation kind in `kinds`, and take answers.
    /// Returns whether an answer is still awaited.
    pub fn follow(
        &mut self,
        ide: &mut Ide,
        on_bar: &[&str],
        changed: bool,
        kinds: &BTreeSet<String>,
    ) -> bool {
        let wanted: Vec<(String, bool)> = on_bar
            .iter()
            .filter_map(|id| {
                let v = ide.presentation().view(id)?;
                v.badge.as_ref()?;
                let refresh = changed || v.refresh_on.iter().any(|k| kinds.contains(k));
                Some(((*id).to_owned(), refresh))
            })
            .collect();
        self.views.retain(|id, e| {
            let keep = wanted.iter().any(|(w, _)| w == id);
            if !keep && let Some(ticket) = e.ticket {
                ide.cancel_capability(ticket);
            }
            keep
        });
        for (id, refresh) in wanted {
            let fresh = !self.views.contains_key(&id);
            let e = self.views.entry(id.clone()).or_default();
            if fresh || refresh || e.again {
                if e.ticket.is_some() {
                    e.again = true;
                    continue;
                }
                e.again = false;
                self.requests += 1;
                match ide.request_view_badge(&id) {
                    Ok(ticket) => e.ticket = Some(ticket),
                    Err(why) => e.failed = Some(why),
                }
            }
        }
        let mut waiting = false;
        for e in self.views.values_mut() {
            let Some(ticket) = e.ticket else {
                continue;
            };
            match ide.view_badge(ticket) {
                BadgeData::Pending => waiting = true,
                BadgeData::Ready(badge) => {
                    e.ticket = None;
                    e.failed = None;
                    e.shown = badge;
                }
                BadgeData::Failed(why) => {
                    e.ticket = None;
                    e.shown = None;
                    e.failed = Some(why);
                }
            }
            waiting |= e.again;
        }
        waiting
    }

    /// The badge to draw on `view`'s entry.
    pub fn get(&self, view: &str) -> Option<ViewBadge> {
        self.views.get(view)?.shown
    }

    /// Why the last request for `view` failed.
    pub fn failure(&self, view: &str) -> Option<&str> {
        self.views.get(view)?.failed.as_deref()
    }
}

/// A count as drawn: `99+` above 99.
pub fn count_text(count: u32) -> String {
    if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    }
}

/// The level in words, for the accessible name.
pub fn level_word(level: BadgeLevel) -> &'static str {
    match level {
        BadgeLevel::Info => "information",
        BadgeLevel::Warning => "warnings",
        BadgeLevel::Error => "errors",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_above_ninety_nine_are_shortened() {
        assert_eq!(count_text(7), "7");
        assert_eq!(count_text(99), "99");
        assert_eq!(count_text(100), "99+");
    }
}
