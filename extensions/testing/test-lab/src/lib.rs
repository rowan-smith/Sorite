//! What recorded results say about one test (`sorite.test-lab`, P4E-014).
//! The shared test explorer runs tests and keeps their results; this crate
//! only reads them. Every answer carries the numbers that it rests on, and
//! says when there are too few.

/// Runs of each kind that a comparison needs at least.
pub const FEWEST: usize = 3;
/// How unlikely it must be that a difference is chance, before it is said.
const CHANCE: f64 = 0.05;
/// A difference in time below this says nothing: timers and the machine
/// are not better.
const LEAST_MS: f64 = 5.0;
/// Of all pairs of an earlier and a later time, how many must go the same
/// way.
const AGREE: f64 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    /// It failed, or could not run to an end.
    Failed,
    Skipped,
}

/// One recorded result of a test, in the order that they were recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded<'a> {
    pub outcome: Outcome,
    pub ms: Option<u64>,
    /// Seconds since 1970.
    pub at: u64,
    /// Equal for results of the same code.
    pub code: Option<u64>,
    pub revision: Option<&'a str>,
    /// Tests that ran together, this one included.
    pub with: Option<u32>,
    pub message: Option<&'a str>,
}

/// Results counted by how they ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub passed: usize,
    pub failed: usize,
}

impl Count {
    fn of<'a>(results: impl Iterator<Item = &'a Recorded<'a>>) -> Self {
        let mut count = Self::default();
        for r in results {
            match r.outcome {
                Outcome::Passed => count.passed += 1,
                Outcome::Failed => count.failed += 1,
                Outcome::Skipped => {}
            }
        }
        count
    }

    pub fn all(self) -> usize {
        self.passed + self.failed
    }
}

/// What the results say about the company that a test keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Company {
    /// It fails only when others run too.
    FailsWithOthers,
    /// It fails only when it runs alone.
    FailsAlone,
    /// It fails both ways.
    FailsEitherWay,
    /// Too few results, or a difference that may well be chance.
    NotKnown,
}

/// A test that passed and failed on the same code.
#[derive(Debug, Clone, PartialEq)]
pub struct Flaky<'a> {
    pub code: u64,
    /// Changes between passing and failing, in recorded order.
    pub flips: usize,
    pub count: Count,
    pub alone: Count,
    pub with_others: Count,
    pub company: Company,
    /// Median time of the passing and of the failing results.
    pub passed_ms: Option<f64>,
    pub failed_ms: Option<f64>,
    /// What the failures said, and how often, the most frequent first.
    pub messages: Vec<(&'a str, usize)>,
    /// When the first and the last of these results were recorded.
    pub between: (u64, u64),
}

/// What the results of `code` say, if the test both passed and failed on it.
/// The test explorer names the code: its flaky mark and this are one rule.
pub fn flaky<'a>(results: &'a [Recorded<'a>], code: u64) -> Option<Flaky<'a>> {
    let ended = || {
        let of = results.iter().filter(move |r| r.code == Some(code));
        of.filter(|r| r.outcome != Outcome::Skipped)
            .map(|r| r.outcome)
    };
    let flips = ended().zip(ended().skip(1)).filter(|(a, b)| a != b).count();
    if flips == 0 {
        return None;
    }
    let of = || {
        let of = results.iter().filter(move |r| r.code == Some(code));
        of.filter(|r| r.outcome != Outcome::Skipped)
    };
    let alone = Count::of(of().filter(|r| r.with == Some(1)));
    let with_others = Count::of(of().filter(|r| r.with.is_some_and(|n| n > 1)));
    let times = |outcome| {
        let of = of().filter(|r| r.outcome == outcome);
        median(of.filter_map(|r| r.ms).map(|ms| ms as f64).collect())
    };
    let mut messages: Vec<(&str, usize)> = Vec::new();
    for r in of().filter(|r| r.outcome == Outcome::Failed) {
        let Some(said) = r.message else { continue };
        match messages.iter_mut().find(|(m, _)| *m == said) {
            Some((_, n)) => *n += 1,
            None => messages.push((said, 1)),
        }
    }
    messages.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    Some(Flaky {
        code,
        flips,
        count: Count::of(of()),
        alone,
        with_others,
        company: company(alone, with_others),
        passed_ms: times(Outcome::Passed),
        failed_ms: times(Outcome::Failed),
        messages,
        between: (
            of().map(|r| r.at).min().unwrap_or_default(),
            of().map(|r| r.at).max().unwrap_or_default(),
        ),
    })
}

/// Whether failures depend on other tests running too.
pub fn company(alone: Count, with_others: Count) -> Company {
    if alone.failed > 0 && with_others.failed > 0 {
        return Company::FailsEitherWay;
    }
    let enough = alone.all() >= FEWEST && with_others.all() >= FEWEST;
    if !enough || alone.failed + with_others.failed == 0 {
        return Company::NotKnown;
    }
    let (clean, other, verdict) = match alone.failed {
        0 => (alone, with_others, Company::FailsWithOthers),
        _ => (with_others, alone, Company::FailsAlone),
    };
    match none_by_chance(clean.all(), other) < CHANCE {
        true => verdict,
        false => Company::NotKnown,
    }
}

/// How likely it is that none of the failures falls among `clean` of all
/// runs, if it made no difference which they were (Fisher's exact test).
fn none_by_chance(clean: usize, other: Count) -> f64 {
    let all = clean + other.all();
    (0..other.failed)
        .map(|n| (all - clean - n) as f64 / (all - n) as f64)
        .product()
}

fn median(mut of: Vec<f64>) -> Option<f64> {
    of.sort_by(f64::total_cmp);
    let middle = of.len() / 2;
    match of.len() {
        0 => None,
        n if n % 2 == 1 => Some(of[middle]),
        _ => Some(f64::midpoint(of[middle - 1], of[middle])),
    }
}

/// For each value, how far all values up to it are from their median, added
/// up.
fn away_so_far(of: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut sorted: Vec<f64> = Vec::new();
    of.map(|v| {
        let at = sorted.partition_point(|s| *s < v);
        sorted.insert(at, v);
        // The upper half is above the median, the lower below.
        let half = sorted.len() / 2;
        let upper: f64 = sorted[sorted.len() - half..].iter().sum();
        upper - sorted[..half].iter().sum::<f64>()
    })
    .collect()
}

/// How far the values usually are from `middle`.
fn spread(of: &[f64], middle: f64) -> f64 {
    median(of.iter().map(|v| (v - middle).abs()).collect()).unwrap_or(0.0)
}

/// The share of pairs in which the later time is the longer one (or, if not
/// `longer`, the shorter one).
fn agreement(old: &[f64], new: &[f64], longer: bool) -> f64 {
    let pairs = old.iter().flat_map(|a| new.iter().map(move |b| (a, b)));
    let agree = pairs.filter(|(a, b)| if longer { b > a } else { b < a });
    agree.count() as f64 / (old.len() * new.len()).max(1) as f64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    Slower,
    Faster,
    /// No change that stands out from how much the times differ anyway.
    Steady,
    /// Too few passing results with a time.
    NotKnown,
}

/// How long a test took, before and after the point where it changed most.
#[derive(Debug, Clone, PartialEq)]
pub struct Pacing<'a> {
    pub pace: Pace,
    /// Medians. Of a steady test both are that of all results.
    pub before_ms: f64,
    pub after_ms: f64,
    /// How far times usually are from their median.
    pub noise_ms: f64,
    /// Results on each side.
    pub counts: (usize, usize),
    /// The first result after the change: its place in the results, when it
    /// was, and its revision; and the revision of the one before.
    pub since: Option<Since<'a>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Since<'a> {
    pub result: usize,
    pub at: u64,
    pub revision: Option<&'a str>,
    pub revision_before: Option<&'a str>,
}

/// Whether a test got slower. Only passing results count: a failure ends
/// early or late for its own reasons. `percent` is how much slower it has
/// to be to be named.
pub fn pacing<'a>(results: &[Recorded<'a>], percent: u32) -> Pacing<'a> {
    let timed: Vec<(usize, f64)> = (results.iter().enumerate())
        .filter(|(_, r)| r.outcome == Outcome::Passed)
        .filter_map(|(i, r)| Some((i, r.ms? as f64)))
        .collect();
    let times: Vec<f64> = timed.iter().map(|(_, ms)| *ms).collect();
    let all = median(times.clone()).unwrap_or(0.0);
    let steady = |pace| Pacing {
        pace,
        before_ms: all,
        after_ms: all,
        noise_ms: spread(&times, all),
        counts: (times.len(), 0),
        since: None,
    };
    if times.len() < 2 * FEWEST {
        return steady(Pace::NotKnown);
    }
    let share = f64::from(percent) / 100.0;
    // Times that hardly differ need no closer look.
    let least = times.iter().copied().fold(f64::INFINITY, f64::min);
    let most = times.iter().copied().fold(0.0, f64::max);
    if most - least < LEAST_MS || most < least * (1.0 + share) {
        return steady(Pace::Steady);
    }
    // Where two medians describe the times best.
    let before = away_so_far(times.iter().copied());
    let after = away_so_far(times.iter().rev().copied());
    let cut = (FEWEST..=times.len() - FEWEST)
        .map(|n| (n, before[n - 1] + after[times.len() - n - 1]))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(FEWEST, |(n, _)| n);
    let (old, new) = times.split_at(cut);
    let before = median(old.to_vec()).unwrap_or(0.0);
    let after = median(new.to_vec()).unwrap_or(0.0);
    let noise = spread(old, before).max(spread(new, after));
    let change = (after - before).abs();
    let stands_out = change >= LEAST_MS
        && change > 3.0 * noise
        && agreement(old, new, after > before) >= AGREE
        && after.max(before) >= after.min(before) * (1.0 + share);
    if !stands_out {
        return steady(Pace::Steady);
    }
    let (first, last) = (timed[cut].0, timed[cut - 1].0);
    Pacing {
        pace: if after > before {
            Pace::Slower
        } else {
            Pace::Faster
        },
        before_ms: before,
        after_ms: after,
        noise_ms: noise,
        counts: (old.len(), new.len()),
        since: Some(Since {
            result: first,
            at: results[first].at,
            revision: results[first].revision,
            revision_before: results[last].revision,
        }),
    }
}

/// A test that passed once and has failed in every result since, after the
/// code changed or may have. On the same code it is [`flaky`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broke<'a> {
    /// Failures since the last result that passed.
    pub failures: usize,
    pub since: Since<'a>,
}

pub fn broke<'a>(results: &[Recorded<'a>]) -> Option<Broke<'a>> {
    let ran = |r: &Recorded<'_>| r.outcome != Outcome::Skipped;
    let passed = results.iter().rposition(|r| r.outcome == Outcome::Passed)?;
    let first = passed + 1 + results[passed + 1..].iter().position(ran)?;
    let (old, new) = (results[passed].code, results[first].code);
    if old.is_some() && old == new {
        return None;
    }
    Some(Broke {
        failures: results[first..].iter().filter(|r| ran(r)).count(),
        since: Since {
            result: first,
            at: results[first].at,
            revision: results[first].revision,
            revision_before: results[passed].revision,
        },
    })
}
