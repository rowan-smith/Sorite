//! Where the lines of a file went since its coverage was read. Each line is
//! a short hash, so that results do not keep the sources.

use ide_text::Rope;
use ide_vcs::diff::{DiffLimits, diff_texts};

/// Bounds of one comparison, on the thread that draws. Beyond them the
/// changed middle counts as changed.
const LIMITS: DiffLimits = DiffLimits {
    max_lines: 100_000,
    max_cost: 300,
    max_steps: 1_000_000,
};
const GONE: u32 = u32::MAX;

/// A hash of each line without its end (FNV-1a, folded). Two lines with the
/// same hash are taken as the same line.
pub(super) fn hashes(text: &Rope) -> Vec<u32> {
    let mut all = Vec::with_capacity(text.len_lines());
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for chunk in text.chunks() {
        for byte in chunk.bytes() {
            if byte == b'\n' {
                all.push((hash ^ (hash >> 32)) as u32);
                hash = 0xcbf2_9ce4_8422_2325;
            } else if byte != b'\r' {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    all.push((hash ^ (hash >> 32)) as u32);
    all
}

/// Where each 0-based line is now.
pub(super) struct LineMap(Option<Vec<u32>>);

impl LineMap {
    /// Nothing moved, or nothing tells.
    pub(super) fn same() -> Self {
        Self(None)
    }

    pub(super) fn new(then: &[u32], now: &[u32]) -> Self {
        let start = then.iter().zip(now).take_while(|(a, b)| a == b).count();
        let (a, b) = (&then[start..], &now[start..]);
        let pairs = a.iter().rev().zip(b.iter().rev());
        let end = pairs.take_while(|(a, b)| a == b).count();
        let (a, b) = (&a[..a.len() - end], &b[..b.len() - end]);

        let mut to: Vec<u32> = (0..start as u32).collect();
        to.resize(start + a.len(), GONE);
        if !a.is_empty() && !b.is_empty() {
            let text = |lines: &[u32]| {
                let mut out = String::with_capacity(lines.len() * 9);
                for l in lines {
                    out.push_str(&format!("{l:x}\n"));
                }
                out
            };
            let found = diff_texts(&text(a), &text(b), LIMITS, &Default::default());
            let hunks = found.map(|d| d.hunks).unwrap_or_default();
            let (mut old, mut new) = (0, 0);
            for h in &hunks {
                for (o, n) in (old..h.old_start).zip(new..) {
                    to[start + o] = (start + n) as u32;
                }
                (old, new) = (h.old_end(), h.new_end());
            }
            // Without hunks the two would be equal, and they are not.
            if !hunks.is_empty() {
                for (o, n) in (old..a.len()).zip(new..) {
                    to[start + o] = (start + n) as u32;
                }
            }
        }
        let rest = (now.len() - end) as u32;
        to.extend((0..end as u32).map(|i| rest + i));
        Self(Some(to))
    }

    pub(super) fn of(&self, line: u32) -> Option<u32> {
        match &self.0 {
            None => Some(line),
            Some(to) => to.get(line as usize).copied().filter(|l| *l != GONE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(then: &str, now: &str) -> Vec<Option<u32>> {
        let (then, now) = (hashes(&Rope::from_str(then)), hashes(&Rope::from_str(now)));
        let map = LineMap::new(&then, &now);
        (0..then.len() as u32).map(|l| map.of(l)).collect()
    }

    #[test]
    fn lines_are_followed_and_changed_ones_are_gone() {
        assert_eq!(moved("a\nb\nc", "a\r\nb\r\nc"), [Some(0), Some(1), Some(2)]);
        assert_eq!(
            moved("a\nb\nc", "a\nx\ny\nb\nc"),
            [Some(0), Some(3), Some(4)]
        );
        assert_eq!(moved("a\nb\nc", "a\nc"), [Some(0), None, Some(1)]);
        assert_eq!(moved("a\nb\nc", "a\nB\nc"), [Some(0), None, Some(2)]);
        assert_eq!(
            moved("a\nb\nc\nd\ne", "a\nx\nc\ny\nz\ne"),
            [Some(0), None, Some(2), None, Some(5)]
        );
        assert_eq!(moved("a", ""), [None]);
    }

    #[test]
    fn each_line_that_is_followed_is_the_same_line() {
        // Made-up edits of a file with many equal lines.
        let mut seed = 7_u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for _ in 0..300 {
            let then: Vec<u32> = (0..next(40)).map(|_| next(6)).collect();
            let mut now = then.clone();
            for _ in 0..next(6) {
                let at = next(now.len() as u32 + 1) as usize;
                match next(3) {
                    0 => now.insert(at, next(9)),
                    1 if at < now.len() => now[at] = next(9),
                    _ if at < now.len() => {
                        now.remove(at);
                    }
                    _ => {}
                }
            }
            let map = LineMap::new(&then, &now);
            let found = (0..then.len()).filter_map(|l| Some((l, map.of(l as u32)? as usize)));
            let found: Vec<_> = found.collect();
            assert!(
                found.iter().all(|(a, b)| then[*a] == now[*b]),
                "{then:?} {now:?}"
            );
            assert!(
                found.windows(2).all(|w| w[0].1 < w[1].1),
                "{then:?} {now:?}"
            );
        }
    }
}
