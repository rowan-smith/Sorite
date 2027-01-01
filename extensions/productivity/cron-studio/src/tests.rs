use crate::field::MonthDay;
use crate::parse::Kind;
use crate::*;

/// The eastern United States since 2007: an hour ahead from the second
/// Sunday of March until the first Sunday of November.
struct NewYork;

impl NewYork {
    fn changes(year: i64) -> [(i64, i32); 2] {
        let sunday = |month, nth: u32| {
            let first = Civil {
                year,
                month,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            };
            let day = 1 + (7 - first.weekday()) % 7 + 7 * (nth - 1);
            Civil { day, ..first }.epoch()
        };
        [
            (sunday(3, 2) + 7 * 3600, -4 * 3600),
            (sunday(11, 1) + 6 * 3600, -5 * 3600),
        ]
    }
}

impl Zone for NewYork {
    fn segment(&self, at: i64) -> Segment {
        let year = from_epoch(at).year;
        let changes: Vec<_> = (year - 1..=year + 1).flat_map(Self::changes).collect();
        let next = changes.iter().position(|(change, _)| *change > at).unwrap();
        let (start, offset) = changes[next - 1];
        Segment {
            start: Some(start),
            end: Some(changes[next].0),
            offset,
        }
    }
}

fn instant(text: &str) -> i64 {
    let part = |range: std::ops::Range<usize>| text[range].parse::<u32>().unwrap();
    Civil {
        year: text[..4].parse().unwrap(),
        month: part(5..7),
        day: part(8..10),
        hour: part(11..13),
        minute: part(14..16),
        second: part(17..19),
    }
    .epoch()
}

/// What differs between a line of the schedulers' answers and ours.
fn differs(line: &str) -> Option<String> {
    let [engine, zone, start, text, answer] = line.splitn(5, '|').collect::<Vec<_>>()[..] else {
        panic!("{line}")
    };
    let dialect = Dialect::from_id(engine).unwrap();
    let zone: &dyn Zone = if zone == "UTC" { &Fixed(0) } else { &NewYork };
    let schedule = match (parse(text, dialect), answer) {
        (Err(_), "E") => return None,
        // cronnext answers nothing for both.
        (Ok(schedule), "E") if dialect == Dialect::Crontab => schedule,
        (Ok(_), "E") => return Some(format!("{line}\n  is taken")),
        (Err(problem), _) => return Some(format!("{line}\n  is refused: {}", problem.what)),
        (Ok(schedule), _) => schedule,
    };
    let wanted: Vec<i64> = answer.split(' ').filter_map(|at| at.parse().ok()).collect();
    let runs = schedule.next(instant(start), zone, wanted.len().max(1));
    if runs.untimed.is_some() {
        return None;
    }
    let found: Vec<i64> = if dialect == Dialect::Quartz && text.contains(['W', 'w']) {
        let more = schedule.next(instant(start), zone, MAX_RUNS).runs;
        let java = more
            .iter()
            .filter(|run| !moved_on(&schedule, run))
            .map(|run| run.at);
        java.take(wanted.len()).collect()
    } else {
        runs.runs
            .iter()
            .filter(|run| run.shift != Shift::Skipped)
            .map(|run| run.at)
            .collect()
    };
    (found != wanted && !(wanted.is_empty() && runs.ended))
        .then(|| format!("{line}\n  found {found:?}"))
}

/// Quartz 2.5.1 for Java leaves these out, against its documentation: the
/// nearest weekday comes after the named day.
fn moved_on(schedule: &Schedule, run: &Run) -> bool {
    let Kind::Fields(fields) = &schedule.kind else {
        return false;
    };
    let Civil {
        year, month, day, ..
    } = run.planned;
    let last = crate::civil::month_days(year, month);
    !fields.days.month_special.is_empty()
        && !fields.days.month.has(day)
        && fields
            .days
            .month_special
            .iter()
            .all(|special| match *special {
                MonthDay::Nearest(named) => day > named,
                MonthDay::Last { before, weekday } => weekday && day > last - before,
            })
}

/// What cronie, robfig/cron, NCrontab and Quartz answered themselves.
#[test]
fn it_answers_as_the_schedulers_do() {
    let text = include_str!("../tests/runs.txt");
    let lines: Vec<_> = text.lines().filter(|line| !line.starts_with('#')).collect();
    assert!(lines.len() > 300, "{}", lines.len());
    for dialect in ["azure|", "crontab|", "kubernetes|", "quartz|"] {
        let of = lines
            .iter()
            .filter(|line| line.starts_with(dialect))
            .count();
        assert!(of >= 60, "{dialect} {of}");
    }
    let wrong: Vec<_> = lines.into_iter().filter_map(differs).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A larger set, made with `tools/cron`: `CRON_RUNS=file`.
#[test]
#[ignore = "needs a file made by the schedulers"]
fn a_given_file_of_answers() {
    let text = std::fs::read_to_string(std::env::var("CRON_RUNS").unwrap()).unwrap();
    let wrong: Vec<_> = text.lines().filter_map(differs).collect();
    println!("{}", wrong.join("\n"));
    println!("{} of {} differ", wrong.len(), text.lines().count());
}

fn read(dialect: Dialect, text: &str) -> Schedule {
    parse(text, dialect).unwrap_or_else(|problem| panic!("{text}: {}", problem.what))
}

fn shown(runs: &Runs) -> Vec<String> {
    let one = |run: &Run| {
        let Civil {
            month,
            day,
            hour,
            minute,
            ..
        } = run.planned;
        let shift = match run.shift {
            Shift::None => String::new(),
            shift => format!(" {shift:?}"),
        };
        format!(
            "{month:02}-{day:02} {hour:02}:{minute:02} {:+}{shift}",
            run.offset / 3600
        )
    };
    runs.runs.iter().map(one).collect()
}

const SPRING: &str = "2027-03-13T12:00:00";
const AUTUMN: &str = "2027-11-06T12:00:00";

fn new_york(dialect: Dialect, text: &str, start: &str, count: usize) -> Vec<String> {
    shown(&read(dialect, text).next(instant(start), &NewYork, count))
}

#[test]
fn days_are_numbered_as_the_calendar_has_them() {
    use crate::civil::{date, days, month_days, weekday};
    assert_eq!(days(1970, 1, 1), 0);
    assert_eq!(days(2000, 3, 1), 11_017);
    assert_eq!(weekday(days(2027, 1, 1)), 5);
    let mut day = days(1899, 12, 31);
    for year in 1900..=2200 {
        for month in 1..=12 {
            for of_month in 1..=month_days(year, month) {
                day += 1;
                assert_eq!(
                    (days(year, month, of_month), date(day)),
                    (day, (year, month, of_month))
                );
            }
        }
    }
    let at = Civil {
        year: 1969,
        month: 12,
        day: 31,
        hour: 23,
        minute: 59,
        second: 58,
    };
    assert_eq!((at.epoch(), from_epoch(-2)), (-2, at));
}

#[test]
fn a_time_that_the_clock_skips() {
    let daily = "30 2 * * *";
    // cronie runs fixed times as soon as the clock has moved.
    assert_eq!(
        new_york(Dialect::Crontab, "0,30 2 * * *", SPRING, 3),
        [
            "03-14 02:00 -4 Moved",
            "03-14 02:30 -4 Moved",
            "03-15 02:00 -4"
        ]
    );
    // And follows the clock when minutes or hours are open.
    assert_eq!(
        new_york(Dialect::Crontab, "*/30 1-3 14 * *", SPRING, 4),
        [
            "03-14 01:00 -5",
            "03-14 01:30 -5",
            "03-14 02:00 -4 Skipped",
            "03-14 03:00 -4",
            "03-14 03:30 -4"
        ]
    );
    assert_eq!(
        new_york(Dialect::Kubernetes, daily, SPRING, 1),
        ["03-14 02:30 -4 Skipped", "03-15 02:30 -4"]
    );
    // GitHub moves it, and does not run twice at that moment.
    assert_eq!(
        new_york(Dialect::GitHub, daily, SPRING, 2),
        ["03-14 02:30 -4 Moved", "03-15 02:30 -4"]
    );
    assert_eq!(
        new_york(Dialect::GitHub, "0 2,3 * * *", SPRING, 2),
        ["03-14 03:00 -4", "03-15 02:00 -4"]
    );
    let quartz = read(Dialect::Quartz, "0 30 2 * * ?");
    assert_eq!(
        shown(&quartz.next(instant(SPRING), &NewYork, 1)),
        ["03-14 02:30 -4 Skipped", "03-15 02:30 -4"]
    );
    let run = read(Dialect::Crontab, daily)
        .next(instant(SPRING), &NewYork, 1)
        .runs[0];
    assert_eq!(run.at, instant("2027-03-14T07:00:00"));
}

#[test]
fn a_time_that_comes_twice() {
    let daily = "30 1 * * *";
    assert_eq!(
        new_york(Dialect::Crontab, daily, AUTUMN, 2),
        ["11-07 01:30 -4 OnlyFirst", "11-08 01:30 -5"]
    );
    assert_eq!(
        new_york(Dialect::Crontab, "0 * * * *", "2027-11-07T04:30:00", 3),
        [
            "11-07 01:00 -4 First",
            "11-07 01:00 -5 Second",
            "11-07 02:00 -5"
        ]
    );
    assert_eq!(
        new_york(Dialect::Kubernetes, daily, AUTUMN, 2),
        ["11-07 01:30 -4 First", "11-07 01:30 -5 Second"]
    );
    assert_eq!(
        new_york(Dialect::GitHub, daily, AUTUMN, 2),
        ["11-07 01:30 -4 First", "11-07 01:30 -5 Perhaps"]
    );
    let quartz = read(Dialect::Quartz, "0 30 1 * * ?");
    assert_eq!(
        shown(&quartz.next(instant(AUTUMN), &NewYork, 2)),
        ["11-07 01:30 -5 OnlySecond", "11-08 01:30 -5"]
    );
}

#[test]
fn azure_is_always_in_utc() {
    assert_eq!(
        new_york(Dialect::Azure, "30 2 * * *", SPRING, 2),
        ["03-14 02:30 +0", "03-15 02:30 +0"]
    );
}

/// Earlier runs are the next ones of an earlier time, the other way round.
#[test]
fn earlier_runs_are_the_same_runs() {
    let (from, to) = (
        instant("2027-01-05T00:00:00"),
        instant("2029-02-01T00:00:00"),
    );
    let texts = [
        (Dialect::Crontab, "30 1,2 * * 0"),
        (Dialect::Crontab, "*/40 1-3 7,14 3,11 *"),
        (Dialect::Kubernetes, "15 */5 * * 6"),
        (Dialect::GitHub, "30 1,2 7,14 * *"),
        (Dialect::Quartz, "0 30 1,2 ? * 1#1,"),
        (Dialect::Quartz, "15/20 59 1,2 L-3W,7,14 * ?"),
    ];
    for (dialect, text) in texts {
        let schedule = read(dialect, text.trim_end_matches(','));
        let mut next = Vec::new();
        let mut at = from;
        while at < to {
            let found = schedule.next(at, &NewYork, 1).runs;
            at = found.last().unwrap().at;
            next.extend(found.into_iter().filter(|run| run.at < to));
        }
        let mut before = Vec::new();
        let mut at = to;
        while at > from {
            let found = schedule.previous(at, &NewYork, MAX_RUNS).runs;
            at = found.last().unwrap().at;
            before.extend(found.into_iter().filter(|run| run.at > from));
        }
        before.reverse();
        // One question after another sees two runs of one instant as one.
        next.dedup_by_key(|run| (run.at, run.shift == Shift::Skipped));
        before.dedup_by_key(|run| (run.at, run.shift == Shift::Skipped));
        let instants = |runs: &[Run]| runs.iter().map(|run| run.at).collect::<Vec<_>>();
        assert!(next.len() > 40, "{text}");
        assert_eq!(instants(&next), instants(&before), "{text}");
    }
}

#[test]
fn rare_schedules_end_the_search() {
    let never = read(Dialect::Crontab, "0 0 30 2 *").next(instant(SPRING), &Fixed(0), 5);
    assert_eq!((never.runs.len(), never.ended), (0, true));
    let leap =
        read(Dialect::Crontab, "0 0 29 2 *").next(instant("2096-03-01T00:00:00"), &Fixed(0), 1);
    assert_eq!(leap.runs[0].planned.year, 2104);
    let past = read(Dialect::Quartz, "0 0 0 1 1 ? 2020-2022");
    assert!(past.next(instant(SPRING), &NewYork, 1).ended);
    assert_eq!(past.previous(instant(SPRING), &NewYork, 9).runs.len(), 3);
    let many = read(Dialect::Quartz, "* * * * * ?").next(instant(SPRING), &NewYork, 9999);
    assert_eq!(many.runs.len(), MAX_RUNS);
}

#[test]
fn some_schedules_have_no_times() {
    for (dialect, text) in [
        (Dialect::Crontab, "@reboot"),
        (Dialect::Kubernetes, "@every 90m"),
    ] {
        let runs = read(dialect, text).next(0, &Fixed(0), 3);
        assert!(runs.untimed.is_some() && runs.runs.is_empty());
    }
}

/// crond itself asks for both when a day field starts with `*`; its helper
/// cronnext does not, so this is from `find_jobs` of its source.
#[test]
fn a_starred_step_makes_cronie_ask_for_both_days() {
    let days = |dialect, text| {
        let runs = read(dialect, text).next(instant("2027-01-01T00:00:00"), &Fixed(0), 3);
        runs.runs
            .iter()
            .map(|run| run.planned.day)
            .collect::<Vec<_>>()
    };
    assert_eq!(days(Dialect::Crontab, "0 0 */2 * 1"), [11, 25, 1]);
    assert_eq!(days(Dialect::Kubernetes, "0 0 */2 * 1"), [3, 4, 5]);
    assert_eq!(days(Dialect::Azure, "0 0 1-10 * 1"), [4, 1, 8]);
    assert_eq!(days(Dialect::Crontab, "0 0 1-3 * 1"), [2, 3, 4]);
}

#[test]
fn schedules_are_explained() {
    let words = [
        (
            Dialect::Crontab,
            "30 4 1,15 * 5",
            "At 04:30, on days 1 and 15 of the month and also on Friday.",
        ),
        (
            Dialect::Crontab,
            "*/5 9-17 * * mon-fri",
            "Every 5 minutes, from 09:00 to 17:59, on Monday to Friday.",
        ),
        (
            Dialect::Crontab,
            "0 9-17 * 1-3 0,6",
            "At minute 0 of each hour from 09:00 to 17:59, on Saturday and Sunday, in January to March.",
        ),
        (
            Dialect::Crontab,
            "5,35 */3 * * *",
            "At minutes 5 and 35 of every 3rd hour.",
        ),
        (Dialect::Crontab, "5 * * * *", "At minute 5 of every hour."),
        (Dialect::Crontab, "* * * * *", "Every minute."),
        (Dialect::Crontab, "*/15 * * * *", "Every 15 minutes."),
        (
            Dialect::Crontab,
            "0 0 */2 * 1",
            "At 00:00, on every 2nd day of the month from day 1 on when that is Monday.",
        ),
        (
            Dialect::Crontab,
            "@reboot",
            "Once each time that cron starts.",
        ),
        (Dialect::Kubernetes, "@weekly", "At 00:00, on Sunday."),
        (Dialect::Kubernetes, "@every 1h30m", "Every 1h30m."),
        (
            Dialect::Azure,
            "0 3 1-7 * Mon",
            "At 03:00, on days 1 to 7 of the month when that is Monday.",
        ),
        (
            Dialect::Quartz,
            "0 0 12 ? * 6#3",
            "At 12:00, on the third Friday of the month.",
        ),
        (
            Dialect::Quartz,
            "15 0 12 ? * FRIL",
            "At 12:00:15, on the last Friday of the month.",
        ),
        (
            Dialect::Quartz,
            "0/20 * 8-18 LW * ? 2027-2029",
            "Every 20 seconds, from 08:00 to 18:59, on the last weekday of the month, in 2027, 2028 and 2029.",
        ),
        (
            Dialect::Quartz,
            "0 15 10 15W,L-2 JAN,JUL ?",
            "At 10:15, on the weekday nearest to day 15 of the month and 2 days before the last day of the month, in January and July.",
        ),
        (
            Dialect::Quartz,
            "0 0 0 1 1 ? 2028/2",
            "At 00:00, on day 1 of the month, in January, in 86 years from 2028 to 2198.",
        ),
    ];
    for (dialect, text, wanted) in words {
        assert_eq!(read(dialect, text).explain(), wanted, "{text}");
    }
}

#[test]
fn what_is_easily_missed_is_noted() {
    let noted = |dialect, text: &str, part: &str| {
        let notes = read(dialect, text).notes();
        assert!(
            notes.iter().any(|note| note.contains(part)),
            "{text}: {notes:?}"
        );
    };
    noted(
        Dialect::Crontab,
        "*/7 * * * *",
        "after 56 comes 0, 4 minutes later",
    );
    noted(
        Dialect::Quartz,
        "0 0 */5 * * ?",
        "after 20 comes 0, 4 hours later",
    );
    noted(Dialect::Crontab, "*/90 * * * *", "once each hour, at 0");
    noted(Dialect::Crontab, "0 0 */2 * *", "starts again on the 1st");
    noted(Dialect::Crontab, "0 0 1 * 1", "need not both");
    noted(Dialect::Crontab, "0 0 */2 * 1", "fits both");
    noted(Dialect::Azure, "0 0 1 * 1", "only on days that fit both");
    noted(Dialect::Azure, "0 22-2 * * *", "turns 22-2 around");
    noted(Dialect::Azure, "0 0 * * Sat-Mon", "turns Sat-Mon around");
    noted(Dialect::GitHub, "*/2 * * * *", "every 5 minutes at most");
    noted(Dialect::GitHub, "0 0 1 * 1", "does not document");
    noted(Dialect::Quartz, "0 0 0 15W * ?", "leaves that run out");
    noted(Dialect::Quartz, "0 0 0 ? * MON-FRI/2", "ignores a step");
    noted(Dialect::Posix, "0 0 * * *", "clocks change");
    for (dialect, text) in [
        (Dialect::Crontab, "0 4 * * 1-5"),
        (Dialect::Kubernetes, "*/15 * * * *"),
        (Dialect::Quartz, "0 0 12 ? * MON-FRI"),
        (Dialect::Azure, "0 0 * * *"),
    ] {
        assert!(read(dialect, text).notes().is_empty(), "{text}");
    }
}

/// Each is refused at the part that is wrong, with words that help.
#[test]
fn another_dialect_is_never_read_silently() {
    let cases = [
        (Dialect::Crontab, "", "", "no schedule"),
        (Dialect::Crontab, "0 0 * *", "0 0 * *", "takes 5 fields"),
        (
            Dialect::Crontab,
            "0 0 0 * * ?",
            "0 0 0 * * ?",
            "Quartz has 6 or 7",
        ),
        (Dialect::Crontab, "0 0 ? * 1", "?", "Write *"),
        (Dialect::Crontab, "5/15 * * * *", "5/15", "Write 5-59/15"),
        (Dialect::Crontab, "0~30 * * * *", "0~30", "random"),
        (
            Dialect::Crontab,
            "0 22-2 * * *",
            "22-2",
            "ends before it starts",
        ),
        (Dialect::Crontab, "1,,2 * * * *", "1,,2", "each side"),
        (
            Dialect::Crontab,
            "0 0 * * @daily",
            "@daily",
            "not a day of week",
        ),
        (Dialect::Crontab, "@daily now", "now", "Nothing comes after"),
        (
            Dialect::Crontab,
            "0 0 * * l\u{f6}",
            "l\u{f6}",
            "not a day of week",
        ),
        (Dialect::Posix, "*/5 * * * *", "*/5", "no steps"),
        (Dialect::Posix, "0 0 * * mon", "mon", "no names"),
        (Dialect::Posix, "0 0 * * 7", "7", "Sunday is 0"),
        (
            Dialect::Kubernetes,
            "CRON_TZ=UTC 0 0 * * *",
            "CRON_TZ=UTC",
            "spec.timeZone",
        ),
        (Dialect::Kubernetes, "@reboot", "@reboot", "crontabs only"),
        (Dialect::Kubernetes, "@every soon", "soon", "not a time"),
        (
            Dialect::Kubernetes,
            "0 0 * * sunday",
            "sunday",
            "three letters: SUN",
        ),
        (Dialect::GitHub, "@daily", "@daily", "no shortcuts"),
        (Dialect::GitHub, "0 0 * * 7", "7", "Sunday is 0"),
        (Dialect::Quartz, "0 0 * * *", "0 0 * * *", "Crontabs have 5"),
        (Dialect::Quartz, "0 0 12 * * *", "*", "only one of"),
        (Dialect::Quartz, "0 0 12 ? * 0", "0", "Sunday is 1"),
        (Dialect::Quartz, "0 0 12 ? * ?", "?", "not for both"),
        (Dialect::Quartz, "0 ? 12 * * ?", "?", "stands alone"),
        (
            Dialect::Quartz,
            "0 0 12 ? * 2#1,4#2",
            "2#1,4#2",
            "only alone",
        ),
        (
            Dialect::Quartz,
            "0 0 12 32W * ?",
            "32W",
            "W follows one day",
        ),
        (Dialect::Quartz, "0 0/70 12 * * ?", "70", "step up to 59"),
        (
            Dialect::Quartz,
            "0 0 12 ? * FRI-7",
            "FRI-7",
            "two names or two numbers",
        ),
        (Dialect::Azure, "0 0 * * 7", "7", "Sunday is 0"),
        (
            Dialect::Azure,
            "99999999999999999999 0 * * *",
            "99999999999999999999",
            "0 to 59",
        ),
    ];
    for (dialect, text, wrong, part) in cases {
        let problem = parse(text, dialect).expect_err(text);
        assert_eq!(
            &text[problem.range.clone()],
            wrong,
            "{text}: {}",
            problem.what
        );
        assert!(problem.what.contains(part), "{text}: {}", problem.what);
    }
    assert!(parse(&"1,".repeat(MAX_TEXT), Dialect::Crontab).is_err());
}

/// No text makes it fail in any other way than by a problem inside it.
#[test]
fn any_text_is_taken_or_refused() {
    let parts = [
        "*", "?", "0", "7", "31", "L", "W", "#", "-", "/", ",", "@every ", "mon", "jan", " ",
        "\u{fc}", "99", "2030",
    ];
    let mut state = 17_u64;
    let mut random = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as usize
    };
    for _ in 0..40_000 {
        let text: String = (0..6 + random() % 9)
            .flat_map(|at| {
                [
                    parts[random() % parts.len()],
                    if at % 2 == 0 { " " } else { "" },
                ]
            })
            .collect();
        for dialect in Dialect::ALL {
            match parse(&text, dialect) {
                Ok(schedule) => {
                    let _ = (schedule.explain(), schedule.notes());
                    let _ = schedule.next(instant(SPRING), &NewYork, 2);
                }
                Err(problem) => assert!(text.get(problem.range).is_some(), "{text}"),
            }
        }
    }
}

#[test]
#[ignore = "a measurement"]
fn what_a_question_costs() {
    for (name, text) in [
        ("often", "*/5 * * * *"),
        ("yearly", "0 0 29 2 *"),
        ("never", "0 0 30 2 *"),
    ] {
        let schedule = read(Dialect::Crontab, text);
        let begin = std::time::Instant::now();
        for _ in 0..20 {
            std::hint::black_box(schedule.next(instant(SPRING), &NewYork, 10));
        }
        println!("{name}: {:?}", begin.elapsed() / 20);
    }
}
