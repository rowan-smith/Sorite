//! The Output view of the native shell: the core's output channels
//! (PF-011: core notices, language server logs) plus this window's own
//! messages, read incrementally by sequence number when the core marks
//! the channel changed. Every buffer is bounded.

use std::collections::VecDeque;
use std::time::SystemTime;

use ide_core::Ide;
use ide_core::output::{MAX_LINES, MAX_PAGE, NOTICES, OutputLevel, OutputLine};

/// The channel of messages this window raised itself (refusals and
/// failures of its own actions, which never pass through the core).
pub const WINDOW: &str = "workbench";

/// Lines kept of the window's own channel (the WebView's Output bound).
pub const MAX_WINDOW_LINES: usize = 200;

/// Pages one pull reads at most; the rest waits for the next change.
const MAX_PAGES_PER_PULL: usize = 4;

#[derive(Debug)]
pub struct OutputView {
    channel: String,
    /// The shown channel's lines, oldest first (at most [`MAX_LINES`]).
    lines: VecDeque<OutputLine>,
    last_seq: u64,
    /// Lines were dropped between reads (the core evicted them first).
    pub truncated: bool,
    window: VecDeque<OutputLine>,
    window_seq: u64,
    /// Reads of the core, for tests and counters.
    pub pulls: u64,
}

impl Default for OutputView {
    fn default() -> Self {
        Self {
            channel: NOTICES.into(),
            lines: VecDeque::new(),
            last_seq: 0,
            truncated: false,
            window: VecDeque::new(),
            window_seq: 0,
            pulls: 0,
        }
    }
}

impl OutputView {
    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// Record a message of this window.
    pub fn note(&mut self, level: OutputLevel, text: &str) {
        self.window_seq += 1;
        self.window.push_back(OutputLine {
            seq: self.window_seq,
            at: SystemTime::now(),
            level,
            text: text
                .chars()
                .take(ide_core::output::MAX_LINE_BYTES)
                .collect(),
        });
        while self.window.len() > MAX_WINDOW_LINES {
            self.window.pop_front();
        }
    }

    /// The channels to choose from: (id, label), the core's first.
    pub fn channels(&self, ide: &Ide) -> Vec<(String, String)> {
        let mut list: Vec<(String, String)> = ide
            .output_channels()
            .into_iter()
            .map(|c| (c.id, c.label))
            .collect();
        if !list.iter().any(|(id, _)| id == NOTICES) {
            list.insert(0, (NOTICES.into(), "Notices".into()));
        }
        list.push((WINDOW.into(), "Workbench".into()));
        list
    }

    /// Show another channel; its lines are read at the next pull.
    pub fn select(&mut self, id: &str) {
        if id == self.channel {
            return;
        }
        self.channel = id.into();
        self.lines.clear();
        self.last_seq = 0;
        self.truncated = false;
    }

    /// Read what is new on the shown channel. Called when the view is
    /// built and when the core marks output changed, never per frame.
    pub fn pull(&mut self, ide: &Ide) {
        if self.channel == WINDOW {
            return;
        }
        self.pulls += 1;
        for _ in 0..MAX_PAGES_PER_PULL {
            let Some(page) = ide.output_since(&self.channel, self.last_seq, MAX_PAGE) else {
                return;
            };
            self.truncated |= page.truncated && self.last_seq > 0;
            let full = page.lines.len() == MAX_PAGE;
            if let Some(last) = page.lines.last() {
                self.last_seq = last.seq;
            }
            self.lines.extend(page.lines);
            while self.lines.len() > MAX_LINES {
                self.lines.pop_front();
            }
            if !full {
                return;
            }
        }
    }

    /// The shown channel's lines, oldest first.
    pub fn lines(&self) -> impl Iterator<Item = &OutputLine> {
        let window = self.channel == WINDOW;
        self.window
            .iter()
            .filter(move |_| window)
            .chain(self.lines.iter().filter(move |_| !window))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::IdeOptions;
    use ide_core::config::ConfigPaths;

    #[test]
    fn the_window_channel_is_bounded_and_separate() {
        let mut v = OutputView::default();
        for i in 0..MAX_WINDOW_LINES + 5 {
            v.note(OutputLevel::Info, &format!("m{i}"));
        }
        assert_eq!(v.lines().count(), 0, "notices shown, not the window's");
        v.select(WINDOW);
        assert_eq!(v.lines().count(), MAX_WINDOW_LINES);
        assert_eq!(v.lines().next().unwrap().text, "m5", "oldest dropped");
    }

    #[test]
    fn core_notices_are_read_incrementally() {
        let dir = std::env::temp_dir().join(format!("nf-output-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("config");
        std::fs::create_dir_all(&config).unwrap();
        // A damaged settings file: the core raises a notice on poll.
        std::fs::write(config.join("settings.toml"), "this is = = not toml").unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
        let mut v = OutputView::default();
        v.pull(&ide);
        assert_eq!(v.lines().count(), 0, "nothing polled yet");
        let channels = v.channels(&ide);
        assert_eq!(channels.first().unwrap().0, NOTICES);
        assert_eq!(channels.last().unwrap().0, WINDOW);
        let _ = ide.poll(std::time::Instant::now());
        let before = ide
            .output_channels()
            .iter()
            .find(|c| c.id == NOTICES)
            .map_or(0, |c| c.len);
        assert!(before > 0, "the core logged a notice");
        v.pull(&ide);
        assert_eq!(v.lines().count(), before);
        v.pull(&ide);
        assert_eq!(v.lines().count(), before, "nothing read twice");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
