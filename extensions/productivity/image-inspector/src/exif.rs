//! EXIF: the values that a person asks for, and apart from them those that
//! can name a place or a person.

use crate::read::plain;

/// Most entries of one list, as a bound on damaged files.
const MAX_ENTRIES: u16 = 500;

#[derive(Debug, Default)]
pub struct Data {
    pub values: Vec<(String, String)>,
    /// Shown only when asked for.
    pub private: Vec<(String, String)>,
    /// Values that are there and not named.
    pub others: usize,
}

struct Tiff<'a> {
    bytes: &'a [u8],
    little: bool,
}

struct Entry<'a> {
    tag: u16,
    kind: u16,
    data: &'a [u8],
}

impl<'a> Tiff<'a> {
    fn u16(&self, at: usize) -> Option<u16> {
        let b = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    /// The entries of the list at `at`. One whose data is not there is left
    /// out.
    fn list(&self, at: u32) -> Vec<Entry<'a>> {
        let at = at as usize;
        let count = self.u16(at).unwrap_or(0).min(MAX_ENTRIES);
        let entry = |i: u16| {
            let at = at.checked_add(2 + usize::from(i) * 12)?;
            let kind = self.u16(at + 2)?;
            let width = match kind {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                5 | 10 | 12 => 8,
                _ => return None,
            };
            let length = (self.u32(at + 4)? as usize).checked_mul(width)?;
            let from = if length <= 4 {
                at + 8
            } else {
                self.u32(at + 8)? as usize
            };
            Some(Entry {
                tag: self.u16(at)?,
                kind,
                data: self.bytes.get(from..from.checked_add(length)?)?,
            })
        };
        (0..count).filter_map(entry).collect()
    }

    fn number(&self, e: &Entry<'_>) -> Option<u32> {
        let inner = Tiff {
            bytes: e.data,
            little: self.little,
        };
        match e.kind {
            3 => inner.u16(0).map(u32::from),
            4 => inner.u32(0),
            1 => e.data.first().map(|b| u32::from(*b)),
            _ => None,
        }
    }

    /// Value `i` of a list of fractions.
    fn fraction(&self, e: &Entry<'_>, i: usize) -> Option<(f64, f64)> {
        let inner = Tiff {
            bytes: e.data,
            little: self.little,
        };
        let (over, under) = (inner.u32(i * 8)?, inner.u32(i * 8 + 4)?);
        let part = |v: u32| {
            if e.kind == 10 {
                f64::from(v as i32)
            } else {
                f64::from(v)
            }
        };
        (under != 0 && matches!(e.kind, 5 | 10)).then(|| (part(over), part(under)))
    }
}

/// A number without needless zeros.
fn short(v: f64) -> String {
    let text = format!("{v:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub fn read(bytes: &[u8]) -> Result<Data, String> {
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return Err("cannot be read".into()),
    };
    let tiff = Tiff { bytes, little };
    let mut data = Data::default();
    let first = tiff.list(tiff.u32(4).unwrap_or(0));
    // The two lists that the first one names, and no further.
    let inner = |tag| {
        let at = first.iter().find(|e| e.tag == tag)?;
        Some(tiff.list(tiff.number(at)?))
    };
    let shot = inner(0x8769).unwrap_or_default();
    let place = inner(0x8825).unwrap_or_default();
    for e in first.iter().chain(&shot) {
        let text = || Some(plain(e.data)).filter(|t| !t.is_empty());
        let over = || tiff.fraction(e, 0);
        let named = match e.tag {
            0x8769 | 0x8825 => continue,
            0x010F => ("Maker", text()),
            0x0110 => ("Model", text()),
            0x0112 => ("Orientation", tiff.number(e).map(orientation)),
            0x0131 => ("Software", text()),
            0x0132 => ("Changed", text()),
            0x8298 => ("Copyright", text()),
            0x9003 => ("Taken", text()),
            0x829A => (
                "Exposure",
                over().map(|(n, d)| {
                    if n > 0.0 && n < d {
                        format!("1/{} s", short(d / n))
                    } else {
                        format!("{} s", short(n / d))
                    }
                }),
            ),
            0x829D => (
                "Aperture",
                over().map(|(n, d)| format!("f/{}", short(n / d))),
            ),
            0x8827 => ("Sensitivity", tiff.number(e).map(|n| format!("ISO {n}"))),
            0x920A => (
                "Focal length",
                over().map(|(n, d)| format!("{} mm", short(n / d))),
            ),
            0xA434 => ("Lens", text()),
            0x013B => {
                data.private.extend(text().map(|t| ("Artist".into(), t)));
                continue;
            }
            0xA430 => {
                data.private
                    .extend(text().map(|t| ("Camera owner".into(), t)));
                continue;
            }
            0xA431 => {
                data.private
                    .extend(text().map(|t| ("Camera serial number".into(), t)));
                continue;
            }
            0xA435 => {
                data.private
                    .extend(text().map(|t| ("Lens serial number".into(), t)));
                continue;
            }
            _ => ("", None),
        };
        match named {
            (name, Some(value)) => data.values.push((name.into(), value)),
            _ => data.others += 1,
        }
    }
    position(&tiff, &place, &mut data);
    Ok(data)
}

fn orientation(n: u32) -> String {
    match n {
        1 => "as stored",
        2 => "mirrored left to right",
        3 => "turned by 180°",
        4 => "mirrored top to bottom",
        5 => "mirrored, turned by 270° clockwise",
        6 => "turned by 90° clockwise",
        7 => "mirrored, turned by 90° clockwise",
        8 => "turned by 270° clockwise",
        _ => "unknown",
    }
    .into()
}

fn position(tiff: &Tiff<'_>, place: &[Entry<'_>], data: &mut Data) {
    let find = |tag| place.iter().find(|e| e.tag == tag);
    let degrees = |tag: u16| {
        let e = find(tag)?;
        let part = |i| tiff.fraction(e, i).map(|(n, d)| n / d);
        let whole = part(0)? + part(1).unwrap_or(0.0) / 60.0 + part(2).unwrap_or(0.0) / 3600.0;
        let side = find(tag - 1).map(|e| plain(e.data)).unwrap_or_default();
        Some(format!("{whole:.6}° {side}").trim_end().to_owned())
    };
    let mut named = 0;
    for (name, tag) in [("Latitude", 2), ("Longitude", 4)] {
        if let Some(value) = degrees(tag) {
            data.private.push((name.into(), value));
            named += 1;
        }
    }
    if let Some((n, d)) = find(6).and_then(|e| tiff.fraction(e, 0)) {
        data.private
            .push(("Height".into(), format!("{} m", short(n / d))));
        named += 1;
    }
    if named == 0 && !place.is_empty() {
        let text = format!("{} values that Sorite does not read", place.len());
        data.private.push(("Position".into(), text));
    }
}
