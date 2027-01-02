//! Architecture decision records: the numbered Markdown files of a folder.
//! Reads their numbers, titles and states, and writes the text of a new one
//! the way that the others are written.

use std::ops::Range;
use std::path::{Path, PathBuf};

/// Folders that hold records by their name.
const FOLDERS: [&str; 7] = [
    "adr",
    "adrs",
    "decisions",
    "decision",
    "decision-records",
    "architecture-decisions",
    "architecture-decision-records",
];
/// Where the first record of a project goes.
pub const FIRST_FOLDER: &str = "docs/adr";

/// What a record says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Proposed,
    Accepted,
    Rejected,
    Deprecated,
    Superseded,
    /// A word of its own.
    Other,
    /// It says nothing.
    Unknown,
}

/// A decision record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub path: PathBuf,
    pub number: u32,
    pub title: String,
    pub state: State,
    /// The state as it is written, without the signs of Markdown.
    pub status: String,
    /// Zero-based line of the status.
    pub line: Option<u32>,
}

/// The parts of a file name such as `adr-0012-use-sqlite.md`.
#[derive(Debug, PartialEq, Eq)]
struct Name<'a> {
    before: &'a str,
    digits: &'a str,
    sign: char,
}

fn name(file: &str) -> Option<Name<'_>> {
    let (stem, ending) = file.rsplit_once('.')?;
    if !ending.eq_ignore_ascii_case("md") && !ending.eq_ignore_ascii_case("markdown") {
        return None;
    }
    let start = stem.find(|c: char| c.is_ascii_digit())?;
    let before = &stem[..start];
    let prefix = before.trim_end_matches(['-', '_']);
    if !prefix.is_empty() && !prefix.eq_ignore_ascii_case("adr") {
        return None;
    }
    let rest = &stem[start..];
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    let sign = rest[end..].chars().next()?;
    // `2026-12-05-notes.md` is a date.
    let date = end == 4 && rest[end + 1..].starts_with(|c: char| c.is_ascii_digit());
    if date || end > 6 || !matches!(sign, '-' | '_' | ' ') {
        return None;
    }
    Some(Name {
        before,
        digits: &rest[..end],
        sign,
    })
}

/// The number of the record `path`, when it is one by its name and folder.
/// `folders` are those that the project names itself.
pub fn number(path: &Path, folders: &[PathBuf]) -> Option<u32> {
    let parent = path.parent()?;
    let known = parent.file_name().and_then(|n| n.to_str());
    let known = known.is_some_and(|n| FOLDERS.iter().any(|f| f.eq_ignore_ascii_case(n)));
    if !known && !folders.iter().any(|f| f == parent) {
        return None;
    }
    name(path.file_name()?.to_str()?)?.digits.parse().ok()
}

fn bare(text: &str) -> String {
    let text: String = text.chars().filter(|c| !matches!(c, '*' | '`')).collect();
    let text = text.trim().trim_matches('_').trim();
    text.trim_matches(['"', '\'']).to_owned()
}

/// Lines of `text` with where each begins, and whether it is in a fence.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str, bool)> {
    let (mut at, mut fenced) = (0, false);
    text.split_inclusive('\n').map(move |line| {
        let start = at;
        at += line.len();
        let edge = line.trim_start().starts_with("```");
        let inside = fenced || edge;
        fenced ^= edge;
        (start, line.trim_end_matches(['\n', '\r']), inside)
    })
}

/// `- Status: **Accepted**` as its name, and where the value is.
fn field<'a>(line: &'a str, key: &str) -> Option<(&'a str, Range<usize>)> {
    let sign = |c: char| matches!(c, '-' | '*' | '+' | '_' | ' ');
    let begin = line.len() - line.trim_start_matches(sign).len();
    let rest = &line[begin..];
    let named = rest.get(..key.len())?;
    if !named.eq_ignore_ascii_case(key) {
        return None;
    }
    let colon = rest.find(':')?;
    // `**Status:** x` and `**Status**: x`, and nothing with other words.
    if !rest[key.len()..colon]
        .chars()
        .all(|c| matches!(c, '*' | '_'))
    {
        return None;
    }
    let mut from = begin + colon + 1;
    from += line[from..]
        .strip_prefix("**")
        .or_else(|| line[from..].strip_prefix("__"))
        .map_or(0, |_| 2);
    let value = &line[from..];
    from += value.len() - value.trim_start().len();
    Some((&line[..from], from..line.trim_end().len().max(from)))
}

struct Status {
    line: u32,
    /// Bytes of the value.
    value: Range<usize>,
}

/// Where a record says its state: in a line before the first section, in
/// its front matter, or in a section of that name.
fn status(text: &str) -> Option<Status> {
    let mut sections = 0;
    let mut wanted = false;
    for (n, (at, line, fenced)) in lines(text).enumerate() {
        if fenced {
            continue;
        }
        if let Some(title) = line.strip_prefix("##").filter(|t| !t.starts_with('#')) {
            sections += 1;
            wanted = bare(title).eq_ignore_ascii_case("status");
            continue;
        }
        if wanted && !line.trim().is_empty() {
            let from = at + line.len() - line.trim_start().len();
            return Some(Status {
                line: n as u32,
                value: from..at + line.trim_end().len(),
            });
        }
        if sections == 0
            && let Some((_, value)) = field(line, "status")
            && !value.is_empty()
        {
            return Some(Status {
                line: n as u32,
                value: at + value.start..at + value.end,
            });
        }
    }
    None
}

fn state(said: &str) -> State {
    let word = said.trim_start_matches(|c: char| !c.is_alphabetic());
    let end = word.find(|c: char| !c.is_alphabetic());
    match word[..end.unwrap_or(word.len())].to_lowercase().as_str() {
        "" => State::Unknown,
        "proposed" | "draft" | "pending" => State::Proposed,
        "accepted" | "approved" | "decided" | "implemented" => State::Accepted,
        "rejected" | "declined" => State::Rejected,
        "deprecated" | "retired" => State::Deprecated,
        "superseded" | "superceded" | "replaced" => State::Superseded,
        _ => State::Other,
    }
}

/// The first heading, split into what is before its title and the title.
fn heading(text: &str) -> Option<(&str, &str)> {
    let found = lines(text).find(|(_, l, fenced)| !fenced && l.starts_with("# "));
    let all = found?.1[2..].trim();
    // `12. `, `0012: `, `ADR-12 — `, `ADR 12: `
    let after = all.get(..3).filter(|p| p.eq_ignore_ascii_case("adr"));
    let mut at = after.map_or(0, |_| 3);
    at += all[at..].len() - all[at..].trim_start_matches(['-', ' ', '#']).len();
    let digits = all[at..].len()
        - all[at..]
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    if digits == 0 {
        return Some(("", all));
    }
    at += digits;
    let rest = all[at..].trim_start_matches(['.', ':', '-', '–', '—', ' ', ')']);
    Some((&all[..all.len() - rest.len()], rest))
}

pub fn read(path: &Path, number: u32, text: &str) -> Record {
    let found = status(text);
    let mut said = found
        .as_ref()
        .map_or(String::new(), |s| bare(&text[s.value.clone()]));
    if let Some((cut, _)) = said.char_indices().nth(300) {
        said.truncate(cut);
        said.push('…');
    }
    let stem = || path.file_stem().unwrap_or_default().to_string_lossy();
    let title = heading(text).map(|(_, t)| bare(t));
    Record {
        path: path.to_path_buf(),
        number,
        title: title
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| stem().into_owned()),
        state: state(&said),
        status: said,
        line: found.map(|s| s.line),
    }
}

/// A record that is there, with its text.
#[derive(Debug)]
pub struct Known<'a> {
    pub path: &'a Path,
    pub number: u32,
    pub text: &'a str,
}

/// A new record: its file name and its text.
#[derive(Debug, PartialEq, Eq)]
pub struct New {
    pub file: String,
    pub text: String,
    pub number: u32,
    /// The number as the files write it.
    pub label: String,
}

fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        match c {
            c if c.is_alphanumeric() => out.push(c),
            '\'' | '’' => {}
            _ if !out.ends_with('-') && !out.is_empty() => out.push('-'),
            _ => {}
        }
    }
    let mut out: String = out.chars().take(80).collect();
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// The next record, written as the last ones of `known` are, which are all
/// of the folder. `day` is today.
pub fn next(known: &[Known<'_>], title: &str, day: &str) -> New {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let last = known.iter().max_by_key(|k| k.number);
    let number = last.map_or(0, |k| k.number) + 1;
    let file_name = last.and_then(|k| k.path.file_name()?.to_str());
    let like = file_name.and_then(name);
    let (before, width, sign) = (like.as_ref()).map_or(("", 4, '-'), |n| {
        // `9-a.md` is followed by `10-b.md`.
        (n.before, n.digits.len(), n.sign)
    });
    let label = format!("{number:0width$}");
    let words = match sign {
        '-' => slug(&title),
        sign => slug(&title).replace('-', &sign.to_string()),
    };
    let words = if words.is_empty() { "decision" } else { &words };
    let file = format!("{before}{label}{sign}{words}.md");
    New {
        text: body(last, known, &title, number, day),
        file,
        number,
        label,
    }
}

fn body(
    last: Option<&Known<'_>>,
    known: &[Known<'_>],
    title: &str,
    number: u32,
    day: &str,
) -> String {
    let Some(last) = last else {
        return format!(
            "# {number}. {title}\n\n- Status: Proposed\n- Date: {day}\n\n## Context\n\n## Decision\n\n## Consequences\n"
        );
    };
    // The heading, with its number in the same place.
    let before = heading(last.text).map_or("", |(b, _)| b);
    let before = match before.find(|c: char| c.is_ascii_digit()) {
        Some(from) => {
            let rest = before[from..].trim_start_matches(|c: char| c.is_ascii_digit());
            let width = before.len() - from - rest.len();
            format!("{}{number:0width$}{rest}", &before[..from])
        }
        None => String::new(),
    };
    let mut out = String::new();
    let mut lines = lines(last.text).peekable();
    // Front matter, when the state is there.
    if last.text.starts_with("---") {
        let end = last.text[3..].find("\n---").map(|e| e + 3);
        let front = end.map_or("", |e| &last.text[..e]);
        let keys: Vec<String> = (front.lines())
            .filter_map(|l| head(l, day).filter(|_| !l.starts_with(['-', ' '])))
            .collect();
        if !keys.is_empty() {
            out.push_str(&format!("---\n{}\n---\n\n", keys.join("\n")));
        }
        let end = end.map_or(0, |e| e + 4);
        while lines.next_if(|(at, ..)| *at < end).is_some() {}
    }
    out.push_str(&format!("# {before}{title}\n"));
    // The lines under the heading that say the state and the day.
    let mut heads = Vec::new();
    for (_, line, _) in lines {
        if line.starts_with("##") {
            break;
        }
        heads.extend(head(line, day));
    }
    if !heads.is_empty() {
        out.push_str(&format!("\n{}\n", heads.join("\n")));
    }
    for section in sections(known) {
        out.push_str(&format!("\n## {section}\n"));
        if section.eq_ignore_ascii_case("status") {
            out.push_str("\nProposed\n");
        } else if section.eq_ignore_ascii_case("date") {
            out.push_str(&format!("\n{day}\n"));
        }
    }
    out
}

/// A line that says the state or the day, for a new record.
fn head(line: &str, day: &str) -> Option<String> {
    let as_it_was = |key: &str, new: &str| field(line, key).map(|(k, _)| format!("{k}{new}"));
    as_it_was("status", "Proposed").or_else(|| as_it_was("date", day))
}

/// Sections that at least half of the last five records have, in the order
/// of the last one that has most of them.
fn sections(known: &[Known<'_>]) -> Vec<String> {
    let mut last: Vec<&Known<'_>> = known.iter().collect();
    last.sort_by_key(|k| std::cmp::Reverse(k.number));
    last.truncate(5);
    let of = |k: &Known<'_>| -> Vec<String> {
        let titles = lines(k.text).filter(|(_, _, fenced)| !fenced);
        titles
            .filter_map(|(_, l, _)| l.strip_prefix("## ").map(|t| t.trim().to_owned()))
            .collect()
    };
    let all: Vec<Vec<String>> = last.iter().map(|k| of(k)).collect();
    let common = |title: &String| {
        let n = all.iter().filter(|one| one.contains(title)).count();
        n * 2 >= all.len() && (n > 1 || all.len() == 1)
    };
    let mut out: Vec<String> = Vec::new();
    for one in &all {
        let own: Vec<String> = one.iter().filter(|t| common(t)).cloned().collect();
        if own.len() > out.len() {
            out = own;
        }
    }
    if out.is_empty() {
        out = ["Context", "Decision", "Consequences"]
            .map(String::from)
            .to_vec();
    }
    out
}

/// The bytes of `text` that say the state of a record, and what they become
/// when `label` in `file` takes its place.
pub fn superseded(text: &str, label: &str, file: &str) -> Option<(Range<usize>, String)> {
    let found = status(text)?;
    Some((
        found.value,
        format!("Superseded by [{label}](./{})", escaped(file)),
    ))
}

fn escaped(file: &str) -> String {
    file.replace(' ', "%20")
}

/// A line for the record `new` in a list of the records, and where it goes:
/// after the last line that links to one, and written like that.
pub fn index_line(
    text: &str,
    known: &[Known<'_>],
    new: &New,
    title: &str,
) -> Option<(usize, String)> {
    let files: Vec<String> = (known.iter())
        .filter_map(|k| Some(escaped(k.path.file_name()?.to_str()?)))
        .collect();
    let named = |line: &str| files.iter().find(|f| line.contains(&format!("{f})")));
    let (at, line, file) = lines(text)
        .filter(|(_, _, fenced)| !fenced)
        .filter_map(|(at, l, _)| named(l).map(|f| (at, l, f)))
        .last()?;
    let of = known.iter().find(|k| k.path.ends_with(file))?;
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = title.replace(['[', ']'], "");
    let (open, close) = (line.find('[')?, line.find("](")?);
    let inner = line.get(open + 1..close)?;
    let target = line[close + 2..].split(')').next()?;
    let target = target.replace(file.as_str(), &escaped(&new.file));
    // `[0012](…)` in a table, `[12. Use SQLite](…)` in a list.
    let digits = inner.trim_matches(|c: char| !c.is_ascii_digit());
    let short = digits.parse::<u32>().ok() == Some(of.number) && !inner.contains(' ');
    let written = match short {
        true => inner.replace(digits, &new.label),
        false => match heading(&format!("# {inner}")) {
            Some((before, _)) if !before.is_empty() => {
                let digits = before.trim_matches(|c: char| !c.is_ascii_digit());
                let width = digits.len();
                let number = format!("{:0width$}", new.number);
                format!("{}{title}", before.replace(digits, &number))
            }
            _ => title.clone(),
        },
    };
    let link = format!("[{written}]({target})");
    let made = if line.trim_start().starts_with('|') {
        let cells = line.trim().trim_matches('|').split('|').count();
        let mut row = vec![link];
        if cells > 1 {
            row.push(title.replace('|', "\\|"));
        }
        if cells > 2 {
            row.push("Proposed".into());
        }
        row.resize(cells, String::new());
        format!("| {} |", row.join(" | "))
    } else {
        let end = if short {
            format!(": {title}")
        } else {
            String::new()
        };
        format!("{}{link}{end}", &line[..open])
    };
    let end = at + line.len();
    Some((end, format!("\n{made}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_known_by_name_and_folder() {
        let n = |p: &str| number(Path::new(p), &[PathBuf::from("/x/why")]);
        assert_eq!(n("/x/docs/adr/0012-use-sqlite.md"), Some(12));
        assert_eq!(n("/x/ADR/adr-7-a.md"), Some(7));
        assert_eq!(n("/x/doc/decisions/3_b.markdown"), Some(3));
        assert_eq!(n("/x/why/0001-a.md"), Some(1));
        assert_eq!(n("/x/blog/0001-a.md"), None);
        assert_eq!(n("/x/docs/adr/index.md"), None);
        assert_eq!(n("/x/docs/adr/2026-12-05-notes.md"), None);
        assert_eq!(n("/x/docs/adr/template-1-a.md"), None);
    }

    #[test]
    fn states_are_read_where_projects_write_them() {
        let of = |text: &str| {
            let r = read(Path::new("/x/adr/0001-a.md"), 1, text);
            (r.title, r.state, r.status, r.line)
        };
        let s = String::from;
        assert_eq!(
            of("# 0001: Use `SQLite`\n\n- Status: **Proposed**, today\n\n## Status\n\nNo\n"),
            (
                s("Use SQLite"),
                State::Proposed,
                s("Proposed, today"),
                Some(2)
            )
        );
        assert_eq!(
            of("# 1. Use it\n\nDate: 2026\n\n## Status\n\nSuperseded by [2](x.md)\n"),
            (
                s("Use it"),
                State::Superseded,
                s("Superseded by [2](x.md)"),
                Some(6)
            )
        );
        assert_eq!(
            of("---\nstatus: \"accepted\"\ndate: x\n---\n\n# ADR-1 — Use it\n"),
            (s("Use it"), State::Accepted, s("accepted"), Some(1))
        );
        assert_eq!(
            of("# Use it\n\n**Status:** On hold\n"),
            (s("Use it"), State::Other, s("On hold"), Some(2))
        );
        assert_eq!(
            of("Status quo is bad.\n```\n- Status: no\n```\n"),
            (s("0001-a"), State::Unknown, s(""), None)
        );
    }

    const OURS: &str = "# 0125: Two measures\n\n- Status: **Accepted** on Monday\n- Date: 2026-01-01\n- Builds on 7\n\n## Context\n\na\n\n## Decision\n\nb\n\n## Only here\n\n## Consequences\n";

    #[test]
    fn a_new_record_is_written_like_the_last() {
        let older = OURS.replace("## Only here\n\n", "");
        let known = [
            Known {
                path: Path::new("/x/adr/0124-a.md"),
                number: 124,
                text: &older,
            },
            Known {
                path: Path::new("/x/adr/0125-two-measures.md"),
                number: 125,
                text: OURS,
            },
            Known {
                path: Path::new("/x/adr/0123-c.md"),
                number: 123,
                text: &older,
            },
        ];
        let new = next(&known, "  Don't use `X` / Y ", "2027-01-02");
        assert_eq!(new.file, "0126-dont-use-x-y.md");
        assert_eq!(
            new.text,
            "# 0126: Don't use `X` / Y\n\n- Status: Proposed\n- Date: 2027-01-02\n\n## Context\n\n## Decision\n\n## Consequences\n"
        );
        let table = "| ADR | What | State |\n|---|---|---|\n| [0124](./0124-a.md) | A | Accepted |\n| [0125](./0125-two-measures.md) | Two | Accepted |\n\nEnd\n";
        let (at, line) = index_line(table, &known, &new, "Use | it").unwrap();
        assert!(table[..at].ends_with("| Two | Accepted |"));
        assert_eq!(
            line,
            "\n| [0126](./0126-dont-use-x-y.md) | Use \\| it | Proposed |"
        );
        let list = "* [124. A](0124-a.md)\n* [125. Two](0125-two-measures.md)\n";
        let (at, line) = index_line(list, &known, &new, "Use it").unwrap();
        assert_eq!(at, list.len() - 1);
        assert_eq!(line, "\n* [126. Use it](0126-dont-use-x-y.md)");
        assert_eq!(index_line("Nothing.\n", &known, &new, "a"), None);

        let (value, text) = superseded(OURS, "0126", "0126-x y.md").unwrap();
        assert_eq!(&OURS[value], "**Accepted** on Monday");
        assert_eq!(text, "Superseded by [0126](./0126-x%20y.md)");
    }

    #[test]
    fn other_ways_to_write_and_the_first() {
        let text = "---\nstatus: accepted\ndate: 2026-01-01\ntags: [a]\n---\n# Use it\n\n## Why\n\n## What\n";
        let known = [Known {
            path: Path::new("/x/adr/adr_9_use_it.md"),
            number: 9,
            text,
        }];
        let new = next(&known, "Other way", "2027-01-02");
        assert_eq!(new.file, "adr_10_other_way.md");
        assert_eq!(
            new.text,
            "---\nstatus: Proposed\ndate: 2027-01-02\n---\n\n# Other way\n\n## Why\n\n## What\n"
        );
        let nygard = "# 4. Use it\n\nDate: 2026-01-01\n\n## Status\n\nAccepted\n\n## Context\n";
        let known = [Known {
            path: Path::new("/x/adr/0004-use-it.md"),
            number: 4,
            text: nygard,
        }];
        assert_eq!(
            next(&known, "New", "2027-01-02").text,
            "# 5. New\n\nDate: 2027-01-02\n\n## Status\n\nProposed\n\n## Context\n"
        );
        let first = next(&[], "¿?", "2027-01-02");
        assert_eq!(first.file, "0001-decision.md");
        assert!(first.text.starts_with("# 1. ¿?\n\n- Status: Proposed\n"));
    }
}
