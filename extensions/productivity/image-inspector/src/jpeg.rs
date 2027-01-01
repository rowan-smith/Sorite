//! JPEG: its segments up to the pixels. The pixels are not drawn.

use ide_artifacts::{ArtifactError, Budget};

use crate::read::be16;
use crate::{Found, MAX_EXPANDED, undrawn};

pub fn facts(bytes: &[u8], budget: &Budget) -> Result<Found, ArtifactError> {
    let mut found = Found::default();
    let mut at = 2;
    let mut frame = None;
    let mut density = None;
    let mut adobe = None;
    let mut icc: Vec<(u8, &[u8])> = Vec::new();
    let mut pixels = false;
    // Each step moves on by at least one byte.
    while let Some(&mark) = bytes.get(at) {
        budget.check()?;
        if mark != 0xFF {
            return Err(ArtifactError::Malformed(
                "something lies between its parts".into(),
            ));
        }
        let Some(&kind) = bytes.get(at + 1) else {
            break;
        };
        if kind == 0xFF {
            at += 1;
            continue;
        }
        if matches!(kind, 0x01 | 0xD0..=0xD8) {
            at += 2;
            continue;
        }
        if kind == 0xD9 {
            break;
        }
        let Some(length) = be16(bytes, at + 2).map(usize::from).filter(|l| *l >= 2) else {
            break;
        };
        let Some(d) = bytes.get(at + 4..at + 2 + length) else {
            break;
        };
        match kind {
            // The start of the pixels: what follows is not read.
            0xDA => {
                pixels = true;
                break;
            }
            0xC0..=0xCF if !matches!(kind, 0xC4 | 0xC8 | 0xCC) && d.len() >= 6 => {
                frame = Some((
                    kind,
                    d[0],
                    be16(d, 1).unwrap_or(0),
                    be16(d, 3).unwrap_or(0),
                    d[5],
                ));
            }
            0xE0 if d.starts_with(b"JFIF\0") && d.len() >= 12 => {
                density = Some((d[7], be16(d, 8).unwrap_or(0), be16(d, 10).unwrap_or(0)));
            }
            0xE1 if d.starts_with(b"Exif\0\0") => found.exif = Some(d[6..].to_vec()),
            0xE1 if d.starts_with(b"http://ns.adobe.com/xap/1.0/\0") => {
                found.xmp = Some(d[29..].to_vec());
            }
            0xE2 if d.starts_with(b"ICC_PROFILE\0") && d.len() > 14 => icc.push((d[12], &d[14..])),
            0xEE if d.starts_with(b"Adobe") && d.len() >= 12 => adobe = Some(d[11]),
            0xFE => found.text(b"Comment", d),
            _ => {}
        }
        at += 2 + length;
    }
    let Some((kind, depth, height, width, channels)) = frame else {
        return Err(ArtifactError::Malformed("it does not say its size".into()));
    };
    icc.sort_by_key(|(number, _)| *number);
    let icc: Vec<u8> = icc
        .iter()
        .flat_map(|(_, d)| d.iter().copied())
        .take(MAX_EXPANDED)
        .collect();
    found.icc = Some(icc).filter(|i| !i.is_empty());
    found.size(width.into(), height.into());
    found.fact(
        "Colours",
        match (channels, adobe) {
            (1, _) => format!("grey, {depth} bits"),
            (3, Some(0)) => format!("RGB, {depth} bits each"),
            (3, _) => format!("colour (YCbCr), {depth} bits each"),
            (4, _) => format!("four inks (CMYK), {depth} bits each"),
            _ => format!("{channels} channels, {depth} bits each"),
        },
    );
    found.fact("Transparency", "none (JPEG has none)");
    found.fact(
        "Order",
        match kind {
            0xC0 | 0xC1 => "from the top (baseline)",
            0xC2 => "coarse first (progressive)",
            0xC3 | 0xC7 | 0xCB | 0xCF => "lossless",
            _ => "another method",
        },
    );
    if let Some((unit, x, y)) = density.filter(|(_, x, y)| *x > 0 && *y > 0) {
        found.fact(
            "Density",
            match unit {
                1 => format!("{x} × {y} pixels per inch"),
                2 => format!("{x} × {y} pixels per centimetre"),
                _ => format!("pixels {x} wide to {y} high"),
            },
        );
    }
    if !pixels {
        found
            .warnings
            .push("The file ends before its pixels.".into());
    }
    if height == 0 {
        found
            .warnings
            .push("The height is only known after the pixels are read.".into());
    }
    found.picture(width.into(), height.into(), undrawn("JPEG"));
    Ok(found)
}
