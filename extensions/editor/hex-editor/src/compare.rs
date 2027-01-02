//! What differs between two files.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::ops::Range;

use crate::{Failure, PART, read_at};

/// Differences named; what comes after is one.
pub const MAX_DIFFERENCES: usize = 10_000;
/// Largest middle of two files of different length whose bytes are matched
/// by what they are. Larger ones are one difference.
pub const MAX_MATCHED: u64 = 16 * 1024 * 1024;
/// Equal bytes between two differences that do not make them two.
const JOIN: u64 = 8;
/// Bytes that have to be equal for two places to belong together.
const BLOCK: usize = 32;
/// Places remembered for one block, for long runs of one byte.
const PLACES: usize = 8;

/// Bytes of the old file that are others, or none, in the new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub old: Range<u64>,
    pub new: Range<u64>,
}

/// Everything outside of `changes` is equal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comparison {
    /// In order, and never overlapping.
    pub changes: Vec<Change>,
    /// The last difference, or the only one, holds more than it has to: a
    /// limit was reached.
    pub rough: bool,
}

impl Comparison {
    /// The change that holds the byte at `at` of the old file, or of the new
    /// one.
    pub fn at(&self, at: u64, new: bool) -> Option<&Change> {
        let of = |c: &Change| if new { c.new.clone() } else { c.old.clone() };
        let n = self.changes.partition_point(|c| of(c).end <= at);
        self.changes.get(n).filter(|c| of(c).contains(&at))
    }

    /// Where the byte at `at` of the old file is in the new one. Inside of a
    /// change it is as far from its start, and never past its end.
    pub fn place(&self, at: u64) -> u64 {
        let n = self.changes.partition_point(|c| c.old.start <= at);
        match n.checked_sub(1).map(|n| &self.changes[n]) {
            None => at,
            Some(c) if at < c.old.end => c.new.end.min(c.new.start + (at - c.old.start)),
            Some(c) => c.new.end + (at - c.old.end),
        }
    }
}

/// Compare two files of `old_len` and `new_len` bytes.
///
/// # Errors
///
/// When a file cannot be read, or `told` ended it.
pub fn compare<A: Read + Seek, B: Read + Seek>(
    (old, old_len): (&mut A, u64),
    (new, new_len): (&mut B, u64),
    told: &mut dyn FnMut(u64) -> bool,
) -> Result<Comparison, Failure> {
    if old_len == new_len {
        return in_place(old, new, old_len, told);
    }
    let least = old_len.min(new_len);
    let (mut a, mut b) = (vec![0; PART], vec![0; PART]);
    let mut start = 0;
    while start < least {
        if !told(start) {
            return Err(Failure::Cancelled);
        }
        let want = part_of(least - start);
        both(old, start, new, start, &mut a[..want], &mut b[..want])?;
        let same = (a[..want].iter().zip(&b[..want])).take_while(|(a, b)| a == b);
        let same = same.count();
        start += same as u64;
        if same < want {
            break;
        }
    }
    let mut end = 0;
    while end < least - start {
        if !told(start + end) {
            return Err(Failure::Cancelled);
        }
        let want = part_of(least - start - end);
        let from = end + want as u64;
        both(
            old,
            old_len - from,
            new,
            new_len - from,
            &mut a[..want],
            &mut b[..want],
        )?;
        let same = (a[..want].iter().rev().zip(b[..want].iter().rev())).take_while(|(a, b)| a == b);
        let same = same.count();
        end += same as u64;
        if same < want {
            break;
        }
    }
    let middle = Change {
        old: start..old_len - end,
        new: start..new_len - end,
    };
    let (of, to) = (
        middle.old.end - middle.old.start,
        middle.new.end - middle.new.start,
    );
    if of == 0 || to == 0 {
        return Ok(Comparison {
            changes: vec![middle],
            rough: false,
        });
    }
    if of > MAX_MATCHED || to > MAX_MATCHED {
        return Ok(Comparison {
            changes: vec![middle],
            rough: true,
        });
    }
    let (mut a, mut b) = (vec![0; of as usize], vec![0; to as usize]);
    both(old, start, new, start, &mut a, &mut b)?;
    if !told(start) {
        return Err(Failure::Cancelled);
    }
    let mut out = matched(&a, &b);
    for c in &mut out.changes {
        c.old = c.old.start + start..c.old.end + start;
        c.new = c.new.start + start..c.new.end + start;
    }
    Ok(out)
}

fn part_of(left: u64) -> usize {
    usize::try_from(left).unwrap_or(PART).min(PART)
}

/// Fill both, or say that a file became shorter.
fn both<A: Read + Seek, B: Read + Seek>(
    old: &mut A,
    old_at: u64,
    new: &mut B,
    new_at: u64,
    a: &mut [u8],
    b: &mut [u8],
) -> Result<(), Failure> {
    if read_at(old, old_at, a)? < a.len() || read_at(new, new_at, b)? < b.len() {
        return Err(Failure::Read(std::io::ErrorKind::UnexpectedEof.into()));
    }
    Ok(())
}

/// Files of one length: byte by byte at the same place.
fn in_place<A: Read + Seek, B: Read + Seek>(
    old: &mut A,
    new: &mut B,
    len: u64,
    told: &mut dyn FnMut(u64) -> bool,
) -> Result<Comparison, Failure> {
    let mut out = Comparison::default();
    let (mut a, mut b) = (vec![0; PART], vec![0; PART]);
    let mut at = 0;
    while at < len {
        if !told(at) {
            return Err(Failure::Cancelled);
        }
        let want = part_of(len - at);
        both(old, at, new, at, &mut a[..want], &mut b[..want])?;
        if a[..want] != b[..want] {
            for i in (0..want).filter(|i| a[*i] != b[*i]) {
                let place = at + i as u64;
                let full = out.changes.len() == MAX_DIFFERENCES;
                match out.changes.last_mut() {
                    Some(last) if place - last.old.end < JOIN => {
                        last.old.end = place + 1;
                        last.new.end = place + 1;
                    }
                    Some(last) if full => {
                        last.old.end = len;
                        last.new.end = len;
                        out.rough = true;
                        return Ok(out);
                    }
                    _ => out.changes.push(Change {
                        old: place..place + 1,
                        new: place..place + 1,
                    }),
                }
            }
        }
        at += want as u64;
    }
    Ok(out)
}

fn hash(block: &[u8]) -> u64 {
    // A polynomial, so that it can move on by one byte.
    block.iter().fold(0, |h: u64, b| {
        h.wrapping_mul(FACTOR).wrapping_add(u64::from(*b) + 1)
    })
}

const FACTOR: u64 = 0x0100_0000_01b3;

/// Find what of `new` is somewhere in `old`, in the same order: blocks of
/// the old one are looked up at each place of the new one.
fn matched(old: &[u8], new: &[u8]) -> Comparison {
    let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, block) in old.chunks_exact(BLOCK).enumerate() {
        let of = places.entry(hash(block)).or_default();
        if of.len() < PLACES {
            of.push(i * BLOCK);
        }
    }
    let first = (1..BLOCK).fold(1_u64, |f, _| f.wrapping_mul(FACTOR));
    let mut out = Comparison::default();
    // Up to here both are dealt with.
    let (mut o, mut n) = (0, 0);
    let mut at = 0;
    let mut now = None;
    while at + BLOCK <= new.len() {
        let block = &new[at..at + BLOCK];
        let h = now.unwrap_or_else(|| hash(block));
        let same = |p: &usize| *p >= o && old.get(*p..*p + BLOCK) == Some(block);
        // As far on as in the old file: bytes were only overwritten. Else the
        // nearest place to that one.
        let straight = o + (at - n);
        let found = Some(straight).filter(same).or_else(|| {
            let all = places.get(&h)?.iter().copied().filter(same);
            all.min_by_key(|p| p.abs_diff(straight))
        });
        let Some(place) = found else {
            now = new.get(at + BLOCK).map(|next| {
                let gone = (u64::from(new[at]) + 1).wrapping_mul(first);
                let h = h.wrapping_sub(gone).wrapping_mul(FACTOR);
                h.wrapping_add(u64::from(*next) + 1)
            });
            at += 1;
            continue;
        };
        let back = (old[o..place].iter().rev())
            .zip(new[n..at].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let on = (old[place..].iter().zip(&new[at..]))
            .take_while(|(a, b)| a == b)
            .count();
        push(&mut out, o..place - back, n..at - back);
        (o, n) = (place + on, at + on);
        (at, now) = (n, None);
        if out.changes.len() >= MAX_DIFFERENCES {
            out.rough = true;
            break;
        }
    }
    push(&mut out, o..old.len(), n..new.len());
    out
}

fn push(out: &mut Comparison, old: Range<usize>, new: Range<usize>) {
    if !old.is_empty() || !new.is_empty() {
        out.changes.push(Change {
            old: old.start as u64..old.end as u64,
            new: new.start as u64..new.end as u64,
        });
    }
}
