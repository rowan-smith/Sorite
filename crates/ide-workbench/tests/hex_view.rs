//! What a tab that shows a file as bytes does (P4E-058). No window.

use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::hex_view::tools::compare::{Change, Comparison};
use ide_core::hex_view::{BytesId, EXTENSION};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::hex_view::{
    Copy, HexPage, Kind, MAX_COPY, Move, change, digits, next_change, offset, place, readings, said,
};

fn page(size: u64) -> HexPage {
    let mut page = HexPage::default();
    page.fit(16, 10, size);
    page
}

#[test]
fn the_cursor_stays_in_the_file_and_in_view() {
    let size = 1_005;
    let mut p = page(size);
    for (to, at) in [
        (Move::Left, 0),
        (Move::Up, 0),
        (Move::Right, 1),
        (Move::Down, 17),
        (Move::Home, 16),
        (Move::End, 31),
        (Move::PageDown, 31 + 144),
        (Move::PageUp, 31),
        (Move::PageUp, 15),
        (Move::Last, 1_004),
        (Move::Right, 1_004),
        (Move::Down, 1_004),
        (Move::PageDown, 1_004),
        (Move::End, 1_004),
        (Move::First, 0),
    ] {
        p.go(to, false, size);
        assert_eq!(p.cursor, at, "{to:?}");
        let (from, end) = p.in_view();
        assert!((from..end).contains(&p.cursor), "{to:?}");
        assert!(!p.has_selection());
    }
    p.scroll_to(u64::MAX, size);
    assert_eq!(p.top, 53, "the last row is the lowest");
    // Nothing to be in: nothing to fall over.
    let mut p = page(0);
    for to in [Move::Right, Move::Last, Move::PageDown, Move::End, Move::Up] {
        p.go(to, true, 0);
        assert_eq!((p.cursor, p.top), (0, 0));
    }
}

#[test]
fn places_in_a_huge_file_are_exact() {
    let size = 5_000_000_000_001;
    let mut p = page(size);
    p.go(Move::Last, false, size);
    assert_eq!(p.cursor, size - 1);
    p.go(Move::Up, false, size);
    assert_eq!(p.cursor, size - 17);
    p.select(4_999_999_999_990, 3, size);
    assert_eq!(p.selected(), (4_999_999_999_990, 4_999_999_999_993));
    assert_eq!(digits(size), 12);
    assert_eq!((digits(0), digits(1), digits(1 << 32)), (8, 8, 8));
    assert_eq!(digits((1 << 32) + 1), 10);
    assert_eq!(digits(u64::MAX), 16);
}

#[test]
fn a_selection_grows_from_where_it_began() {
    let mut p = page(1_000);
    p.put(100, false, 1_000);
    p.go(Move::Right, true, 1_000);
    p.go(Move::Right, true, 1_000);
    assert_eq!(p.selected(), (100, 103));
    p.put(90, true, 1_000);
    assert_eq!(p.selected(), (90, 101));
    p.go(Move::Left, false, 1_000);
    assert_eq!(p.selected(), (89, 90));
    p.select_all(1_000);
    assert_eq!(p.selected(), (0, 1_000));
    // Another width keeps the bytes that are at the top.
    p.scroll_to(20, 1_000);
    p.fit(8, 10, 1_000);
    assert_eq!(p.in_view().0, 320);
}

#[test]
fn an_offset_is_read_in_each_way_it_is_written() {
    let at = |text| offset(text, 100, 5_000);
    assert_eq!(at("0x1F"), Ok(31));
    assert_eq!(at("1f"), Ok(31));
    assert_eq!(at("31"), Ok(31));
    assert_eq!(at(" 0x0000_0010 "), Ok(16));
    assert_eq!(at("+0x10"), Ok(116));
    assert_eq!(at("-100"), Ok(0));
    for wrong in [
        "",
        "+",
        "x",
        "0x",
        "-101",
        "5000",
        "99999999999999999999999",
    ] {
        assert!(at(wrong).is_err(), "{wrong}");
    }
    assert_eq!(at("5000").unwrap_err(), "The file ends at 0x1387 (4999).");
    assert_eq!(offset("0x100000001", 0, 1 << 40), Ok((1 << 32) + 1));
}

struct Shown {
    ide: Ide,
    id: BytesId,
    _dir: tempfile::TempDir,
}

fn show(bytes: &[u8]) -> Shown {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("shop");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("app.bin"), bytes).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    let id = ide.open_bytes(&root.join("app.bin")).unwrap();
    ide.want_bytes(id, 0, 1_000);
    let end = Instant::now() + Duration::from_secs(20);
    while ide.bytes(id).unwrap().is_reading() {
        assert!(Instant::now() < end, "it is not read");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
    Shown { ide, id, _dir: dir }
}

#[test]
fn bytes_are_copied_said_and_read_as_numbers() {
    let s = show(b"\x7FELF\x02\x01\x00\xFFhello");
    let file = s.ide.bytes(s.id).unwrap();
    let mut p = page(file.size());
    assert_eq!(place(&p, file), "Offset 0x0 (0), byte 0x7F (127)");
    p.select(0, 4, file.size());
    assert_eq!(place(&p, file), "Offset 0x0 (0), 4 bytes selected");
    for (what, text) in [
        (Copy::Hex, "7F 45 4C 46"),
        (Copy::Text, "\x7FELF"),
        (Copy::Array, "{ 0x7F, 0x45, 0x4C, 0x46 }"),
        (Copy::Offset, "0x0"),
    ] {
        p.copy(what);
        assert_eq!(p.copied(file).as_deref(), Some(text));
        assert_eq!(p.copied(file), None, "once");
    }
    p.select(6, 2, file.size());
    p.copy(Copy::Text);
    assert_eq!(p.copied(file).as_deref(), Some("\u{FFFD}\u{FFFD}"));
    assert_eq!(said(file, 0, 8), "0x0: 7F 45 4C 46 02 01 00 FF, ·ELF····");
    let number = |p: &HexPage, name: &str| {
        let all = readings(p, file).into_iter();
        all.filter(|r| r.name == name).map(|r| r.value).next()
    };
    p.put(4, false, file.size());
    assert_eq!(number(&p, "unsigned 16").as_deref(), Some("258"));
    p.big = true;
    assert_eq!(number(&p, "unsigned 16").as_deref(), Some("513"));
    p.go(Move::Last, false, file.size());
    assert_eq!(number(&p, "unsigned 16"), None);
}

#[test]
fn a_copy_waits_for_its_bytes_and_has_a_limit() {
    let size = 3 * MAX_COPY;
    let s = show(&vec![1; size as usize]);
    let file = s.ide.bytes(s.id).unwrap();
    let mut p = page(size);
    p.select_all(size);
    p.copy(Copy::Hex);
    assert!(p.copying.is_none());
    let why = p.problem.clone().unwrap();
    assert_eq!(why, "At most 1.0 MiB are copied at once.");
    p.select(MAX_COPY, 20, size);
    p.copy(Copy::Hex);
    assert_eq!(p.copied(file), None, "they are not read yet");
    assert!(p.copying.is_some());
}

#[test]
fn a_search_goes_on_after_what_it_found() {
    let mut p = page(1_000);
    assert!(p.pattern().is_err(), "nothing was typed");
    p.find = "7f 4?".into();
    assert_eq!(p.pattern().unwrap().len(), 2);
    p.kind = Kind::Text;
    assert_eq!(p.pattern().unwrap().len(), 5);
    p.kind = Kind::Utf16;
    assert_eq!(p.pattern().unwrap().len(), 10);
    p.put(40, false, 1_000);
    assert_eq!(p.search_from(false, 1_000), 40);
    (p.shown_found, _) = (Some(50), p.select(50, 2, 1_000));
    assert_eq!(p.search_from(false, 1_000), 51);
    assert_eq!(p.search_from(true, 1_000), 50);
    p.put(7, false, 1_000);
    assert_eq!(p.search_from(false, 1_000), 7);
}

#[test]
fn differences_are_named_and_gone_through() {
    let of = |old: std::ops::Range<u64>, new: std::ops::Range<u64>| Change { old, new };
    let c = Comparison {
        changes: vec![
            of(10..11, 10..11),
            of(20..24, 20..20),
            of(50..50, 46..49),
            of(60..62, 59..66),
        ],
        rough: false,
    };
    let all: Vec<String> = (0..4).filter_map(|n| change(&c, n)).collect();
    assert_eq!(
        all,
        [
            "1 of 4: 1 byte changed",
            "2 of 4: 4 bytes only here",
            "3 of 4: 3 bytes only in the other file",
            "4 of 4: 2 bytes here, 7 bytes there",
        ]
    );
    assert_eq!(next_change(&c, 0, false), Some(0));
    assert_eq!(next_change(&c, 10, false), Some(1));
    assert_eq!(next_change(&c, 60, false), Some(0), "round");
    assert_eq!(next_change(&c, 60, true), Some(2));
    assert_eq!(next_change(&c, 10, true), Some(3), "round");
    assert_eq!(next_change(&Comparison::default(), 0, false), None);
}
