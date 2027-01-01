//! The Regex Playground window (P4E-009): the pattern, the texts it is
//! tried on, when it is tried again, and what the answer says. The engine
//! is asked through `ide_core::regex_play`; what is typed here lives in
//! this window alone until the person saves it.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::regex_play::{Answer, Flags, Mistake, Question, Saved, Source};

/// A question waits this long after the last change.
const PAUSE: Duration = Duration::from_millis(150);

/// What is shown below the pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// The matches in one text.
    #[default]
    Text,
    /// Lines that should match, and lines that should not.
    Cases,
    /// The pattern in words, and what other engines do otherwise.
    Explain,
}

impl Page {
    pub const ALL: [Self; 3] = [Self::Text, Self::Cases, Self::Explain];

    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Cases => "Test Cases",
            Self::Explain => "Explanation",
        }
    }
}

/// What the question is made of, without the texts.
#[derive(Clone, PartialEq)]
struct About {
    page: Page,
    pattern: String,
    flags: Flags,
    replacement: Option<String>,
    typed: u64,
}

/// A line to match, and how it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub text: String,
    /// It should match.
    pub wanted: bool,
    pub matched: bool,
}

impl Case {
    pub fn passed(&self) -> bool {
        self.wanted == self.matched
    }

    /// How it went, in words.
    pub fn says(&self) -> &'static str {
        match (self.wanted, self.matched) {
            (true, true) => "matches",
            (false, false) => "does not match",
            (true, false) => "should match",
            (false, true) => "should not match",
        }
    }
}

#[derive(Default)]
pub struct RegexPlayModel {
    pub page: Page,
    pub pattern: String,
    pub flags: Flags,
    /// Whether matches are replaced, and with what.
    pub replace: bool,
    pub replacement: String,
    pub text: String,
    /// One case a line.
    pub wanted: String,
    pub unwanted: String,
    /// Counts the changes of the texts.
    typed: u64,
    asked: Option<About>,
    next: Option<(About, Instant)>,
    /// The pattern that was adopted last, as the core counts them.
    taken: u64,
}

/// Not the texts typed here.
impl std::fmt::Debug for RegexPlayModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegexPlayModel")
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

/// The lines of a box of cases. One without text has none.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split_terminator('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
}

impl RegexPlayModel {
    /// One of the texts changed.
    pub fn typed(&mut self) {
        self.typed += 1;
    }

    /// Show the pattern that was taken from a file since the last call.
    /// Returns whether there was one.
    pub fn adopt(&mut self, ide: &Ide) -> bool {
        if self.taken == ide.regex_taken() {
            return false;
        }
        self.taken = ide.regex_taken();
        let Some(source) = ide.regex_source() else {
            return false;
        };
        self.pattern.clone_from(&source.pattern);
        self.flags = source.flags;
        true
    }

    fn about(&self) -> About {
        let replaced = self.replace && self.page == Page::Text;
        About {
            page: self.page,
            pattern: self.pattern.clone(),
            flags: self.flags,
            replacement: replaced.then(|| self.replacement.clone()),
            typed: self.typed,
        }
    }

    /// Ask when something changed and then stood still for a moment. How
    /// long until this should be called again. Call it while the window is
    /// shown, and only then.
    pub fn follow(&mut self, ide: &mut Ide, now: Instant) -> Option<Duration> {
        if self.pattern.is_empty() {
            self.rest(ide);
            return None;
        }
        let about = self.about();
        if self.asked.as_ref() == Some(&about) {
            self.next = None;
            return None;
        }
        let since = match &self.next {
            Some((next, since)) if *next == about => *since,
            _ => {
                self.next = Some((about.clone(), now));
                now
            }
        };
        let left = PAUSE.saturating_sub(now.saturating_duration_since(since));
        // A choice is answered at once.
        let typing = self.asked.as_ref().is_some_and(|a| {
            a.page == about.page
                && a.flags == about.flags
                && a.replacement.is_some() == about.replacement.is_some()
        });
        if typing && !left.is_zero() {
            return Some(left);
        }
        let by_line = self.page == Page::Cases;
        let text: String = match self.page {
            Page::Text => self.text.clone(),
            Page::Cases => lines(&self.wanted)
                .chain(lines(&self.unwanted))
                .collect::<Vec<_>>()
                .join("\n"),
            Page::Explain => String::new(),
        };
        ide.ask_regex(Question {
            pattern: self.pattern.clone(),
            flags: self.flags,
            text: text.into(),
            replacement: about.replacement.clone(),
            by_line,
        });
        self.asked = Some(about);
        self.next = None;
        None
    }

    pub fn is_asking(&self) -> bool {
        self.asked.is_some()
    }

    /// The window is not shown, or there is no pattern: forget the question
    /// and the answer. What was typed stays until Sorite ends.
    pub fn rest(&mut self, ide: &mut Ide) {
        self.next = None;
        if self.asked.take().is_some() {
            ide.clear_regex();
        }
    }

    /// The answer, while it is the one to what stands here now. The marks
    /// of an older one would stand in the wrong places.
    pub fn answer(&self, ide: &Ide) -> Option<Arc<Result<Answer, Mistake>>> {
        (self.asked.as_ref() == Some(&self.about()))
            .then(|| ide.regex_answer().cloned())
            .flatten()
    }

    /// The cases with how they went.
    pub fn cases(&self, answer: &Answer) -> Vec<Case> {
        let wanted = lines(&self.wanted).map(|l| (l, true));
        let unwanted = lines(&self.unwanted).map(|l| (l, false));
        // A search that was stopped has no word on the last lines.
        wanted
            .chain(unwanted)
            .zip(&answer.lines)
            .map(|((text, wanted), (_, matched))| Case {
                text: text.to_owned(),
                wanted,
                matched: *matched,
            })
            .collect()
    }

    /// What is saved: the pattern with everything that was typed for it.
    pub fn to_save(&self) -> Saved {
        let mut saved = Saved {
            pattern: self.pattern.clone(),
            replacement: self.replace.then(|| self.replacement.clone()),
            text: self.text.clone(),
            matches: lines(&self.wanted).map(str::to_owned).collect(),
            does_not_match: lines(&self.unwanted).map(str::to_owned).collect(),
            ..Saved::default()
        };
        saved.set_flags(self.flags);
        saved
    }

    /// Show a saved pattern.
    pub fn load(&mut self, ide: &mut Ide, saved: Saved) {
        ide.forget_regex_source();
        let all = |lines: &[String]| lines.iter().map(|l| format!("{l}\n")).collect();
        self.flags = saved.read_flags().unwrap_or_default();
        self.replace = saved.replacement.is_some();
        self.replacement = saved.replacement.unwrap_or_default();
        self.wanted = all(&saved.matches);
        self.unwanted = all(&saved.does_not_match);
        self.pattern = saved.pattern;
        self.text = saved.text;
        let cases = !self.wanted.is_empty() || !self.unwanted.is_empty();
        self.page = if cases { Page::Cases } else { Page::Text };
        self.typed();
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// How many matches there are, and why there may be more.
pub fn counted(answer: &Answer) -> String {
    match (&answer.stopped, answer.found.len()) {
        (None, 0) => "Nothing matches.".into(),
        (None, n) => count(n, "match", "matches"),
        (Some(why), n) => format!("{}. {why}", count(n, "match", "matches")),
    }
}

/// How the cases went.
pub fn judged(cases: &[Case], all: usize) -> String {
    let passed = cases.iter().filter(|c| c.passed()).count();
    match all {
        0 => "Write lines that should match, and lines that should not.".into(),
        all if passed == all => format!("{} as they should.", went(all)),
        all => format!("{passed} of {} as they should.", went(all)),
    }
}

fn went(n: usize) -> String {
    count(n, "line goes", "lines go")
}

impl RegexPlayModel {
    /// How many cases there are.
    pub fn case_count(&self) -> usize {
        lines(&self.wanted).count() + lines(&self.unwanted).count()
    }
}

/// A match or a group as one line: its name, its place in characters and
/// what it is.
pub fn told(text: &str, name: &str, range: Option<&Range<usize>>) -> String {
    let Some(range) = range else {
        return format!("{name}: took no part");
    };
    let Some(what) = text.get(range.clone()) else {
        return name.to_owned();
    };
    if what.is_empty() {
        return format!("{name}: empty");
    }
    format!("{name}: {}", shown(what))
}

/// A text in one line, and not too much of it.
pub fn shown(text: &str) -> String {
    const MOST: usize = 200;
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i == MOST {
            out.push('…');
            break;
        }
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// What is said where the pattern comes from code of another engine.
pub fn other_engine(source: &Source) -> Option<String> {
    (!source.is_same_engine()).then(|| {
        format!(
            "The program itself uses {}. What is shown here is what Rust's engine does, which can differ: see Explanation.",
            source.engine()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_has_as_many_cases_as_lines() {
        assert_eq!(lines("").count(), 0);
        assert_eq!(lines("a").collect::<Vec<_>>(), ["a"]);
        assert_eq!(lines("a\r\n\nb\n").collect::<Vec<_>>(), ["a", "", "b"]);
    }

    #[test]
    fn what_is_saved_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ide_core::config::ConfigPaths::at(dir.path());
        let mut ide = Ide::new(ide_core::IdeOptions::new(paths));
        let mut model = RegexPlayModel {
            pattern: "a+".into(),
            replace: true,
            replacement: "b".into(),
            wanted: "a\n\naa".into(),
            unwanted: "x\n".into(),
            ..RegexPlayModel::default()
        };
        model.flags.multi_line = true;
        let doc = ide.save_regex(model.to_save()).unwrap();
        let saved = ide.saved_regex(doc).unwrap();
        let mut other = RegexPlayModel::default();
        other.load(&mut ide, saved);
        assert_eq!(other.to_save(), model.to_save());
        assert_eq!((other.page, other.flags), (Page::Cases, model.flags));
        assert_eq!(other.case_count(), 4);
    }
}
