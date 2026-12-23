//! History at the point of use (P4-032): the core's history context
//! ([`ide_core::history_context::HistoryContext`]) as lines to draw in the
//! History section of the Version Control tool window. Every count says
//! how many revisions it was taken from; nothing ranks people.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ide_core::history_context::{
    Frequency, HistoryContextState, HistoryContextView, RECENT_DAYS, RevisionLine, SymbolPart,
};

use super::history::age;

/// One revision line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionRow {
    pub id: String,
    /// "a1b2c3d  Fix totals"
    pub text: String,
    /// "Ann, 3 days ago"
    pub detail: String,
    pub reviews: Vec<(String, String)>,
}

/// The symbol part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolRows {
    /// "total (lines 12-20)"
    pub title: String,
    pub summary: String,
    pub revisions: Vec<RevisionRow>,
    /// More than the listed ones.
    pub more: usize,
    /// One-based lines and name, to open its history tab.
    pub open: Option<(u32, u32, String)>,
    /// Why there is no symbol history.
    pub note: Option<String>,
}

/// The section's lines.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContextRows {
    /// "History of lib.rs"
    pub heading: String,
    pub computing: bool,
    pub problem: Option<String>,
    /// "Changed in 14 revisions (3 in the last 90 days); last 2 days ago by Ann"
    pub file: Option<String>,
    pub last: Option<RevisionRow>,
    pub symbol: Option<SymbolRows>,
    /// (relative path, "together in 5 of 14 revisions")
    pub co_changes: Vec<(String, String)>,
    pub co_change_note: Option<String>,
}

fn when(time: i64, now: SystemTime) -> String {
    let at = UNIX_EPOCH + Duration::from_secs(time.max(0) as u64);
    age(at, now)
}

fn revision_row(r: &RevisionLine, now: SystemTime) -> RevisionRow {
    RevisionRow {
        id: r.id.clone(),
        text: format!("{}  {}", r.short_id, r.subject),
        detail: format!("{}, {}", r.author, when(r.time, now)),
        reviews: r.reviews.clone(),
    }
}

fn frequency_text(what: &str, f: &Frequency, now: SystemTime) -> String {
    if f.revisions == 0 {
        return format!("{what}: in no revision yet");
    }
    let count = if f.capped {
        format!("in the newest {} revisions read (more exist)", f.revisions)
    } else if f.revisions == 1 {
        "in 1 revision".to_owned()
    } else {
        format!("in {} revisions", f.revisions)
    };
    let mut text = format!(
        "{what} changed {count}, {} in the last {RECENT_DAYS} days",
        f.recent
    );
    if let Some(last) = &f.last {
        text.push_str(&format!("; last {}", when(last.time, now)));
    }
    text
}

/// The lines for `view` (paths shown relative to `root`).
pub fn rows(view: &HistoryContextView, root: Option<&Path>, now: SystemTime) -> ContextRows {
    let name = view.path.file_name().map_or_else(
        || view.path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut out = ContextRows {
        heading: format!("History of {name}"),
        ..ContextRows::default()
    };
    let c = match &view.state {
        HistoryContextState::Computing => {
            out.computing = true;
            return out;
        }
        HistoryContextState::Failed(e) => {
            out.problem = Some(e.clone());
            return out;
        }
        HistoryContextState::Ready(c) => c,
    };
    out.file = Some(frequency_text("The file", &c.file, now));
    out.last = c.file.last.as_ref().map(|r| revision_row(r, now));
    out.symbol = Some(match &c.symbol {
        SymbolPart::Ready(s) => SymbolRows {
            title: format!("{} (lines {}-{})", s.name, s.start, s.end),
            summary: frequency_text("It", &s.frequency, now),
            revisions: s.revisions.iter().map(|r| revision_row(r, now)).collect(),
            more: s.frequency.revisions.saturating_sub(s.revisions.len()),
            open: Some((s.start, s.end, s.name.clone())),
            note: None,
        },
        other => SymbolRows {
            title: "Symbol at the caret".into(),
            summary: String::new(),
            revisions: Vec::new(),
            more: 0,
            open: None,
            note: Some(match other {
                SymbolPart::NoSymbol => "No declaration encloses the caret".into(),
                SymbolPart::NotCommitted(n) => format!("{n} is in no revision yet"),
                SymbolPart::Unsupported(why) | SymbolPart::Failed(why) => why.clone(),
                SymbolPart::Ready(_) => unreachable!("handled above"),
            }),
        },
    });
    let of = c.co_change_revisions.saturating_sub(c.co_change_skipped);
    out.co_changes = c
        .co_changes
        .iter()
        .map(|cc| {
            let path = root
                .and_then(|r| cc.path.strip_prefix(r).ok())
                .unwrap_or(&cc.path)
                .display()
                .to_string();
            (
                path,
                format!("together in {} of {of} revisions", cc.together),
            )
        })
        .collect();
    out.co_change_note = if c.co_change_revisions == 0 {
        None
    } else if c.co_changes.is_empty() {
        Some(format!(
            "No file changed with it twice in its newest {of} revisions"
        ))
    } else if c.co_change_skipped > 0 {
        Some(format!(
            "{} revisions changing many files were left out",
            c.co_change_skipped
        ))
    } else {
        None
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::history_context::{CoChange, HistoryContext, SymbolHistory};
    use std::path::PathBuf;
    use std::sync::Arc;

    fn rev(id: &str, time: i64) -> RevisionLine {
        RevisionLine {
            id: id.into(),
            short_id: id[..3].into(),
            author: "Ann".into(),
            time,
            subject: format!("change {id}"),
            reviews: vec![("#4".into(), "https://example.invalid/pull/4".into())],
        }
    }

    #[test]
    fn counts_say_what_they_were_taken_from() {
        let now = UNIX_EPOCH + Duration::from_secs(100 * 86_400);
        let view = HistoryContextView {
            path: PathBuf::from("/w/src/lib.rs"),
            line: 3,
            revision: 1,
            state: HistoryContextState::Ready(Arc::new(HistoryContext {
                path: PathBuf::from("/w/src/lib.rs"),
                provider: "git".into(),
                file: Frequency {
                    revisions: 500,
                    capped: true,
                    recent: 2,
                    last: Some(rev("abcdef", 98 * 86_400)),
                },
                symbol: SymbolPart::Ready(SymbolHistory {
                    name: "total".into(),
                    start: 5,
                    end: 8,
                    frequency: Frequency {
                        revisions: 3,
                        capped: false,
                        recent: 1,
                        last: Some(rev("abcdef", 98 * 86_400)),
                    },
                    revisions: vec![rev("abcdef", 98 * 86_400)],
                }),
                co_changes: vec![CoChange {
                    path: PathBuf::from("/w/src/main.rs"),
                    together: 4,
                }],
                co_change_revisions: 12,
                co_change_skipped: 2,
                reviews_linked: true,
            })),
        };
        let r = rows(&view, Some(Path::new("/w")), now);
        assert_eq!(r.heading, "History of lib.rs");
        let file = r.file.unwrap();
        assert!(
            file.contains("newest 500 revisions read (more exist)"),
            "{file}"
        );
        assert!(file.contains("2 in the last 90 days") && file.contains("2 days ago"));
        let s = r.symbol.unwrap();
        assert_eq!(s.title, "total (lines 5-8)");
        assert!(
            s.summary.starts_with("It changed in 3 revisions"),
            "{}",
            s.summary
        );
        assert_eq!(s.more, 2);
        assert_eq!(s.open, Some((5, 8, "total".into())));
        assert_eq!(s.revisions[0].reviews[0].0, "#4");
        assert_eq!(
            r.co_changes,
            [(
                "src/main.rs".to_owned(),
                "together in 4 of 10 revisions".to_owned()
            )]
        );
        assert!(
            r.co_change_note
                .unwrap()
                .contains("2 revisions changing many files")
        );
    }
}
