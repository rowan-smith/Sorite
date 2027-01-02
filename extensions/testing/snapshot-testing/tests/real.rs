//! Against what the tools really wrote: insta 1, Jest 30.5, Vitest 5.1 and
//! syrupy 8. `old` is what a first run kept, `new` what the tool itself
//! made of it when it was told to accept the values of a second run.

use ide_snapshots::printed::{New, mismatches, new_value};
use ide_snapshots::{Tool, insta, jest, names, same_data, syrupy};

fn real(path: &str) -> String {
    let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/real");
    std::fs::read_to_string(at.join(path))
        .unwrap()
        .replace("\r\n", "\n")
}

#[test]
fn a_pending_insta_file_becomes_what_insta_itself_writes() {
    let pending = real("insta/receipt.snap.new");
    let read = insta::read(&pending).unwrap();
    assert_eq!(read.source.as_deref(), Some("src/lib.rs"));
    assert_eq!((read.line, read.binary), (Some(6), false));
    assert!(read.expression.unwrap().contains("env::var(\"N\")"));
    assert_eq!(read.body, "items: 5\ntotal: 15\n\nthanks");
    let old = real("insta/receipt.snap");
    assert_eq!(
        insta::read(&old).unwrap().body,
        "items: 2\ntotal: 6\n\nthanks"
    );
    assert_eq!(
        insta::accepted(&pending).unwrap(),
        real("insta/receipt.accepted.snap")
    );
    // Once for each assertion, however often it ran.
    let inline = insta::inline(&real("insta/lib.rs.pending-snap"));
    assert_eq!(inline.len(), 1);
    assert_eq!((inline[0].line, inline[0].old.as_str()), (10, "old"));
    assert_eq!(inline[0].new, "items: 1\ntotal: 3\n\nthanks");
    assert!(insta::inline("{\"line\":3,\"new\":null,\"old\":null}\nno json").is_empty());
    assert!(insta::read("no head").is_none());
}

/// Accept every printed value and compare with the tool's own update.
fn accepts_as_the_tool(folder: &str, tool: Tool, names_: &[&str]) {
    let old = real(&format!("{folder}/old.snap"));
    let new = real(&format!("{folder}/new.snap"));
    let printed = real(&format!("{folder}/printed.txt"));
    assert_eq!(jest::tool(&old), tool);
    let (entries, unread) = jest::read(&old);
    assert_eq!((entries.len(), unread), (3, 0));
    let mut found: Vec<&str> = Vec::new();
    let mut values = Vec::new();
    for m in mismatches(&printed) {
        let entry = entries.iter().find(|e| m.is_of(&e.name)).unwrap();
        let New::Value(value) = m.new_value(&entry.value) else {
            panic!("{} does not fit", m.name);
        };
        // Once it is accepted, the same print says that it is there.
        assert_eq!(m.new_value(&value), New::There, "{}", m.name);
        // With another expected value nothing is made up.
        let other = entry.value.replacen('2', "7", 1);
        assert_eq!(m.new_value(&other), New::Unfit, "{}", m.name);
        found.push(&entry.name);
        values.push((entry.at.clone(), value));
    }
    assert_eq!(found, names_);
    let values = values.iter().map(|(at, v)| (at.clone(), v.as_str()));
    let made = jest::with_values(&old, values.collect());
    if tool == Tool::Vitest {
        // A test ends at its first mismatch there: the value after it was
        // not compared, and the next run says so.
        assert_eq!(made, new.replace("text 1`] = `5`", "text 1`] = `2`"));
    } else {
        assert_eq!(made, new);
    }
    // A file with the other line ends keeps them.
    let windows = old.replace('\n', "\r\n");
    let (theirs, _) = jest::read(&windows);
    assert_eq!(theirs[0].value, entries[0].value);
    let first = (theirs[0].at.clone(), "\na\nb\n");
    let made = jest::with_values(&windows, vec![first]);
    assert!(!made.replace("\r\n", "").contains('\n'));
}

#[test]
fn what_jest_printed_makes_the_file_that_jest_makes() {
    let names = ["cart prints `it` 1", "cart text: named 1", "cart text 1"];
    accepts_as_the_tool("jest", Tool::Jest, &names);
}

#[test]
fn what_vitest_printed_makes_the_file_that_vitest_makes() {
    let names = ["cart > prints `it` 1", "cart > text > named 1"];
    accepts_as_the_tool("vitest", Tool::Vitest, &names);
}

#[test]
fn what_was_not_printed_whole_is_not_offered() {
    let text = real("jest/printed.txt");
    let old = real("jest/old.snap");
    let (entries, _) = jest::read(&old);
    let value = &entries[0].value;
    for cut in [200, 300, 420] {
        let m = mismatches(&text[..cut]);
        assert_eq!(m[0].new_value(value), New::Unfit, "{cut}");
    }
    let odd = [
        "Snapshot name: `cart prints `it` 1`",
        "Snapshot name: `cart prints `it` 1`\n\n+ Received\n\n@@ -9999999,2 +1,1 @@\n- a\n",
        "Snapshot name: `cart prints `it` 1`\n\n+ Received\n\n@@ -0,0 +0,0 @@\n",
        "Snapshot name: `cart prints `it` 1`\n\nSnapshot: a\nReceived: b\nc",
    ];
    for text in odd {
        assert_eq!(mismatches(text)[0].new_value(value), New::Unfit, "{text}");
    }
    // Cut where it could have been whole.
    let whole = "Snapshot name: `a 1`\n\nSnapshot: 2\nReceived: 55\n    at x";
    assert_eq!(mismatches(whole)[0].new_value("2"), New::Value("55".into()));
    for end in [5, 6] {
        let cut = &whole[..whole.len() - end];
        assert_eq!(mismatches(cut)[0].new_value("2"), New::Unfit);
    }
    let twice = format!("Snapshot `a 1` mismatched\n    at y\n\n{whole}");
    assert_eq!(new_value(&twice, "a 1", "2"), Some(New::Value("55".into())));
    assert_eq!(new_value(&twice, "a 2", "2"), None);
    assert!(mismatches("Error: expected 4 to be 5").is_empty());
}

#[test]
fn lines_that_are_added_or_removed_at_an_end_fit_too() {
    let head = "Snapshot name: `a 1`\n\n- Snapshot\n+ Received\n\n";
    let new = |old: &str, lines: &str| {
        let text = format!("{head}{lines}\n    at Object.x (/a.js:1:1)");
        mismatches(&text)[0].new_value(old)
    };
    let value = |v: &str| New::Value(v.to_owned());
    assert_eq!(new("\na\nb\n", "  a\n  b\n+ c"), value("\na\nb\nc\n"));
    assert_eq!(new("\na\nb\n", "- a\n  b"), value("b"));
    assert_eq!(new("\na\n\nb\n", "  a\n\n- b\n+ c"), value("\na\n\nc\n"));
    assert_eq!(new("\n\"a\nb\"\n", "  a\n- b\n+"), value("\n\"a\n\"\n"));
    // Nothing differs in it: then it does not say what the new value is.
    assert_eq!(new("\na\nb\n", "  a\n  b"), New::Unfit);
    let red = format!("{head}\u{1b}[31m- a\u{1b}[39m\n\u{1b}[32m+ b\u{1b}[39m\n ❯ a.js:1:1");
    assert_eq!(mismatches(&red)[0].new_value("a"), value("b"));
}

#[test]
fn a_value_in_backticks_says_what_javascript_would_read() {
    let file = "exports[`a \\` 1`] = `x \\\\ \\${y} $z`;\n\nexports[`b 1`] = `${run()}`;\n";
    let (entries, unread) = jest::read(file);
    assert_eq!((entries.len(), unread), (1, 1));
    assert_eq!(entries[0].name, "a ` 1");
    assert_eq!(entries[0].value, "x \\ ${y} $z");
    let same = vec![(entries[0].at.clone(), entries[0].value.as_str())];
    assert_eq!(jest::with_values(file, same), file);
    assert_eq!(jest::read("exports[`open").1, 1);
}

#[test]
fn syrupy_values_are_read_without_their_margin() {
    let entries = syrupy::read(&real("syrupy/cart.ambr"));
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["test_cart", "test_text", "test_text[named]"]);
    assert_eq!(entries[1].value, "'''\none\ntwo 2\n  three\n'''");
    assert_eq!(entries[2].value, "2");
}

#[test]
fn a_snapshot_finds_its_test() {
    let of = |tool, name: &str, tests: &[&str]| names::test_of(tool, name, tests);
    let js = ["cart > text", "cart > text more", "cart"];
    assert_eq!(of(Tool::Jest, "cart text: named 1", &js), Some(0));
    assert_eq!(of(Tool::Jest, "cart text more 12", &js), Some(1));
    assert_eq!(of(Tool::Jest, "cart texts 1", &js), None);
    assert_eq!(of(Tool::Vitest, "cart > text > named 1", &js), Some(0));
    let rust = ["tests::prints_a_receipt", "tests::test_total", "total_2"];
    assert_eq!(
        of(Tool::Insta, "shop__tests__prints_a_receipt-2", &rust),
        Some(0)
    );
    assert_eq!(of(Tool::Insta, "shop__tests__total", &rust), Some(1));
    assert_eq!(of(Tool::Insta, "shop__tests__cart", &rust), None);
    let net = ["Shop.CartTests.Sized", "Shop.CartTests.Sized_twice"];
    assert_eq!(of(Tool::Verify, "CartTests.Sized_n=1", &net), Some(0));
    assert_eq!(of(Tool::Verify, "CartTests.Sized_twice_n=1", &net), Some(1));
    assert_eq!(of(Tool::Verify, "CartTests.Size", &net), None);
    let py = ["TestCart::test_total", "test_total"];
    assert_eq!(of(Tool::Syrupy, "test_total[named]", &py), Some(1));
    assert_eq!(of(Tool::Syrupy, "TestCart.test_total.1", &py), Some(0));
    let pictures = ["cart > drawsIt"];
    let name = "cart-test-js-cart-draws-it-1-snap";
    assert_eq!(of(Tool::JestImages, name, &pictures), Some(0));
}

#[test]
fn verify_names_a_received_and_a_verified_file() {
    let pair = |f: &str| names::verify_pair(f);
    let both = Some(("A.B.verified.txt".into(), "A.B.received.txt".into()));
    assert_eq!(pair("A.B.received.txt"), both);
    assert_eq!(pair("A.B.verified.txt"), both);
    assert_eq!(pair("A.B.txt"), None);
    assert_eq!(pair(".received.txt"), None);
    assert_eq!(pair("mail.received.by.txt"), None);
}

#[test]
fn the_same_data_written_in_another_way_is_named() {
    assert!(same_data(
        "{\"a\":1,\"b\":2}",
        "{\n  \"b\": 2,\n  \"a\": 1\n}"
    ));
    assert!(!same_data("{\"a\":1}", "{\"a\":2}"));
    assert!(!same_data("{\"a\":1}", "{\"a\":1}"), "nothing differs");
    assert!(!same_data("[1, 2]", "[2, 1]"));
    assert!(!same_data("[9007199254740993.0]", "[9007199254740992.0]"));
    assert!(!same_data("2", " 2"), "no data, a text");
}
