//! A stream of a service's resource as the Services window shows it
//! (DS-003): the output channel's lines read by number, paused, searched
//! and copied. And how measurements are written.

use std::collections::VecDeque;
use std::time::UNIX_EPOCH;

use ide_core::Ide;
use ide_core::contracts::MetricUnit;
use ide_core::output::{MAX_LINES, MAX_PAGE, OutputLine};
use ide_core::services::StreamView;

#[derive(Debug)]
pub struct LogView {
    /// The stream and its run these lines are of.
    of: Option<(u64, u64)>,
    lines: VecDeque<OutputLine>,
    last_seq: u64,
    /// Lines of this run that are no longer there.
    left_out: bool,
    /// New lines are not read.
    pub paused: bool,
    /// Stay at the newest line.
    pub follow: bool,
    pub times: bool,
    pub search: String,
    matches: Vec<usize>,
    matched: Option<(u64, String)>,
}

impl Default for LogView {
    fn default() -> Self {
        Self {
            of: None,
            lines: VecDeque::new(),
            last_seq: 0,
            left_out: false,
            paused: false,
            follow: true,
            times: true,
            search: String::new(),
            matches: Vec::new(),
            matched: None,
        }
    }
}

impl LogView {
    /// Read what is new of `stream`. Another stream, or the same one
    /// started over, starts empty.
    pub fn pull(&mut self, ide: &Ide, stream: &StreamView) {
        if self.of != Some((stream.id, stream.run)) {
            *self = Self {
                of: Some((stream.id, stream.run)),
                follow: self.follow,
                times: self.times,
                search: std::mem::take(&mut self.search),
                ..Self::default()
            };
        }
        if self.paused {
            return;
        }
        // Bounded: a channel holds this much at most.
        for _ in 0..=MAX_LINES / MAX_PAGE {
            let Some(page) = ide.output_since(&stream.channel, self.last_seq, MAX_PAGE) else {
                return;
            };
            // Numbers go on when a stream starts over: only a gap after
            // something was read, or in the first run, is a loss.
            self.left_out |= page.truncated && (self.last_seq > 0 || stream.run == 1);
            let full = page.lines.len() == MAX_PAGE;
            if let Some(last) = page.lines.last() {
                self.last_seq = last.seq;
            }
            self.lines.extend(page.lines);
            while self.lines.len() > MAX_LINES {
                self.lines.pop_front();
                self.left_out = true;
            }
            if !full {
                return;
            }
        }
    }

    /// The number of the last line read, for noticing that there is more
    /// while paused.
    pub fn waiting(&self, ide: &Ide, stream: &StreamView) -> u64 {
        let newest = ide
            .output_channels()
            .into_iter()
            .find(|c| c.id == stream.channel)
            .map_or(0, |c| c.last_seq);
        newest.saturating_sub(self.last_seq)
    }

    pub fn left_out(&self) -> bool {
        self.left_out
    }

    /// Lines that hold the searched text, in any case, by position.
    pub fn matches(&mut self) -> &[usize] {
        let now = (self.last_seq, self.search.trim().to_lowercase());
        if self.matched.as_ref() != Some(&now) {
            self.matches = self
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| now.1.is_empty() || l.text.to_lowercase().contains(&now.1))
                .map(|(i, _)| i)
                .collect();
            self.matched = Some(now);
        }
        &self.matches
    }

    pub fn line(&self, at: usize) -> Option<&OutputLine> {
        self.lines.get(at)
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The shown lines, for the clipboard.
    pub fn text(&mut self) -> String {
        let shown = self.matches().to_vec();
        let mut out = String::new();
        for line in shown.into_iter().filter_map(|i| self.lines.get(i)) {
            if self.times {
                out.push_str(&time(line));
                out.push(' ');
            }
            out.push_str(&line.text);
            out.push('\n');
        }
        out
    }
}

/// When a line was written, in UTC: `08:30:15`.
pub fn time(line: &OutputLine) -> String {
    let s = line
        .at
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() % 86_400);
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// A measurement for people.
pub fn amount(unit: MetricUnit, value: f64) -> String {
    let bytes = |v: f64| {
        const STEPS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
        let mut v = v;
        let mut step = 0;
        while v.abs() >= 1024.0 && step + 1 < STEPS.len() {
            v /= 1024.0;
            step += 1;
        }
        if step == 0 {
            format!("{v:.0} {}", STEPS[step])
        } else {
            format!("{v:.1} {}", STEPS[step])
        }
    };
    match unit {
        MetricUnit::Count if value.fract() == 0.0 => format!("{value:.0}"),
        MetricUnit::Count => format!("{value:.1}"),
        MetricUnit::Percent => format!("{value:.0}%"),
        MetricUnit::Bytes => bytes(value),
        MetricUnit::BytesPerSecond => format!("{}/s", bytes(value)),
        MetricUnit::Milliseconds => format!("{value:.0} ms"),
    }
}

/// A chart of one metric: its words and how high it goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    /// `Memory: 184.0 MiB now, 180.0 MiB to 184.0 MiB`.
    pub text: String,
    /// The value at the top; the bottom is zero.
    pub top: f64,
}

pub fn chart(title: &str, unit: MetricUnit, samples: &[f64]) -> Chart {
    let Some(last) = samples.last() else {
        return Chart {
            text: format!("{title}: nothing measured yet"),
            top: 1.0,
        };
    };
    let low = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let high = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let top = match unit {
        // More than 100% is possible: several processors.
        MetricUnit::Percent => high.max(100.0),
        // Some room above the line.
        _ => (high * 1.2).max(1.0),
    };
    Chart {
        text: format!(
            "{title}: {} now, {} to {}",
            amount(unit, *last),
            amount(unit, low),
            amount(unit, high)
        ),
        top,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurements_read_well() {
        use MetricUnit::{Bytes, BytesPerSecond, Count, Milliseconds, Percent};
        for (unit, value, words) in [
            (Count, 12.0, "12"),
            (Count, 1.25, "1.2"),
            (Percent, 41.6, "42%"),
            (Bytes, 512.0, "512 B"),
            (Bytes, 188_743_680.0, "180.0 MiB"),
            (BytesPerSecond, 2048.0, "2.0 KiB/s"),
            (Milliseconds, 14.4, "14 ms"),
        ] {
            assert_eq!(amount(unit, value), words);
        }
        let c = chart("Processor", Percent, &[10.0, 250.0, 40.0]);
        assert_eq!(c.text, "Processor: 40% now, 10% to 250%");
        assert_eq!(c.top, 250.0);
        assert_eq!(chart("Processor", Percent, &[10.0]).top, 100.0);
        assert_eq!(chart("Load", Count, &[]).text, "Load: nothing measured yet");
    }
}
