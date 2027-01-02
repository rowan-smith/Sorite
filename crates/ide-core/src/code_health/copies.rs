//! Code that is there more than once (P4E-004).
//!
//! Files are compared as the words and signs of their syntax, without
//! comments and spaces, exactly as they are written: a copy whose names were
//! changed is not found, and nothing that only looks alike is reported.
//!
//! Every block of half the smallest copy, at every multiple of that length,
//! is remembered by a hash. Any copy holds at least one such block whole, so
//! going once over all the files finds each. What a hash finds is compared
//! word for word and grown to both sides, so a collision finds nothing.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

/// A word of a file, as its number among all words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Word {
    pub id: u32,
    /// Zero-based.
    pub line: u32,
}

/// Where a copy is: the file's number, the first word and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub file: u32,
    pub start: u32,
}

/// The same words in two or more places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub words: u32,
    pub places: Vec<Place>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The longest first.
    pub groups: Vec<Group>,
    /// Something was left out: a block that is almost everywhere, or there
    /// are more groups than are kept.
    pub cut: bool,
}

/// Places that are remembered of one block.
const MAX_SAME: usize = 24;
/// Groups that are kept.
pub const MAX_GROUPS: usize = 2_000;
/// Pairs that are looked at.
const MAX_PAIRS: usize = 200_000;
/// Any odd number with its bits well spread.
const BASE: u64 = 0x9E37_79B9_7F4A_7C15;

/// The copies of at least `least` words among `files`.
pub fn find(files: &[Vec<Word>], least: usize, stop: &AtomicBool) -> Found {
    let block = (least / 2).max(8);
    let mut found = Found::default();
    let mut known: HashMap<u64, Vec<Place>> = HashMap::new();
    for (file, words) in (0_u32..).zip(files) {
        if stop.load(Ordering::Relaxed) {
            return found;
        }
        for (n, part) in (0_u32..).zip(words.chunks_exact(block)) {
            if !is_telling(part) {
                continue;
            }
            let places = known.entry(hash(part)).or_default();
            if places.len() < MAX_SAME {
                let start = n * block as u32;
                places.push(Place { file, start });
            } else {
                found.cut = true;
            }
        }
    }
    known.retain(|_, places| !places.is_empty());

    let high = (1..block).fold(1_u64, |p, _| p.wrapping_mul(BASE));
    // How far the same two stretches of two files were compared already, by
    // the files and the distance between the two.
    let mut done: HashMap<(u32, u32, i64), u32> = HashMap::new();
    let mut groups: HashMap<(u32, u64), HashSet<Place>> = HashMap::new();
    let mut pairs = 0;
    'files: for (file, words) in (0_u32..).zip(files) {
        if stop.load(Ordering::Relaxed) {
            return Found::default();
        }
        if words.len() < block {
            continue;
        }
        let mut rolling = hash(&words[..block]);
        for at in 0..=words.len() - block {
            if at > 0 {
                let out = mixed(words[at - 1].id).wrapping_mul(high);
                rolling = rolling
                    .wrapping_sub(out)
                    .wrapping_mul(BASE)
                    .wrapping_add(mixed(words[at + block - 1].id));
            }
            let Some(places) = known.get(&rolling) else {
                continue;
            };
            let here = Place {
                file,
                start: at as u32,
            };
            for other in places {
                // Each pair once: the earlier place is the remembered one,
                // or the remembered one is later in the same file.
                if *other == here {
                    continue;
                }
                let (a, b) = if *other < here {
                    (*other, here)
                } else {
                    (here, *other)
                };
                let key = (a.file, b.file, i64::from(b.start) - i64::from(a.start));
                if done.get(&key).is_some_and(|end| a.start < *end) {
                    continue;
                }
                let (start, len) = grown(files, a, b, block);
                done.insert(key, start.start + len.max(block as u32));
                if (len as usize) < least {
                    continue;
                }
                let second = Place {
                    file: b.file,
                    start: b.start - (a.start - start.start),
                };
                let first = &files[a.file as usize][start.start as usize..][..len as usize];
                let group = groups.entry((len, hash(first))).or_default();
                group.extend([start, second]);
                pairs += 1;
                if pairs == MAX_PAIRS {
                    found.cut = true;
                    break 'files;
                }
            }
        }
    }
    let mut all: Vec<Group> = groups
        .into_iter()
        .map(|((words, _), places)| {
            let mut places: Vec<Place> = places.into_iter().collect();
            places.sort_unstable();
            // Words that go on and on, one place inside the next.
            places.dedup_by(|b, a| a.file == b.file && b.start < a.start + words);
            Group { words, places }
        })
        .filter(|g| g.places.len() > 1)
        .collect();
    all.sort_unstable_by(|a, b| (b.words, &a.places).cmp(&(a.words, &b.places)));
    // What lies in a longer copy, at every one of its places, is that copy.
    let mut covered: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for group in all {
        let inside = |p: &Place| {
            covered.get(&p.file).is_some_and(|kept| {
                let end = p.start + group.words;
                kept.iter().any(|(s, e)| *s <= p.start && end <= *e)
            })
        };
        if group.places.iter().all(inside) {
            continue;
        }
        if found.groups.len() == MAX_GROUPS {
            found.cut = true;
            break;
        }
        for p in &group.places {
            let kept = covered.entry(p.file).or_default();
            kept.push((p.start, p.start + group.words));
        }
        found.groups.push(group);
    }
    found
}

fn mixed(id: u32) -> u64 {
    // Zero would leave a hash as it is.
    (u64::from(id) + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93)
}

fn hash(words: &[Word]) -> u64 {
    words
        .iter()
        .fold(0_u64, |h, w| h.wrapping_mul(BASE).wrapping_add(mixed(w.id)))
}

/// Whether a block is more than a few words again and again, as in a table
/// of numbers.
fn is_telling(words: &[Word]) -> bool {
    let different: HashSet<u32> = words.iter().map(|w| w.id).collect();
    different.len() * 5 >= words.len()
}

/// The stretch around `a` and `b` that is the same: where it starts beside
/// `a`, and its length. In one file the two never overlap.
fn grown(files: &[Vec<Word>], a: Place, b: Place, block: usize) -> (Place, u32) {
    let (x, y) = (&files[a.file as usize], &files[b.file as usize]);
    let (i, j) = (a.start as usize, b.start as usize);
    let same = |n: usize| x[i + n].id == y[j + n].id;
    if !(0..block).all(same) {
        return (a, 0);
    }
    let apart = if a.file == b.file { j - i } else { usize::MAX };
    let back = (1..=i.min(j))
        .take_while(|n| x[i - n].id == y[j - n].id)
        .count()
        .min(apart.saturating_sub(1));
    let most = (x.len() - i).min(y.len() - j);
    let on = (0..most).take_while(|n| same(*n)).count();
    let start = Place {
        file: a.file,
        start: (i - back) as u32,
    };
    (start, (back + on).min(apart) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(ids: impl IntoIterator<Item = u32>) -> Vec<Word> {
        let word = |(n, id): (usize, u32)| Word {
            id,
            line: n as u32 / 5,
        };
        ids.into_iter().enumerate().map(word).collect()
    }

    fn run(files: &[Vec<Word>], least: usize) -> Vec<(u32, Vec<(u32, u32)>)> {
        let found = find(files, least, &AtomicBool::new(false));
        let place = |p: &Place| (p.file, p.start);
        let group = |g: Group| (g.words, g.places.iter().map(place).collect());
        found.groups.into_iter().map(group).collect()
    }

    #[test]
    fn a_copy_is_found_wherever_it_starts() {
        for shift in 0..25 {
            let a = words((0..shift).map(|n| 900 + n).chain(0..40).chain(800..810));
            let b = words((500..503).chain(0..40).chain(600..620));
            let found = run(&[a, b], 40);
            assert_eq!(found, [(40, vec![(0, shift), (1, 3)])], "{shift}");
        }
    }

    #[test]
    fn places_of_one_copy_are_one_group() {
        let with = |n: u32| words((n..n + 7).chain(0..60).chain(n + 7..n + 9));
        let found = run(&[with(100), with(200), with(300)], 40);
        assert_eq!(found, [(60, vec![(0, 7), (1, 7), (2, 7)])]);
        // Two of them go on together: a longer copy, and the shorter one
        // that all three have.
        let long = |n: u32| words((n..n + 7).chain(0..80));
        let found = run(&[long(100), long(200), with(300)], 40);
        assert_eq!(found[0], (80, vec![(0, 7), (1, 7)]));
        assert_eq!(found[1].0, 60);
        assert!(found[1].1.contains(&(2, 7)));
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn one_file_can_hold_both_and_they_do_not_overlap() {
        let twice = words((0..50).chain(100..103).chain(0..50));
        assert_eq!(run(&[twice], 40), [(50, vec![(0, 0), (0, 53)])]);
        // The same ten words eight times: no stretch is counted twice.
        let again = words((0..8).flat_map(|_| 0..10));
        for (len, places) in run(&[again], 20) {
            for pair in places.windows(2) {
                assert!(pair[0].1 + len <= pair[1].1, "{len} {places:?}");
            }
        }
    }

    #[test]
    fn short_or_empty_repetition_is_no_copy() {
        assert!(run(&[words(0..39), words(0..39)], 40).is_empty());
        let zeros = || words((0..400).map(|n| n % 2));
        assert!(run(&[zeros(), zeros()], 40).is_empty());
        assert!(run(&[], 40).is_empty());
        let stopped = find(&[words(0..90), words(0..90)], 40, &AtomicBool::new(true));
        assert!(stopped.groups.is_empty());
    }

    #[test]
    fn what_is_everywhere_is_cut_and_said() {
        let files: Vec<_> = (0..200).map(|_| words(0..60)).collect();
        let found = find(&files, 40, &AtomicBool::new(false));
        assert!(found.cut);
        assert_eq!(found.groups.len(), 1);
    }

    #[test]
    fn it_agrees_with_comparing_everything() {
        // A small alphabet, so that copies come about by themselves.
        let mut seed = 7_u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as u32
        };
        for round in 0..120 {
            // In every other round a file has each piece once, so that no
            // copy lies partly in itself.
            let once = round % 2 == 0;
            let pieces: Vec<Vec<u32>> = (0..4)
                .map(|_| (0..24).map(|_| next() % 12).collect())
                .collect();
            let files: Vec<_> = (0..3)
                .map(|_| {
                    let first = next() as usize;
                    let ids: Vec<u32> = (0..if once { 4 } else { 6 })
                        .map(|n| if once { first + n } else { next() as usize })
                        .flat_map(|n| pieces[n % 4].clone())
                        .collect();
                    words(ids)
                })
                .collect();
            let least = 20;
            let groups = run(&files, least);
            for (len, places) in &groups {
                let at = |p: &(u32, u32)| {
                    let all = &files[p.0 as usize][p.1 as usize..][..*len as usize];
                    all.iter().map(|w| w.id).collect::<Vec<_>>()
                };
                assert!(places.iter().all(|p| at(p) == at(&places[0])));
                assert!(places.len() > 1);
            }
            // Every pair of equal stretches across files is in some group.
            for (i, a) in files.iter().enumerate() {
                for (j, b) in files.iter().enumerate().skip(i + 1) {
                    for (s, x) in a.windows(least).enumerate() {
                        let same = |y: &&[Word]| y.iter().zip(x).all(|(p, q)| p.id == q.id);
                        if !is_telling(&x[..least / 2]) || !b.windows(least).any(|y| same(&y)) {
                            continue;
                        }
                        let held = groups.iter().any(|(len, places)| {
                            let (from, to) = (s as u32, s as u32 + 20);
                            places.iter().any(|(f, p)| match once {
                                true => *f as usize == i && *p <= from && to <= p + len,
                                // Of places that overlap, the first is kept.
                                false => *f as usize == i && *p < to && from < p + len,
                            })
                        });
                        assert!(held, "{i} {j} {s}");
                    }
                }
            }
        }
    }
}
