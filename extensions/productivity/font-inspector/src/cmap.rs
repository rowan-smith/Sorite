//! Which characters a font has: its `cmap` table. A character counts when
//! it leads to a glyph other than the one for what is missing.

use ide_artifacts::{ArtifactError, Budget};

use crate::sfnt::{be16, be24, be32};

/// Most characters that are looked at, over all segments: a little more
/// than Unicode has, so that a table that names them again and again ends.
const MAX_LOOKED_AT: u32 = 1_500_000;
const LAST: u32 = 0x10_FFFF;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    /// First and last character of each run, in order, never touching.
    pub runs: Vec<(u32, u32)>,
    /// Glyphs that a character leads to.
    pub reached: u32,
    /// The table names more than is looked at.
    pub cut: bool,
    /// Characters of a symbol font, which lie in the private area.
    pub symbols: bool,
}

/// Collects characters, which mostly come in order.
struct Runs {
    runs: Vec<(u32, u32)>,
    /// A bit for each glyph that was seen.
    glyphs: Vec<u64>,
    left: u32,
}

impl Runs {
    fn add(&mut self, c: u32, glyph: u32) {
        if glyph == 0 || c > LAST || (0xD800..0xE000).contains(&c) {
            return;
        }
        // A glyph that the font does not have draws nothing.
        let Some(word) = self.glyphs.get_mut(glyph as usize / 64) else {
            return;
        };
        *word |= 1 << (glyph % 64);
        match self.runs.last_mut() {
            Some((_, last)) if last.checked_add(1) == Some(c) => *last = c,
            _ => self.runs.push((c, c)),
        }
    }

    /// Whether `count` more characters may be looked at.
    fn room(&mut self, count: u32) -> u32 {
        let taken = count.min(self.left);
        self.left -= taken;
        taken
    }

    fn done(mut self) -> Coverage {
        self.runs.sort_unstable();
        let mut runs: Vec<(u32, u32)> = Vec::with_capacity(self.runs.len());
        for (a, b) in self.runs {
            match runs.last_mut() {
                Some((_, last)) if a <= last.saturating_add(1) => *last = (*last).max(b),
                _ => runs.push((a, b)),
            }
        }
        Coverage {
            runs,
            reached: self.glyphs.iter().map(|w| w.count_ones()).sum(),
            cut: self.left == 0,
            symbols: false,
        }
    }
}

/// How good the subtable for a platform and encoding is: one with all of
/// Unicode first, then one with its first plane, then symbols.
fn rank(platform: u16, encoding: u16) -> Option<u8> {
    Some(match (platform, encoding) {
        (3, 10) => 5,
        (0, 4 | 6) => 4,
        (3, 1) => 3,
        (0, 0..=3) => 2,
        (3, 0) => 1,
        _ => return None,
    })
}

/// Read the best subtable that this reader knows. `None`: there is none.
pub fn read(table: &[u8], glyphs: u32, budget: &Budget) -> Result<Option<Coverage>, ArtifactError> {
    let count = usize::from(be16(table, 2).unwrap_or_default());
    let mut best: Option<(u8, &[u8])> = None;
    for i in 0..count.min(64) {
        let at = 4 + i * 8;
        let (Some(platform), Some(encoding), Some(from)) =
            (be16(table, at), be16(table, at + 2), be32(table, at + 4))
        else {
            break;
        };
        let Some(rank) = rank(platform, encoding) else {
            continue;
        };
        let Some(sub) = table.get(from as usize..) else {
            continue;
        };
        let known = matches!(be16(sub, 0), Some(0 | 4 | 6 | 10 | 12 | 13));
        if known && best.is_none_or(|(b, _)| rank > b) {
            best = Some((rank, sub));
        }
    }
    let Some((rank, sub)) = best else {
        return Ok(None);
    };
    let mut runs = Runs {
        runs: Vec::new(),
        glyphs: vec![0; (glyphs as usize).div_ceil(64)],
        left: MAX_LOOKED_AT,
    };
    // Glyphs past the number that the font has are no glyphs.
    let real = |g: u32| if g < glyphs { g } else { 0 };
    match be16(sub, 0) {
        Some(0) => {
            for c in 0..256 {
                let glyph = sub.get(6 + c).copied().unwrap_or_default();
                runs.add(c as u32, real(glyph.into()));
            }
        }
        Some(4) => segments(sub, &mut runs, real, budget)?,
        Some(6) => {
            let first = be16(sub, 6).unwrap_or_default();
            for i in 0..be16(sub, 8).unwrap_or_default() {
                let glyph = be16(sub, 10 + usize::from(i) * 2).unwrap_or_default();
                runs.add(u32::from(first) + u32::from(i), real(glyph.into()));
            }
        }
        Some(10) => {
            let first = be32(sub, 12).unwrap_or_default();
            let count = runs.room(be32(sub, 16).unwrap_or_default());
            for i in 0..count {
                let Some(glyph) = be16(sub, 20 + i as usize * 2) else {
                    break;
                };
                runs.add(first.saturating_add(i), real(glyph.into()));
            }
        }
        Some(format @ (12 | 13)) => {
            let count = be32(sub, 12).unwrap_or_default() as usize;
            for i in 0..count {
                if i % 1024 == 0 {
                    budget.check()?;
                }
                let at = 16 + i * 12;
                let (Some(a), Some(b), Some(glyph)) =
                    (be32(sub, at), be32(sub, at + 4), be32(sub, at + 8))
                else {
                    break;
                };
                let b = b.min(LAST);
                if a > b {
                    continue;
                }
                for n in 0..runs.room(b - a + 1) {
                    // 13: one glyph stands for the whole range.
                    let glyph = glyph.saturating_add(if format == 12 { n } else { 0 });
                    runs.add(a + n, real(glyph));
                }
                if runs.left == 0 {
                    break;
                }
            }
        }
        _ => unreachable!("only known formats are chosen"),
    }
    let mut out = runs.done();
    out.symbols = rank == 1;
    Ok(Some(out))
}

/// Format 4: the first plane in segments.
fn segments(
    sub: &[u8],
    runs: &mut Runs,
    real: impl Fn(u32) -> u32,
    budget: &Budget,
) -> Result<(), ArtifactError> {
    let count = usize::from(be16(sub, 6).unwrap_or_default() / 2);
    let (ends, starts) = (14, 16 + count * 2);
    let (deltas, offsets) = (starts + count * 2, starts + count * 4);
    for i in 0..count {
        if i % 256 == 0 {
            budget.check()?;
        }
        let at = i * 2;
        let (Some(end), Some(start), Some(delta), Some(offset)) = (
            be16(sub, ends + at),
            be16(sub, starts + at),
            be16(sub, deltas + at),
            be16(sub, offsets + at),
        ) else {
            break;
        };
        if start > end {
            continue;
        }
        for n in 0..runs.room(u32::from(end - start) + 1) {
            let c = start + n as u16;
            let glyph = if offset == 0 {
                c.wrapping_add(delta)
            } else {
                let place = offsets + at + usize::from(offset) + n as usize * 2;
                match be16(sub, place) {
                    None | Some(0) => 0,
                    Some(glyph) => glyph.wrapping_add(delta),
                }
            };
            // The last segment ends the list and names no character.
            if c != 0xFFFF {
                runs.add(c.into(), real(glyph.into()));
            }
        }
        if runs.left == 0 {
            break;
        }
    }
    Ok(())
}

/// Characters with forms chosen by a selector (`cmap` format 14): how many
/// selectors the font knows.
pub fn selectors(table: &[u8]) -> usize {
    let count = usize::from(be16(table, 2).unwrap_or_default());
    (0..count.min(64))
        .filter_map(|i| {
            let from = be32(table, 4 + i * 8 + 4)? as usize;
            let sub = table.get(from..)?;
            (be16(sub, 0)? == 14).then_some(())?;
            let count = be32(sub, 6)? as usize;
            let real = |i: &usize| be24(sub, 10 + i * 11).is_some();
            Some((0..count.min(1024)).take_while(real).count())
        })
        .sum()
}
