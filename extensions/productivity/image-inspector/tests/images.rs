//! Real small files of each format (`fixtures/make.py` makes them with
//! Pillow), damaged ones, and pixels held against the `png` crate.

use std::time::{Duration, Instant};

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, CancelToken, Inspection, Limits,
    Picture, PictureRequest, Probe,
};
use ide_images::{ImageProvider, PRIVATE, XMP};

const WHOLE: PictureRequest = PictureRequest {
    index: 0,
    max_side: 4096,
    max_pixels: 8_000_000,
};

fn budget() -> Budget {
    Budget::new(Limits::default(), CancelToken::new(), Instant::now())
}

macro_rules! file {
    ($name:literal) => {
        ArtifactInput::new($name, &include_bytes!(concat!("fixtures/", $name))[..])
    };
}

fn read(input: &ArtifactInput) -> Inspection {
    let head = &input.bytes[..input.bytes.len().min(Probe::HEAD)];
    assert!(
        ImageProvider.sniff(&Probe {
            name: &input.name,
            head
        }),
        "{}",
        input.name
    );
    let found = ImageProvider.inspect(input, &budget()).unwrap();
    found.check(&Limits::default()).unwrap();
    found
}

fn fact<'a>(i: &'a Inspection, name: &str) -> &'a str {
    let found = i.summary.iter().find(|(n, _)| n == name);
    found.map_or("", |(_, v)| v)
}

fn listed(i: &Inspection) -> String {
    let line = |n: &ide_artifacts::MetaNode| {
        let indent = "  ".repeat(n.depth.into());
        format!(
            "{indent}{}: {}\n",
            n.label,
            n.detail.as_deref().unwrap_or("")
        )
    };
    i.nodes.iter().map(line).collect()
}

fn draw(input: &ArtifactInput, request: PictureRequest) -> Picture {
    let picture = ImageProvider.picture(input, &request, &budget()).unwrap();
    picture.check(&request).unwrap();
    picture
}

/// The drawing of `make.py`.
fn drawing(x: u32, y: u32) -> [u8; 4] {
    let alpha = if x > 2 { 255 } else { x * 80 };
    [x * 20, y * 25, 200 - x * y, alpha].map(|v| v as u8)
}

#[test]
fn a_photo_says_what_it_is_and_keeps_where_it_was_taken_apart() {
    let photo = file!("photo.jpg");
    let i = read(&photo);
    assert_eq!(i.kind, "JPEG image");
    assert_eq!(fact(&i, "Size"), "12 × 9 pixels");
    assert_eq!(fact(&i, "Order"), "from the top (baseline)");
    assert_eq!(fact(&i, "Density"), "72 × 72 pixels per inch");
    assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    let list = listed(&i);
    for line in [
        "Colour profile: sRGB built-in, RGB, ",
        "  Maker: Example Cameras\n",
        "  Model: One\n",
        "  Orientation: turned by 90° clockwise\n",
        "  Exposure: 1/250 s\n",
        "  Aperture: f/2.8\n",
        "  Sensitivity: ISO 200\n",
        "  Taken: 2026:05:04 10:20:30\n",
        "Place and person: 4 values, open to see\n",
        "XMP metadata: ",
        "  Comment: A comment\n",
    ] {
        assert!(list.contains(line), "{line} in\n{list}");
    }
    // Said to be there, and nowhere what they are.
    let all = format!("{i:?}");
    for hidden in ["51.5", "0.125", "Alex", "SN-12345", "Exampletown"] {
        assert!(!all.contains(hidden), "{hidden} in {all}");
    }
    let text = ImageProvider
        .document(&photo, PRIVATE, &budget())
        .unwrap()
        .text;
    assert_eq!(
        text,
        "Artist: Alex Example\nCamera serial number: SN-12345\n\
         Latitude: 51.500000° N\nLongitude: 0.125000° W\n"
    );
    let xmp = ImageProvider.document(&photo, XMP, &budget()).unwrap();
    assert!(xmp.text.contains("<city>Exampletown</city>"));
    assert_eq!(xmp.language.as_deref(), Some("xml"));

    let grey = read(&file!("grey-progressive.jpg"));
    assert_eq!(fact(&grey, "Colours"), "grey, 8 bits");
    assert_eq!(fact(&grey, "Order"), "coarse first (progressive)");
    assert!(
        grey.pictures[0]
            .undrawn
            .as_deref()
            .unwrap()
            .contains("JPEG")
    );
}

#[test]
fn animations_say_their_frames_time_and_repeats() {
    for (input, loops) in [
        (file!("three.gif"), "repeats without end"),
        (file!("three.webp"), "plays 2 times"),
        (file!("three.png"), "plays 3 times"),
    ] {
        let i = read(&input);
        assert_eq!(fact(&i, "Size"), "12 × 9 pixels", "{}", input.name);
        assert_eq!(
            fact(&i, "Animation"),
            format!("3 frames, 0.35 s, {loops}"),
            "{}",
            input.name
        );
    }
    assert_eq!(fact(&read(&file!("three.gif")), "Transparency"), "palette");
}

#[test]
fn webp_has_its_size_kind_and_metadata() {
    let lossy = read(&file!("lossy.webp"));
    assert_eq!(fact(&lossy, "Size"), "12 × 9 pixels");
    assert_eq!(fact(&lossy, "Compression"), "with loss");
    assert_eq!(fact(&lossy, "Transparency"), "none");
    let lossless = read(&file!("lossless.webp"));
    assert_eq!(fact(&lossless, "Size"), "12 × 9 pixels");
    assert_eq!(fact(&lossless, "Compression"), "without loss");
    assert_eq!(fact(&lossless, "Transparency"), "alpha channel");
    assert!(listed(&lossless).contains("Model: One"));
    assert!(lossless.documents.iter().any(|d| d.key == PRIVATE));
}

#[test]
fn a_png_has_its_texts_and_its_pixels() {
    let input = file!("texts.png");
    let i = read(&input);
    assert_eq!(fact(&i, "Colours"), "RGB and alpha, 8 bits each");
    assert_eq!(fact(&i, "Density"), "144 × 144 pixels per inch");
    let list = listed(&i);
    assert!(list.contains("  Title: Café\n"), "{list}");
    assert!(list.contains("  Notes: packed packed"), "{list}");
    assert!(list.contains("  Beschreibung: Grüße\n"), "{list}");
    assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    assert!(i.documents.iter().any(|d| d.key == XMP));
    let picture = draw(&input, WHOLE);
    assert_eq!((picture.width, picture.height, picture.reduced), (12, 9, 1));
    for y in 0..9 {
        for x in 0..12 {
            assert_eq!(picture.pixel(x, y), Some(drawing(x, y)), "{x}, {y}");
        }
    }
    assert_eq!((picture.transparent, picture.partly), (9, 18));
    assert_eq!(picture.pixel(12, 0), None);
}

#[test]
fn bitmaps_and_icons_are_drawn() {
    let bmp = file!("colours.bmp");
    assert_eq!(fact(&read(&bmp), "Colours"), "24 bits for each pixel");
    let picture = draw(&bmp, WHOLE);
    for (x, y) in [(3, 0), (11, 0), (5, 8), (11, 8)] {
        assert_eq!(picture.pixel(x, y), Some(drawing(x, y)), "{x}, {y}");
    }
    let palette = file!("palette.bmp");
    assert!(fact(&read(&palette), "Colours").starts_with("palette of "));
    assert_eq!(draw(&palette, WHOLE).width, 12);

    for input in [file!("sizes.ico"), file!("packed.ico")] {
        let i = read(&input);
        assert_eq!(i.kind, "Windows icon");
        for (index, entry) in i.pictures.iter().enumerate() {
            assert_eq!(entry.undrawn, None);
            let picture = draw(&input, PictureRequest { index, ..WHOLE });
            assert_eq!((picture.width, picture.height), (entry.width, entry.height));
            // Clear at the left edge, which the smaller sizes mix with the
            // pixels beside it.
            let edge = picture.pixel(0, 0).unwrap()[3];
            assert!(edge < 128 && (edge == 0 || entry.width < 48), "{edge}");
            assert_eq!(picture.pixel(entry.width - 1, 0).unwrap()[3], 255);
        }
        let none = PictureRequest { index: 9, ..WHOLE };
        assert!(ImageProvider.picture(&input, &none, &budget()).is_err());
    }
    let sizes = read(&file!("sizes.ico"));
    assert_eq!(fact(&sizes, "Sizes"), "16 × 16, 32 × 32, 48 × 48");
}

/// Numbers that look random and are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> usize {
        (self.next() % n) as usize
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend(crc.sum().to_be_bytes());
}

/// A PNG whose rows are random bytes with random filters: valid, whatever
/// they mean.
fn noise(
    n: &mut Numbers,
    width: u32,
    height: u32,
    colour: u8,
    depth: u8,
    interlaced: bool,
) -> Vec<u8> {
    let channels = [1, 0, 3, 1, 2, 0, 4][usize::from(colour)];
    let bits = channels * usize::from(depth);
    let passes: &[(u32, u32, u32, u32)] = if interlaced {
        &[
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ]
    } else {
        &[(0, 0, 1, 1)]
    };
    let mut raw = Vec::new();
    for (x0, y0, dx, dy) in passes {
        let w = width.saturating_sub(*x0).div_ceil(*dx) as usize;
        let h = height.saturating_sub(*y0).div_ceil(*dy);
        if w == 0 {
            continue;
        }
        for _ in 0..h {
            raw.push(n.below(5) as u8);
            raw.extend((0..(w * bits).div_ceil(8)).map(|_| n.next() as u8));
        }
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
    header.extend([depth, colour, 0, 0, interlaced.into()]);
    chunk(&mut out, b"IHDR", &header);
    if colour == 3 {
        let colours = 1usize << depth;
        let palette: Vec<u8> = (0..colours * 3).map(|_| n.next() as u8).collect();
        chunk(&mut out, b"PLTE", &palette);
        let clear: Vec<u8> = (0..colours / 2).map(|_| n.next() as u8).collect();
        chunk(&mut out, b"tRNS", &clear);
    }
    if matches!(colour, 0 | 2) && depth <= 8 {
        let most = (1u64 << depth) - 1;
        let key = (0..channels).flat_map(|_| ((n.next() & most) as u16).to_be_bytes());
        let key: Vec<u8> = key.collect();
        chunk(&mut out, b"tRNS", &key);
    }
    let mut packed = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::ZlibEncoder::new(&raw[..], flate2::Compression::fast()),
        &mut packed,
    )
    .unwrap();
    // In parts of any size, as writers do.
    for part in packed.chunks(1 + n.below(700)) {
        chunk(&mut out, b"IDAT", part);
    }
    chunk(&mut out, b"IEND", &[]);
    out
}

fn with_the_png_crate(bytes: &[u8]) -> Vec<u8> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().unwrap();
    let mut out = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut out).unwrap();
    let out = &out[..info.buffer_size()];
    match info.color_type {
        png::ColorType::Grayscale => out.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => out
            .chunks(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Rgb => out
            .chunks(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::Rgba => out.to_vec(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_kind_of_png_is_drawn_as_the_png_crate_reads_it() {
    let mut n = Numbers(0x5EED_0F14);
    let kinds: &[(u8, &[u8])] = &[
        (0, &[1, 2, 4, 8, 16]),
        (2, &[8, 16]),
        (3, &[1, 2, 4, 8]),
        (4, &[8, 16]),
        (6, &[8, 16]),
    ];
    let mut seen = 0;
    for (colour, depths) in kinds {
        for depth in *depths {
            for interlaced in [false, true] {
                for _ in 0..12 {
                    let (w, h) = (1 + n.below(37) as u32, 1 + n.below(37) as u32);
                    let bytes = noise(&mut n, w, h, *colour, *depth, interlaced);
                    let theirs = with_the_png_crate(&bytes);
                    let input = ArtifactInput::new("noise.png", bytes);
                    let what = format!("{w} × {h}, colour {colour}, {depth} bits, {interlaced}");
                    assert!(read(&input).warnings.is_empty(), "{what}");
                    let ours = draw(&input, WHOLE);
                    assert_eq!((ours.width, ours.height), (w, h), "{what}");
                    assert!(ours.rgba == theirs, "{what}");
                    let clear = theirs.chunks(4).filter(|p| p[3] == 0).count() as u64;
                    assert_eq!(ours.transparent, clear, "{what}");
                    seen += 1;
                }
            }
        }
    }
    assert_eq!(seen, 15 * 2 * 12);
}

#[test]
fn made_smaller_each_pixel_is_the_mean_of_those_it_stands_for() {
    let mut n = Numbers(77);
    for (colour, depth) in [(6, 8), (2, 8)] {
        let bytes = noise(&mut n, 31, 17, colour, depth, false);
        let input = ArtifactInput::new("noise.png", bytes);
        let whole = draw(&input, WHOLE);
        let small = draw(
            &input,
            PictureRequest {
                max_side: 8,
                ..WHOLE
            },
        );
        assert_eq!((small.width, small.height, small.reduced), (8, 5, 4));
        assert_eq!(small.transparent, whole.transparent);
        for y in 0..5 {
            for x in 0..8 {
                let cells =
                    (y * 4..y * 4 + 4).flat_map(|b| (x * 4..x * 4 + 4).map(move |a| (a, b)));
                let cells: Vec<[u8; 4]> = cells.filter_map(|(a, b)| whole.pixel(a, b)).collect();
                let alpha: u64 = cells.iter().map(|c| u64::from(c[3])).sum();
                let mean = |i: usize| {
                    let sum: u64 = cells
                        .iter()
                        .map(|c| u64::from(c[i]) * u64::from(c[3]))
                        .sum();
                    sum.checked_div(alpha).unwrap_or(0) as u8
                };
                let expected = [
                    mean(0),
                    mean(1),
                    mean(2),
                    (alpha / cells.len() as u64) as u8,
                ];
                assert_eq!(small.pixel(x, y), Some(expected), "{x}, {y}");
            }
        }
    }
    // A bitmap is stored from the bottom: the same picture upright.
    let small = draw(
        &file!("colours.bmp"),
        PictureRequest {
            max_side: 3,
            ..WHOLE
        },
    );
    let top = small.pixel(0, 0).unwrap();
    let bottom = small.pixel(0, 2).unwrap();
    assert!(top[1] < bottom[1], "{top:?} {bottom:?}");
}

#[test]
fn a_small_file_cannot_claim_much_memory_or_time() {
    let png = |width: u32, height: u32, raw: &[u8]| {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
        header.extend([8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &header);
        let mut packed = Vec::new();
        let mut encoder = flate2::read::ZlibEncoder::new(raw, flate2::Compression::best());
        std::io::Read::read_to_end(&mut encoder, &mut packed).unwrap();
        chunk(&mut out, b"IDAT", &packed);
        chunk(&mut out, b"IEND", &[]);
        ArtifactInput::new("bomb.png", out)
    };
    // Said in words, and refused before anything is drawn.
    let huge = png(2_000_000_000, 2_000_000_000, &[0; 100]);
    let i = read(&huge);
    let why = i.pictures[0].undrawn.as_deref().unwrap();
    assert!(why.contains("100 million pixels"), "{why}");
    assert!(matches!(
        ImageProvider.picture(&huge, &WHOLE, &budget()),
        Err(ArtifactError::Limit(_))
    ));
    // As large as may be drawn: no larger than was asked for.
    let large = png(10_000, 10_000, &vec![0; 40_001 * 40]);
    let picture = draw(&large, WHOLE);
    assert!(u64::from(picture.width) * u64::from(picture.height) <= WHOLE.max_pixels);
    assert_eq!(picture.reduced, 4);
    assert!(
        picture.notes[0].contains("40 of 10000 rows"),
        "{:?}",
        picture.notes
    );
    // A text that expands without end is cut off.
    let mut bytes = png(1, 1, &[0; 5]).bytes.to_vec();
    bytes.truncate(33);
    let mut packed = Vec::new();
    let zeros = vec![b'a'; 20_000_000];
    let mut encoder = flate2::read::ZlibEncoder::new(&zeros[..], flate2::Compression::best());
    std::io::Read::read_to_end(&mut encoder, &mut packed).unwrap();
    chunk(&mut bytes, b"zTXt", &[b"Long\0\0", &packed[..]].concat());
    let i = read(&ArtifactInput::new("text.png", bytes));
    let why = i.warnings.join(" ");
    assert!(
        why.contains("The text Long expands to more than 1.0 MiB"),
        "{why}"
    );
    // The clock and the person can end it.
    let none = Limits {
        time: Duration::ZERO,
        ..Limits::default()
    };
    let late = Budget::new(none, CancelToken::new(), Instant::now());
    assert_eq!(
        ImageProvider.picture(&file!("texts.png"), &WHOLE, &late),
        Err(ArtifactError::TimedOut)
    );
    let cancel = CancelToken::new();
    cancel.cancel();
    let stopped = Budget::new(Limits::default(), cancel, Instant::now());
    assert_eq!(
        ImageProvider.inspect(&file!("three.gif"), &stopped),
        Err(ArtifactError::Cancelled)
    );
}

#[test]
fn damaged_files_are_said_to_be_and_end_nothing() {
    let whole = file!("texts.png");
    let mut broken = whole.bytes.to_vec();
    let at = broken.windows(4).position(|w| w == b"IDAT").unwrap() + 20;
    broken[at] ^= 0x55;
    let i = read(&ArtifactInput::new("broken.png", broken));
    assert_eq!(
        i.warnings,
        ["1 part has a wrong checksum: the file is damaged."]
    );

    let files = [
        file!("photo.jpg"),
        file!("grey-progressive.jpg"),
        file!("three.gif"),
        file!("three.webp"),
        file!("lossy.webp"),
        file!("lossless.webp"),
        file!("three.png"),
        file!("texts.png"),
        file!("sizes.ico"),
        file!("packed.ico"),
        file!("colours.bmp"),
        file!("palette.bmp"),
    ];
    let mut n = Numbers(0xBAD_F00D);
    let try_it = |name: &str, bytes: Vec<u8>| {
        let input = ArtifactInput::new(name, bytes);
        let Ok(i) = ImageProvider.inspect(&input, &budget()) else {
            return;
        };
        i.check(&Limits::default()).unwrap();
        for document in &i.documents {
            let _ = ImageProvider.document(&input, &document.key, &budget());
        }
        for index in 0..i.pictures.len().min(3) {
            let request = PictureRequest {
                index,
                max_side: 64,
                max_pixels: 4096,
            };
            if let Ok(p) = ImageProvider.picture(&input, &request, &budget()) {
                p.check(&request).unwrap();
            }
        }
    };
    for file in &files {
        // Every length of a short file, and some of a longer one.
        for end in (0..file.bytes.len()).step_by(1 + file.bytes.len() / 800) {
            try_it(&file.name, file.bytes[..end].to_vec());
        }
        for _ in 0..600 {
            let mut bytes = file.bytes.to_vec();
            for _ in 0..1 + n.below(4) {
                let at = n.below(bytes.len().min(900) as u64);
                bytes[at] = match n.below(4) {
                    0 => 0xFF,
                    1 => 0,
                    _ => n.next() as u8,
                };
            }
            try_it(&file.name, bytes);
        }
    }
}

#[test]
fn only_images_are_taken() {
    let takes = |name: &str, head: &[u8]| ImageProvider.sniff(&Probe { name, head });
    // What the file is decides, not its name.
    assert!(takes("a.jpg", b"\x89PNG\r\n\x1a\n"));
    assert!(!takes("a.png", b"PK\x03\x04"));
    // These beginnings are common: the name must agree.
    assert!(!takes("data.bin", &[0, 0, 1, 0, 1, 0]));
    assert!(!takes("notes.txt", b"BMW is a car maker"));
    assert!(takes("a.cur", &[0, 0, 2, 0, 1, 0]));
    assert!(!takes("", b""));
}

/// Held against another reader: a folder of pictures, each with the pixels
/// that Pillow reads (`x.png` and `x.png.rgba`).
#[test]
#[ignore = "needs SORITE_IMAGES, a folder made by tests/compare.py"]
fn pictures_are_drawn_as_another_reader_does() {
    let folder = std::env::var("SORITE_IMAGES").unwrap();
    let mut seen = 0;
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let Ok(theirs) = std::fs::read(format!("{}.rgba", path.display())) else {
            continue;
        };
        let name = path.file_name().unwrap().to_string_lossy();
        let input = ArtifactInput::new(name.clone(), std::fs::read(&path).unwrap());
        assert!(draw(&input, WHOLE).rgba == theirs, "{name}");
        seen += 1;
    }
    assert!(seen > 0);
    eprintln!("{seen} pictures are the same");
}
