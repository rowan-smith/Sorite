//! What the Snapshots window lists and says (P4E-065), over snapshots that
//! the core read from files. No window.

#[path = "../../ide-core/tests/tests_support/mod.rs"]
mod tests_support;

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use tests_support::*;

use ide_core::snapshots::EXTENSION;
use ide_workbench::model::snapshots::{Group, Kind, SnapshotsModel, by_tool, compared, findings};

fn look(f: &mut Fixture, m: &mut SnapshotsModel) {
    let end = Instant::now() + Duration::from_secs(20);
    let turn = f.ide.snapshots_turn();
    while f.ide.snapshots_turn() == turn || f.ide.reading_snapshots() {
        assert!(Instant::now() < end, "nothing is read");
        f.ide
            .look_at_snapshots(Instant::now() + Duration::from_secs(5));
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    }
    m.follow(f.ide.snapshots());
}

fn said(m: &SnapshotsModel) -> Vec<String> {
    m.rows().iter().map(|r| r.said()).collect()
}

fn folder() -> Fixture {
    let mut f = fixture(true);
    let snap = "// Jest Snapshot v1, https://jestjs.io/docs/snapshot-testing\n\nexports[`adds 1`] = `2`;\n\nexports[`gone 1`] = `1`;\n";
    f.write("app/shop/__snapshots__/cart.spect.snap", snap);
    for (name, old, new) in [("Total", "2\n", "5\n"), ("Name", "a\n", "b\n")] {
        f.write(&format!("app/shop/Cart.{name}.verified.txt"), old);
        f.write(&format!("app/shop/Cart.{name}.received.txt"), new);
    }
    f.write("app/shop/Cart.New.received.txt", "fresh\n");
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    f
}

#[test]
fn what_waits_comes_first_and_choices_stay() {
    let mut f = folder();
    let mut m = SnapshotsModel::default();
    look(&mut f, &mut m);
    assert_eq!(
        said(&m),
        [
            "New values to review, 3",
            "Cart.Name, Cart.Name.verified.txt",
            "Cart.New, new, Cart.New.verified.txt",
            "Cart.Total, Cart.Total.verified.txt",
            "Perhaps not used any more, 1",
            "gone 1, cart.spect.snap",
            "No difference known, 1",
        ]
    );
    assert_eq!(m.chosen().unwrap().1.name, "Cart.Name");

    // Ticked ones stay when something else is listed, and go with the value.
    m.tick_all();
    m.follow(f.ide.snapshots());
    assert_eq!((m.all_ticked(), m.ticked().len()), (Some(true), 3));
    let row = m.rows()[1].clone();
    m.toggle(&row);
    m.set_filter("total".into());
    m.follow(f.ide.snapshots());
    assert_eq!(said(&m).len(), 2);
    assert_eq!(m.ticked().len(), 2, "hidden ones are still ticked");
    m.set_filter(String::new());
    std::fs::remove_file(f.root.join("app/shop/Cart.New.received.txt")).unwrap();
    look(&mut f, &mut m);
    assert_eq!(m.ticked().len(), 1);

    // Keys go through the rows, and a group closes.
    m.step(1);
    assert_eq!(m.chosen().unwrap().1.name, "Cart.Total");
    let row = m.rows()[0].clone();
    m.toggle(&row);
    m.follow(f.ide.snapshots());
    assert_eq!(m.rows()[1].group, Group::Lost);

    // Those of one test.
    m.show_only(Some((SHOP.into(), id("adds"), "adds".into())));
    m.follow(f.ide.snapshots());
    assert_eq!(
        said(&m),
        ["No difference known, 1", "adds 1, cart.spect.snap"]
    );
    let facts = findings(m.chosen().unwrap().1, 0);
    assert_eq!(facts, ["Its test has not run yet."]);
}

#[test]
fn a_comparison_keeps_to_what_changed() {
    let text = |at: &str| {
        let mut all = String::new();
        for i in 1..=20 {
            writeln!(all, "{}", if i == 10 { at.into() } else { i.to_string() }).unwrap();
        }
        all
    };
    let found = compared(&text("old"), &text("new"));
    let shown: Vec<String> = (found.lines.iter())
        .map(|l| format!("{}{}", l.sign(), l.text))
        .collect();
    assert_eq!(
        shown,
        [
            "⋯6 equal lines",
            " 7",
            " 8",
            " 9",
            "-old",
            "+new",
            " 11",
            " 12",
            " 13",
            "⋯7 equal lines"
        ]
    );
    assert!(found.notes.is_empty());

    let found = compared("a\n", "a");
    assert_eq!(found.notes.len(), 1, "{:?}", found.notes);
    let found = compared("a\r\nb\r\n", "a\nb\n");
    assert!(found.notes[0].contains("line ends"), "{:?}", found.notes);
    // A first value is all new.
    let found = compared("", "x\ny\n");
    let kinds: Vec<Kind> = found.lines.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, [Kind::New, Kind::New]);
    // Too long, and too many.
    let long = "x\n".repeat(400_000);
    assert!(compared("", &long).lines.is_empty());
    let many = "x\n".repeat(5_000);
    let found = compared("", &many);
    assert_eq!(found.lines.len(), 2_000);
    assert!(found.notes[0].starts_with("Only the first"));
}

#[test]
fn a_command_never_holds_what_a_shell_reads_in_another_way() {
    let mut f = folder();
    let printed = |file: &str| format!("FAIL {file}::x Error\\n\\nSnapshot name: `x 1`\\n\\n(cut");
    let snap =
        "// Jest Snapshot v1, https://jestjs.io/docs/snapshot-testing\n\nexports[`x 1`] = `1`;\n";
    let names = ["my$(run).spect", "fine.spect"];
    for name in names {
        f.write(&format!("app/shop/{name}"), "test x\n");
        f.write(&format!("app/shop/__snapshots__/{name}.snap"), snap);
    }
    f.restart(true);
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    let lines: Vec<String> = names.iter().map(|n| printed(n)).collect();
    results(&f, &lines.iter().map(String::as_str).collect::<Vec<_>>());
    run_all(&mut f);
    let mut m = SnapshotsModel::default();
    look(&mut f, &mut m);
    let listing = f.ide.snapshots().unwrap();
    let command = |name: &str| {
        let item = (listing.items.iter())
            .find(|i| i.file.ends_with(format!("{name}.snap")))
            .unwrap();
        by_tool(item, Some(&f.root)).unwrap().1
    };
    assert_eq!(
        command("fine.spect").as_deref(),
        Some("npx jest app/shop/fine.spect -u")
    );
    assert_eq!(command("my$(run).spect"), None);
}
