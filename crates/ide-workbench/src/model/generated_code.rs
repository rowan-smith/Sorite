//! What the Generated Code window shows (P4E-057): the files that
//! generators wrote, by generator, with what they were made from and
//! whether that changed since.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use ide_core::generated_code::{File, Found, MAX_FILES, State};

/// A generator with more files than this is closed at first.
const OPEN_BELOW: usize = 12;

/// A row: a generator, or one of its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What it is, for whether it is open or chosen.
    pub key: String,
    pub level: usize,
    pub text: String,
    pub more: String,
    pub out_of_date: bool,
    pub expanded: Option<bool>,
    /// The file, among those that were found.
    pub file: Option<usize>,
}

impl Row {
    /// The whole row in words.
    pub fn said(&self) -> String {
        match self.more.is_empty() {
            true => self.text.clone(),
            false => format!("{}, {}", self.text, self.more),
        }
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn files(n: usize) -> String {
    format!("{n} {}", if n == 1 { "file" } else { "files" })
}

/// How many files there are, and what is not in the list.
pub fn summary(found: &Found) -> String {
    if found.files.is_empty() {
        return "No generated files were found. Build the project, then look again.".into();
    }
    let old = (found.files.iter())
        .filter(|f| matches!(f.state, State::OutOfDate(_)))
        .count();
    let mut text = files(found.files.len());
    if old > 0 {
        text.push_str(&format!(", {old} out of date"));
    }
    text.push('.');
    if found.older > 0 {
        let of = files(found.older);
        text.push_str(&format!(" {of} of earlier build script runs left out."));
    }
    if found.cut {
        text.push_str(&format!(
            " There is more than is listed: at most {MAX_FILES} files are."
        ));
    }
    text
}

/// What is known of a file, as names and values.
pub fn details(file: &File, now: SystemTime) -> Vec<(&'static str, String)> {
    let mut out = vec![("File", file.short(&file.path))];
    let who = file.full_name.as_ref().unwrap_or(&file.generator);
    let version = file.version.as_deref().map(|v| format!(" {v}"));
    out.push((
        "Written by",
        format!("{who}{}", version.unwrap_or_default()),
    ));
    let seconds = |t: SystemTime| {
        let since = t.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        i64::try_from(since.as_secs()).ok()
    };
    if let (Some(at), Some(now)) = (file.written.and_then(seconds), seconds(now)) {
        out.push(("Written", super::vcs_history::format_time(at, now)));
    }
    out.push((
        "State",
        match &file.state {
            State::Current => "Up to date with what it was made from.".into(),
            State::OutOfDate(path) => {
                format!("Out of date: {} changed. Build again.", file_name(path))
            }
            State::Unknown(why) => format!("Not known. {why}"),
        },
    ));
    out
}

type Of = (u64, String, u64);

/// State of the window.
#[derive(Debug, Default)]
pub struct GeneratedCodeModel {
    pub filter: String,
    /// A line whose generated code is shown when the files are known.
    pub ask: Option<(PathBuf, u32)>,
    chosen: Option<String>,
    opened: BTreeSet<String>,
    closed: BTreeSet<String>,
    turns: u64,
    rows: Vec<Row>,
    rows_of: Option<Of>,
}

impl GeneratedCodeModel {
    /// Bring the rows up to date. Nothing is done while nothing changed.
    pub fn view(&mut self, found: &Arc<Found>, times: u64) {
        let of = (times, self.filter.clone(), self.turns);
        if self.rows_of.as_ref() == Some(&of) {
            return;
        }
        self.rows = self.rows_for(found);
        self.rows_of = Some(of);
    }

    /// Let everything go: the extension is off.
    pub fn clear(&mut self) {
        *self = Self::default();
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

    /// The chosen file, while its row is there.
    pub fn chosen_file(&self) -> Option<usize> {
        self.rows.iter().find(|r| self.is_chosen(r))?.file
    }

    /// Open a row or close it.
    pub fn toggle(&mut self, row: &Row) {
        let Some(expanded) = row.expanded else {
            return;
        };
        let (from, to) = match expanded {
            true => (&mut self.opened, &mut self.closed),
            false => (&mut self.closed, &mut self.opened),
        };
        from.remove(&row.key);
        to.insert(row.key.clone());
        self.turns += 1;
    }

    /// Choose the row after or before the chosen one.
    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| self.is_chosen(r));
        let last = self.rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        self.chosen = self.rows.get(to).map(|r| r.key.clone());
    }

    /// Choose the generator of the chosen file.
    pub fn up(&mut self) {
        let Some(at) = self.rows.iter().position(|r| self.is_chosen(r)) else {
            return;
        };
        let over = self.rows[..at].iter().rev().find(|r| r.level == 1);
        if let Some(over) = over.filter(|_| self.rows[at].level > 1) {
            self.chosen = Some(over.key.clone());
        }
    }

    fn rows_for(&self, found: &Found) -> Vec<Row> {
        let filter = self.filter.trim().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&filter);
        let fits = |f: &File| {
            filter.is_empty()
                || has(&f.generator)
                || has(&f.short(&f.path))
                || f.inputs.iter().any(|(name, _)| has(name))
        };
        let all: Vec<(usize, &File)> = (found.files.iter().enumerate())
            .filter(|(_, f)| fits(f))
            .collect();
        let mut out = Vec::new();
        // They come sorted by generator.
        for group in all.chunk_by(|a, b| a.1.generator == b.1.generator) {
            let name = &group[0].1.generator;
            let old = |f: &File| matches!(f.state, State::OutOfDate(_));
            let late = group.iter().filter(|(_, f)| old(f)).count();
            let open = !filter.is_empty() || group.len() <= OPEN_BELOW;
            let expanded = self.opened.contains(name) || (open && !self.closed.contains(name));
            out.push(Row {
                key: name.clone(),
                level: 1,
                text: name.clone(),
                more: match late {
                    0 => files(group.len()),
                    n => format!("{}, {n} out of date", files(group.len())),
                },
                out_of_date: late > 0,
                expanded: Some(expanded),
                file: None,
            });
            if !expanded {
                continue;
            }
            for (i, file) in group {
                let from = file.inputs.first().map(|(name, _)| {
                    let more = match file.inputs.len() {
                        1 => String::new(),
                        n => format!(" and {} more", n - 1),
                    };
                    format!("from {}{more}", file_name(Path::new(name)))
                });
                let late = match &file.state {
                    State::OutOfDate(path) => Some(format!("{} changed", file_name(path))),
                    _ => None,
                };
                let more = [late, from].into_iter().flatten().collect::<Vec<_>>();
                out.push(Row {
                    key: file.path.display().to_string(),
                    level: 2,
                    text: file_name(&file.path),
                    more: more.join(", "),
                    out_of_date: old(file),
                    expanded: None,
                    file: Some(*i),
                });
            }
        }
        out
    }
}
