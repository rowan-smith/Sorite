//! Caret phase: blink for a while after input, then steady (NF-004).
//!
//! A blinking caret repaints the window twice a second; egui cannot
//! repaint only the caret, so the blink is bounded: it stops
//! [`BLINK_FOR`] after the last input and the caret stays on. An idle
//! editor therefore costs no CPU after that. `steady` never blinks.

use std::time::{Duration, Instant};

/// Blinking stops this long after the last input.
pub const BLINK_FOR: Duration = Duration::from_secs(10);
/// Half a blink period: on for this long, then off for this long.
pub const HALF: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Blink for [`BLINK_FOR`] after input, then steady.
    #[default]
    Blink,
    /// Always on.
    Steady,
}

impl std::str::FromStr for Mode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "blink" => Ok(Self::Blink),
            "steady" => Ok(Self::Steady),
            other => Err(format!(
                "--caret: expected auto, blink or steady, not {other}"
            )),
        }
    }
}

/// The automatic choice (ADR 0045): blink where the window is drawn by a
/// GPU, steady where it is drawn in software, because a blink repaints the
/// whole window. On the measured virtual machine (software OpenGL) a blink
/// cost 0.36 s of CPU per 9 s at 1280 × 800 and about 3 s at 3840 × 2160,
/// against a budget of 0.05 s per 10 s.
pub fn auto(software: bool) -> Mode {
    if software { Mode::Steady } else { Mode::Blink }
}

/// `auto`, `blink` or `steady`; `None` for auto or anything unknown.
pub fn parse_setting(value: &str) -> Option<Mode> {
    value.parse().ok()
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Caret {
    pub mode: Mode,
    since: Option<Instant>,
}

impl Caret {
    pub fn new(mode: Mode) -> Self {
        Self { mode, since: None }
    }

    /// Input happened (typing, a click, focus): restart the blink with
    /// the caret on.
    pub fn input(&mut self, now: Instant) {
        self.since = Some(now);
    }

    /// Whether the caret shows at `now`, and when the next change is due
    /// (`None`: no repaint needed for the caret).
    pub fn phase(&self, now: Instant) -> (bool, Option<Duration>) {
        let since = match (self.mode, self.since) {
            (Mode::Steady, _) | (_, None) => return (true, None),
            (Mode::Blink, Some(since)) => since,
        };
        let elapsed = now.saturating_duration_since(since);
        if elapsed >= BLINK_FOR {
            return (true, None);
        }
        let half = HALF.as_nanos();
        let n = elapsed.as_nanos() / half;
        let next = Duration::from_nanos(((n + 1) * half - elapsed.as_nanos()) as u64);
        // The blink ends with the caret on.
        let next = next.min(BLINK_FOR - elapsed);
        (n.is_multiple_of(2), Some(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blinks_after_input_then_stays_on() {
        let t0 = Instant::now();
        let mut c = Caret::new(Mode::Blink);
        assert_eq!(c.phase(t0), (true, None), "no input yet: steady");
        c.input(t0);
        assert_eq!(c.phase(t0), (true, Some(HALF)));
        let (on, next) = c.phase(t0 + Duration::from_millis(700));
        assert!(!on);
        assert_eq!(next, Some(Duration::from_millis(300)));
        assert!(c.phase(t0 + Duration::from_millis(1100)).0);
        let (on, next) = c.phase(t0 + Duration::from_millis(9_300));
        assert!(on);
        assert_eq!(next, Some(Duration::from_millis(200)));
        assert_eq!(c.phase(t0 + BLINK_FOR), (true, None));
        assert_eq!(c.phase(t0 + Duration::from_secs(60)), (true, None));
    }

    #[test]
    fn steady_never_asks_for_a_repaint() {
        let t0 = Instant::now();
        let mut c = Caret::new(Mode::Steady);
        c.input(t0);
        for ms in [0, 400, 600, 5_000, 20_000] {
            assert_eq!(c.phase(t0 + Duration::from_millis(ms)), (true, None));
        }
        assert_eq!("steady".parse(), Ok(Mode::Steady));
        assert!("fast".parse::<Mode>().is_err());
        assert_eq!(parse_setting("auto"), None);
        assert_eq!(auto(true), Mode::Steady);
        assert_eq!(auto(false), Mode::Blink);
    }
}
