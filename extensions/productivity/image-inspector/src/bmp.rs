//! BMP, and the icons and cursors that are made of BMP and PNG pictures.

use ide_artifacts::{ArtifactError, Budget, MAX_PICTURES, Picture, PictureEntry, PictureRequest};

use crate::canvas::Canvas;
use crate::read::{le16, le32};
use crate::{Found, png, too_large};

/// A bitmap's header, and where its parts are.
struct Header {
    width: u32,
    height: u32,
    /// The first row stored is the top one.
    down: bool,
    bits: u16,
    compression: u32,
    /// Where the palette starts, its colours and the bytes of each.
    palette: (usize, usize, usize),
    /// Which bits are red, green, blue and alpha.
    masks: [u32; 4],
    /// The end of header, masks and palette.
    end: usize,
}

impl Header {
    /// The header at the start of `d`. In an icon the height counts the
    /// mask below the picture too.
    fn read(d: &[u8], icon: bool) -> Result<Self, ArtifactError> {
        let bad = || ArtifactError::Malformed("its header is not one of a bitmap".into());
        let length = le32(d, 0).ok_or_else(bad)? as usize;
        let (width, height, bits, compression, used) = match length {
            12 => (
                i32::from(le16(d, 4).ok_or_else(bad)?),
                i32::from(le16(d, 6).ok_or_else(bad)?),
                le16(d, 10).ok_or_else(bad)?,
                0,
                0,
            ),
            40..=124 => (
                le32(d, 4).ok_or_else(bad)? as i32,
                le32(d, 8).ok_or_else(bad)? as i32,
                le16(d, 14).ok_or_else(bad)?,
                le32(d, 16).ok_or_else(bad)?,
                le32(d, 32).ok_or_else(bad)?,
            ),
            _ => return Err(bad()),
        };
        let high = height.unsigned_abs() / if icon { 2 } else { 1 };
        if width <= 0 || high == 0 || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) {
            return Err(bad());
        }
        let mut end = length;
        let mut masks = match bits {
            16 => [0x7C00, 0x03E0, 0x001F, 0],
            _ => [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0],
        };
        if matches!(compression, 3 | 6) {
            for (i, mask) in masks.iter_mut().enumerate().take(3) {
                *mask = le32(d, 40 + i * 4).ok_or_else(bad)?;
            }
            if length >= 56 || compression == 6 {
                masks[3] = le32(d, 52).unwrap_or(0);
            }
            if length == 40 {
                end += if compression == 6 { 16 } else { 12 };
            }
        } else if length >= 56 && bits == 32 {
            masks[3] = le32(d, 52).unwrap_or(0);
        }
        let colours = match (bits, used) {
            (1 | 4 | 8, 0) => 1 << bits,
            (1 | 4 | 8, n) => (n as usize).min(1 << bits),
            _ => 0,
        };
        let each = if length == 12 { 3 } else { 4 };
        Ok(Self {
            width: width as u32,
            height: high,
            down: height < 0,
            bits,
            compression,
            palette: (end, colours, each),
            masks,
            end: end + colours * each,
        })
    }

    fn undrawn(&self) -> Option<String> {
        match self.compression {
            0 | 3 | 6 => too_large(self.width, self.height),
            _ => Some("This build does not draw compressed BMP pictures.".into()),
        }
    }

    fn row(&self) -> usize {
        (self.width as usize * usize::from(self.bits)).div_ceil(32) * 4
    }

    fn colours(&self) -> String {
        match self.bits {
            1 | 4 | 8 => format!("palette of {}", self.palette.1),
            bits => format!("{bits} bits for each pixel"),
        }
    }

    /// Draw the rows at `pixels`. `mask` starts an icon's mask: one bit for
    /// each pixel, set where it is clear.
    fn draw(
        &self,
        d: &[u8],
        pixels: usize,
        icon: bool,
        request: &PictureRequest,
        budget: &Budget,
    ) -> Result<Picture, ArtifactError> {
        if let Some(why) = self.undrawn() {
            return Err(ArtifactError::Unsupported(why));
        }
        let mut canvas = Canvas::new(self.width, self.height, request)?;
        let (from, colours, each) = self.palette;
        let palette: Vec<[u8; 4]> = (0..colours)
            .map_while(|i| d.get(from + i * each..from + i * each + 3))
            .map(|c| [c[2], c[1], c[0], 255])
            .collect();
        let row = self.row();
        let stored = |at: usize, length: usize| {
            let start = at.checked_mul(length)?.checked_add(pixels)?;
            d.get(start..start.checked_add(length)?)
        };
        // An old icon has no alpha: all zero means that the mask says it.
        let alpha = self.bits == 32
            && if icon {
                let all = d.get(pixels..).unwrap_or_default();
                let all = &all[..all.len().min(row * self.height as usize)];
                all.chunks_exact(4).any(|p| p[3] != 0)
            } else {
                self.masks[3] != 0
            };
        let masks = match (icon, alpha) {
            (true, true) => [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000],
            _ => self.masks,
        };
        let clear_at = pixels.saturating_add(row * self.height as usize);
        let clear_row = (self.width as usize).div_ceil(32) * 4;
        let clear = |at: usize, x: usize| {
            icon && !alpha
                && d.get(clear_at.saturating_add(at * clear_row + x / 8))
                    .is_some_and(|b| b >> (7 - x % 8) & 1 == 1)
        };
        let mut drawn = 0;
        for at in 0..self.height {
            budget.check()?;
            let Some(data) = stored(at as usize, row) else {
                break;
            };
            let y = if self.down { at } else { self.height - 1 - at };
            let pixel = |x: usize| {
                let mut c = match self.bits {
                    bits @ (1 | 4 | 8) => {
                        let bits = usize::from(bits);
                        let shift = 8 - bits - (x * bits) % 8;
                        let i = data[x * bits / 8] >> shift & ((1u16 << bits) - 1) as u8;
                        palette
                            .get(usize::from(i))
                            .copied()
                            .unwrap_or([0, 0, 0, 255])
                    }
                    24 => [data[x * 3 + 2], data[x * 3 + 1], data[x * 3], 255],
                    bits => {
                        let v = if bits == 16 {
                            u32::from(le16(data, x * 2).unwrap_or(0))
                        } else {
                            le32(data, x * 4).unwrap_or(0)
                        };
                        let [r, g, b, a] = masks.map(|m| part(v, m));
                        [r, g, b, if masks[3] == 0 { 255 } else { a }]
                    }
                };
                if clear(at as usize, x) {
                    c[3] = 0;
                }
                c
            };
            canvas.row(y, (0..self.width as usize).map(pixel));
            drawn += 1;
        }
        if drawn == 0 {
            return Err(ArtifactError::Malformed("its pixels are not there".into()));
        }
        let notes = (drawn < self.height).then(|| {
            format!(
                "The file ends early: {drawn} of {} rows are drawn.",
                self.height
            )
        });
        Ok(canvas.finish(notes.into_iter().collect()))
    }
}

/// The bits of `mask` in `v`, as 0 to 255.
fn part(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let most = u64::from(mask >> shift);
    (u64::from((v & mask) >> shift) * 255 / most) as u8
}

pub fn facts(bytes: &[u8]) -> Result<Found, ArtifactError> {
    let header = Header::read(bytes.get(14..).unwrap_or_default(), false)?;
    let mut found = Found::default();
    found.size(header.width, header.height);
    found.fact("Colours", header.colours());
    let alpha = header.bits == 32 && header.masks[3] != 0;
    found.fact("Transparency", if alpha { "alpha channel" } else { "none" });
    found.picture(header.width, header.height, header.undrawn());
    Ok(found)
}

pub fn draw(
    bytes: &[u8],
    request: &PictureRequest,
    budget: &Budget,
) -> Result<Picture, ArtifactError> {
    let d = bytes.get(14..).unwrap_or_default();
    let header = Header::read(d, false)?;
    let pixels = (le32(bytes, 10).unwrap_or(0) as usize)
        .checked_sub(14)
        .ok_or_else(|| ArtifactError::Malformed("its pixels are not there".into()))?;
    header.draw(d, pixels, false, request, budget)
}

/// The pictures of an icon: where each lies, and its spot for a cursor.
fn icons(bytes: &[u8]) -> Vec<(&[u8], u16, u16)> {
    let count = usize::from(le16(bytes, 4).unwrap_or(0)).min(MAX_PICTURES);
    (0..count)
        .map_while(|i| {
            let at = 6 + i * 16;
            let length = le32(bytes, at + 8)? as usize;
            let from = le32(bytes, at + 12)? as usize;
            let end = from
                .checked_add(length)
                .map_or(bytes.len(), |e| e.min(bytes.len()));
            let data = bytes.get(from..end).unwrap_or_default();
            Some((data, le16(bytes, at + 4)?, le16(bytes, at + 6)?))
        })
        .collect()
}

pub fn icon_facts(bytes: &[u8], budget: &Budget) -> Result<Found, ArtifactError> {
    let cursor = bytes.get(2) == Some(&2);
    let mut found = Found::default();
    let said = le16(bytes, 4).unwrap_or(0);
    for (i, (data, x, y)) in icons(bytes).into_iter().enumerate() {
        budget.check()?;
        let (width, height, what, undrawn) = match png::measure(data) {
            Some((w, h)) => (w, h, "PNG".to_owned(), too_large(w, h)),
            None => match Header::read(data, true) {
                Ok(h) => (h.width, h.height, h.colours(), h.undrawn()),
                Err(e) => {
                    found.warnings.push(format!("Picture {}: {e}.", i + 1));
                    continue;
                }
            },
        };
        let spot = if cursor {
            format!(", points at {x}, {y}")
        } else {
            String::new()
        };
        found.pictures.push(PictureEntry {
            // The number finds it again when others are damaged.
            title: format!("{}: {width} × {height}, {what}{spot}", i + 1),
            width,
            height,
            undrawn,
        });
    }
    if found.pictures.is_empty() {
        return Err(ArtifactError::Malformed("it has no picture".into()));
    }
    let sizes: Vec<String> = found
        .pictures
        .iter()
        .take(20)
        .map(|p| format!("{} × {}", p.width, p.height))
        .collect();
    found.fact("Pictures", said.to_string());
    found.fact("Sizes", sizes.join(", "));
    found.truncated = usize::from(said) > MAX_PICTURES;
    Ok(found)
}

pub fn draw_icon(
    bytes: &[u8],
    request: &PictureRequest,
    budget: &Budget,
) -> Result<Picture, ArtifactError> {
    // The same order as the facts: those without a header are not counted.
    let data = icons(bytes)
        .into_iter()
        .map(|(d, ..)| d)
        .filter(|d| png::measure(d).is_some() || Header::read(d, true).is_ok())
        .nth(request.index)
        .ok_or_else(|| ArtifactError::NotFound("no such picture".into()))?;
    if png::measure(data).is_some() {
        return png::draw(data, request, budget);
    }
    let header = Header::read(data, true)?;
    header.draw(data, header.end, true, request, budget)
}
