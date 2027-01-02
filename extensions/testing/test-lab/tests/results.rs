//! What recorded results say, and what they do not say yet (P4E-014).

use ide_test_lab::{
    Broke, Company, Count, Outcome, Pace, Recorded, Since, broke, company, flaky, pacing,
};

fn result(outcome: Outcome, ms: u64, n: u64) -> Recorded<'static> {
    Recorded {
        outcome,
        ms: Some(ms),
        at: 1_000 + n,
        code: Some(1),
        revision: None,
        with: Some(10),
        message: None,
    }
}

fn timed(times: &[u64]) -> Vec<Recorded<'static>> {
    (times.iter().zip(0..))
        .map(|(ms, n)| result(Outcome::Passed, *ms, n))
        .collect()
}

#[test]
fn only_changes_on_the_same_code_are_flaky() {
    use Outcome::{Failed, Passed, Skipped};
    let mut r: Vec<_> = ([Passed, Failed, Skipped, Passed, Failed, Failed]
        .iter()
        .zip(0..))
    .map(|(o, n)| result(*o, 10 + n, n))
    .collect();
    r[1].message = Some("timed out");
    r[4].message = Some("timed out");
    r[5].message = Some("refused");
    let f = flaky(&r, 1).unwrap();
    assert_eq!(f.flips, 3, "a skipped result is no change");
    assert_eq!(
        f.count,
        Count {
            passed: 2,
            failed: 3
        }
    );
    assert_eq!(f.messages, [("timed out", 2), ("refused", 1)]);
    assert_eq!((f.passed_ms, f.failed_ms), (Some(11.5), Some(14.0)));
    assert_eq!(f.between, (1_000, 1_005));
    assert_eq!(f.company, Company::NotKnown);

    // The code changed between: a regression, or a fix.
    for (n, r) in r.iter_mut().enumerate() {
        r.code = Some(n as u64);
    }
    assert_eq!(flaky(&r, 1), None);
    // Nobody knows what code ran.
    for r in &mut r {
        r.code = None;
    }
    assert_eq!(flaky(&r, 1), None);
    assert_eq!(flaky(&[], 1), None);
}

#[test]
fn company_is_named_only_when_it_is_unlikely_to_be_chance() {
    let count = |passed, failed| Count { passed, failed };
    for (alone, others, expected) in [
        // Too few of one kind.
        (count(2, 0), count(0, 9), Company::NotKnown),
        // One failure of ten says little about three runs alone.
        (count(3, 0), count(9, 1), Company::NotKnown),
        (count(3, 0), count(0, 3), Company::NotKnown),
        (count(5, 0), count(0, 3), Company::FailsWithOthers),
        (count(10, 0), count(5, 5), Company::FailsWithOthers),
        (count(0, 5), count(5, 0), Company::FailsAlone),
        (count(9, 1), count(9, 1), Company::FailsEitherWay),
        (count(9, 0), count(9, 0), Company::NotKnown),
    ] {
        assert_eq!(company(alone, others), expected, "{alone:?} {others:?}");
    }
}

#[test]
fn a_test_is_slower_when_the_change_stands_out_from_the_noise() {
    let mut r = timed(&[100, 104, 98, 101, 180, 176, 184, 181]);
    r[3].revision = Some("old");
    r[4].revision = Some("new");
    let p = pacing(&r, 30);
    assert_eq!((p.pace, p.counts), (Pace::Slower, (4, 4)));
    assert_eq!((p.before_ms, p.after_ms), (100.5, 180.5));
    assert_eq!(
        p.since,
        Some(Since {
            result: 4,
            at: 1_004,
            revision: Some("new"),
            revision_before: Some("old"),
        })
    );
    // Eighty percent slower is not twice as slow.
    assert_eq!(pacing(&r, 100).pace, Pace::Steady);

    for (times, expected) in [
        (&[180, 176, 184, 100, 104, 98][..], Pace::Faster),
        // One slow run is an accident.
        (&[100, 101, 99, 100, 400, 101, 100, 99], Pace::Steady),
        // Times that always differ a lot.
        (&[50, 200, 90, 160, 60, 220, 120, 240], Pace::Steady),
        // Three times as long, and still nothing.
        (&[1, 1, 1, 3, 3, 3], Pace::Steady),
        (&[100, 100, 300, 300, 300], Pace::NotKnown),
        (&[], Pace::NotKnown),
    ] {
        assert_eq!(pacing(&timed(times), 30).pace, expected, "{times:?}");
    }

    // Slow for a while, and repaired: nothing is slower now.
    let repaired: Vec<u64> = [[100; 8], [300; 8], [100; 8]].concat();
    assert_ne!(pacing(&timed(&repaired), 30).pace, Pace::Slower);

    // Failures do not count.
    let mut r = timed(&[100, 100, 100, 900, 900, 900]);
    for r in &mut r[3..] {
        r.outcome = Outcome::Failed;
    }
    assert_eq!(pacing(&r, 30).pace, Pace::NotKnown);
}

#[test]
fn a_test_that_broke_says_since_when() {
    use Outcome::{Failed, Passed, Skipped};
    let of = |outcomes: &[Outcome]| -> Vec<_> {
        let mut all: Vec<_> = (outcomes.iter().zip(0..))
            .map(|(o, n)| result(*o, 1, n))
            .collect();
        let revisions = ["a", "b", "c", "d", "e"];
        for (r, revision) in all.iter_mut().zip(revisions) {
            r.revision = Some(revision);
            r.code = Some(u64::from(revision.as_bytes()[0]));
        }
        all
    };
    assert_eq!(
        broke(&of(&[Failed, Passed, Skipped, Failed, Failed])),
        Some(Broke {
            failures: 2,
            since: Since {
                result: 3,
                at: 1_003,
                revision: Some("d"),
                revision_before: Some("b"),
            }
        })
    );
    assert_eq!(broke(&of(&[Failed, Failed])), None, "it never passed");
    assert_eq!(broke(&of(&[Failed, Passed])), None);
    assert_eq!(broke(&of(&[Failed, Passed, Skipped])), None);
    // Nothing changed between: not broken by a change.
    let mut same = of(&[Passed, Failed]);
    same[1].code = same[0].code;
    assert_eq!(broke(&same), None);
    same[0].code = None;
    assert!(broke(&same).is_some(), "it may have changed");
}

/// A list of slower tests is only worth reading when it names few that are
/// not, so the rule is tried on times that only vary.
#[test]
fn times_that_only_vary_are_rarely_called_slower() {
    // A small generator, so that every run sees the same numbers.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    for (runs, vary) in [(6, 0.3), (10, 0.3), (20, 0.3), (50, 0.3), (20, 1.0)] {
        let mut wrong = 0;
        let mut found = 0;
        for _ in 0..1_000 {
            // Mostly near 100 ms, now and then a much longer one.
            let mut time = |n: usize, slower: bool| {
                let base = if slower && n >= runs / 2 {
                    200.0
                } else {
                    100.0
                };
                let long = if next() < 0.05 { 3.0 } else { 1.0 };
                (base * long * (1.0 + vary * (next() + next() - 1.0))) as u64
            };
            let same: Vec<u64> = (0..runs).map(|n| time(n, false)).collect();
            let slower: Vec<u64> = (0..runs).map(|n| time(n, true)).collect();
            wrong += usize::from(pacing(&timed(&same), 30).pace == Pace::Slower);
            found += usize::from(pacing(&timed(&slower), 30).pace == Pace::Slower);
        }
        println!("{runs} results, varying by {vary}: {wrong} wrong and {found} found of 1000");
        assert!(wrong <= 20, "{runs} {vary}: {wrong}");
        if vary < 0.5 && runs >= 10 {
            assert!(found >= 700, "{runs} {vary}: {found}");
        }
    }
}

/// What the lists of the window cost for the most tests and results that
/// Sorite keeps. Run it with `--release -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn twenty_thousand_tests_with_fifty_results() {
    let all: Vec<Vec<Recorded<'_>>> = (0..20_000_u64)
        .map(|n| {
            let times: Vec<u64> = (0..50).map(|i| 100 + (n * 31 + i * 17) % 23).collect();
            let mut results = timed(&times);
            results[(n % 50) as usize].outcome = Outcome::Failed;
            results
        })
        .collect();
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let found = (all.iter())
            .filter(|r| {
                flaky(r, 1).is_some() | broke(r).is_some() | (pacing(r, 30).pace == Pace::Slower)
            })
            .count();
        println!("{found} found in {:?}", start.elapsed());
    }
}
