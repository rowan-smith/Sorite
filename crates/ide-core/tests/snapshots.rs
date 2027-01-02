//! Snapshot Testing (P4E-065): what is found in a folder, and how expected
//! values are replaced. The tests are those of a synthetic tool; what Jest,
//! insta, Verify and syrupy write is checked in `ide-snapshots` against
//! real files of theirs.

#[path = "tests_support/mod.rs"]
mod tests_support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_artifacts::Leeway;
use ide_core::proposals::Fault;
use ide_core::snapshots::{EXTENSION, Item, Lost, State, VIEW, Value};
use ide_text::EditCommand;
use tests_support::*;

const JEST: &str = "app/shop/__snapshots__/cart.spect.snap";
const JEST_TEXT: &str = "// Jest Snapshot v1, https://jestjs.io/docs/snapshot-testing\n\nexports[`adds 1`] = `2`;\n\nexports[`gone 1`] = `1`;\n\nexports[`wrong 1`] = `\n{\n  \"n\": 2,\n}\n`;\n";
const INSTA: &str = "app/shop/src/snapshots/shop__total.snap";
const VERIFY: &str = "app/shop/Cart.Total.verified.txt";
const PICTURE: &str = "app/shop/Cart.Draws.verified.bmp";

/// A picture of 4 by 2 pixels: `first` is the red of its first pixel.
fn bmp(first: u8) -> Vec<u8> {
    let mut out = b"BM".to_vec();
    let size = 54 + 24u32;
    for n in [size, 0, 54, 40, 4, 2] {
        out.extend(n.to_le_bytes());
    }
    out.extend([1, 0, 24, 0]);
    for n in [0u32, 24, 0, 0, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    // From the lowest row up, blue first.
    let mut pixels = [200u8; 24];
    pixels[14] = first;
    out.extend(pixels);
    out
}

fn insta(line: &str, n: u32) -> String {
    format!("---\nsource: app/shop/src/total.rs\n{line}expression: total()\n---\n{{\"n\": {n}}}\n")
}

fn folder() -> Fixture {
    let mut f = fixture(true);
    f.write(JEST, JEST_TEXT);
    f.write("app/shop/src/total.rs", "fn total() {}\n");
    f.write(INSTA, &insta("", 2));
    f.write("app/shop/src/snapshots/shop__old_name.snap", &insta("", 1));
    f.write(&format!("{INSTA}.new"), &insta("assertion_line: 1\n", 5));
    f.write(
        "app/shop/src/.total.rs.pending-snap",
        "{\"line\":1,\"new\":{\"snapshot\":\"b\"},\"old\":{\"snapshot\":\"a\"}}\n",
    );
    f.write(VERIFY, "two\n");
    f.write("app/shop/Cart.Total.received.txt", "five\n");
    f.write("app/shop/Cart.New.received.txt", "fresh\n");
    f.write("app/shop/Cart.cs", "class Cart {}\n");
    fs::write(f.root.join(PICTURE), bmp(200)).unwrap();
    fs::write(f.root.join("app/shop/Cart.Draws.received.bmp"), bmp(190)).unwrap();
    f.write(
        "app/shop/__snapshots__/test_gone.ambr",
        "# serializer version: 1\n# name: test_a\n  1\n# ---\n",
    );
    // As projects do: new values are not for version control.
    f.write(".gitignore", "*.snap.new\n*.pending-snap\n*.received.*\n");
    fs::create_dir_all(f.root.join(".git")).unwrap();
    // `fixture` opened the folder and listed its files before these were
    // there. macOS tells of new files late, so the first look found none of
    // them. What is asked here is how they are read: open the folder anew.
    let config = f.root.parent().unwrap().join("anew");
    fs::create_dir(&config).unwrap();
    f.ide = open_ide(&config, &f.root, true);
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    f
}

/// What a run of Jest would print about `wrong`.
fn fail(f: &mut Fixture) {
    let printed = r#"FAIL cart.spect::wrong Error: no match\n\nSnapshot name: `wrong 1`\n\n- Snapshot  - 1\n+ Received  + 1\n\n  {\n-   "n": 2,\n+   "n": 5,\n  }\n    at Object.x (/cart.spect:2:1)"#;
    results(f, &["PASS cart.spect::adds", printed]);
    run_all(f);
}

fn look(f: &mut Fixture) -> Vec<Item> {
    let end = Instant::now() + Duration::from_secs(20);
    let turn = f.ide.snapshots_turn();
    loop {
        assert!(Instant::now() < end, "nothing is read");
        // As the window does, and later than what it waits between looks.
        f.ide
            .look_at_snapshots(Instant::now() + Duration::from_secs(5));
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
        if f.ide.snapshots_turn() > turn && !f.ide.reading_snapshots() {
            return f.ide.snapshots().unwrap().items.clone();
        }
    }
}

fn settled(f: &mut Fixture) {
    wait(&mut f.ide, "the files", |ide| {
        ide.resource_transactions().iter().all(|r| !r.running)
    });
}

fn index(items: &[Item], name: &str) -> usize {
    items.iter().position(|i| i.name == name).unwrap()
}

/// Every file of the folder and what it holds.
fn disk(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                all.insert(name.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    all
}

#[test]
fn snapshots_are_found_with_their_tests_and_what_differs() {
    let mut f = folder();
    assert!(f.ide.snapshots().is_none(), "nothing is read by itself");
    let items = look(&mut f);
    let state = |name: &str| &items[index(&items, name)].state;
    assert_eq!(state("adds 1"), &State::Quiet);
    assert_eq!(state("gone 1"), &State::Lost(Lost::Name));
    assert_eq!(state("wrong 1"), &State::Quiet, "its test did not run");
    assert_eq!(state("test_a"), &State::Lost(Lost::File));
    assert_eq!(state("shop__old_name"), &State::Lost(Lost::Name));
    assert!(matches!(state("line 1"), State::Inline(_)));
    let total = &items[index(&items, "shop__total")];
    let w = total.waiting().unwrap();
    assert_eq!(w.old, Value::Text("{\"n\": 2}".into()));
    assert_eq!(w.new, Value::Text("{\"n\": 5}".into()));
    assert_eq!(total.source.as_ref().unwrap().1, Some(1));
    let fresh = items[index(&items, "Cart.New")].waiting().unwrap();
    assert_eq!(fresh.old, Value::None);

    fail(&mut f);
    let items = look(&mut f);
    let wrong = &items[index(&items, "wrong 1")];
    let of = wrong.test.as_ref().unwrap();
    assert_eq!((of.id.as_str(), of.stale), ("cart.spect::wrong", false));
    assert!(of.at.is_some());
    let w = wrong.waiting().unwrap();
    assert_eq!(w.new, Value::Text("\n{\n  \"n\": 5,\n}\n".into()));
    assert_eq!(w.received, None);
    // Nothing changed by looking.
    assert_eq!(fs::read_to_string(f.root.join(JEST)).unwrap(), JEST_TEXT);

    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.snapshots().is_none());
    assert!(!f.ide.commands().iter().any(|c| c.id.starts_with(EXTENSION)));
    assert!(f.ide.presentation().view(VIEW).is_none());
}

#[test]
fn accepted_values_are_written_together_and_taken_back_together() {
    let mut f = folder();
    fail(&mut f);
    let items = look(&mut f);
    let before = disk(&f.root);
    let all: Vec<usize> = [
        "wrong 1",
        "shop__total",
        "Cart.Total",
        "Cart.New",
        "Cart.Draws",
    ]
    .iter()
    .map(|n| index(&items, n))
    .collect();
    let change = f.ide.accept_snapshots(&all).unwrap();
    assert_eq!(change.title(), "Accept 5 snapshots");
    assert_eq!(disk(&f.root), before, "only a person's yes changes files");
    f.ide.apply_snapshot_change(&change).unwrap();
    settled(&mut f);

    let after = disk(&f.root);
    let text = |path: &str| String::from_utf8(after[path].clone()).unwrap();
    assert_eq!(text(JEST), JEST_TEXT.replace("\"n\": 2", "\"n\": 5"));
    assert_eq!(text(INSTA), insta("", 5), "without the line, as insta does");
    assert_eq!(text(VERIFY), "five\n");
    assert_eq!(text("app/shop/Cart.New.verified.txt"), "fresh\n");
    assert_eq!(after[PICTURE], bmp(190));
    assert!(
        !after
            .keys()
            .any(|k| k.contains(".received.") || k.ends_with(".new"))
    );
    // The run's words still say what differed: it is there now.
    let items = look(&mut f);
    assert_eq!(items[index(&items, "wrong 1")].state, State::Accepted);

    assert_eq!(f.ide.undoable_snapshot_change(), Some("Accept 5 snapshots"));
    f.ide.undo_snapshot_change().unwrap();
    settled(&mut f);
    assert_eq!(disk(&f.root), before, "to the byte");
    assert_eq!(f.ide.undoable_snapshot_change(), None);
    assert!(look(&mut f)[0].waiting().is_some());
}

#[test]
fn a_step_that_fails_leaves_every_file_as_it_was() {
    let mut f = folder();
    fail(&mut f);
    let items = look(&mut f);
    let before = disk(&f.root);
    let all: Vec<usize> = ["wrong 1", "shop__total", "Cart.Total", "Cart.Draws"]
        .iter()
        .map(|n| index(&items, n))
        .collect();
    let steps = f.ide.accept_snapshots(&all).unwrap().steps.len();
    assert_eq!(steps, 7);
    for step in 0..steps {
        f.ide
            .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
                if !rollback && index == step {
                    Fault::Fail("no space left (injected)".into())
                } else {
                    Fault::None
                }
            })));
        let change = f.ide.accept_snapshots(&all).unwrap();
        f.ide.apply_snapshot_change(&change).unwrap();
        settled(&mut f);
        assert_eq!(disk(&f.root), before, "step {step}");
        f.ide.set_proposal_fault_hook(None);
        look(&mut f);
    }
}

#[test]
fn what_changed_since_it_was_read_is_never_overwritten() {
    let mut f = folder();
    let items = look(&mut f);
    let total = index(&items, "Cart.Total");
    // After it was shown, before the yes.
    let change = f.ide.accept_snapshots(&[total]).unwrap();
    f.write(VERIFY, "written by someone else\n");
    assert!(f.ide.apply_snapshot_change(&change).is_err());
    let why = f.ide.accept_snapshots(&[total]).unwrap_err();
    assert!(why.contains("changed since it was read"), "{why}");
    let text = |f: &Fixture| fs::read_to_string(f.root.join(VERIFY)).unwrap();
    assert_eq!(text(&f), "written by someone else\n");

    // Open with changes that are not saved.
    let items = look(&mut f);
    let doc = f.ide.open_file(&f.root.join(VERIFY)).unwrap();
    f.ide.edit(doc, EditCommand::Insert("mine".into()));
    let total = index(&items, "Cart.Total");
    assert!(f.ide.accept_snapshots(&[total]).is_err());

    // Nor does undo take back more than what was accepted.
    let fresh = index(&items, "Cart.New");
    let change = f.ide.accept_snapshots(&[fresh]).unwrap();
    f.ide.apply_snapshot_change(&change).unwrap();
    settled(&mut f);
    f.write("app/shop/Cart.New.verified.txt", "edited after\n");
    f.ide.undo_snapshot_change().unwrap();
    settled(&mut f);
    let kept = fs::read_to_string(f.root.join("app/shop/Cart.New.verified.txt")).unwrap();
    assert_eq!(kept, "edited after\n");

    // What is not waiting cannot be accepted.
    let items = look(&mut f);
    for name in ["line 1", "adds 1"] {
        assert!(f.ide.accept_snapshots(&[index(&items, name)]).is_err());
    }
}

#[test]
fn a_new_value_that_is_turned_down_is_deleted_and_can_come_back() {
    let mut f = folder();
    fail(&mut f);
    let items = look(&mut f);
    let before = disk(&f.root);
    let some = [index(&items, "Cart.Draws"), index(&items, "shop__total")];
    let change = f.ide.reject_snapshots(&some).unwrap();
    f.ide.apply_snapshot_change(&change).unwrap();
    settled(&mut f);
    let after = disk(&f.root);
    assert_eq!(after.len(), before.len() - 2);
    assert_eq!(after[PICTURE], before[PICTURE]);
    assert_eq!(after[INSTA], before[INSTA]);
    f.ide.undo_snapshot_change().unwrap();
    settled(&mut f);
    assert_eq!(disk(&f.root), before);
    let items = look(&mut f);
    let printed = index(&items, "wrong 1");
    assert!(
        f.ide.reject_snapshots(&[printed]).is_err(),
        "no file holds it"
    );
}

#[test]
fn pictures_are_compared_exactly_unless_a_person_allows_more() {
    let mut f = folder();
    let items = look(&mut f);
    let item = items[index(&items, "Cart.Draws")].clone();
    let mut with = |leeway: Leeway| {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < end, "the pictures are not drawn");
            if let Some(found) = f.ide.snapshot_pictures(&item, &leeway) {
                let d = found.clone().unwrap().difference.unwrap();
                return (d.pixels, d.different, d.left_out, d.largest);
            }
            f.ide.poll(Instant::now());
            f.ide.wait_for_background(Duration::from_millis(5));
        }
    };
    let leeway = |channel, ignored: &[[u32; 4]]| Leeway {
        channel,
        ignored: ignored.to_vec(),
    };
    assert_eq!(with(Leeway::default()), (8, 1, 0, 10));
    assert_eq!(with(leeway(9, &[])), (8, 1, 0, 10));
    assert_eq!(with(leeway(10, &[])), (8, 0, 1, 10));
    assert_eq!(with(leeway(0, &[[0, 0, 1, 1]])), (8, 0, 1, 0));
    assert_eq!(with(leeway(0, &[[1, 0, 4, 2]])), (8, 1, 0, 10));

    // Another size, and a file that is no picture.
    fs::write(f.root.join("app/shop/Cart.Draws.received.bmp"), "no").unwrap();
    let items = look(&mut f);
    let item = items[index(&items, "Cart.Draws")].clone();
    let none = Leeway::default();
    let end = Instant::now() + Duration::from_secs(20);
    while f.ide.snapshot_pictures(&item, &none).is_none() {
        assert!(Instant::now() < end);
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    }
    let found = f.ide.snapshot_pictures(&item, &none).unwrap();
    assert!(found.as_ref().unwrap_err().contains("cannot be drawn"));
}

#[cfg(unix)]
#[test]
fn a_link_leads_nowhere_else() {
    let mut f = folder();
    let outside = f._dir.path().join("secret.txt");
    fs::write(&outside, "secret").unwrap();
    let received = f.root.join("app/shop/Cart.Total.received.txt");
    fs::remove_file(&received).unwrap();
    std::os::unix::fs::symlink(&outside, &received).unwrap();
    let away = f._dir.path().join("away");
    fs::create_dir_all(&away).unwrap();
    fs::write(away.join("far.snap.new"), insta("", 9)).unwrap();
    f.write("app/shop/lib/a.rs", "");
    std::os::unix::fs::symlink(&away, f.root.join("app/shop/lib/snapshots")).unwrap();
    // An expected value that is a link.
    fs::remove_file(f.root.join(PICTURE)).unwrap();
    std::os::unix::fs::symlink(&outside, f.root.join(PICTURE)).unwrap();
    let items = look(&mut f);
    assert!(
        !items
            .iter()
            .any(|i| i.name == "far" || i.name == "Cart.Draws")
    );
    assert!(items[index(&items, "Cart.Total")].waiting().is_none());
    let notes = &f.ide.snapshots().unwrap().notes;
    assert!(notes.iter().any(|n| n.contains("links to other files")));
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
}

/// Figures for the ledger: `cargo test … -- --ignored --nocapture`.
#[test]
#[ignore = "measures"]
fn what_a_look_costs() {
    use std::fmt::Write as _;
    let mut f = fixture(true);
    for n in 0..1_000 {
        let text: String = (0..40).fold(String::new(), |mut s, i| {
            writeln!(s, "line {i} of {n}").unwrap();
            s
        });
        f.write(&format!("app/shop/v{}/T.N{n}.verified.txt", n % 20), &text);
        if n % 10 == 0 {
            let new = text.replace("line 7 ", "line seven ");
            f.write(&format!("app/shop/v{}/T.N{n}.received.txt", n % 20), &new);
        }
    }
    for n in 0..500 {
        let mut text = "// Jest Snapshot v1, https://jestjs.io/docs/snapshot-testing\n".to_owned();
        for i in 0..20 {
            write!(
                text,
                "\nexports[`case {i} 1`] = `\n{{\n  \"n\": {i},\n}}\n`;\n"
            )
            .unwrap();
        }
        f.write(&format!("app/shop/j/__snapshots__/a{n}.spect.snap"), &text);
    }
    f.restart(true);
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    let first = Instant::now();
    let items = look(&mut f);
    println!(
        "{} snapshots, first look {:?}",
        items.len(),
        first.elapsed()
    );
    let again = Instant::now();
    f.ide.read_snapshots();
    while f.ide.reading_snapshots() {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(1));
    }
    println!("read again {:?}", again.elapsed());
    let idle = Instant::now();
    for n in 0..100 {
        f.ide
            .look_at_snapshots(Instant::now() + Duration::from_secs(5 * n));
    }
    println!("asking whether anything changed {:?}", idle.elapsed() / 100);
    let all: Vec<usize> = (0..items.len())
        .filter(|i| items[*i].waiting().is_some())
        .collect();
    let accept = Instant::now();
    let change = f.ide.accept_snapshots(&all).unwrap();
    f.ide.apply_snapshot_change(&change).unwrap();
    settled(&mut f);
    println!("{} accepted in {:?}", all.len(), accept.elapsed());
}
