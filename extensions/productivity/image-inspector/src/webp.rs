//! WebP: its parts. The pixels are not drawn.

use ide_artifacts::{ArtifactError, Budget};

use crate::read::{le16, le24, le32};
use crate::{Found, MAX_EXPANDED, undrawn};

pub fn facts(bytes: &[u8], budget: &Budget) -> Result<Found, ArtifactError> {
    let mut found = Found::default();
    let mut at = 12;
    let (mut canvas, mut alpha, mut animated) = (None, false, false);
    let (mut lossy, mut lossless) = (false, false);
    let (mut frames, mut time, mut loops) = (0, 0, None);
    let mut early = false;
    while let (Some(kind), Some(length)) = (bytes.get(at..at + 4), le32(bytes, at + 4)) {
        budget.check()?;
        let from = at + 8;
        let Some(end) = from.checked_add(length as usize) else {
            break;
        };
        early = end > bytes.len();
        let d = &bytes[from..end.min(bytes.len())];
        match kind {
            b"VP8X" if d.len() >= 10 => {
                alpha |= d[0] & 0x10 != 0;
                animated = d[0] & 0x02 != 0;
                canvas = Some((le24(d, 4).unwrap_or(0) + 1, le24(d, 7).unwrap_or(0) + 1));
            }
            b"VP8 " => {
                lossy = true;
                canvas = canvas.or_else(|| lossy_size(d));
            }
            b"VP8L" => {
                lossless = true;
                if d.first() == Some(&0x2F)
                    && let Some(bits) = le32(d, 1)
                {
                    alpha |= bits & 1 << 28 != 0;
                    canvas = canvas.or(Some(((bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1)));
                }
            }
            b"ANIM" => loops = le16(d, 4).map(u64::from),
            b"ANMF" => {
                frames += 1;
                time += u64::from(le24(d, 12).unwrap_or(0));
                match d.get(16..20) {
                    Some(b"VP8L") => lossless = true,
                    Some(_) => lossy = true,
                    None => {}
                }
            }
            b"ICCP" if d.len() <= MAX_EXPANDED => found.icc = Some(d.to_vec()),
            b"EXIF" => {
                // Some programs write the JPEG prefix here too.
                found.exif = Some(d.strip_prefix(b"Exif\0\0").unwrap_or(d).to_vec());
            }
            b"XMP " if d.len() <= MAX_EXPANDED => found.xmp = Some(d.to_vec()),
            _ => {}
        }
        // Parts start at even places.
        let Some(next) = end.checked_add(end % 2) else {
            break;
        };
        at = next;
    }
    let (width, height) =
        canvas.ok_or_else(|| ArtifactError::Malformed("it does not say its size".into()))?;
    found.size(width, height);
    found.fact(
        "Compression",
        match (lossy, lossless) {
            (true, true) => "with and without loss",
            (_, true) => "without loss",
            _ => "with loss",
        },
    );
    found.fact("Transparency", if alpha { "alpha channel" } else { "none" });
    if animated {
        found.animation(frames, time, loops);
    }
    if early {
        found.warnings.push("The file ends early.".into());
    }
    found.picture(width, height, undrawn("WebP"));
    Ok(found)
}

fn lossy_size(d: &[u8]) -> Option<(u32, u32)> {
    (d.get(3..6)? == [0x9D, 0x01, 0x2A]).then_some(())?;
    let side = |at| Some(u32::from(le16(d, at)?) & 0x3FFF);
    Some((side(6)?, side(8)?))
}
