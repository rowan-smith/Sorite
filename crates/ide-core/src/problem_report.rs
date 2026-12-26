//! A report about a problem with Sorite, for the person to read and pass
//! on themselves (P4-040).
//!
//! Made only when the person asks. It is opened as an untitled text:
//! nothing is written to disk, copied or sent. It holds what Sorite knows
//! about itself. Names of folders and the person's home are replaced and
//! values that look like credentials are masked. No file content, program
//! output, setting value, conversation or language-server log goes in.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::SystemTime;

use ide_extensions::ExtensionState;
use ide_languages::lsp::ServiceState;
use ide_process::redaction::{Profile, redact};

use super::Ide;
use crate::documents::DocumentId;
use crate::notifications::{NotificationLevel, NotificationSource};

/// Messages listed, the newest.
const MAX_MESSAGES: usize = 40;
/// Characters of one message.
const MAX_MESSAGE_CHARS: usize = 400;
/// Extensions and language servers listed, each.
const MAX_LISTED: usize = 100;

const INTRO: &str = "\
# Sorite problem report

Nothing has been sent. Read this text before you pass it on: folder names and
values that look like passwords were removed, but a message can still name a
file or a branch. It has no file contents, program output, setting values or
conversations.

What happened, and what did you expect?

(write here)
";

/// Paths that say who the person is or what they work on, with what is
/// written instead. Longer ones come first, so that a project inside the
/// home folder is not left half replaced.
struct Names(Vec<(String, String)>);

impl Names {
    fn new(paths: impl IntoIterator<Item = (PathBuf, String)>) -> Self {
        let mut names = Vec::new();
        for (path, instead) in paths {
            // A file system's root says nothing, and is in every path.
            if path.parent().is_none() {
                continue;
            }
            let text = path.to_string_lossy().into_owned();
            let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
            // As other programs write them: with `/`, escaped in JSON.
            // In an address a drive's colon can be `%3A`.
            for form in [
                text.replace('\\', "/"),
                text.replace('\\', "/").replacen(':', "%3A", 1),
                text.replace('\\', r"\\"),
                text.clone(),
            ] {
                if !names.iter().any(|(n, _)| *n == form) {
                    names.push((form, instead.clone()));
                }
            }
        }
        names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
        Self(names)
    }

    fn hide(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (name, instead) in &self.0 {
            out = replace_path(&out, name, instead);
        }
        redact(&out, Profile::UserInterface).0
    }
}

/// `text` with every whole `path` replaced: `/home/a` is not in
/// `/home/ab`. Windows does not tell capitals apart.
fn replace_path(text: &str, path: &str, instead: &str) -> String {
    let same = |c: char| {
        if cfg!(windows) {
            c.to_ascii_lowercase()
        } else {
            c
        }
    };
    let wanted: Vec<char> = path.chars().map(same).collect();
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let end = i + wanted.len();
        let whole = chars
            .get(end)
            .is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '_' | '-')));
        if whole
            && end <= chars.len()
            && chars[i..end]
                .iter()
                .zip(&wanted)
                .all(|(a, b)| same(*a) == *b)
        {
            out.push_str(instead);
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// One line of at most [`MAX_MESSAGE_CHARS`] characters.
fn line(text: &str) -> String {
    let mut words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((cut, _)) = words.char_indices().nth(MAX_MESSAGE_CHARS) {
        words.truncate(cut);
        words.push('…');
    }
    words
}

fn ago(at: SystemTime, now: SystemTime) -> String {
    let s = now.duration_since(at).unwrap_or_default().as_secs();
    match s {
        0..60 => format!("{s} s ago"),
        60..3600 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

impl Ide {
    /// The report as text. `host` is what the frontend knows of itself
    /// (its renderer, for example), as name and value.
    pub fn problem_report(&self, host: &[(&str, String)]) -> String {
        let names = self.names_to_hide();
        let mut out = String::from(INTRO);
        self.report_program(&mut out, host);
        self.report_workspace(&mut out);
        self.report_settings(&mut out);
        self.report_servers(&mut out, &names);
        self.report_extensions(&mut out, &names);
        self.report_messages(&mut out, &names);
        out
    }

    /// Open the report as an untitled text. It is not marked as unsaved
    /// work: closing it drops it, and no recovery copy is written.
    pub fn open_problem_report(&mut self, host: &[(&str, String)]) -> DocumentId {
        let text = self.problem_report(host);
        self.new_untitled_with(&text)
    }

    fn names_to_hide(&self) -> Names {
        let roots = self.roots().iter().enumerate().map(|(i, r)| {
            let name = match i {
                0 => "<folder>".to_owned(),
                n => format!("<folder {}>", n + 1),
            };
            (r.root().to_path_buf(), name)
        });
        let settings = self.config_paths().settings();
        let config = settings.parent().map(std::path::Path::to_path_buf);
        Names::new(
            roots
                .chain(config.map(|c| (c, "<settings folder>".to_owned())))
                .chain(dirs::home_dir().map(|h| (h, "~".to_owned()))),
        )
    }

    fn report_program(&self, out: &mut String, host: &[(&str, String)]) {
        let build = crate::startup::build_info();
        let _ = writeln!(out, "\n## Sorite\n");
        let _ = writeln!(out, "- Version: {}", build.summary());
        let _ = writeln!(out, "- System: {} ({})", build.os, build.arch);
        for (name, value) in host.iter().filter(|(_, v)| !v.is_empty()) {
            let _ = writeln!(out, "- {name}: {}", line(value));
        }
    }

    fn report_workspace(&self, out: &mut String) {
        let _ = writeln!(out, "\n## Open now\n");
        let roots = self.roots();
        let trusted = roots.iter().filter(|r| r.trust().is_trusted()).count();
        let _ = writeln!(out, "- Folders: {} ({trusted} trusted)", roots.len());
        let mut languages = std::collections::BTreeMap::<&str, usize>::new();
        for doc in self.documents() {
            *languages.entry(doc.language.as_str()).or_default() += 1;
        }
        let documents: Vec<String> = languages
            .iter()
            .map(|(language, n)| format!("{n} {language}"))
            .collect();
        let documents = match documents.is_empty() {
            true => "none".to_owned(),
            false => documents.join(", "),
        };
        let _ = writeln!(out, "- Files: {documents}");
        let _ = writeln!(out, "- Tasks running: {}", self.running_task_count());
    }

    /// Which settings are not the default. Their values can hold names,
    /// addresses and paths, and so can the keys inside them.
    fn report_settings(&self, out: &mut String) {
        let table = |s: &crate::config::Settings| toml::Table::try_from(s).unwrap_or_default();
        let (mine, usual) = (
            table(self.settings()),
            table(&crate::config::Settings::default()),
        );
        let changed: Vec<&str> = mine
            .iter()
            .filter(|(key, value)| usual.get(*key) != Some(value))
            .map(|(key, _)| key.as_str())
            .collect();
        let changed = match changed.is_empty() {
            true => "none".to_owned(),
            false => changed.join(", "),
        };
        let _ = writeln!(out, "- Settings that were changed (names only): {changed}");
    }

    fn report_servers(&self, out: &mut String, names: &Names) {
        let _ = writeln!(out, "\n## Language servers\n");
        let servers = self.service_statuses();
        if servers.is_empty() {
            let _ = writeln!(out, "None.");
        }
        for s in servers.iter().take(MAX_LISTED) {
            let why = match &s.state {
                ServiceState::Crashed { message } | ServiceState::Failed { message } => {
                    format!(": {}", line(&names.hide(message)))
                }
                _ => String::new(),
            };
            let _ = writeln!(
                out,
                "- {}: {}, {} file(s){why}",
                s.key.server_id,
                s.state.label(),
                s.documents
            );
        }
    }

    fn report_extensions(&self, out: &mut String, names: &Names) {
        let _ = writeln!(out, "\n## Extensions\n");
        let mut left_out = 0;
        for (i, record) in self.extensions().records().iter().enumerate() {
            if i >= MAX_LISTED {
                left_out += 1;
                continue;
            }
            let state = match &record.state {
                ExtensionState::Enabled => "on".to_owned(),
                ExtensionState::Disabled => "off".to_owned(),
                ExtensionState::MissingDependency(why) => format!("needs another: {why}"),
                ExtensionState::Incompatible(why) => format!("incompatible: {why}"),
                ExtensionState::Invalid(why) => format!("invalid: {why}"),
                ExtensionState::NeedsConsent(_) => "waits for permission".to_owned(),
                ExtensionState::Conflict(why) => format!("conflict: {why}"),
            };
            let version = record
                .manifest
                .as_ref()
                .map_or_else(|| "unknown version".to_owned(), |m| m.version.to_string());
            let _ = writeln!(
                out,
                "- {} {version}: {}",
                line(&names.hide(&record.id)),
                line(&names.hide(&state))
            );
        }
        if left_out > 0 {
            let _ = writeln!(out, "- and {left_out} more");
        }
    }

    fn report_messages(&self, out: &mut String, names: &Names) {
        let _ = writeln!(out, "\n## Latest warnings and errors\n");
        let now = SystemTime::now();
        let all = self.notifications_since(0).changed;
        let mut shown: Vec<_> = all
            .iter()
            .filter(|n| {
                matches!(
                    n.level,
                    NotificationLevel::Warning | NotificationLevel::Error
                )
            })
            .collect();
        shown.sort_by_key(|n| std::cmp::Reverse(n.at));
        if shown.is_empty() {
            let _ = writeln!(out, "None.");
        }
        for n in shown.into_iter().take(MAX_MESSAGES) {
            let from = match &n.source {
                NotificationSource::Subsystem(name) => name,
                NotificationSource::Extension(_) => "an extension",
                NotificationSource::Frontend(_) => "the window",
            };
            let times = match n.count {
                0 | 1 => String::new(),
                many => format!(", {many} times"),
            };
            let text = names.hide(&format!("{} {}", n.title, n.text));
            let _ = writeln!(
                out,
                "- {} ({from}, {}{times}): {}",
                n.level.name(),
                ago(n.at, now),
                line(&text)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_replaced_whole_and_the_longest_first() {
        let names = Names::new([
            (PathBuf::from("/home/ann"), "~".to_owned()),
            (
                PathBuf::from("/home/ann/secret-client"),
                "<folder>".to_owned(),
            ),
            (PathBuf::from("/"), "<root>".to_owned()),
        ]);
        assert_eq!(
            names.hide("no /home/ann/secret-client/src/a.rs, /home/ann/x, /home/anna/y"),
            "no <folder>/src/a.rs, ~/x, /home/anna/y"
        );
        assert_eq!(
            names.hide("file:///home/ann/secret-client: https://ann:pw12345@git.example/x"),
            "file://<folder>: https://[redacted]@git.example/x"
        );
    }

    #[test]
    fn a_windows_path_is_found_however_it_is_written() {
        let names = Names::new([(
            PathBuf::from(r"\\?\C:\Users\Ann\work"),
            "<folder>".to_owned(),
        )]);
        for text in [
            r"in C:\Users\Ann\work\a.cs",
            "in C:/Users/Ann/work/a.cs",
            r"in C:\\Users\\Ann\\work\\a.cs",
            "in C%3A/Users/Ann/work/a.cs",
        ] {
            let hidden = names.hide(text);
            assert!(hidden.starts_with("in <folder>"), "{hidden}");
        }
        #[cfg(windows)]
        assert_eq!(names.hide(r"c:\users\ann\WORK\a"), r"<folder>\a");
    }

    #[test]
    fn a_long_message_becomes_one_short_line() {
        let text = format!("a\nb {}", "ü".repeat(1000));
        let short = line(&text);
        assert!(!short.contains('\n'));
        assert_eq!(short.chars().count(), MAX_MESSAGE_CHARS + 1);
    }
}
