//! The Accessibility window (P4E-046): what the last look at the open
//! folders found ([`ide_core::accessibility::Audit`]) as rows in groups by
//! rule, and the one that is chosen with what helps. Made again only when
//! the look, the filter or the choice changed.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use ide_core::accessibility::{Audit, LookedAt, RULES, RULES_VERSION, Rule, Told};
use ide_core::frameworks::Place;

/// What the window lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    #[default]
    All,
    /// Wrong as it is written.
    Wrong,
    /// A person has to look.
    ToLookAt,
    Allowed,
}

pub const LISTS: [(List, &str); 4] = [
    (List::All, "All"),
    (List::Wrong, "Wrong"),
    (List::ToLookAt, "To Look At"),
    (List::Allowed, "Allowed"),
];

/// Rows of one rule. All are counted.
const MAX_OF_RULE: usize = 2_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// What it is known by. It stays the same when the folder is looked at
    /// again and the line did not change.
    pub key: String,
    /// 1 for a rule, 2 for a finding.
    pub level: usize,
    pub text: String,
    /// Said after it, less loud.
    pub more: String,
    pub expanded: Option<bool>,
    /// The file and the finding in it.
    finding: Option<(usize, usize)>,
    rule: &'static Rule,
    /// It is wrong as it is written.
    pub sure: bool,
}

impl Row {
    /// All of it, for a screen reader.
    pub fn said(&self) -> String {
        match self.more.is_empty() {
            true => self.text.clone(),
            false => format!("{}, {}", self.text, self.more),
        }
    }
}

/// What is chosen, to be read and acted on.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub rule: &'static Rule,
    /// The criterion and the version of the rules.
    pub about: String,
    pub finding: Option<Shown>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub path: PathBuf,
    pub at: (u32, u32),
    /// File and line.
    pub place: String,
    pub message: String,
    pub sure: bool,
    pub excerpt: String,
    pub fixes: Vec<String>,
    pub allowed: Option<String>,
}

impl Shown {
    pub fn go(&self) -> Place {
        Place {
            path: self.path.clone(),
            line: self.at.0,
            character: self.at.1,
            name: self.place.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    list: List,
    filter: String,
    new: bool,
    turns: usize,
}

#[derive(Debug, Default)]
pub struct AccessibilityModel {
    pub list: List,
    pub filter: String,
    /// Only what was not there at the last look.
    pub new: bool,
    closed: BTreeSet<String>,
    chosen: Option<String>,
    turns: usize,
    rows: Vec<Row>,
    rows_of: Option<(Arc<Audit>, Asked)>,
}

fn counted(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// What was found, in one line.
pub fn summary(audit: &Audit) -> String {
    let (mut wrong, mut look, mut allowed) = (0, 0, 0);
    for (_, told) in audit.findings() {
        match (&told.allowed, told.sure) {
            (Some(_), _) => allowed += 1,
            (None, true) => wrong += 1,
            (None, false) => look += 1,
        }
    }
    let files = counted(audit.looked.values().sum(), "file", "files");
    let mut out = format!("{files}: {wrong} wrong, {look} to look at");
    if allowed > 0 {
        out += &format!(", {allowed} allowed");
    }
    if let Some(before) = &audit.before {
        out += &format!(
            ". Since the last look: {} new, {} gone",
            before.new,
            before.gone.len()
        );
    }
    out + "."
}

/// What was not looked at, or is not listed.
pub fn gaps(audit: &Audit) -> Vec<String> {
    let mut out = Vec::new();
    if audit.looked.is_empty() && audit.cut.is_none() {
        out.push("No file here writes elements that this can read.".to_owned());
    }
    out.extend(audit.cut.map(str::to_owned));
    if audit.unread > 0 {
        let files = counted(audit.unread, "file is", "files are");
        out.push(format!("{files} over 2 MiB, or could not be read."));
    }
    if audit.partly > 0 {
        let files = counted(audit.partly, "file was", "files were");
        out.push(format!(
            "{files} looked at in part only: they are too large."
        ));
    }
    if audit.hidden > 0 {
        let hidden = counted(audit.hidden, "finding is", "findings are");
        out.push(format!("{hidden} hidden by your settings."));
    }
    if audit.more > 0 {
        let more = counted(audit.more, "finding is", "findings are");
        out.push(format!("{more} not listed."));
    }
    out
}

impl AccessibilityModel {
    /// Bring the rows up to date.
    pub fn view(&mut self, audit: &Arc<Audit>) {
        let asked = Asked {
            list: self.list,
            filter: self.filter.trim().to_lowercase(),
            new: self.new,
            turns: self.turns,
        };
        let same = self.rows_of.as_ref();
        if same.is_some_and(|(of, by)| Arc::ptr_eq(of, audit) && *by == asked) {
            return;
        }
        if audit.before.is_none() {
            self.new = false;
        }
        self.rows = self.rows_for(audit, &asked.filter);
        self.rows_of = Some((Arc::clone(audit), asked));
    }

    fn rows_for(&self, audit: &Audit, words: &str) -> Vec<Row> {
        let listed = |t: &Told| match self.list {
            List::All => t.allowed.is_none(),
            List::Wrong => t.allowed.is_none() && t.sure,
            List::ToLookAt => t.allowed.is_none() && !t.sure,
            List::Allowed => t.allowed.is_some(),
        };
        let fits = |rule: &Rule, file: &LookedAt, t: &Told| {
            words.is_empty()
                || [rule.title, rule.id, &file.label, &t.message, &t.excerpt]
                    .iter()
                    .any(|s| s.to_lowercase().contains(words))
        };
        let mut groups = Vec::new();
        for (order, rule) in RULES.iter().copied().enumerate() {
            let mut of: Vec<(usize, usize)> = Vec::new();
            for (n, file) in audit.files.iter().enumerate() {
                let found = file.found.iter().enumerate().filter(|(_, t)| {
                    t.rule == rule && listed(t) && (!self.new || t.new) && fits(rule, file, t)
                });
                of.extend(found.map(|(m, _)| (n, m)));
            }
            let told = |(n, m): (usize, usize)| &audit.files[n].found[m];
            let wrong = of.iter().filter(|at| told(**at).sure).count();
            of.sort_by_key(|at| !told(*at).sure);
            if !of.is_empty() {
                groups.push((rule, order, wrong, of));
            }
        }
        // What is wrong in most places first.
        groups.sort_by_key(|(_, order, wrong, of)| {
            (*wrong == 0, std::cmp::Reverse(of.len()), *order)
        });
        let mut out = Vec::new();
        for (rule, _, wrong, of) in groups {
            let open = !self.closed.contains(rule.id);
            let mut more = of.len().to_string();
            if let Some(criterion) = rule.criterion {
                more += &format!(", WCAG {criterion}");
            }
            out.push(Row {
                key: rule.id.into(),
                level: 1,
                text: rule.title.into(),
                more,
                expanded: Some(open),
                finding: None,
                rule,
                sure: wrong > 0,
            });
            if !open {
                continue;
            }
            let (count, mut keys) = (of.len(), BTreeSet::new());
            for (n, m) in of.into_iter().take(MAX_OF_RULE) {
                let (file, told) = (&audit.files[n], &audit.files[n].found[m]);
                let mut key = format!("{}/{}/{}", rule.id, file.label, told.excerpt);
                while !keys.insert(key.clone()) {
                    key.push('+');
                }
                let mut more = format!("{}:{}", file.label, told.line + 1);
                if told.new {
                    more += ", new";
                }
                if let Some(why) = &told.allowed {
                    more += &format!(", allowed: {why}");
                }
                out.push(Row {
                    key,
                    level: 2,
                    text: told.message.clone(),
                    more,
                    expanded: None,
                    finding: Some((n, m)),
                    rule,
                    sure: told.sure,
                });
            }
            if let Some(left) = count.checked_sub(MAX_OF_RULE + 1) {
                out.push(Row {
                    key: format!("{}/more", rule.id),
                    level: 2,
                    text: format!("And {} more", left + 1),
                    more: String::new(),
                    expanded: None,
                    finding: None,
                    rule,
                    sure: false,
                });
            }
        }
        out
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn is_chosen(&self, row: &Row) -> bool {
        self.chosen.as_ref() == Some(&row.key)
    }

    pub fn choose(&mut self, row: &Row) {
        self.chosen = Some(row.key.clone());
    }

    /// The chosen row, when it is listed.
    pub fn detail(&self) -> Option<Detail> {
        let (audit, _) = self.rows_of.as_ref()?;
        let row = self.rows.iter().find(|r| self.is_chosen(r))?;
        let about = match row.rule.criterion {
            Some(criterion) => format!("WCAG 2.2, {criterion}"),
            None => "Good practice, and no criterion of WCAG".into(),
        };
        let finding = row.finding.map(|(n, m)| {
            let (file, told) = (&audit.files[n], &audit.files[n].found[m]);
            Shown {
                path: file.path.clone(),
                at: (told.line, told.character),
                place: format!("{}:{}", file.label, told.line + 1),
                message: told.message.clone(),
                sure: told.sure,
                excerpt: told.excerpt.clone(),
                fixes: told.fixes.clone(),
                allowed: told.allowed.clone(),
            }
        });
        Some(Detail {
            rule: row.rule,
            about: format!("{about}. Rules version {RULES_VERSION}."),
            finding,
        })
    }

    /// Open a rule or close it.
    pub fn toggle(&mut self, row: &Row) {
        if row.expanded.is_none() {
            return;
        }
        if !self.closed.remove(&row.key) {
            self.closed.insert(row.key.clone());
        }
        self.turns += 1;
    }

    /// Choose the row after or before the chosen one.
    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| self.is_chosen(r));
        let last = self.rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        self.chosen = self.rows.get(to).map(|r| r.key.clone());
    }

    /// Choose the rule that the chosen finding is of.
    pub fn up(&mut self) {
        let of = self.rows.iter().find(|r| self.is_chosen(r));
        self.chosen = of.map(|r| r.rule.id.to_owned());
    }
}
