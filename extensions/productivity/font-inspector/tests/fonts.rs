//! Small fonts that `fixtures/make.py` makes with fontTools, damaged ones,
//! and every font of a machine held against fontTools.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, CancelToken, FontEntry, Inspection,
    Limits, Probe,
};
use ide_fonts::{FontProvider, by_script, characters};

fn budget() -> Budget {
    Budget::new(Limits::default(), CancelToken::new(), Instant::now())
}

macro_rules! file {
    ($name:literal) => {
        ArtifactInput::new($name, &include_bytes!(concat!("fixtures/", $name))[..])
    };
}

fn read(input: &ArtifactInput) -> Inspection {
    let found = FontProvider.inspect(input, &budget()).unwrap();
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
        let detail = n.detail.as_deref().unwrap_or("");
        format!("{indent}{}: {detail}\n", n.label)
    };
    i.nodes.iter().map(line).collect()
}

#[test]
fn a_font_says_what_it_is_and_has() {
    let i = read(&file!("boxes.ttf"));
    assert_eq!(i.kind, "TrueType font");
    assert_eq!(fact(&i, "Family"), "Sorite Boxes");
    assert_eq!(fact(&i, "Weight"), "400, Regular");
    assert_eq!(fact(&i, "Characters"), "8");
    assert_eq!(fact(&i, "Glyphs"), "11, 3 without a character");
    assert_eq!(fact(&i, "Shapes"), "TrueType");
    assert_eq!(
        fact(&i, "Embedding"),
        "may be embedded for viewing and printing"
    );
    let list = listed(&i);
    for line in [
        "  Hebrew: 1 of 134",
        "  liga: Ligatures",
        "  ss01: Stylistic set 1",
        "  Units per em: 1000",
        "  Ascent: 800",
        "  Height of x: 500",
        "  Designer: Example Designer",
        "  Licence: Made for Sorite's tests.",
        "Scripts with rules: DFLT, latn",
    ] {
        assert!(list.contains(line), "{line}\n{list}");
    }
    let font = &i.fonts[0];
    assert!(font.undrawn.is_none() && font.axes.is_empty());
    for (c, has) in [
        ('A', true),
        ('é', true),
        ('🙂', true),
        ('C', false),
        ('\0', false),
    ] {
        assert_eq!(font.has(c), has, "{c:?}");
    }
    assert_eq!(read(&file!("curves.otf")).kind, "OpenType font");
}

#[test]
fn a_variable_font_has_axes_and_named_styles() {
    let i = read(&file!("axes.ttf"));
    let font = &i.fonts[0];
    let axes: Vec<_> = (font.axes.iter())
        .map(|a| (a.tag.as_str(), a.name.as_str(), a.min, a.default, a.max))
        .collect();
    assert_eq!(
        axes,
        [
            ("wght", "Weight", 400.0, 400.0, 700.0),
            ("SPAC", "Spacing", 0.0, 0.0, 100.0)
        ]
    );
    assert_eq!(font.instances[1].name, "Bold");
    assert_eq!(font.instances[1].values, [700.0, 0.0]);
    assert!(listed(&i).contains("  Bold: wght 700, SPAC 0"));
}

#[test]
fn a_collection_has_several_and_woff_is_unpacked() {
    let i = read(&file!("both.ttc"));
    let families: Vec<_> = i.fonts.iter().map(|f| (f.index, &f.family[..])).collect();
    assert_eq!(families, [(0, "Sorite Boxes"), (1, "Sorite Axes")]);
    assert_eq!(fact(&i, "Fonts"), "2");

    // One of them by itself is what it was.
    let second = FontProvider.font_file(&file!("both.ttc"), 1, &budget());
    let mut second = read(&ArtifactInput::new("a.ttf", second.unwrap())).fonts;
    second[0].index = 1;
    assert_eq!(second, i.fonts[1..]);

    let woff = file!("boxes.woff");
    let (packed, plain) = (read(&woff), read(&file!("boxes.ttf")));
    assert_eq!(packed.kind, "WOFF font");
    assert_eq!(packed.fonts, plain.fonts);
    // What is handed on is a font by itself, and reads the same.
    let file = FontProvider.font_file(&woff, 0, &budget()).unwrap();
    assert!(file.len() > woff.bytes.len());
    assert_eq!(read(&ArtifactInput::new("a.ttf", file)).fonts, plain.fonts);
    // A plain file is not copied.
    let ttf = file!("boxes.ttf");
    let same = FontProvider.font_file(&ttf, 0, &budget()).unwrap();
    assert!(Arc::ptr_eq(&same, &ttf.bytes));

    let i = read(&file!("boxes.woff2"));
    assert!(i.fonts.is_empty() && i.warnings[0].contains("Brotli"));
}

#[test]
fn characters_are_counted_by_script() {
    let all: u32 = by_script(&[(0, 0x10_FFFF)]).iter().map(|s| s.2).sum();
    for (name, have, of) in by_script(&[(0, 0x10_FFFF)]) {
        assert_eq!(have, of, "{name}");
    }
    let one_by_one = (0..=0x10_FFFF).filter_map(char::from_u32).filter(|c| {
        let kind = ide_text::unicode::category(*c);
        !["control character", "private use", "not assigned"].contains(&kind)
    });
    assert_eq!(all as usize, one_by_one.count());
    let some = by_script(&[(0x20, 0x20), (0x41, 0x43), (0x3B1, 0x3B2), (0xE000, 0xE010)]);
    let some: Vec<_> = some.iter().map(|(n, have, _)| (*n, *have)).collect();
    assert_eq!(some, [("Latin", 3), ("Greek", 2), ("Common", 1)]);
}

/// Numbers that look random and are the same in every run.
struct Chance(u64);

impl Chance {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[test]
fn damaged_fonts_end_nothing() {
    let mut chance = Chance(0x5EED);
    for whole in [
        file!("boxes.ttf"),
        file!("axes.ttf"),
        file!("curves.otf"),
        file!("both.ttc"),
        file!("boxes.woff"),
    ] {
        for cut in (0..whole.bytes.len()).step_by(7) {
            let part = ArtifactInput::new(whole.name.clone(), &whole.bytes[..cut]);
            let _ = FontProvider.inspect(&part, &budget());
        }
        for _ in 0..600 {
            let mut bytes = whole.bytes.to_vec();
            for _ in 0..1 + chance.below(4) {
                let at = chance.below(bytes.len());
                bytes[at] = [0, 0xFF, 0x7F, 0x80, chance.below(256) as u8][chance.below(5)];
            }
            let broken = ArtifactInput::new(whole.name.clone(), bytes);
            let started = Instant::now();
            // Whatever it says of it, it says it soon and within limits.
            if let Ok(found) = FontProvider.inspect(&broken, &budget()) {
                found.check(&Limits::default()).unwrap();
            }
            let _ = FontProvider.font_file(&broken, 1, &budget());
            assert!(started.elapsed() < Duration::from_secs(5));
        }
    }
}

/// A `cmap` of format 12 with the groups that are given.
fn with_groups(groups: &[(u32, u32, u32)]) -> ArtifactInput {
    let mut cmap = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12, 0, 12, 0, 0];
    cmap.extend((16 + groups.len() as u32 * 12).to_be_bytes());
    cmap.extend([0; 4]);
    cmap.extend((groups.len() as u32).to_be_bytes());
    for (a, b, g) in groups {
        cmap.extend([*a, *b, *g].map(u32::to_be_bytes).concat());
    }
    let mut maxp = vec![0, 1, 0, 0, 0xFF, 0xFF];
    maxp.resize(8, 0);
    let mut out = vec![0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
    let start = 12 + 32;
    for (tag, from, len) in [(b"cmap", start + 8, cmap.len()), (b"maxp", start, 8)] {
        out.extend(tag);
        out.extend([0; 4]);
        out.extend([from as u32, len as u32].map(u32::to_be_bytes).concat());
    }
    out.extend(maxp);
    out.extend(cmap);
    ArtifactInput::new("many.ttf", out)
}

#[test]
fn a_small_file_cannot_claim_much_memory_or_time() {
    // Everything, named ten thousand times.
    let started = Instant::now();
    let i = read(&with_groups(&vec![(0, u32::MAX, 1); 10_000]));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(i.warnings.iter().any(|w| w.contains("more than Unicode")));
    let font: &FontEntry = &i.fonts[0];
    assert!(characters(&font.coverage) <= 0x11_0000);
    assert!(font.undrawn.as_ref().unwrap().contains("the shapes"));
    // Groups out of order and over each other.
    let i = read(&with_groups(&[
        (70, 75, 9),
        (65, 71, 1),
        (90, 80, 1),
        (76, 76, 2),
    ]));
    assert_eq!(i.fonts[0].coverage[..], [(65, 76)]);

    // A packed table that expands without end.
    let mut packed = Vec::new();
    let zeros = vec![0; 70 * 1024 * 1024];
    let mut encoder = flate2::read::ZlibEncoder::new(&zeros[..], flate2::Compression::best());
    std::io::Read::read_to_end(&mut encoder, &mut packed).unwrap();
    let bomb = |claimed: u32| {
        let mut out = b"wOFF\0\x01\0\0".to_vec();
        out.extend([0; 4]);
        out.extend([0, 1]);
        out.resize(44, 0);
        out.extend(b"glyf");
        out.extend(
            [64, packed.len() as u32, claimed, 0]
                .map(u32::to_be_bytes)
                .concat(),
        );
        out.extend(&packed);
        ArtifactInput::new("bomb.woff", out)
    };
    assert!(matches!(
        FontProvider.inspect(&bomb(70 * 1024 * 1024), &budget()),
        Err(ArtifactError::Limit(_))
    ));
    // One that says less than it has ends where it said.
    let small = FontProvider.inspect(&bomb(200_000), &budget());
    assert!(
        matches!(small, Err(ArtifactError::Malformed(_))),
        "{small:?}"
    );

    let cancel = CancelToken::new();
    cancel.cancel();
    let stopped = Budget::new(Limits::default(), cancel, Instant::now());
    assert_eq!(
        FontProvider.inspect(&file!("boxes.ttf"), &stopped),
        Err(ArtifactError::Cancelled)
    );
}

#[test]
fn only_fonts_are_taken() {
    let taken = |name: &str, head: &[u8]| FontProvider.sniff(&Probe { name, head });
    assert!(taken("a.ttf", &[0, 1, 0, 0]) && taken("A.OTF", b"OTTO"));
    assert!(taken("a.woff2", b"wOF2"));
    // The beginning of a TrueType font is that of other files too.
    assert!(!taken("a.bin", &[0, 1, 0, 0]) && !taken("a.ttf", b"text"));
}

/// `tests/compare.py` says how to run it.
#[test]
#[ignore = "needs the facts that compare.py writes"]
fn fonts_read_as_fonttools_reads_them() {
    let facts = std::fs::read_to_string(std::env::var("SORITE_FONTS").unwrap()).unwrap();
    let (mut same, mut others) = (0, Vec::new());
    for line in facts.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let bytes = std::fs::read(fields[0]).unwrap();
        let started = Instant::now();
        let found = FontProvider.inspect(&ArtifactInput::new(fields[0], bytes), &budget());
        let took = started.elapsed();
        let index: usize = fields[1].parse().unwrap();
        let ours = match &found {
            Err(why) => vec![why.to_string()],
            Ok(i) => {
                let f = &i.fonts[index];
                let all = f.coverage.iter().flat_map(|(a, b)| *a..=*b);
                let mixed = all.fold(0, |m, c| m ^ c.wrapping_mul(2_654_435_761));
                let axes: Vec<_> = (f.axes.iter())
                    .map(|a| format!("{}:{:.3}:{:.3}:{:.3}", a.tag, a.min, a.default, a.max))
                    .collect();
                let features: Vec<_> = f.features.iter().map(|f| &f.tag[..]).collect();
                vec![
                    f.weight.to_string(),
                    f.units_per_em.to_string(),
                    f.glyphs.to_string(),
                    characters(&f.coverage).to_string(),
                    mixed.to_string(),
                    axes.join(","),
                    f.instances.len().to_string(),
                    features.join(","),
                ]
            }
        };
        let theirs: Vec<&str> = [2, 3, 4, 5, 6, 8, 9, 10].map(|i| fields[i]).to_vec();
        let agree = ours.iter().zip(&theirs).all(|(a, b)| a == b || *b == "-");
        if agree && ours.len() == theirs.len() {
            same += 1;
        } else {
            others.push(format!("{} {index}\n  {ours:?}\n  {theirs:?}", fields[0]));
        }
        if took > Duration::from_millis(500) {
            eprintln!("{took:?} {}", fields[0]);
        }
    }
    eprintln!("{same} the same");
    assert!(others.is_empty(), "{}", others.join("\n"));
}

/// `SORITE_FONTS` names font files, one on each line of a file.
#[test]
#[ignore = "a measurement: run it alone, with --nocapture"]
fn what_it_costs() {
    let list = std::fs::read_to_string(std::env::var("SORITE_FONTS").unwrap()).unwrap();
    for path in list.lines() {
        let input = ArtifactInput::new("font", std::fs::read(path).unwrap());
        let start = Instant::now();
        let found = read(&input);
        let read = start.elapsed();
        let start = Instant::now();
        FontProvider.font_file(&input, 0, &budget()).unwrap();
        println!(
            "{path}: {} characters read in {read:.1?}, the file to draw with {:.1?}",
            fact(&found, "Characters"),
            start.elapsed()
        );
    }
}
