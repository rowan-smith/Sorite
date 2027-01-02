//! Finding bytes.

use std::io::{Read, Seek};

use crate::{Failure, PART, read_at};

/// Longest pattern.
pub const MAX_PATTERN: usize = 1_024;

/// Bytes to find. Half bytes may be open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    /// Value and mask of each byte.
    bytes: Vec<(u8, u8)>,
}

impl Pattern {
    /// Read `7f 45 ?? 4?`: hexadecimal, with or without spaces, and `?` for
    /// a half byte that may be anything.
    ///
    /// # Errors
    ///
    /// A sentence that says what is wrong.
    pub fn hex(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let text = text.strip_prefix("0x").unwrap_or(text);
        let mut halves = Vec::new();
        for c in text.chars().filter(|c| !c.is_whitespace() && *c != ',') {
            halves.push(match (c, c.to_digit(16)) {
                ('?', _) => (0, 0),
                (_, Some(digit)) => (digit as u8, 0xF),
                _ => return Err(format!("`{c}` is no hexadecimal digit.")),
            });
            if halves.len() > 2 * MAX_PATTERN {
                return Err(format!("At most {MAX_PATTERN} bytes can be looked for."));
            }
        }
        if halves.len() % 2 == 1 {
            return Err("Each byte needs two digits.".into());
        }
        let bytes = halves.chunks_exact(2);
        Self::of(
            bytes
                .map(|h| (h[0].0 << 4 | h[1].0, h[0].1 << 4 | h[1].1))
                .collect(),
        )
    }

    /// The text as UTF-8, or as UTF-16 in the byte order of Windows.
    ///
    /// # Errors
    ///
    /// A sentence that says what is wrong.
    pub fn text(text: &str, utf16: bool) -> Result<Self, String> {
        let exact = |b: u8| (b, 0xFF);
        Self::of(match utf16 {
            false => text.bytes().map(exact).collect(),
            true => (text.encode_utf16().flat_map(u16::to_le_bytes))
                .map(exact)
                .collect(),
        })
    }

    fn of(bytes: Vec<(u8, u8)>) -> Result<Self, String> {
        if bytes.is_empty() {
            return Err("There is nothing to look for.".into());
        }
        if bytes.len() > MAX_PATTERN {
            return Err(format!("At most {MAX_PATTERN} bytes can be looked for."));
        }
        if bytes.iter().all(|(_, mask)| *mask == 0) {
            return Err("At least one digit must be known.".into());
        }
        Ok(Self { bytes })
    }

    /// How many bytes it covers.
    #[expect(clippy::len_without_is_empty, reason = "it never is")]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether `part` begins with it.
    fn fits(&self, part: &[u8]) -> bool {
        part.len() >= self.bytes.len()
            && (self.bytes.iter().zip(part)).all(|((value, mask), b)| b & mask == *value)
    }

    fn first(&self, part: &[u8]) -> Option<usize> {
        let starts = (part.len() + 1).checked_sub(self.bytes.len())?;
        let (value, mask) = self.bytes[0];
        let mut from = 0;
        while from < starts {
            let rest = &part[from..starts];
            let next = match mask {
                0xFF => rest.iter().position(|b| *b == value)?,
                _ => rest.iter().position(|b| b & mask == value)?,
            };
            if self.fits(&part[from + next..]) {
                return Some(from + next);
            }
            from += next + 1;
        }
        None
    }

    fn last(&self, part: &[u8]) -> Option<usize> {
        let starts = (part.len() + 1).checked_sub(self.bytes.len())?;
        (0..starts).rev().find(|at| self.fits(&part[*at..]))
    }
}

/// The first place at `from` or after it. `told` is asked after each part
/// with the place reached, and ends the work with `false`.
///
/// # Errors
///
/// When the file cannot be read, or `told` ended it.
pub fn forward<R: Read + Seek>(
    file: &mut R,
    pattern: &Pattern,
    from: u64,
    told: &mut dyn FnMut(u64) -> bool,
) -> Result<Option<u64>, Failure> {
    let over = pattern.len() - 1;
    let mut part = vec![0; PART + over];
    let mut at = from;
    loop {
        if !told(at) {
            return Err(Failure::Cancelled);
        }
        let got = read_at(file, at, &mut part)?;
        if let Some(found) = pattern.first(&part[..got]) {
            return Ok(Some(at + found as u64));
        }
        if got < part.len() {
            return Ok(None);
        }
        // What may begin at the end of this part is read again.
        at += PART as u64;
    }
}

/// The last place that begins before `before`.
///
/// # Errors
///
/// When the file cannot be read, or `told` ended it.
pub fn backward<R: Read + Seek>(
    file: &mut R,
    pattern: &Pattern,
    before: u64,
    told: &mut dyn FnMut(u64) -> bool,
) -> Result<Option<u64>, Failure> {
    let over = pattern.len() - 1;
    let mut part = vec![0; PART + over];
    let mut end = before;
    while end > 0 {
        if !told(end) {
            return Err(Failure::Cancelled);
        }
        let at = end.saturating_sub(PART as u64);
        let want = (end - at) as usize + over;
        let got = read_at(file, at, &mut part[..want])?;
        if let Some(found) = pattern.last(&part[..got]) {
            return Ok(Some(at + found as u64));
        }
        end = at;
    }
    Ok(None)
}
