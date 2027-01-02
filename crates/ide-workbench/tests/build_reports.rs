//! What the Build Detective window shows of reports that the tools wrote
//! (P4E-054).

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use ide_core::build_reports::tools::Level;
use ide_core::build_reports::{EXTENSION, Kept};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::build_reports::{self as model, BuildReportsModel, Row};

/// The reports `names`, the last one first.
fn read(names: &[&str]) -> Vec<Arc<Kept>> {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/build-tools/build-detective/tests/real");
    let config = tempfile::tempdir().unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(
        config.path().to_path_buf(),
    )));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    for name in names {
        std::fs::copy(from.join(name), root.join(name)).unwrap();
        ide.open_build_report(&root.join(name)).unwrap();
        let end = Instant::now() + Duration::from_secs(30);
        while ide.reading_build_report() {
            assert!(Instant::now() < end);
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(2));
        }
        assert_eq!(ide.build_report_failure(), None);
    }
    ide.build_reports().to_vec()
}

fn show<'a>(model: &'a mut BuildReportsModel, all: &[Arc<Kept>]) -> &'a [Row] {
    let (shown, with) = model.pick(all).unwrap();
    model.view(shown, with.map(|w| &**w));
    model.rows()
}

fn under<'a>(rows: &'a [Row], heading: &str) -> Vec<&'a Row> {
    let at = rows.iter().position(|r| r.text == heading).unwrap();
    rows[at + 1..].iter().take_while(|r| r.level > 1).collect()
}

#[test]
fn cargos_report_leads_with_what_set_the_end() {
    let all = read(&["cargo-cold.html"]);
    let report = &all[0].report;
    assert_eq!(
        model::summary(report),
        "Took 2.58 s, with 6.03 s of work, up to 5 at once."
    );
    let fresh = model::freshness(report).unwrap();
    assert!(
        fresh.ends_with("units ran. None was left out as up to date."),
        "{fresh}"
    );
    assert_eq!(
        model::kind(report),
        "dev, rustc 1.97.0, x86_64-unknown-linux-gnu"
    );
    let mut m = BuildReportsModel::default();
    let rows = show(&mut m, &all);
    assert_eq!(rows[0].text, model::CHAIN);
    let chain = under(rows, model::CHAIN);
    assert_eq!(chain.len(), 5);
    assert_eq!(
        chain[2].said(),
        "serde_core, 1.62 s, 1.0.230, needed for 1.55 s"
    );
    // A page of Cargo holds no reasons, and nothing is made up.
    assert!(!rows.iter().any(|r| r.text == model::WHY));
    let long = under(rows, model::LONG);
    assert_eq!(
        (long[0].text.as_str(), long[0].share),
        ("serde_core", Some(1.0))
    );
    m.by = Some(Level::Package);
    let packages = under(show(&mut m, &all), model::LONG).len();
    assert!(packages < long_count(&all), "{packages}");
    m.filter = "JSON".into();
    let long = under(show(&mut m, &all), model::LONG);
    assert!(long.iter().all(|r| r.text == "serde_json"), "{long:?}");
}

fn long_count(all: &[Arc<Kept>]) -> usize {
    all[0].report.rows(Level::Unit).len()
}

#[test]
fn msbuilds_report_says_why_and_opens_by_level() {
    let all = read(&["warm.binlog"]);
    let mut m = BuildReportsModel::default();
    let rows = show(&mut m, &all);
    assert!(!rows.iter().any(|r| r.text == model::CHAIN));
    let why = under(rows, model::WHY);
    let compiled: Vec<String> = (why.iter())
        .filter(|r| r.text == "CoreCompile")
        .map(|r| r.said())
        .collect();
    assert_eq!(compiled[0], "CoreCompile, L.cs changed, Lib.csproj");
    let place = why.iter().find(|r| r.text == "CoreCompile").unwrap();
    let place = place.place.as_ref().unwrap();
    assert!(place.near.as_ref().unwrap().ends_with("Lib.csproj"));
    // What runs each time is not among the reasons, and closed.
    assert!(!why.iter().any(|r| r.more.contains("each time")));
    assert!(under(rows, model::EACH_TIME).is_empty());
    m.by = Some(Level::Task);
    let csc = under(show(&mut m, &all), model::LONG)[0].clone();
    assert_eq!(csc.said(), "Csc, 2.37 s, 2 times");
    m.choose(&csc);
    m.toggle(&csc);
    let rows = show(&mut m, &all);
    let at = rows.iter().position(|r| r.key == csc.key).unwrap();
    let projects: Vec<&str> = rows[at + 1..at + 3]
        .iter()
        .map(|r| r.text.as_str())
        .collect();
    assert!(projects.contains(&"App.csproj") && projects.contains(&"Lib.csproj"));
    m.step(1);
    m.up();
    assert!(m.is_chosen(&csc));
}

#[test]
fn a_comparison_says_first_what_makes_the_builds_unlike() {
    let all = read(&["cargo-cold.html", "cargo-warm.html", "broken.binlog"]);
    let mut m = BuildReportsModel::default();
    (m.shown, m.with) = (Some(all[1].id), Some(all[2].id));
    let rows = show(&mut m, &all).to_vec();
    assert_eq!(m.unlike().len(), 1);
    let changed = under(&rows, model::CHANGED);
    assert!(
        changed[0].more.ends_with("did not run now"),
        "{:?}",
        changed[0]
    );
    assert_eq!(changed[0].text, "serde_core");
    assert_eq!(changed[0].longer, Some(false));
    assert!(changed[0].time.starts_with('−'), "{:?}", changed[0]);
    // Another tool: said, and nothing compared.
    m.with = Some(all[0].id);
    let rows = show(&mut m, &all);
    assert!(!rows.iter().any(|r| r.text == model::CHANGED));
    assert!(
        !under(rows, model::LONG).is_empty(),
        "it is shown by itself"
    );
    assert!(m.unlike()[0].contains("cannot be compared"));
    // One that was closed is not waited for.
    (m.shown, m.with) = (Some(99), Some(98));
    let rows = show(&mut m, &all);
    assert_eq!(rows[0].text, model::FOUND);
    let found = under(rows, model::FOUND);
    assert_eq!(
        found[0].said(),
        "Identifier expected, error CS1001, P.cs:2, failed"
    );
    assert_eq!((m.shown, m.with), (None, None));
    let name = model::name(&all[0], SystemTime::now());
    assert!(name.starts_with("broken.binlog, "), "{name}");
}

#[test]
fn times_are_short() {
    let all = [0.0, 0.004, 0.35, 9.99, 9.999, 59.9, 60.0, 185.2];
    let all: Vec<String> = all.into_iter().map(model::time_text).collect();
    let want = [
        "0 ms",
        "4 ms",
        "0.35 s",
        "9.99 s",
        "10.0 s",
        "59.9 s",
        "1 min 00 s",
        "3 min 05 s",
    ];
    assert_eq!(all, want);
}
