//! Output channels (PF-011): bounded, append-only logs that any frontend
//! pulls by sequence number.
//!
//! - `notices` holds every core notice (level, time, text);
//! - `language/<server id>` holds a server's `window/logMessage` lines and
//!   the (redacted) lines it writes to stderr;
//! - `network` holds one line per outbound request (PF-012): purpose,
//!   caller, host, bytes and outcome, never a body or a credential;
//! - `services/<connection>/<number>` holds a stream of a service's
//!   resource (DS-003), as it is followed. It goes with its connection;
//! - `extension/<id>` holds what commands that call an extension's code
//!   answered (EM-017).
//!
//! An [`OutputLine`] is one message with one level and time; a message that
//! spans several lines (a compiler error with context) stays one entry, so
//! its text may hold newlines. Each channel keeps at most [`MAX_LINES`]
//! entries and [`MAX_BYTES`] bytes, each entry cut to [`MAX_LINE_BYTES`];
//! the oldest entries go first. At most
//! [`MAX_CHANNELS`] channels exist: the least recently written one (never
//! `notices`) goes when another is needed. Sequence numbers are per
//! channel, start at 1 and never repeat, so a reader that asks for lines
//! after one that was evicted is told so (`truncated`).
//!
//! Appending marks `Invalidation::Output { channel }`; a channel appearing
//! or going away marks `Registry { OutputChannels }`.

use std::collections::{HashMap, VecDeque};
use std::time::SystemTime;

use crate::Ide;
use crate::invalidations::{Invalidation, RegistryKind};
use crate::subsystem::{Cx, Subsystem};

/// Lines one channel keeps.
pub const MAX_LINES: usize = 2000;
/// Bytes of text one channel keeps.
pub const MAX_BYTES: usize = 512 * 1024;
/// Longest line kept; longer lines are cut and end with `…`.
pub const MAX_LINE_BYTES: usize = 2000;
/// Channels kept at once.
pub const MAX_CHANNELS: usize = 64;
/// Most lines one [`Ide::output_since`] page returns.
pub const MAX_PAGE: usize = 1000;
/// The channel of core notices.
pub const NOTICES: &str = "notices";
/// The channel of outbound requests.
pub const NETWORK: &str = "network";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutputKind {
    Notices,
    Language,
    /// The outbound request log (PF-012).
    Network,
    /// A stream of a service's resource (DS-003).
    Service,
    /// What the code of an extension answered (EM-017).
    Extension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputLevel {
    Error,
    Warning,
    Info,
    /// Verbose log output (`window/logMessage` type log or debug).
    Log,
    /// A line the process wrote to stderr.
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputChannelInfo {
    pub id: String,
    pub label: String,
    pub kind: OutputKind,
    /// Lines currently kept.
    pub len: usize,
    /// Sequence number of the newest line (0 when none was written).
    pub last_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputLine {
    pub seq: u64,
    pub at: SystemTime,
    pub level: OutputLevel,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OutputPage {
    pub lines: Vec<OutputLine>,
    /// Sequence number of the oldest line still kept (`last_seq + 1` when
    /// the channel is empty).
    pub first_seq: u64,
    /// Lines after `after_seq` were evicted before this read.
    pub truncated: bool,
}

#[derive(Debug)]
struct Channel {
    label: String,
    kind: OutputKind,
    lines: VecDeque<OutputLine>,
    bytes: usize,
    last_seq: u64,
    /// Order of the last write, for choosing which channel to drop.
    touched: u64,
}

impl Channel {
    fn first_seq(&self) -> u64 {
        self.lines.front().map_or(self.last_seq + 1, |l| l.seq)
    }
}

/// The output channels of a session.
#[derive(Debug, Default)]
pub struct OutputLog {
    channels: HashMap<String, Channel>,
    clock: u64,
    /// Outbound log entries already copied to [`NETWORK`].
    outbound_seen: u64,
}

/// Cut `text` to [`MAX_LINE_BYTES`] at a character boundary.
fn bounded(text: &str) -> String {
    if text.len() <= MAX_LINE_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_LINE_BYTES - '…'.len_utf8();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// What one append changed, for the caller to mark.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Appended {
    pub(crate) registry_changed: bool,
}

impl OutputLog {
    /// Make room for channel `id` and create it. Whether it is new.
    fn open(&mut self, id: &str, label: &str, kind: OutputKind) -> bool {
        if self.channels.contains_key(id) {
            return false;
        }
        if self.channels.len() >= MAX_CHANNELS {
            let oldest = self
                .channels
                .iter()
                .filter(|(name, _)| name.as_str() != NOTICES)
                .min_by_key(|(_, c)| c.touched)
                .map(|(name, _)| name.clone());
            if let Some(oldest) = oldest {
                self.channels.remove(&oldest);
            }
        }
        self.channels.insert(
            id.to_owned(),
            Channel {
                label: label.to_owned(),
                kind,
                lines: VecDeque::new(),
                bytes: 0,
                last_seq: 0,
                touched: 0,
            },
        );
        true
    }

    /// Append the message `text` to `id`, creating the channel.
    pub(crate) fn append(
        &mut self,
        id: &str,
        label: &str,
        kind: OutputKind,
        level: OutputLevel,
        text: &str,
    ) -> Appended {
        let appended = Appended {
            registry_changed: self.open(id, label, kind),
        };
        self.clock += 1;
        let channel = self.channels.get_mut(id).expect("inserted above");
        channel.touched = self.clock;
        let text = bounded(text.trim_end_matches(['\r', '\n']));
        channel.last_seq += 1;
        channel.bytes += text.len();
        channel.lines.push_back(OutputLine {
            seq: channel.last_seq,
            at: SystemTime::now(),
            level,
            text,
        });
        while channel.lines.len() > MAX_LINES || channel.bytes > MAX_BYTES {
            let Some(old) = channel.lines.pop_front() else {
                break;
            };
            channel.bytes -= old.text.len();
        }
        appended
    }

    /// Append lines a service wrote, with the times it gave them.
    /// `dropped` older ones never got here: they take their numbers with
    /// them, so a reader sees that lines are missing and how many.
    pub(crate) fn extend_service(
        &mut self,
        id: &str,
        label: &str,
        dropped: u64,
        lines: impl IntoIterator<Item = (OutputLevel, Option<SystemTime>, String)>,
    ) -> Appended {
        let kind = OutputKind::Service;
        let appended = Appended {
            registry_changed: self.open(id, label, kind),
        };
        if dropped > 0
            && let Some(channel) = self.channels.get_mut(id)
        {
            // Only a full batch drops lines, so nothing older stays.
            channel.lines.clear();
            channel.bytes = 0;
            channel.last_seq += dropped;
        }
        for (level, at, text) in lines {
            self.append(id, label, kind, level, &text);
            if let Some(at) = at
                && let Some(line) = self.channels.get_mut(id).and_then(|c| c.lines.back_mut())
            {
                line.at = at;
            }
        }
        appended
    }

    /// Forget what a channel holds, or the channel itself. Numbers go on
    /// from where they were while the channel stays.
    pub(crate) fn empty(&mut self, id: &str) {
        if let Some(channel) = self.channels.get_mut(id) {
            channel.lines.clear();
            channel.bytes = 0;
        }
    }

    pub(crate) fn remove(&mut self, id: &str) -> bool {
        self.channels.remove(id).is_some()
    }

    pub fn channels(&self) -> Vec<OutputChannelInfo> {
        let mut list: Vec<OutputChannelInfo> = self
            .channels
            .iter()
            .map(|(id, c)| OutputChannelInfo {
                id: id.clone(),
                label: c.label.clone(),
                kind: c.kind,
                len: c.lines.len(),
                last_seq: c.last_seq,
            })
            .collect();
        // Notices first, then by id: a stable order for menus.
        list.sort_by(|a, b| (a.id != NOTICES, &a.id).cmp(&(b.id != NOTICES, &b.id)));
        list
    }

    /// Up to `max` (at most [`MAX_PAGE`]) lines after `after_seq`.
    pub fn since(&self, id: &str, after_seq: u64, max: usize) -> Option<OutputPage> {
        let channel = self.channels.get(id)?;
        let first_seq = channel.first_seq();
        let skip = (after_seq + 1).saturating_sub(first_seq) as usize;
        Some(OutputPage {
            lines: channel
                .lines
                .iter()
                .skip(skip)
                .take(max.min(MAX_PAGE))
                .cloned()
                .collect(),
            first_seq,
            truncated: after_seq + 1 < first_seq,
        })
    }
}

impl Subsystem for OutputLog {
    // Append-only state with no workers, timers or permission-dependent
    // content. A poll copies new outbound requests to `network`.
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let (entries, seen) = ide_process::outbound::log_since(self.outbound_seen);
        self.outbound_seen = seen;
        if entries.is_empty() {
            return;
        }
        for entry in entries {
            let ok = entry.outcome.starts_with("HTTP 2") || entry.outcome.starts_with("HTTP 3");
            let line = format!(
                "{} ({}) {}: {}, {} B sent, {} B received",
                entry.purpose.label(),
                entry.caller,
                entry.host,
                entry.outcome,
                entry.bytes_sent,
                entry.bytes_received
            );
            let level = if ok {
                OutputLevel::Info
            } else {
                OutputLevel::Warning
            };
            let appended = self.append(NETWORK, "Network", OutputKind::Network, level, &line);
            if appended.registry_changed {
                cx.mark(Invalidation::Registry {
                    registry: RegistryKind::OutputChannels,
                });
            }
        }
        cx.mark(Invalidation::Output {
            channel: NETWORK.to_owned(),
        });
    }
}

impl Ide {
    /// Every output channel, `notices` first.
    pub fn output_channels(&self) -> Vec<OutputChannelInfo> {
        self.output.channels()
    }

    /// Lines of channel `id` after `after_seq` (0 = from the start), at
    /// most `max`. `None` when the channel does not exist.
    pub fn output_since(&self, id: &str, after_seq: u64, max: usize) -> Option<OutputPage> {
        self.output.since(id, after_seq, max)
    }

    pub(crate) fn log_output(
        &mut self,
        id: &str,
        label: &str,
        kind: OutputKind,
        level: OutputLevel,
        text: &str,
    ) {
        let appended = self.output.append(id, label, kind, level, text);
        if appended.registry_changed {
            self.mark(Invalidation::Registry {
                registry: RegistryKind::OutputChannels,
            });
        }
        self.mark(Invalidation::Output {
            channel: id.to_owned(),
        });
    }

    /// Copy every notice in `events` to the `notices` channel.
    pub(crate) fn log_notice_events(&mut self, events: &[crate::IdeEvent]) {
        for event in events {
            if let crate::IdeEvent::Notice(notice) = event {
                self.log_notice(notice);
            }
        }
    }

    pub(crate) fn log_notice(&mut self, notice: &crate::Notice) {
        self.notify_notice(notice);
        let level = match notice {
            crate::Notice::Info(_) => OutputLevel::Info,
            crate::Notice::Warning(_) => OutputLevel::Warning,
            crate::Notice::Error(_) => OutputLevel::Error,
        };
        self.log_output(
            NOTICES,
            "Notices",
            OutputKind::Notices,
            level,
            notice.text(),
        );
    }

    /// What the code of extension `id` answered, below a line that says
    /// that these are its words (EM-017).
    #[cfg(feature = "extension-modules")]
    pub(crate) fn log_extension(&mut self, id: &str, name: &str, words: &[String], more: usize) {
        let channel = format!("extension/{id}");
        let mut line = |level, text: &str| {
            self.log_output(&channel, name, OutputKind::Extension, level, text);
        };
        line(OutputLevel::Log, "Sorite: the extension says:");
        for text in words {
            line(OutputLevel::Info, text);
        }
        if more > 0 {
            let text = format!("Sorite: {more} more results are not shown");
            line(OutputLevel::Log, &text);
        }
    }

    /// A language server's log line, in `language/<server id>`.
    pub(crate) fn log_language(
        &mut self,
        server_id: &str,
        level: ide_languages::lsp::LogLevel,
        text: &str,
    ) {
        use ide_languages::lsp::LogLevel;
        let level = match level {
            LogLevel::Error => OutputLevel::Error,
            LogLevel::Warning => OutputLevel::Warning,
            LogLevel::Info => OutputLevel::Info,
            LogLevel::Log => OutputLevel::Log,
            LogLevel::Stderr => OutputLevel::Stderr,
        };
        self.log_output(
            &format!("language/{server_id}"),
            server_id,
            OutputKind::Language,
            level,
            text,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> OutputLog {
        OutputLog::default()
    }

    #[test]
    fn lines_are_numbered_and_paged() {
        let mut out = log();
        assert!(
            out.append(
                "a",
                "A",
                OutputKind::Language,
                OutputLevel::Info,
                "one\ntwo"
            )
            .registry_changed
        );
        assert!(
            !out.append("a", "A", OutputKind::Language, OutputLevel::Info, "three\n")
                .registry_changed
        );
        out.append("a", "A", OutputKind::Language, OutputLevel::Info, "four");
        let page = out.since("a", 0, 2).unwrap();
        assert_eq!(page.lines.iter().map(|l| l.seq).collect::<Vec<_>>(), [1, 2]);
        assert_eq!((page.first_seq, page.truncated), (1, false));
        // One message is one entry, its own lines kept inside it.
        assert_eq!(page.lines[0].text, "one\ntwo");
        assert_eq!(page.lines[1].text, "three");
        let page = out.since("a", 2, 10).unwrap();
        assert_eq!(page.lines[0].text, "four");
        assert!(out.since("a", 3, 10).unwrap().lines.is_empty());
        assert!(out.since("b", 0, 10).is_none());
    }

    #[test]
    fn channels_stay_bounded_and_report_gaps() {
        let mut out = log();
        for i in 0..MAX_LINES + 10 {
            out.append(
                "a",
                "A",
                OutputKind::Language,
                OutputLevel::Log,
                &format!("{i}"),
            );
        }
        let page = out.since("a", 0, MAX_PAGE).unwrap();
        assert!(page.truncated);
        assert_eq!(page.first_seq, 11);
        assert_eq!(page.lines[0].text, "10");
        assert_eq!(out.channels()[0].len, MAX_LINES);

        let long = "é".repeat(MAX_LINE_BYTES);
        out.append("b", "B", OutputKind::Language, OutputLevel::Log, &long);
        let line = &out.since("b", 0, 1).unwrap().lines[0].text;
        assert!(line.len() <= MAX_LINE_BYTES && line.ends_with('…'));

        let big = "x".repeat(MAX_LINE_BYTES - 10);
        for _ in 0..MAX_BYTES / big.len() + 5 {
            out.append("c", "C", OutputKind::Language, OutputLevel::Log, &big);
        }
        let kept = out.since("c", 0, MAX_PAGE).unwrap().lines;
        assert!(kept.iter().map(|l| l.text.len()).sum::<usize>() <= MAX_BYTES);
    }

    #[test]
    fn the_least_recent_channel_goes_but_never_notices() {
        let mut out = log();
        out.append(
            NOTICES,
            "Notices",
            OutputKind::Notices,
            OutputLevel::Info,
            "n",
        );
        for i in 0..MAX_CHANNELS + 3 {
            out.append(
                &format!("c{i}"),
                "C",
                OutputKind::Language,
                OutputLevel::Log,
                "x",
            );
        }
        let ids: Vec<String> = out.channels().into_iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), MAX_CHANNELS);
        assert_eq!(ids[0], NOTICES);
        assert!(!ids.contains(&"c0".to_owned()));
        assert!(ids.contains(&format!("c{}", MAX_CHANNELS + 2)));
    }
}
