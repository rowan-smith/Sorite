//! What a failed run of Jest or Vitest printed about a snapshot. Neither
//! writes the new value to a file. They print how it differs, with a few
//! lines around each place, so the whole new value follows from the
//! expected one. It is given only when everything printed fits.

/// A snapshot that did not match, by its full name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mismatch<'a> {
    pub name: &'a str,
    /// What was printed after the name.
    rest: &'a str,
}

/// What follows for the snapshot that the run was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum New {
    /// The value that the test made.
    Value(String),
    /// The expected value is already the one that the test made.
    There,
    /// It does not fit: the file changed since, or not all was printed.
    Unfit,
}

/// What the text of a failed test says about the snapshot `name`, which
/// holds `expected`. `None`: nothing.
pub fn new_value(text: &str, name: &str, expected: &str) -> Option<New> {
    let about = mismatches(text).into_iter().filter(|m| m.is_of(name));
    // It can be named more than once, and only one says how it differs.
    about
        .map(|m| m.new_value(expected))
        .reduce(|a, b| if a == New::Unfit { b } else { a })
}

/// Every mismatch that is named in the text of a failed test.
pub fn mismatches(text: &str) -> Vec<Mismatch<'_>> {
    let mut found: Vec<(usize, Mismatch<'_>)> = Vec::new();
    for (i, line) in lines_at(text) {
        // A name can hold backticks: the last one closes it.
        let inside = |from: &str, to: &str| {
            let at = line.find(from)? + from.len();
            let end = at + line[at..].rfind(to)?;
            Some(&line[at..end])
        };
        let name = if line.starts_with("Snapshot name: `") {
            inside("Snapshot name: `", "`")
        } else if line.ends_with("` mismatched") {
            inside("Snapshot `", "` mismatched")
        } else {
            None
        };
        if let Some(name) = name {
            let rest = &text[(i + line.len()).min(text.len())..];
            found.push((i, Mismatch { name, rest }));
        }
    }
    let starts: Vec<usize> = found.iter().map(|(i, _)| *i).collect();
    (found.into_iter().enumerate())
        .map(|(n, (_, m))| match starts.get(n + 1) {
            Some(next) => Mismatch {
                rest: &m.rest[..m.rest.len() - (text.len() - next)],
                ..m
            },
            None => m,
        })
        .collect()
}

fn lines_at(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n').map(move |line| {
        let here = at;
        at += line.len();
        (here, line.trim_end_matches(['\n', '\r']))
    })
}

/// A hunk's head: where it is in the old and the new value (1-based), and
/// how many lines of each it has.
fn head(line: &str) -> Option<[usize; 4]> {
    let inside = line.strip_prefix("@@ -")?.strip_suffix(" @@")?;
    let (old, new) = inside.split_once(" +")?;
    let pair = |side: &str| match side.split_once(',') {
        Some((at, n)) => Some((at.parse().ok()?, n.parse().ok()?)),
        None => Some((side.parse().ok()?, 1)),
    };
    let ((a, b), (c, d)) = (pair(old)?, pair(new)?);
    Some([a, b, c, d])
}

/// Takes one printed line: its side and its text.
fn side(line: &str) -> Option<(char, &str)> {
    match line.as_bytes() {
        [] => Some((' ', "")),
        [b'-'] => Some(('-', "")),
        [b'+'] => Some(('+', "")),
        [b' ', b' ', ..] => Some((' ', &line[2..])),
        [b'-', b' ', ..] => Some(('-', &line[2..])),
        [b'+', b' ', ..] => Some(('+', &line[2..])),
        _ => None,
    }
}

/// Lines that differ go the other way round when `back`.
fn turned(c: char, back: bool) -> char {
    match (c, back) {
        ('-', true) => '+',
        ('+', true) => '-',
        (c, _) => c,
    }
}

/// The value that the printed difference makes of `old`. `None` unless every
/// line of it fits.
fn apply(old: &[&str], printed: &[&str], back: bool) -> Option<Vec<String>> {
    let mut new: Vec<String> = Vec::new();
    let mut at = 0;
    let mut differs = false;
    let mut take = |line: &str, new: &mut Vec<String>, at: &mut usize| {
        let (c, text) = side(line)?;
        let c = turned(c, back);
        if c != '+' {
            (*old.get(*at)? == text).then_some(())?;
            *at += 1;
        }
        if c != '-' {
            new.push(text.to_owned());
        }
        differs |= c != ' ';
        Some(())
    };
    let mut lines = printed.iter().copied().peekable();
    if lines.peek().is_some_and(|l| l.starts_with("@@ ")) {
        while let Some([a, b, c, d]) = lines.peek().copied().and_then(head) {
            lines.next();
            let [a, b, c, d] = if back { [c, d, a, b] } else { [a, b, c, d] };
            // An empty side names the line before it.
            let from = if b == 0 { a } else { a.checked_sub(1)? };
            let to = if d == 0 { c } else { c.checked_sub(1)? };
            if from < at || from > old.len() {
                return None;
            }
            new.extend(old[at..from].iter().map(|l| (*l).to_owned()));
            at = from;
            (new.len() == to).then_some(())?;
            while at < from + b || new.len() < to + d {
                take(lines.next()?, &mut new, &mut at)?;
            }
            (at == from + b && new.len() == to + d).then_some(())?;
        }
        new.extend(old[at..].iter().map(|l| (*l).to_owned()));
    } else {
        // All of it is printed. What follows can look like lines that are
        // the same, so the old value says where it ends.
        while let Some(line) = lines.peek().filter(|l| !closes(l)) {
            let more = side(line).map(|(c, _)| turned(c, back));
            if at == old.len() && more != Some('+') {
                break;
            }
            take(line, &mut new, &mut at)?;
            lines.next();
        }
        (at == old.len()).then_some(())?;
    }
    // A long text is cut: without an end there can have been more.
    let end = lines.find(|l| !l.is_empty());
    (differs && end.is_some_and(closes)).then_some(new)
}

/// A text in quotes, as the tools write one in a file, is printed without
/// them by Jest when it has several lines.
fn bare(value: &str) -> Option<&str> {
    value.strip_prefix('"')?.strip_suffix('"')
}

impl Mismatch<'_> {
    /// Whether it is about the snapshot of that name. Jest prints a name
    /// as its file holds it, with a backslash before some signs.
    pub fn is_of(&self, name: &str) -> bool {
        self.name == name || crate::jest::quoted(self.name, 0, true).is_some_and(|q| q.0 == name)
    }

    /// The new value, for the expected one as the file holds it.
    pub fn new_value(&self, expected: &str) -> New {
        let all = clean(self.rest);
        let lines: Vec<&str> = all
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        // Values of several lines are written with one more at each end.
        let whole = expected
            .strip_prefix('\n')
            .and_then(|v| v.strip_suffix('\n'));
        let inner = whole.unwrap_or(expected);
        let wrap = |new: String| {
            if new.contains('\n') {
                format!("\n{new}\n")
            } else {
                new
            }
        };

        // `Snapshot: 2` and `Received: 5`.
        if let Some(i) = lines.iter().position(|l| l.starts_with("Snapshot: ")) {
            let old = &lines[i]["Snapshot: ".len()..];
            let end = lines.iter().skip(i + 2).find(|l| !l.is_empty());
            return match lines.get(i + 1).and_then(|l| l.strip_prefix("Received: ")) {
                Some(new) if end.is_some_and(|l| closes(l)) => {
                    if inner == old {
                        New::Value(new.to_owned())
                    } else if inner == new {
                        New::There
                    } else {
                        New::Unfit
                    }
                }
                _ => New::Unfit,
            };
        }

        let Some(start) = lines
            .iter()
            .position(|l| *l == "+ Received" || l.starts_with("+ Received  + "))
        else {
            return New::Unfit;
        };
        let after = &lines[start + 1..];
        let after = after.strip_prefix(&[""]).unwrap_or(after);
        let fits = |back: bool| {
            let split = |v: &str| -> Option<Vec<String>> {
                apply(&v.split('\n').collect::<Vec<_>>(), after, back)
            };
            split(inner).map(|l| l.join("\n")).or_else(|| {
                let new = split(bare(inner)?)?.join("\n");
                Some(format!("\"{new}\""))
            })
        };
        match fits(false) {
            Some(new) => New::Value(wrap(new)),
            None if fits(true).is_some() => New::There,
            None => New::Unfit,
        }
    }
}

/// A line that can only stand after a difference: of a stack trace, the
/// place in the source, or the line that Vitest draws.
fn closes(line: &str) -> bool {
    line.starts_with("    at ") || line.starts_with(" ❯ ") || line.starts_with('⎯')
}

/// Without the colours that a terminal shows.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("\u{1b}[") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let end = after.find(|c: char| !(c.is_ascii_digit() || c == ';'));
        match end {
            Some(end) if after[end..].starts_with('m') => rest = &after[end + 1..],
            _ => {
                out.push_str("\u{1b}[");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
