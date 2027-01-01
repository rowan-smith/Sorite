//! GIF: its blocks. The pixels are not drawn.

use ide_artifacts::{ArtifactError, Budget};

use crate::read::le16;
use crate::{Found, MAX_EXPANDED, undrawn};

/// Most frames that are counted.
const MAX_FRAMES: u64 = 100_000;

/// Skip the parts of a block, or collect them. `None` where the file ends.
fn parts(bytes: &[u8], at: &mut usize, mut keep: Option<&mut Vec<u8>>) -> Option<()> {
    loop {
        let length = usize::from(*bytes.get(*at)?);
        *at += 1;
        if length == 0 {
            return Some(());
        }
        let part = bytes.get(*at..*at + length)?;
        if let Some(out) = keep.as_mut()
            && out.len() < MAX_EXPANDED
        {
            out.extend_from_slice(part);
        }
        *at += length;
    }
}

fn table(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    }
}

pub fn facts(bytes: &[u8], budget: &Budget) -> Result<Found, ArtifactError> {
    let short = || ArtifactError::Malformed("it has no header".into());
    let width = le16(bytes, 6).ok_or_else(short)?;
    let height = le16(bytes, 8).ok_or_else(short)?;
    let flags = *bytes.get(10).ok_or_else(short)?;
    let mut found = Found::default();
    found.size(width.into(), height.into());
    let mut at = 13 + table(flags);
    let (mut frames, mut time, mut loops, mut clear) = (0, 0, None, false);
    // `None` where the file ends within a block.
    let mut walk = || -> Option<Result<(), ArtifactError>> {
        loop {
            if let Err(e) = budget.check() {
                return Some(Err(e));
            }
            let kind = *bytes.get(at)?;
            at += 1;
            match kind {
                0x3B => return Some(Ok(())),
                0x2C => {
                    let flags = *bytes.get(at + 8)?;
                    at += 9 + table(flags) + 1;
                    frames += 1;
                    parts(bytes, &mut at, None)?;
                    if frames == MAX_FRAMES {
                        found.truncated = true;
                        return Some(Ok(()));
                    }
                }
                0x21 => {
                    let label = *bytes.get(at)?;
                    at += 1;
                    let mut data = Vec::new();
                    parts(bytes, &mut at, Some(&mut data))?;
                    match label {
                        0xF9 if data.len() >= 4 => {
                            clear |= data[0] & 1 == 1;
                            time += u64::from(le16(&data, 1)?) * 10;
                        }
                        0xFE => found.text(b"Comment", &data),
                        0xFF if data.starts_with(b"NETSCAPE2.0") && data.len() >= 14 => {
                            loops = le16(&data, 12).map(u64::from);
                        }
                        0xFF if data.starts_with(b"XMP DataXMP") => {
                            // Stored as it is, with a tail that lets readers
                            // skip it: the parts' lengths are its letters.
                        }
                        _ => {}
                    }
                }
                _ => {
                    return Some(Err(ArtifactError::Malformed(
                        "something lies between its parts".into(),
                    )));
                }
            }
        }
    };
    match walk() {
        Some(Err(e @ (ArtifactError::Cancelled | ArtifactError::TimedOut))) => return Err(e),
        Some(Err(e)) => found.warnings.push(format!("The file is {e}.")),
        None => found.warnings.push("The file ends early.".into()),
        Some(Ok(())) => {}
    }
    if flags & 0x80 != 0 {
        found.fact("Colours", format!("palette of {}", table(flags) / 3));
    } else {
        found.fact("Colours", "a palette for each frame");
    }
    found.fact("Transparency", if clear { "palette" } else { "none" });
    if frames > 1 {
        // The number says how often it is repeated after the first time.
        let times = loops.map(|n: u64| if n == 0 { 0 } else { n + 1 });
        found.animation(frames, time, times);
    }
    if frames == 0 {
        found.warnings.push("The file has no picture.".into());
    }
    if found.truncated {
        found.warnings.push("Not all frames were counted.".into());
    }
    found.picture(width.into(), height.into(), undrawn("GIF"));
    Ok(found)
}
