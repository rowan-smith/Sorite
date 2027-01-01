//! Git Lens (`sorite.git-lens`, P4E-034): who changed the caret's line
//! last, at its end. Version control says so through the host; this only
//! puts it in words.

use ide_contracts::decorations::{
    About, Facts, LastChange, LineDecoration, LineForm, LineProvider, ScanContext, Tone,
};

#[derive(Debug)]
pub struct GitLens;

/// Characters of a note when the setting says nothing.
const LENGTH: i64 = 100;

impl LineProvider for GitLens {
    fn id(&self) -> &'static str {
        "sorite.git-lens/change"
    }

    fn reads_changes(&self) -> bool {
        true
    }

    fn decorate(&self, cx: &ScanContext, facts: &Facts, out: &mut Vec<LineDecoration>) {
        let (Some(line), Some(change)) = (facts.caret_line, facts.caret_change) else {
            return;
        };
        let text = match change {
            // Who it was is not known here, so no one is named.
            LastChange::Revision {
                time,
                cut_off: true,
                ..
            } => {
                let when = match cx.text("date").as_deref() {
                    Some("none") => "In the oldest commit here".to_owned(),
                    Some("day") => day(time),
                    _ => ago(facts.now.saturating_sub(time)),
                };
                format!("{when} or earlier · the history here is cut off")
            }
            LastChange::Revision {
                author,
                time,
                subject,
                ..
            } => {
                let mut parts = Vec::new();
                if cx.bool("author", true) {
                    parts.push(author.trim().to_owned());
                }
                match cx.text("date").as_deref() {
                    Some("none") => {}
                    Some("day") => parts.push(day(time)),
                    _ => parts.push(ago(facts.now.saturating_sub(time))),
                }
                let mut text = parts.join(", ");
                if cx.bool("summary", true) && !subject.trim().is_empty() {
                    if !text.is_empty() {
                        text.push_str(" · ");
                    }
                    text.push_str(subject.trim());
                }
                text
            }
            _ if !cx.bool("uncommitted", true) => return,
            LastChange::Uncommitted => "Not committed yet".to_owned(),
            LastChange::Unsaved => "Not saved yet".to_owned(),
        };
        let length = cx.integer("length", LENGTH).clamp(20, 400);
        out.push(LineDecoration {
            line,
            form: LineForm::Note {
                text: cut(&text, usize::try_from(length).unwrap_or(100)),
                tone: Tone::Hint,
                about: Some(About::Change),
            },
        });
    }
}

fn cut(text: &str, length: usize) -> String {
    if text.chars().count() <= length {
        return text.to_owned();
    }
    let kept: String = text.chars().take(length - 1).collect();
    format!("{}…", kept.trim_end())
}

/// How long ago, in the largest unit that fits. A time ahead of this
/// machine's clock is "just now".
pub(crate) fn ago(seconds: i64) -> String {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    let (n, unit) = match seconds {
        ..MINUTE => return "just now".to_owned(),
        MINUTE..HOUR => (seconds / MINUTE, "minute"),
        HOUR..DAY => (seconds / HOUR, "hour"),
        _ => match seconds / DAY {
            days @ ..=13 => (days, "day"),
            days @ 14..=59 => (days / 7, "week"),
            days @ 60..=729 => (days / 30, "month"),
            days => (days / 365, "year"),
        },
    };
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {unit}{s} ago")
}

/// The day of `seconds` since 1970 in UTC, as `2027-01-31`.
fn day(seconds: i64) -> String {
    // Days to a civil date: eras of 400 years that start in March.
    let days = seconds.div_euclid(86_400) + 719_468;
    let (era, day_of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    const NOW: i64 = 1_798_761_600; // 2027-01-01
    const DAY: i64 = 86_400;

    fn note(change: Option<LastChange>, settings: &[(&str, SettingValue)]) -> Option<String> {
        let lookup = |key: &str| {
            let found = settings.iter().find(|(k, _)| *k == key);
            found.map(|(_, v)| v.clone())
        };
        let cx = ScanContext {
            language: "rust",
            tab_size: 4,
            comments: Default::default(),
            settings: &lookup,
        };
        let facts = Facts {
            caret_line: Some(3),
            caret_change: change,
            now: NOW,
            ..Facts::default()
        };
        let mut out = Vec::new();
        GitLens.decorate(&cx, &facts, &mut out);
        assert!(out.len() <= 1);
        out.pop().map(|d| match d.form {
            LineForm::Note { text, tone, about } => {
                assert_eq!((d.line, tone, about), (3, Tone::Hint, Some(About::Change)));
                text
            }
            other => panic!("{other:?}"),
        })
    }

    fn by(time: i64) -> Option<LastChange<'static>> {
        Some(LastChange::Revision {
            id: "1a2b3c4",
            author: "Sam Field",
            time,
            subject: "Count the basket once",
            cut_off: false,
        })
    }

    #[test]
    fn where_the_history_is_cut_off_no_one_is_named() {
        let Some(LastChange::Revision {
            id,
            author,
            time,
            subject,
            ..
        }) = by(NOW - 21 * DAY)
        else {
            unreachable!()
        };
        let change = Some(LastChange::Revision {
            id,
            author,
            time,
            subject,
            cut_off: true,
        });
        let said = "3 weeks ago or earlier · the history here is cut off";
        assert_eq!(note(change, &[]).unwrap(), said);
    }

    #[test]
    fn a_note_says_who_when_and_why_as_asked_for() {
        let on = |b| SettingValue::Bool(b);
        let text = |s: &str| SettingValue::Text(s.into());
        let change = by(NOW - 21 * DAY);
        assert_eq!(
            note(change, &[]).unwrap(),
            "Sam Field, 3 weeks ago · Count the basket once"
        );
        let plain = [("summary", on(false)), ("date", text("day"))];
        assert_eq!(note(change, &plain).unwrap(), "Sam Field, 2026-12-11");
        let why = [("author", on(false)), ("date", text("none"))];
        assert_eq!(note(change, &why).unwrap(), "Count the basket once");
        let short = [("length", SettingValue::Integer(20))];
        assert_eq!(note(change, &short).unwrap(), "Sam Field, 3 weeks…");
    }

    #[test]
    fn what_is_in_no_revision_says_so_and_what_is_unknown_says_nothing() {
        assert_eq!(note(None, &[]), None);
        let uncommitted = note(Some(LastChange::Uncommitted), &[]);
        assert_eq!(uncommitted.unwrap(), "Not committed yet");
        let unsaved = note(Some(LastChange::Unsaved), &[]);
        assert_eq!(unsaved.unwrap(), "Not saved yet");
        let off = [("uncommitted", SettingValue::Bool(false))];
        assert_eq!(note(Some(LastChange::Unsaved), &off), None);
    }

    #[test]
    fn times_are_in_the_largest_unit_that_fits() {
        for (seconds, said) in [
            (-500, "just now"),
            (59, "just now"),
            (60, "1 minute ago"),
            (7_300, "2 hours ago"),
            (DAY, "1 day ago"),
            (13 * DAY, "13 days ago"),
            (14 * DAY, "2 weeks ago"),
            (60 * DAY, "2 months ago"),
            (729 * DAY, "24 months ago"),
            (730 * DAY, "2 years ago"),
        ] {
            assert_eq!(ago(seconds), said);
        }
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(-1), "1969-12-31");
        assert_eq!(day(951_782_400), "2000-02-29");
        assert_eq!(day(NOW), "2027-01-01");
    }
}
