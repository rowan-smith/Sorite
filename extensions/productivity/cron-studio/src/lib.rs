//! Cron Studio (`sorite.cron`, P4E-062): a schedule is read the way the
//! scheduler that it is written for reads it, explained in words, and its
//! next and earlier runs are listed. The dialect is always given: nothing
//! here guesses one. Pure functions with bounds; nothing is read, run,
//! scheduled or kept.
//!
//! What each dialect accepts and when it runs is held to the schedulers'
//! own code: `tests/runs.txt` was written by them (see `tools/cron`).

#![forbid(unsafe_code)]

mod civil;
mod explain;
mod field;
mod parse;
mod places;
mod runs;

pub use civil::{Civil, from_epoch};
pub use parse::{Dialect, MAX_TEXT, Problem, Schedule, parse};
pub use places::{Place, is_crontab, place};
pub use runs::{Fixed, HORIZON_YEARS, MAX_RUNS, Run, Runs, Segment, Shift, Zone};

#[cfg(test)]
mod tests;
