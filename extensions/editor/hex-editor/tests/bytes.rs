//! P4E-058: finding, reading and comparing bytes, against the plain way of
//! doing each of them.

use std::cell::Cell;
use std::io::{self, Cursor, Read, Seek, SeekFrom};

use ide_hex::Failure;
use ide_hex::compare::{Comparison, MAX_DIFFERENCES, compare};
use ide_hex::find::{MAX_PATTERN, Pattern, backward, forward};
use ide_hex::numbers;

/// Numbers that look random and are the same in each run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below.max(1) as u64) as usize
    }

    fn bytes(&mut self, len: usize, kinds: usize) -> Vec<u8> {
        (0..len).map(|_| self.roll(kinds) as u8).collect()
    }
}

const PART: usize = 256 * 1024;

fn find(data: &[u8], pattern: &Pattern, from: u64) -> Option<u64> {
    forward(&mut Cursor::new(data), pattern, from, &mut |_| true).unwrap()
}

fn find_back(data: &[u8], pattern: &Pattern, before: u64) -> Option<u64> {
    backward(&mut Cursor::new(data), pattern, before, &mut |_| true).unwrap()
}

#[test]
fn a_pattern_says_what_is_wrong_with_it() {
    assert_eq!(Pattern::hex("7F 45 4c,46").unwrap().len(), 4);
    assert_eq!(Pattern::hex("0x7f45"), Pattern::hex("7f 45"));
    assert_eq!(Pattern::text("aé", false).unwrap().len(), 3);
    assert_eq!(Pattern::text("aé", true).unwrap().len(), 4);
    for (text, why) in [
        ("", "There is nothing to look for."),
        ("7f 4", "Each byte needs two digits."),
        ("7g", "`g` is no hexadecimal digit."),
        ("?? ??", "At least one digit must be known."),
    ] {
        assert_eq!(Pattern::hex(text).unwrap_err(), why);
    }
    assert!(Pattern::hex(&"00".repeat(MAX_PATTERN)).is_ok());
    assert!(Pattern::hex(&"00".repeat(MAX_PATTERN + 1)).is_err());
    assert!(Pattern::text(&"a".repeat(MAX_PATTERN + 1), false).is_err());
}

#[test]
fn bytes_are_found_wherever_the_parts_end() {
    let wanted = [1, 2, 3, 4, 5];
    let pattern = Pattern::hex("01 02 03 04 05").unwrap();
    for at in [
        0,
        1,
        PART - 5,
        PART - 4,
        PART - 1,
        PART,
        PART + 1,
        2 * PART - 2,
    ] {
        let mut data = vec![0; 2 * PART + 100];
        data[at..at + 5].copy_from_slice(&wanted);
        let at = at as u64;
        assert_eq!(find(&data, &pattern, 0), Some(at));
        assert_eq!(find(&data, &pattern, at), Some(at));
        assert_eq!(find(&data, &pattern, at + 1), None);
        assert_eq!(find_back(&data, &pattern, data.len() as u64), Some(at));
        assert_eq!(find_back(&data, &pattern, at + 1), Some(at));
        assert_eq!(find_back(&data, &pattern, at), None);
    }
    assert_eq!(find(b"", &pattern, 0), None);
    assert_eq!(find(&wanted[..4], &pattern, 0), None);
    assert_eq!(find(&wanted, &pattern, 999), None);
}

#[test]
fn finding_agrees_with_looking_at_every_place() {
    let mut dice = Dice(7);
    for _ in 0..300 {
        let len = dice.roll(200);
        let data = dice.bytes(len, 3);
        let digits = ["00", "01", "02", "0?", "?1", "??"];
        let n = 1 + dice.roll(4);
        let text: Vec<&str> = (0..n).map(|_| digits[dice.roll(6)]).collect();
        let Ok(pattern) = Pattern::hex(&text.join(" ")) else {
            continue;
        };
        let fits = |at: usize| {
            at + n <= data.len()
                && (text.iter().zip(&data[at..])).all(|(d, b)| {
                    let b = format!("{b:02x}");
                    d.chars().zip(b.chars()).all(|(d, b)| d == '?' || d == b)
                })
        };
        let from = dice.roll(len + 2);
        let first = (from..len).find(|at| fits(*at)).map(|a| a as u64);
        let last = (0..from).rev().find(|at| fits(*at)).map(|a| a as u64);
        assert_eq!(find(&data, &pattern, from as u64), first, "{text:?} {from}");
        assert_eq!(
            find_back(&data, &pattern, from as u64),
            last,
            "{text:?} {from}"
        );
    }
}

/// A file with nothing in it, far larger than any memory, with a mark.
struct Sparse {
    len: u64,
    mark: (u64, &'static [u8]),
    at: u64,
    read: Cell<u64>,
}

impl Read for Sparse {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = (self.len.saturating_sub(self.at)).min(out.len() as u64) as usize;
        out[..n].fill(0);
        for (i, b) in self.mark.1.iter().enumerate() {
            let place = self.mark.0 + i as u64;
            if (self.at..self.at + n as u64).contains(&place) {
                out[(place - self.at) as usize] = *b;
            }
        }
        self.at += n as u64;
        self.read.set(self.read.get() + n as u64);
        Ok(n)
    }
}

impl Seek for Sparse {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let SeekFrom::Start(at) = to else {
            unreachable!()
        };
        self.at = at;
        Ok(at)
    }
}

#[test]
fn places_beyond_four_gigabytes_are_right() {
    let at = 6_000_000_123;
    let mut file = Sparse {
        len: 6_100_000_000,
        mark: (at, b"SORITE"),
        at: 0,
        read: Cell::new(0),
    };
    let pattern = Pattern::text("SORITE", false).unwrap();
    let from = at - 1_000_000;
    let found = forward(&mut file, &pattern, from, &mut |_| true).unwrap();
    assert_eq!(found, Some(at));
    assert!(
        file.read.get() < 2_000_000,
        "only what was asked for is read"
    );
    let end = file.len;
    let found = backward(&mut file, &pattern, end, &mut |at| at > 5_900_000_000);
    assert_eq!(found.unwrap(), Some(at));
}

#[test]
fn work_ends_when_it_is_told_to() {
    let data = vec![0; 4 * PART];
    let pattern = Pattern::hex("01").unwrap();
    let mut asked = 0;
    let mut told = |_| {
        asked += 1;
        asked < 3
    };
    let found = forward(&mut Cursor::new(&data), &pattern, 0, &mut told);
    assert!(matches!(found, Err(Failure::Cancelled)));
    assert_eq!(asked, 3);
    let (mut a, mut b) = (Cursor::new(&data), Cursor::new(&data[1..]));
    let (al, bl) = (data.len() as u64, data.len() as u64 - 1);
    let stopped = compare((&mut a, al), (&mut b, bl), &mut |_| false);
    assert!(matches!(stopped, Err(Failure::Cancelled)));
}

fn value(bytes: &[u8], big: bool, name: &str) -> Option<String> {
    let all = numbers::read(bytes, big).into_iter();
    all.filter(|r| r.name == name).map(|r| r.value).next()
}

#[test]
fn bytes_are_read_as_numbers_in_both_orders() {
    let bytes = [0xFF, 0xFE, 0, 0, 0, 0, 0, 0x80];
    let get = |big, name| value(&bytes, big, name).unwrap();
    assert_eq!(get(false, "unsigned 8"), "255");
    assert_eq!(get(false, "signed 8"), "-1");
    assert_eq!(get(false, "unsigned 16"), "65279");
    assert_eq!(get(true, "unsigned 16"), "65534");
    assert_eq!(get(true, "signed 16"), "-2");
    assert_eq!(get(false, "unsigned 32"), "65279");
    assert_eq!(get(false, "signed 64"), "-9223372036854710529");
    assert_eq!(
        value(&1.5_f32.to_le_bytes(), false, "float 32").unwrap(),
        "1.5"
    );
    assert_eq!(
        value(&1e300_f64.to_be_bytes(), true, "float 64").unwrap(),
        "1e300"
    );
    // Short of bytes: what does not fit is left out.
    assert_eq!(value(&bytes[..3], false, "unsigned 32"), None);
    assert!(numbers::read(&[], false).is_empty());
    assert_eq!(
        value(&[0xE5, 0x8E, 0x26], false, "LEB128").unwrap(),
        "624485"
    );
    let most = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 1];
    let max = u64::MAX.to_string();
    assert_eq!(value(&most, false, "LEB128").unwrap(), max);
    let mut more = most;
    more[9] = 2;
    assert_eq!(value(&more, false, "LEB128"), None, "it does not fit");
    assert_eq!(value("é!".as_bytes(), false, "UTF-8").unwrap(), "é  U+00E9");
    assert_eq!(value(b"\n", false, "UTF-8").unwrap(), "U+000A");
    assert_eq!(value(&[0x80], false, "UTF-8"), None);
}

fn differ(old: &[u8], new: &[u8]) -> Comparison {
    let of = (&mut Cursor::new(old), old.len() as u64);
    let to = (&mut Cursor::new(new), new.len() as u64);
    compare(of, to, &mut |_| true).unwrap()
}

/// The new file, made of the old one and the differences.
fn applied(old: &[u8], new: &[u8], c: &Comparison) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    for change in &c.changes {
        out.extend_from_slice(&old[at as usize..change.old.start as usize]);
        assert_eq!(
            out.len() as u64,
            change.new.start,
            "equal parts are as long"
        );
        out.extend_from_slice(&new[change.new.start as usize..change.new.end as usize]);
        at = change.old.end;
    }
    out.extend_from_slice(&old[at as usize..]);
    out
}

#[test]
fn what_is_outside_of_the_differences_is_equal() {
    let mut dice = Dice(11);
    for round in 0..400 {
        let kinds = [2, 256][round % 2];
        let len = dice.roll(3_000);
        let old = dice.bytes(len, kinds);
        let mut new = old.clone();
        for _ in 0..dice.roll(5) {
            let at = dice.roll(new.len() + 1);
            let end = (at + dice.roll(60)).min(new.len());
            let len = dice.roll(60);
            let other = dice.bytes(len, kinds);
            new.splice(at..end, other);
        }
        let c = differ(&old, &new);
        assert_eq!(applied(&old, &new, &c), new, "round {round}");
        assert!(!c.rough);
    }
    let same = vec![9; 10_000];
    assert!(differ(&same, &same).changes.is_empty());
    assert!(differ(b"", b"").changes.is_empty());
}

#[test]
fn bytes_that_only_moved_are_no_difference() {
    let mut dice = Dice(3);
    let old = dice.bytes(600_000, 256);
    let mut new = old.clone();
    new.splice(400_000..400_000, [1, 2, 3]);
    new.splice(300_000..300_010, []);
    new.splice(10..10, [7; 20]);
    let c = differ(&old, &new);
    assert_eq!(c.changes.len(), 3, "{:?}", c.changes);
    assert_eq!(applied(&old, &new, &c), new);
    let of = |r: &std::ops::Range<u64>| r.end - r.start;
    let changed: u64 = c.changes.iter().map(|c| of(&c.old) + of(&c.new)).sum();
    assert!(changed < 50, "{changed}");
}

#[test]
fn a_place_in_one_file_is_known_in_the_other() {
    let old = [vec![1; 100], vec![2; 100], vec![3; 100]].concat();
    let mut new = old.clone();
    new.splice(100..110, [9; 4]);
    let c = differ(&old, &new);
    assert_eq!(c.changes.len(), 1);
    let change = c.changes[0].clone();
    assert_eq!(c.place(50), 50);
    assert_eq!(c.place(change.old.start), change.new.start);
    assert_eq!(c.place(change.old.end - 1), change.new.end);
    assert_eq!(c.place(250), 244);
    assert_eq!(c.at(change.old.start, false), Some(&change));
    assert_eq!(c.at(change.old.end, false), None);
    assert_eq!(c.at(change.new.start, true), Some(&change));
    assert_eq!(c.at(change.new.start - 1, true), None);
    for at in (0..300).filter(|at| c.at(*at, false).is_none()) {
        assert_eq!(old[at as usize], new[c.place(at) as usize], "{at}");
    }
}

#[test]
fn many_differences_end_in_one_that_says_so() {
    let old = vec![0; 40 * MAX_DIFFERENCES];
    let mut new = old.clone();
    new.iter_mut().step_by(20).for_each(|b| *b = 1);
    let c = differ(&old, &new);
    assert!(c.rough);
    assert_eq!(c.changes.len(), MAX_DIFFERENCES);
    assert_eq!(c.changes.last().unwrap().old.end, old.len() as u64);
    assert_eq!(applied(&old, &new, &c), new);
}
