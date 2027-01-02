//! Reports that the tools themselves wrote: .NET SDK 10.0.405 (MSBuild
//! 18.9.25) and Cargo 1.97.0, each for a build from nothing and for one after
//! a file changed.

use std::fs::{File, read_to_string};
use std::io::Cursor;

use ide_build_reports::{Level, Report, Tool, Why, cargo, compare, msbuild};

fn log(name: &str) -> Report {
    let file = File::open(format!("tests/real/{name}.binlog")).unwrap();
    msbuild::read(file, &|| false).unwrap()
}

fn page(name: &str) -> Report {
    cargo::read(&read_to_string(format!("tests/real/cargo-{name}.html")).unwrap()).unwrap()
}

fn time_of(report: &Report, level: Level, name: &str) -> (usize, f64) {
    let rows = report.rows(level);
    let row = rows.iter().find(|r| r.name == name).unwrap();
    (row.count, row.own)
}

fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by
}

#[test]
fn an_msbuild_log_says_what_took_long() {
    let report = log("warm");
    assert_eq!(report.tool, Tool::MsBuild);
    assert_eq!(report.title, "App.csproj");
    assert_eq!(report.ok, Some(true));
    assert_eq!(report.began.as_deref(), Some("2027-01-02T07:55:51"));
    // `dotnet build` printed 3.05 s.
    assert!(near(report.wall, 3.05, 0.01), "{}", report.wall);
    let kind = |name| {
        report
            .kind
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap()
            .1
            .as_str()
    };
    assert_eq!(kind("Configuration"), "Debug");
    assert_eq!(kind("Framework"), "net10.0");
    assert_eq!(kind("MSBuild"), "18.9.25");
    // MSBuild's own summary of this log: `dotnet msbuild warm.binlog
    // -flp:PerformanceSummary`. It rounds each call to a millisecond.
    for (level, name, calls, ms) in SUMMARY {
        let (count, own) = time_of(&report, level, name);
        assert_eq!(count, calls, "{name}");
        #[allow(clippy::cast_precision_loss)]
        let slack = 0.001 * calls as f64;
        assert!(near(own, f64::from(ms) / 1e3, slack), "{name}: {own}");
    }
    // A project that waits for another one does not count that time.
    let projects: f64 = report.rows(Level::Project).iter().map(|r| r.own).sum();
    assert!(projects < report.wall, "{projects}");
    assert!(report.work < projects, "{} {projects}", report.work);
    // What is not recorded is not worked out.
    assert!(report.chain.is_none());
}

const SUMMARY: [(Level, &str, usize, u32); 3] = [
    (Level::Task, "Csc", 2, 2_372),
    (Level::Task, "Copy", 6, 33),
    (Level::Task, "ResolveAssemblyReference", 2, 29),
];

#[test]
fn an_msbuild_log_says_why_it_was_built_again() {
    let report = log("warm");
    let reasons = report.reasons.as_deref().unwrap();
    let of = |step: &str, project: &str| {
        let same = |r: &&ide_build_reports::Reason| {
            r.step == step
                && r.project
                    .is_some_and(|p| report.steps[p as usize].name == project)
        };
        reasons.iter().find(same).unwrap()
    };
    let lib = of("CoreCompile", "Lib.csproj");
    assert!(matches!(lib.why, Why::Newer { .. }), "{lib:?}");
    assert_eq!(lib.file.as_deref(), Some("L.cs"));
    // The library was built, so the program was.
    let app = of("CoreCompile", "App.csproj");
    let made = app.file.as_deref().unwrap();
    assert!(made.ends_with("ref/Lib.dll"), "{made}");
    assert_eq!(of("_GenerateSourceLinkFile", "App.csproj").why, Why::Always);
    let first = log("cold");
    let missing = first.reasons.as_deref().unwrap();
    let compiled = missing.iter().find(|r| r.step == "CoreCompile").unwrap();
    assert_eq!(compiled.why, Why::Missing);
    // Left out because nothing changed.
    assert!(
        report.fresh > first.fresh,
        "{:?} {:?}",
        report.fresh,
        first.fresh
    );
}

#[test]
fn a_build_that_failed_says_where() {
    let report = log("broken");
    assert_eq!(report.ok, Some(false));
    let errors: Vec<_> = report.findings.iter().filter(|f| f.error).collect();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert_eq!(errors[0].code, "CS1001");
    assert_eq!(errors[0].file.as_deref(), Some("/tmp/shop/App/P.cs"));
    assert_eq!(errors[0].line, 2);
    let tasks = report.rows(Level::Task);
    assert!(tasks.iter().find(|r| r.name == "Csc").unwrap().failed);
}

#[test]
fn a_damaged_log_is_an_answer_and_not_a_crash() {
    let whole = std::fs::read("tests/real/warm.binlog").unwrap();
    let read = |bytes: &[u8]| msbuild::read(Cursor::new(bytes), &|| false);
    // Cut: what was there is shown, and the report says so.
    for part in [3, 5, 9] {
        match read(&whole[..whole.len() * part / 10]) {
            Ok(report) => assert!(
                report.notes[0].contains("ends before"),
                "{:?}",
                report.notes
            ),
            Err(msbuild::Failure::Cannot(why)) => assert!(why.ends_with('.'), "{why}"),
            Err(other) => panic!("{other:?}"),
        }
    }
    assert!(read(b"").is_err());
    assert!(read(b"no gzip at all").is_err());
    // Bytes that are wrong inside: any answer will do.
    let mut plain = Vec::new();
    let mut unpack = flate2::read::MultiGzDecoder::new(whole.as_slice());
    std::io::copy(&mut unpack, &mut plain).unwrap();
    for n in 0..60_usize {
        let mut bad = plain.clone();
        let at = 8 + n * 7_919 % (bad.len() - 8);
        bad[at] ^= 0xff;
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::copy(&mut bad.as_slice(), &mut packed).unwrap();
        drop(read(&packed.finish().unwrap()));
    }
    let stopped = msbuild::read(Cursor::new(&whole), &|| true);
    assert_eq!(stopped, Err(msbuild::Failure::Stopped));
}

#[test]
fn a_log_of_an_older_msbuild_is_refused_with_its_version() {
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::copy(&mut [17_u8, 0, 0, 0, 9, 9].as_slice(), &mut packed).unwrap();
    let packed = packed.finish().unwrap();
    let Err(msbuild::Failure::Cannot(why)) = msbuild::read(packed.as_slice(), &|| false) else {
        panic!("it was read");
    };
    assert!(why.contains("format 17"), "{why}");
}

#[test]
fn cargos_page_says_what_set_the_end() {
    let report = page("cold");
    assert_eq!(report.title, "app 0.1.0, one 0.1.0, two 0.1.0");
    // Cargo printed 2.58 s, and the page says 2.6 s.
    assert!(near(report.wall, 2.58, 0.011), "{}", report.wall);
    assert_eq!(report.allowed, Some(4));
    // Cargo's own count, which can be over the number of jobs.
    assert_eq!(report.most, 5);
    assert_eq!(report.fresh, Some(0));
    let names = |report: &Report| -> Vec<String> {
        let chain = report.chain.as_deref().unwrap();
        chain
            .iter()
            .map(|s| report.steps[*s as usize].name.clone())
            .collect()
    };
    let all = [
        "serde_core",
        "serde_core",
        "serde_core",
        "serde_json",
        "app",
    ];
    assert_eq!(names(&report), all);
    // serde_json started when the first part of serde_core was ready.
    let chain = report.chain.as_deref().unwrap();
    let json = &report.steps[chain[3] as usize];
    assert!(matches!(json.after, Some((_, true))), "{json:?}");
    for step in chain {
        assert!(report.waited(*step).is_none_or(|w| w < 0.05));
    }
    let warm = page("warm");
    assert_eq!((warm.fresh.is_some_and(|n| n > 10), warm.ran), (true, 3));
    assert_eq!(names(&warm), ["one", "two", "app"]);
}

#[test]
fn cargo_says_why_in_its_output() {
    let output = read_to_string("tests/real/cargo-warm.txt").unwrap();
    let reasons = cargo::reasons(&output);
    assert_eq!(reasons.len(), 3);
    assert_eq!(reasons[0].step, "one v0.1.0");
    assert_eq!(reasons[0].file.as_deref(), Some("one/src/lib.rs"));
    assert_eq!(reasons[1].why, Why::Needs("one".into()));
    let place = cargo::saved_to(&output).unwrap();
    assert!(
        place.starts_with("/tmp/shop-rs/target/cargo-timings/"),
        "{place}"
    );
    assert!(place.ends_with(".html"), "{place}");
    assert_eq!(cargo::saved_to("    Finished"), None);
}

#[test]
fn a_page_in_another_form_says_what_is_missing() {
    let whole = read_to_string("tests/real/cargo-cold.html").unwrap();
    assert!(cargo::read("<html>Cargo Build Timings</html>").is_err());
    assert!(cargo::read(&whole[..whole.find("UNIT_DATA").unwrap() + 400]).is_err());
    let odd = whole
        .replace("Total time:", "Zeit:")
        .replace("unblocked_", "freed_");
    let report = cargo::read(&odd).unwrap();
    assert_eq!(report.notes.len(), 2, "{:?}", report.notes);
    assert!(report.chain.is_none());
    assert!(report.wall > 2.0);
    // A circle, which Cargo never writes, ends.
    let units = r#"const UNIT_DATA = [{"i":0,"name":"a","start":0,"duration":1,"unblocked_units":[1]},
        {"i":1,"name":"b","start":1,"duration":1e999,"unblocked_units":[0]}];"#;
    let units = units.replace("1e999", "1");
    let report = cargo::read(&format!("Cargo Build Timings {units}")).unwrap();
    assert_eq!(report.chain.as_deref().map(<[u32]>::len), Some(2));
}

#[test]
fn two_builds_are_compared_and_what_makes_them_unlike_is_said() {
    let (old, new) = (page("cold"), page("warm"));
    let result = compare::compare(&old, &new, Level::Unit).unwrap();
    assert_eq!(result.unlike.len(), 1, "{:?}", result.unlike);
    assert!(result.unlike[0].contains("did everything"));
    assert_eq!(result.rows[0].name, "serde_core");
    assert!(result.rows[0].by() < -1.0);
    let same = compare::compare(&old, &old, Level::Package).unwrap();
    assert!(same.unlike.is_empty());
    assert!(same.rows.iter().all(|r| r.by() == 0.0));
    let why = compare::compare(&old, &log("warm"), Level::Unit).unwrap_err();
    assert!(why.contains("MSBuild"), "{why}");
}
