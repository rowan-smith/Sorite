//! PNG: its chunks, and its pixels. An animated PNG shows its main picture.

use std::io::Read;

use ide_artifacts::{ArtifactError, Budget, Picture, PictureRequest};

use crate::Found;
use crate::canvas::Canvas;
use crate::read::{be16, be32, expand, plain, size};

const SIGNATURE: usize = 8;
/// Most chunks that are looked at.
const MAX_CHUNKS: usize = 200_000;

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
    /// The data and the checksum are all there, and agree.
    sound: bool,
}

/// The chunks up to the end, a damaged length or [`MAX_CHUNKS`].
fn chunks(bytes: &[u8]) -> impl Iterator<Item = Chunk<'_>> {
    let mut at = SIGNATURE;
    std::iter::from_fn(move || {
        let length = be32(bytes, at)? as usize;
        let kind: [u8; 4] = bytes.get(at + 4..at + 8)?.try_into().ok()?;
        let from = at + 8;
        let end = from.checked_add(length)?;
        let data = &bytes[from..end.min(bytes.len())];
        let sound = be32(bytes, end).is_some_and(|sum| {
            let mut crc = flate2::Crc::new();
            crc.update(&kind);
            crc.update(data);
            crc.sum() == sum
        });
        at = end.checked_add(4)?;
        Some(Chunk { kind, data, sound })
    })
    .take(MAX_CHUNKS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    width: u32,
    height: u32,
    depth: u8,
    colour: u8,
    interlaced: bool,
}

impl Header {
    fn read(bytes: &[u8]) -> Result<Self, ArtifactError> {
        let bad = |why: &str| ArtifactError::Malformed(why.to_owned());
        let first = chunks(bytes).next().filter(|c| &c.kind == b"IHDR");
        let d = first
            .map(|c| c.data)
            .filter(|d| d.len() == 13)
            .ok_or_else(|| bad("it has no header"))?;
        let header = Self {
            width: be32(d, 0).unwrap_or(0),
            height: be32(d, 4).unwrap_or(0),
            depth: d[8],
            colour: d[9],
            interlaced: d[12] == 1,
        };
        let allowed: &[u8] = match header.colour {
            0 => &[1, 2, 4, 8, 16],
            3 => &[1, 2, 4, 8],
            2 | 4 | 6 => &[8, 16],
            _ => &[],
        };
        let side = |s| (1..=i32::MAX as u32).contains(&s);
        if !allowed.contains(&header.depth)
            || !side(header.width)
            || !side(header.height)
            || d[10] != 0
            || d[11] != 0
            || d[12] > 1
        {
            return Err(bad("its header is not one of a PNG"));
        }
        Ok(header)
    }

    fn channels(self) -> usize {
        match self.colour {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        }
    }

    fn bits(self) -> usize {
        self.channels() * usize::from(self.depth)
    }

    /// Bytes of a row of `width` pixels, without its filter.
    fn row(self, width: u32) -> usize {
        (width as usize * self.bits()).div_ceil(8)
    }
}

pub fn facts(bytes: &[u8], budget: &Budget) -> Result<Found, ArtifactError> {
    let header = Header::read(bytes)?;
    let mut found = Found::default();
    found.size(header.width, header.height);
    let (mut colours, mut clear) = (0, false);
    let (mut frames, mut loops, mut time) = (0, 0, 0);
    let (mut broken, mut ended, mut pixels) = (0, false, false);
    let mut density = None;
    let mut last = Vec::new();
    for (i, chunk) in chunks(bytes).enumerate() {
        if i.is_multiple_of(256) {
            budget.check()?;
        }
        broken += u32::from(!chunk.sound);
        let d = chunk.data;
        match &chunk.kind {
            b"PLTE" => colours = d.len() / 3,
            b"tRNS" => clear = true,
            b"IDAT" => pixels = true,
            b"IEND" => {
                ended = true;
                break;
            }
            b"pHYs" if d.len() == 9 => density = Some((be32(d, 0), be32(d, 4), d[8])),
            b"acTL" => {
                frames = be32(d, 0).unwrap_or(0);
                loops = be32(d, 4).unwrap_or(0);
            }
            b"fcTL" if d.len() == 26 => {
                let (n, of) = (be16(d, 20).unwrap_or(0), be16(d, 22).unwrap_or(0));
                time += u64::from(n) * 1000 / u64::from(if of == 0 { 100 } else { of });
            }
            b"tIME" if d.len() == 7 => {
                let year = be16(d, 0).unwrap_or(0);
                last.push((
                    "Last changed",
                    format!(
                        "{year}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
                        d[2], d[3], d[4], d[5], d[6]
                    ),
                ));
            }
            b"iCCP" => {
                if let Some((name, rest)) = split(d)
                    && let Some((0, packed)) = rest.split_first()
                {
                    match expand(packed) {
                        Ok(icc) => found.icc = Some(icc),
                        Err(why) => found
                            .warnings
                            .push(format!("The colour profile {} {why}.", plain(name))),
                    }
                }
            }
            b"sRGB" => last.push(("Colour space", "sRGB".into())),
            b"eXIf" => found.exif = Some(d.to_vec()),
            b"tEXt" => {
                if let Some((name, text)) = split(d) {
                    // Latin-1: every byte is a letter of that number.
                    let text: String = text.iter().take(4096).map(|b| char::from(*b)).collect();
                    found.text(name, text.as_bytes());
                }
            }
            b"zTXt" => {
                if let Some((name, rest)) = split(d)
                    && let Some((0, packed)) = rest.split_first()
                {
                    match expand(packed) {
                        Ok(text) => {
                            let text: String =
                                text.iter().take(4096).map(|b| char::from(*b)).collect();
                            found.text(name, text.as_bytes());
                        }
                        Err(why) => found
                            .warnings
                            .push(format!("The text {} {why}.", plain(name))),
                    }
                }
            }
            b"iTXt" => international(d, &mut found),
            _ => {}
        }
    }
    let depth = header.depth;
    found.fact(
        "Colours",
        match header.colour {
            0 => format!("grey, {depth} bits"),
            2 => format!("RGB, {depth} bits each"),
            3 => format!("palette of {colours}"),
            4 => format!("grey and alpha, {depth} bits each"),
            _ => format!("RGB and alpha, {depth} bits each"),
        },
    );
    found.fact(
        "Transparency",
        match (header.colour, clear) {
            (4 | 6, _) => "alpha channel",
            (3, true) => "palette",
            (_, true) => "one colour",
            _ => "none",
        },
    );
    if let Some((Some(x), Some(y), unit)) = density {
        found.fact(
            "Density",
            match unit {
                1 => format!(
                    "{:.0} × {:.0} pixels per inch",
                    f64::from(x) * 0.0254,
                    f64::from(y) * 0.0254
                ),
                _ => format!("pixels {x} wide to {y} high"),
            },
        );
    }
    if frames > 0 {
        found.animation(frames.into(), time, Some(loops.into()));
        found
            .warnings
            .push("Of an animated PNG, the main picture is drawn.".into());
    }
    if header.interlaced {
        found.fact("Order", "interlaced (shows coarse first)");
    }
    for (name, value) in last {
        found.fact(name, value);
    }
    if broken > 0 {
        let parts = if broken == 1 {
            "part has"
        } else {
            "parts have"
        };
        found.warnings.push(format!(
            "{broken} {parts} a wrong checksum: the file is damaged."
        ));
    }
    if !ended {
        found.warnings.push("The file ends early.".into());
    }
    let none = (!pixels).then(|| "The file has no pixels.".to_owned());
    found.picture(header.width, header.height, none);
    Ok(found)
}

/// A name that ends with a zero, and the rest.
fn split(d: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = d.iter().take(80).position(|b| *b == 0)?;
    Some((&d[..end], &d[end + 1..]))
}

/// A text with a language: name, packed?, method, language, translated
/// name, text.
fn international(d: &[u8], found: &mut Found) {
    let Some((name, rest)) = split(d) else {
        return;
    };
    let (Some(packed), Some(rest)) = (rest.first(), rest.get(2..)) else {
        return;
    };
    let mut rest = rest;
    for _ in 0..2 {
        let Some(end) = rest.iter().position(|b| *b == 0) else {
            return;
        };
        rest = &rest[end + 1..];
    }
    let text = match packed {
        0 => Ok(rest.to_vec()),
        _ => expand(rest),
    };
    match text {
        Ok(text) if name == b"XML:com.adobe.xmp" => {
            if text.len() > crate::MAX_EXPANDED {
                found.warnings.push(format!(
                    "The XMP metadata is too large: {}.",
                    size(text.len() as u64)
                ));
            } else {
                found.xmp = Some(text);
            }
        }
        Ok(text) => found.text(name, &text),
        Err(why) => found
            .warnings
            .push(format!("The text {} {why}.", plain(name))),
    }
}

/// The data of all `IDAT` chunks as one stream.
struct Packed<'a, I: Iterator<Item = Chunk<'a>>> {
    chunks: I,
    now: &'a [u8],
}

impl<'a, I: Iterator<Item = Chunk<'a>>> Read for Packed<'a, I> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.now.is_empty() {
            match self.chunks.next() {
                Some(chunk) if &chunk.kind == b"IDAT" => self.now = chunk.data,
                Some(_) => {}
                None => return Ok(0),
            }
        }
        self.now.read(out)
    }
}

/// How a row's bytes become pixels.
struct Colours {
    header: Header,
    palette: Vec<[u8; 4]>,
    /// The colour that is transparent, as it is stored.
    clear: Option<[u16; 3]>,
}

impl Colours {
    fn read(header: Header, bytes: &[u8]) -> Self {
        let mut palette = Vec::new();
        let mut clear = None;
        for chunk in chunks(bytes).take_while(|c| &c.kind != b"IDAT") {
            let d = chunk.data;
            match &chunk.kind {
                b"PLTE" => {
                    let colours = d.chunks_exact(3).take(256);
                    palette = colours.map(|c| [c[0], c[1], c[2], 255]).collect();
                }
                b"tRNS" if header.colour == 3 => {
                    for (colour, alpha) in palette.iter_mut().zip(d) {
                        colour[3] = *alpha;
                    }
                }
                b"tRNS" if header.colour == 0 => {
                    clear = be16(d, 0).map(|v| [v, v, v]);
                }
                b"tRNS" if header.colour == 2 => {
                    clear = (|| Some([be16(d, 0)?, be16(d, 2)?, be16(d, 4)?]))();
                }
                _ => {}
            }
        }
        Self {
            header,
            palette,
            clear,
        }
    }

    /// Pixel `x` of a row without its filter.
    fn pixel(&self, row: &[u8], x: usize) -> [u8; 4] {
        let depth = usize::from(self.header.depth);
        let sample = |i: usize| -> u16 {
            match depth {
                16 => u16::from_be_bytes([row[i * 2], row[i * 2 + 1]]),
                8 => row[i].into(),
                _ => {
                    let shift = 8 - depth - (i * depth) % 8;
                    u16::from(row[i * depth / 8] >> shift) & ((1 << depth) - 1)
                }
            }
        };
        // To eight bits: the high byte of sixteen, fewer spread over all.
        let eight = |v: u16| match depth {
            16 => (v >> 8) as u8,
            8 => v as u8,
            _ => (v * 255 / ((1 << depth) - 1)) as u8,
        };
        let alpha = |stored: [u16; 3]| if self.clear == Some(stored) { 0 } else { 255 };
        match self.header.colour {
            0 => {
                let v = sample(x);
                let grey = eight(v);
                [grey, grey, grey, alpha([v; 3])]
            }
            2 => {
                let c = [sample(x * 3), sample(x * 3 + 1), sample(x * 3 + 2)];
                [eight(c[0]), eight(c[1]), eight(c[2]), alpha(c)]
            }
            3 => {
                let at = usize::from(sample(x));
                self.palette.get(at).copied().unwrap_or([0, 0, 0, 255])
            }
            4 => {
                let grey = eight(sample(x * 2));
                [grey, grey, grey, eight(sample(x * 2 + 1))]
            }
            _ => [0, 1, 2, 3].map(|i| eight(sample(x * 4 + i))),
        }
    }
}

/// Undo a row's filter with the row above.
fn unfilter(filter: u8, row: &mut [u8], above: &[u8], step: usize) -> bool {
    match filter {
        0 => {}
        1 => {
            for i in step..row.len() {
                row[i] = row[i].wrapping_add(row[i - step]);
            }
        }
        2 => {
            for (b, up) in row.iter_mut().zip(above) {
                *b = b.wrapping_add(*up);
            }
        }
        3 => {
            for i in 0..row.len() {
                let left = if i < step {
                    0
                } else {
                    u16::from(row[i - step])
                };
                let mean = (left + u16::from(above[i])) / 2;
                row[i] = row[i].wrapping_add(mean as u8);
            }
        }
        4 => {
            for i in 0..row.len() {
                let (left, corner) = match i.checked_sub(step) {
                    Some(j) => (i16::from(row[j]), i16::from(above[j])),
                    None => (0, 0),
                };
                let up = i16::from(above[i]);
                let guess = left + up - corner;
                let (a, b, c) = (
                    (guess - left).abs(),
                    (guess - up).abs(),
                    (guess - corner).abs(),
                );
                let best = if a <= b && a <= c {
                    left
                } else if b <= c {
                    up
                } else {
                    corner
                };
                row[i] = row[i].wrapping_add(best as u8);
            }
        }
        _ => return false,
    }
    true
}

/// Start and step, across and down, of the seven passes.
const PASSES: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

pub fn draw(
    bytes: &[u8],
    request: &PictureRequest,
    budget: &Budget,
) -> Result<Picture, ArtifactError> {
    let header = Header::read(bytes)?;
    let mut canvas = Canvas::new(header.width, header.height, request)?;
    let colours = Colours::read(header, bytes);
    let mut packed = flate2::read::ZlibDecoder::new(Packed {
        chunks: chunks(bytes),
        now: &[],
    });
    let step = header.bits().div_ceil(8);
    let whole = [(0, 0, 1, 1)];
    let passes = if header.interlaced {
        &PASSES[..]
    } else {
        &whole
    };
    let mut done = 0u64;
    let mut ends = None;
    'passes: for &(x0, y0, dx, dy) in passes {
        let width = header.width.saturating_sub(x0).div_ceil(dx);
        let height = header.height.saturating_sub(y0).div_ceil(dy);
        if width == 0 || height == 0 {
            continue;
        }
        let length = header.row(width);
        let (mut row, mut above) = (vec![0; length], vec![0; length]);
        for y in 0..height {
            budget.check()?;
            let mut filter = [0];
            let read = packed
                .read_exact(&mut filter)
                .and_then(|()| packed.read_exact(&mut row));
            if read.is_err() || !unfilter(filter[0], &mut row, &above, step) {
                ends = Some(y);
                break 'passes;
            }
            if header.interlaced {
                for x in 0..width {
                    canvas.place(x0 + x * dx, y0 + y * dy, colours.pixel(&row, x as usize));
                }
            } else {
                canvas.row(y, (0..width as usize).map(|x| colours.pixel(&row, x)));
            }
            done += u64::from(width);
            std::mem::swap(&mut row, &mut above);
        }
    }
    let mut notes = Vec::new();
    if let Some(y) = ends {
        if done == 0 {
            return Err(ArtifactError::Malformed("its pixels cannot be read".into()));
        }
        notes.push(if header.interlaced {
            "The pixels are damaged or end early: the picture is coarse or has gaps.".into()
        } else {
            format!(
                "The pixels are damaged or end early: {y} of {} rows are drawn.",
                header.height
            )
        });
    }
    Ok(canvas.finish(notes))
}

/// The size of a PNG within another file.
pub fn measure(bytes: &[u8]) -> Option<(u32, u32)> {
    let signed = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    let header = signed.then(|| Header::read(bytes).ok()).flatten()?;
    Some((header.width, header.height))
}
