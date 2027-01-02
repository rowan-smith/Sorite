//! The Test Lab window (P4E-014): the tests whose recorded results say
//! something, and all that is known of one of them. Made again only when
//! results, the filter or the choice changed, and only while it shows.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use ide_core::Ide;
use ide_core::languages::testing::{TestRef, TestSelection};
use ide_core::test_explorer::{MAX_CASES, MAX_RECORDS, TestNode, TestStatus};
use ide_core::test_lab::recorded;
use ide_core::test_lab::tools::{
    Broke, Company, Count, FEWEST, Flaky, Outcome, Pace, Pacing, Recorded, Since, broke, flaky,
    pacing,
};

use super::tests_view::{age_text, duration_text};

pub use ide_core::test_lab::VIEW as TEST_LAB_VIEW;

/// Tests listed as the slowest.
pub const SLOWEST: usize = 10;
/// Rows of one group at most.
pub const MAX_GROUP: usize = 200;
/// How often a test can be asked to run again.
pub const TIMES: [usize; 4] = [5, 10, 25, 50];

/// A test: its project and id.
pub type Key = (String, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What it is known by. It stays the same when results come.
    pub key: String,
    /// 1 for a group.
    pub level: usize,
    pub text: String,
    /// Said after it, less loud.
    pub more: String,
    pub expanded: Option<bool>,
    /// The test that it is about.
    pub test: Option<Key>,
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

/// A test in a group, before it has a row.
struct Listed<'a> {
    /// How much it matters there.
    weight: f64,
    project: &'a str,
    node: &'a TestNode,
    more: String,
}

impl Listed<'_> {
    fn row(self, group: &str) -> Row {
        let item = &self.node.item;
        Row {
            key: format!("{group} {} {}", self.project, item.id),
            level: 2,
            text: item.label.clone(),
            more: self.more,
            expanded: None,
            test: Some((self.project.to_owned(), item.id.clone())),
        }
    }
}

/// One recorded result, for the chart and the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub outcome: TestStatus,
    pub ms: Option<u64>,
    /// How it ended, how long it took, when, of what.
    pub text: String,
    pub message: Option<String>,
    /// Whether the code is another than that of the result before it. Of
    /// the first, and where it is not known, it is not.
    pub other_code: bool,
}

/// What is known of one test.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Detail {
    pub name: String,
    pub id: String,
    /// What the results say, each with what it rests on.
    pub findings: Vec<String>,
    /// Oldest first.
    pub ran: Vec<Ran>,
    /// Name, results oldest first, and what the last one took and said.
    pub cases: Vec<(String, String)>,
    pub cases_cut: bool,
    pub place: Option<(PathBuf, u32)>,
    /// What to run so that others run too, and what to call it.
    pub company: Option<(TestSelection, String)>,
}

#[derive(Debug, Default)]
pub struct TestLabModel {
    pub filter: String,
    /// How often to run again: an index into [`TIMES`].
    pub times: usize,
    pub error: Option<String>,
    chosen: Option<Key>,
    /// The chosen row: a test can be in several groups.
    chosen_row: Option<String>,
    closed: BTreeSet<String>,
    stale: bool,
    visible: bool,
    rows: Vec<Row>,
    detail: Option<Detail>,
    /// Tests that have results.
    pub tests: usize,
    /// Reads of the core (tests: none while hidden).
    pub reads: u64,
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn ms(ms: f64) -> String {
    match ms < 1.0 {
        true => "under 1 ms".into(),
        false => duration_text(Duration::from_secs_f64(ms / 1000.0)),
    }
}

/// A case's results in words: how many, and how the last one ended.
fn case_results(results: &[TestStatus]) -> String {
    let Some(last) = results.last() else {
        return String::new();
    };
    let failed = results.iter().filter(|r| is_failing(**r)).count();
    if results.iter().all(|r| r == last) {
        return format!("{} {}", last.label(), times(results.len()));
    }
    format!(
        "failed {failed} of {} times, {} last",
        results.len(),
        last.label()
    )
}

fn times(n: usize) -> String {
    match n {
        1 => "once".into(),
        n => format!("{n} times"),
    }
}

fn short(revision: &str) -> &str {
    revision.get(..8).unwrap_or(revision)
}

/// When something began, and between which revisions.
fn since(s: &Since<'_>, now: u64) -> String {
    let when = age_text(now.saturating_sub(s.at));
    match (s.revision_before, s.revision) {
        (Some(a), Some(b)) if a == b => {
            format!("{when}, with {} checked out before and after", short(a))
        }
        (Some(a), Some(b)) => format!("{when}, between {} and {}", short(a), short(b)),
        _ => when,
    }
}

fn counted(count: Count) -> String {
    format!("{} passed, {} failed", count.passed, count.failed)
}

/// What the flaky evidence is, and what it says about the cause.
pub fn flaky_findings(f: &Flaky<'_>, now: u64) -> Vec<String> {
    let mut out = vec![format!(
        "Passed {} and failed {} on the same code, the last time {}.",
        times(f.count.passed),
        times(f.count.failed),
        age_text(now.saturating_sub(f.between.1))
    )];
    let (alone, others) = (f.alone, f.with_others);
    let both = format!(
        "Alone: {}. With others: {}.",
        counted(alone),
        counted(others)
    );
    out.push(match f.company {
        Company::FailsWithOthers => format!(
            "It failed only when other tests ran too. This points to something that they share, or to their order. {both}"
        ),
        Company::FailsAlone => format!(
            "It failed only when it ran alone. This points to something that another test prepares. {both}"
        ),
        Company::FailsEitherWay => {
            format!("It fails alone and with others, so other tests are not the cause. {both}")
        }
        Company::NotKnown if alone.all() < FEWEST || others.all() < FEWEST => format!(
            "Run it alone and with others to learn whether other tests are the cause. {both}"
        ),
        Company::NotKnown => format!(
            "The difference between alone and with others may be chance. More runs can tell. {both}"
        ),
    });
    // Such as a failure that waited for its time to run out.
    if let (Some(a), Some(b)) = (f.passed_ms, f.failed_ms)
        && a.max(b) >= 10.0
        && a.max(b) >= 1.5 * a.min(b)
    {
        out.push(format!(
            "Passing runs took {}, failing runs {} (medians).",
            ms(a),
            ms(b)
        ));
    }
    if f.messages.len() > 1 {
        out.push(format!(
            "The failures say {} different things.",
            f.messages.len()
        ));
    }
    out
}

fn pace_finding(p: &Pacing<'_>, now: u64) -> Option<String> {
    let (a, b) = p.counts;
    let word = match p.pace {
        Pace::Slower => "Got slower",
        Pace::Faster => "Got faster",
        Pace::Steady => {
            return Some(format!(
                "Takes {}, give or take {} ({a} passing runs). No change stands out.",
                ms(p.before_ms),
                ms(p.noise_ms)
            ));
        }
        Pace::NotKnown => return None,
    };
    let s = p.since.as_ref()?;
    Some(format!(
        "{word} {}: {} before ({a} runs), {} after ({b} runs), give or take {}.",
        since(s, now),
        ms(p.before_ms),
        ms(p.after_ms),
        ms(p.noise_ms)
    ))
}

fn broke_finding(b: &Broke<'_>, now: u64) -> String {
    let after = match b.failures {
        1 => "Failed in the last run, after it had passed".to_owned(),
        n => format!("Failed in each of the last {n} runs, after it had passed"),
    };
    format!("{after}. It began {}.", since(&b.since, now))
}

fn ran(results: &[Recorded<'_>], node: &TestNode, now: u64) -> Vec<Ran> {
    let mut before: Option<u64> = None;
    (results.iter().zip(&node.records))
        .map(|(r, record)| {
            let other_code = matches!((before, r.code), (Some(a), Some(b)) if a != b);
            before = r.code.or(before);
            let mut text = vec![record.status.label().to_owned()];
            text.extend(r.ms.map(|took| ms(took as f64)));
            text.push(age_text(now.saturating_sub(r.at)));
            text.extend(r.with.map(|n| match n {
                0 | 1 => "alone".to_owned(),
                2 => "with 1 other".to_owned(),
                n => format!("with {} others", n - 1),
            }));
            text.extend(r.revision.map(|r| short(r).to_owned()));
            if r.code.is_none() {
                text.push("code not known".into());
            }
            Ran {
                outcome: record.status,
                ms: r.ms,
                text: text.join(", "),
                message: r.message.map(str::to_owned),
                other_code,
            }
        })
        .collect()
}

impl TestLabModel {
    /// Results changed: read again when next shown.
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Once per frame: read the core when shown and something changed.
    pub fn follow(&mut self, ide: &Ide, shown: bool) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        if shown && self.stale {
            self.stale = false;
            self.read(ide);
        }
    }

    /// Show one test.
    pub fn show(&mut self, key: Key) {
        self.filter.clear();
        self.chosen = Some(key);
        self.chosen_row = None;
        self.error = None;
        self.stale = true;
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn detail(&self) -> Option<&Detail> {
        self.detail.as_ref()
    }

    pub fn chosen(&self) -> Option<&Key> {
        self.chosen.as_ref()
    }

    pub fn is_chosen(&self, row: &Row) -> bool {
        self.chosen_row.as_ref() == Some(&row.key)
    }

    pub fn choose(&mut self, row: &Row) {
        self.chosen_row = Some(row.key.clone());
        if row.test.is_some() && row.test != self.chosen {
            self.chosen.clone_from(&row.test);
            self.error = None;
            self.stale = true;
        }
    }

    /// Open a group or close it.
    pub fn toggle(&mut self, row: &Row) {
        if row.expanded.is_some() {
            if !self.closed.remove(&row.key) {
                self.closed.insert(row.key.clone());
            }
            self.stale = true;
        }
    }

    /// Choose the row after or before the chosen one.
    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| self.is_chosen(r));
        let last = self.rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        if let Some(row) = self.rows.get(to).cloned() {
            self.choose(&row);
        }
    }

    fn read(&mut self, ide: &Ide) {
        self.reads += 1;
        let now = now();
        let percent = ide.test_lab_slower();
        let words = self.filter.trim().to_lowercase();
        // Each with how much it matters, the most first.
        let mut groups: [(&str, Vec<Listed<'_>>); 5] = [
            ("Pass and fail on the same code", Vec::new()),
            ("Broke", Vec::new()),
            ("Slower than before", Vec::new()),
            ("Slowest", Vec::new()),
            ("With cases", Vec::new()),
        ];
        let mut slowest: Vec<Listed<'_>> = Vec::new();
        self.tests = 0;
        for (project, node) in ide.tests_with_results() {
            self.tests += 1;
            let has = |text: &str| text.to_lowercase().contains(&words);
            if !words.is_empty() && !has(&node.item.label) && !has(&node.item.id) {
                continue;
            }
            let results = recorded(node);
            let mut add = |group: usize, weight: f64, more: String| {
                groups[group].1.push(Listed {
                    weight,
                    project,
                    node,
                    more,
                });
            };
            if let Some(f) = marked(node, &results) {
                add(
                    0,
                    f.flips as f64,
                    format!("failed {} of {} runs", f.count.failed, f.count.all()),
                );
            }
            if let Some(b) = broke(&results) {
                let when = age_text(now.saturating_sub(b.since.at));
                add(1, b.since.at as f64, format!("fails since {when}"));
            }
            let p = pacing(&results, percent);
            if p.pace == Pace::Slower {
                add(
                    2,
                    p.after_ms - p.before_ms,
                    format!("{}, before {}", ms(p.after_ms), ms(p.before_ms)),
                );
            }
            let last = results.iter().rev().find(|r| r.outcome == Outcome::Passed);
            if let Some(took) = last.and_then(|r| r.ms).filter(|ms| *ms > 0) {
                let took_ms = Duration::from_millis(took);
                // Only the slowest few, so that not every test gets a line.
                if slowest.len() < SLOWEST || slowest[SLOWEST - 1].weight < took as f64 {
                    let at = slowest.partition_point(|l| l.weight >= took as f64);
                    slowest.insert(
                        at,
                        Listed {
                            weight: took as f64,
                            project,
                            node,
                            more: duration_text(took_ms),
                        },
                    );
                    slowest.truncate(SLOWEST);
                }
            }
            if !node.cases.is_empty() {
                let failing = (node.cases.iter())
                    .filter(|c| c.results.last().is_some_and(|r| is_failing(*r)))
                    .count();
                let count = node.cases.len();
                let all = if count == 1 { "case" } else { "cases" };
                let more = match failing {
                    0 => format!("{count} {all}"),
                    n => format!("{count} {all}, {n} failing"),
                };
                add(4, failing as f64, more);
            }
        }
        groups[3].1 = slowest;
        self.rows.clear();
        for (title, mut rows) in groups {
            if rows.is_empty() {
                continue;
            }
            rows.sort_by(|a, b| {
                let heavier = b.weight.total_cmp(&a.weight);
                let (a, b) = (&a.node.item, &b.node.item);
                heavier.then_with(|| (&a.label, &a.id).cmp(&(&b.label, &b.id)))
            });
            let expanded = !self.closed.contains(title);
            let count = rows.len();
            self.rows.push(Row {
                key: title.to_owned(),
                level: 1,
                text: title.to_owned(),
                more: match count > MAX_GROUP {
                    true => format!("{count}, the first {MAX_GROUP} are shown"),
                    false => count.to_string(),
                },
                expanded: Some(expanded),
                test: None,
            });
            if expanded {
                let rows = rows.into_iter().take(MAX_GROUP);
                self.rows.extend(rows.map(|l| l.row(title)));
            }
        }
        self.detail =
            (self.chosen.as_ref()).and_then(|(project, id)| detail(ide, project, id, percent, now));
        let found = |rows: &[Row], key: &Option<Key>| {
            let row = rows.iter().find(|r| r.test.is_some() && r.test == *key);
            row.map(|r| r.key.clone())
        };
        let here = |k: &String| self.rows.iter().any(|r| r.key == *k);
        if !self.chosen_row.as_ref().is_some_and(here) {
            self.chosen_row = found(&self.rows, &self.chosen);
        }
    }

    /// Run the chosen test again and again: alone, or with others.
    pub fn repeat(&mut self, ide: &mut Ide, with_others: bool) {
        let Some((project, id)) = self.chosen.clone() else {
            return;
        };
        let company = self.detail.as_ref().and_then(|d| d.company.clone());
        let selection = match (with_others, company) {
            (true, Some((selection, _))) => selection,
            _ => TestSelection::Items(vec![TestRef::test(id)]),
        };
        let times = TIMES.get(self.times).copied().unwrap_or(TIMES[0]);
        self.error = ide.repeat_tests(&project, selection, times).err();
        self.stale = true;
    }
}

/// What is known of a test that the explorer marks as flaky.
fn marked<'a>(node: &TestNode, results: &'a [Recorded<'a>]) -> Option<Flaky<'a>> {
    flaky(results, node.flaky.as_ref()?.code)
}

fn is_failing(status: TestStatus) -> bool {
    matches!(status, TestStatus::Failed | TestStatus::Errored)
}

fn detail(ide: &Ide, project: &str, id: &str, percent: u32, now: u64) -> Option<Detail> {
    let node = ide.test_node(project, id)?;
    let results = recorded(&node);
    let mut findings = Vec::new();
    if let Some(f) = marked(&node, &results) {
        findings.extend(flaky_findings(&f, now));
    }
    if let Some(b) = broke(&results) {
        findings.push(broke_finding(&b, now));
    }
    findings.extend(pace_finding(&pacing(&results, percent), now));
    if results.is_empty() {
        findings.push("No results are kept of this test yet.".into());
    } else if findings.is_empty() && results.iter().all(|r| r.outcome == Outcome::Failed) {
        findings.push(format!(
            "Failed {}, in each result that is kept.",
            times(results.len())
        ));
    } else if findings.is_empty() {
        findings.push("Too few results to say more.".into());
    }
    // Its suite, if that has other tests; else the project, if it has.
    let company = match &node.item.parent {
        Some(p) if ide.has_other_tests(project, id, Some(p)) => {
            let suite = ide.test_node(project, p);
            let name = suite.map_or_else(|| p.clone(), |n| n.item.label);
            Some((
                TestSelection::Items(vec![TestRef::suite(p.clone())]),
                format!("with {name}"),
            ))
        }
        _ if ide.has_other_tests(project, id, None) => {
            Some((TestSelection::All, "with the whole project".into()))
        }
        _ => None,
    };
    let cases = (node.cases.iter())
        .map(|c| {
            let mut text = case_results(&c.results);
            if let Some(took) = c.duration_ms {
                text.push_str(&format!("; {}", ms(took as f64)));
            }
            if let Some(m) = &c.message {
                text.push_str(&format!("; {}", m.lines().next().unwrap_or_default()));
            }
            (c.name.clone(), text)
        })
        .collect();
    Some(Detail {
        name: node.item.label.clone(),
        id: id.to_owned(),
        findings,
        ran: ran(&results, &node, now),
        cases,
        cases_cut: node.cases.len() >= MAX_CASES,
        place: node.location.clone(),
        company,
    })
}

/// What the lists say when there is nothing in them.
pub fn nothing(tests: usize, filter: &str) -> String {
    match (tests, filter.trim().is_empty()) {
        (0, _) => format!(
            "No results are kept yet. Run tests, and up to {MAX_RECORDS} results of each are kept here."
        ),
        (_, false) => "No test fits.".into(),
        (_, true) => {
            "Nothing stands out. Choose Investigate Test at Cursor to see the results of a test."
                .into()
        }
    }
}
