//! Colours as CSS writes them (CSS Color 4): read from text, turned into
//! sRGB, written back in another notation. Arithmetic only.

/// A colour in sRGB, each channel and the alpha from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colour {
    pub rgb: [f64; 3],
    pub alpha: f64,
}

/// How a colour is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Notation {
    Hex,
    Rgb,
    Hsl,
    Hwb,
    Lab,
    Lch,
    Oklab,
    Oklch,
    Named,
}

/// A colour read from text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Read {
    pub colour: Colour,
    pub notation: Notation,
    /// sRGB cannot show it: the nearest it can is shown.
    pub clipped: bool,
    /// Bytes it takes.
    pub len: usize,
}

/// Longest colour function read, in bytes.
const MAX_FUNCTION: usize = 120;

impl Colour {
    /// The channels and alpha as bytes.
    pub fn bytes(self) -> [u8; 4] {
        let [r, g, b] = self.rgb;
        [r, g, b, self.alpha].map(|v| {
            // Clamped to a byte first.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let byte = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            byte
        })
    }

    /// Written in `notation`. A name only where one is exactly this colour.
    pub fn write(self, notation: Notation) -> Option<String> {
        let [r, g, b, a] = self.bytes();
        let alpha = if a == 255 {
            String::new()
        } else {
            format!(" / {}", number(self.alpha, 3))
        };
        Some(match notation {
            Notation::Hex if a == 255 => format!("#{r:02x}{g:02x}{b:02x}"),
            Notation::Hex => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
            Notation::Rgb => format!("rgb({r} {g} {b}{alpha})"),
            Notation::Hsl => {
                let (h, s, l) = to_hsl(self.rgb);
                format!(
                    "hsl({} {}% {}%{alpha})",
                    number(h, 1),
                    number(s * 100.0, 1),
                    number(l * 100.0, 1)
                )
            }
            Notation::Hwb => {
                let (h, _, _) = to_hsl(self.rgb);
                let [r, g, b] = self.rgb;
                let (white, black) = (r.min(g).min(b), 1.0 - r.max(g).max(b));
                format!(
                    "hwb({} {}% {}%{alpha})",
                    number(h, 1),
                    number(white * 100.0, 1),
                    number(black * 100.0, 1)
                )
            }
            Notation::Oklch | Notation::Oklab => {
                let [l, x, y] = to_oklab(self.rgb);
                if notation == Notation::Oklab {
                    format!(
                        "oklab({} {} {}{alpha})",
                        number(l, 5),
                        number(x, 5),
                        number(y, 5)
                    )
                } else {
                    let (c, h) = polar(x, y);
                    format!(
                        "oklch({} {} {}{alpha})",
                        number(l, 5),
                        number(c, 5),
                        number(h, 2)
                    )
                }
            }
            Notation::Named => {
                let code = u32::from_be_bytes([0, r, g, b]);
                let found = NAMES.iter().find(|(_, c)| a == 255 && *c == code)?;
                found.0.to_owned()
            }
            Notation::Lab | Notation::Lch => return None,
        })
    }

    /// This colour over an opaque one.
    pub fn over(self, below: Colour) -> Colour {
        let mut rgb = self.rgb;
        for (c, under) in rgb.iter_mut().zip(below.rgb) {
            *c = *c * self.alpha + under * (1.0 - self.alpha);
        }
        Colour { rgb, alpha: 1.0 }
    }

    /// The contrast ratio of WCAG 2 between two opaque colours, 1 to 21.
    pub fn contrast(self, other: Colour) -> f64 {
        let luminance = |c: Colour| {
            let [r, g, b] = c.rgb.map(linear);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (luminance(self), luminance(other));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// At most `digits` after the point, without zeros at the end.
fn number(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    if text == "-0" { "0" } else { text }.to_owned()
}

/// The colour that `text` begins with: `#…`, a function or a name. What
/// depends on something else (`var(…)`, `calc(…)`, `from …`) is none.
pub fn read(text: &str) -> Option<Read> {
    if let Some(digits) = text.strip_prefix('#') {
        let len = digits.bytes().take_while(u8::is_ascii_hexdigit).count();
        let ends = digits[len..].chars().next();
        if ends.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            return None;
        }
        return hex(&digits[..len]);
    }
    let word = text
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        .count();
    let (name, rest) = (&text[..word], &text[word..]);
    if name.is_empty() || name.len() > 24 {
        return None;
    }
    if let Some(inside) = rest.strip_prefix('(') {
        let end = inside.bytes().take(MAX_FUNCTION).position(|b| b == b')')?;
        let (notation, colour, clipped) = function(name, &inside[..end])?;
        return Some(Read {
            colour,
            notation,
            clipped,
            len: word + end + 2,
        });
    }
    let name = name.to_ascii_lowercase();
    let (code, alpha) = if name == "transparent" {
        (0, 0.0)
    } else {
        let at = NAMES.binary_search_by(|(n, _)| (*n).cmp(&name)).ok()?;
        (NAMES[at].1, 1.0)
    };
    let [_, r, g, b] = code.to_be_bytes();
    Some(Read {
        colour: Colour {
            rgb: [r, g, b].map(|c| f64::from(c) / 255.0),
            alpha,
        },
        notation: Notation::Named,
        clipped: false,
        len: word,
    })
}

fn hex(digits: &str) -> Option<Read> {
    let value = u32::from_str_radix(digits, 16).ok()?;
    let short = digits.len() <= 4;
    let channels = match digits.len() {
        3 | 4 => digits.len(),
        6 | 8 => digits.len() / 2,
        _ => return None,
    };
    let at = |i: usize| {
        let bits = if short { 4 } else { 8 };
        let part = (value >> (bits * (channels - 1 - i))) & ((1 << bits) - 1);
        f64::from(if short { part * 17 } else { part }) / 255.0
    };
    Some(Read {
        colour: Colour {
            rgb: [at(0), at(1), at(2)],
            alpha: if channels == 4 { at(3) } else { 1.0 },
        },
        notation: Notation::Hex,
        clipped: false,
        len: digits.len() + 1,
    })
}

/// One argument: a number, a percentage, an angle or `none`.
#[derive(Clone, Copy)]
enum Arg {
    Number(f64),
    Percent(f64),
    /// Degrees.
    Angle(f64),
}

fn arg(text: &str) -> Option<Arg> {
    let text = text.to_ascii_lowercase();
    if text == "none" {
        return Some(Arg::Number(0.0));
    }
    type Unit = (&'static str, fn(f64) -> Arg);
    let units: [Unit; 5] = [
        ("%", |v| Arg::Percent(v / 100.0)),
        ("grad", |v| Arg::Angle(v * 0.9)),
        ("deg", Arg::Angle),
        ("rad", |v| Arg::Angle(v.to_degrees())),
        ("turn", |v| Arg::Angle(v * 360.0)),
    ];
    let (number, make) = units
        .iter()
        .find_map(|(unit, make)| text.strip_suffix(unit).map(|n| (n, *make)))
        .unwrap_or((&text, Arg::Number as fn(f64) -> Arg));
    // Not what Rust also reads: `inf`, `nan`.
    let plain = |b: u8| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e');
    if !number.bytes().all(plain) || !number.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: f64 = number.parse().ok()?;
    value.is_finite().then(|| make(value))
}

impl Arg {
    /// As a number, where 100 % is `whole`.
    fn of(self, whole: f64) -> Option<f64> {
        match self {
            Arg::Number(v) => Some(v),
            Arg::Percent(v) => Some(v * whole),
            Arg::Angle(_) => None,
        }
    }

    fn hue(self) -> Option<f64> {
        match self {
            Arg::Number(v) | Arg::Angle(v) => Some(v.rem_euclid(360.0)),
            Arg::Percent(_) => None,
        }
    }
}

fn function(name: &str, inside: &str) -> Option<(Notation, Colour, bool)> {
    let name = name.to_ascii_lowercase();
    let notation = match name.as_str() {
        "rgb" | "rgba" => Notation::Rgb,
        "hsl" | "hsla" => Notation::Hsl,
        "hwb" => Notation::Hwb,
        "lab" => Notation::Lab,
        "lch" => Notation::Lch,
        "oklab" => Notation::Oklab,
        "oklch" => Notation::Oklch,
        _ => return None,
    };
    let old = inside.contains(',');
    let (parts, alpha): (Vec<&str>, Option<&str>) = if old {
        // The older form, with commas throughout and the alpha last.
        if !matches!(notation, Notation::Rgb | Notation::Hsl) || inside.contains('/') {
            return None;
        }
        let mut parts: Vec<&str> = inside.split(',').map(str::trim).collect();
        let alpha = (parts.len() == 4).then(|| parts.pop()).flatten();
        (parts, alpha)
    } else {
        let mut halves = inside.splitn(3, '/');
        let parts = halves.next()?.split_whitespace().collect();
        let alpha = halves.next().map(str::trim);
        if halves.next().is_some() {
            return None;
        }
        (parts, alpha)
    };
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let (a, b, c) = (arg(a)?, arg(b)?, arg(c)?);
    let alpha = match alpha {
        Some(text) => arg(text)?.of(1.0)?.clamp(0.0, 1.0),
        None => 1.0,
    };
    let (rgb, wide) = match notation {
        Notation::Rgb => (
            [a.of(255.0)?, b.of(255.0)?, c.of(255.0)?].map(|v| (v / 255.0).clamp(0.0, 1.0)),
            false,
        ),
        Notation::Hsl => {
            let part = |v: Arg| match v {
                Arg::Percent(v) => Some(v.clamp(0.0, 1.0)),
                Arg::Number(v) if !old => Some((v / 100.0).clamp(0.0, 1.0)),
                _ => None,
            };
            (from_hsl(a.hue()?, part(b)?, part(c)?), false)
        }
        Notation::Hwb => {
            let (white, black) = (b.of(100.0)?.max(0.0) / 100.0, c.of(100.0)?.max(0.0) / 100.0);
            let sum = white + black;
            let rgb = if sum >= 1.0 {
                [white / sum; 3]
            } else {
                from_hsl(a.hue()?, 1.0, 0.5).map(|v| v * (1.0 - sum) + white)
            };
            (rgb, false)
        }
        Notation::Oklab => (
            from_oklab([a.of(1.0)?.clamp(0.0, 1.0), b.of(0.4)?, c.of(0.4)?]),
            true,
        ),
        Notation::Oklch => {
            let (x, y) = flat(b.of(0.4)?, c.hue()?);
            (from_oklab([a.of(1.0)?.clamp(0.0, 1.0), x, y]), true)
        }
        Notation::Lab => (
            from_lab([a.of(100.0)?.clamp(0.0, 100.0), b.of(125.0)?, c.of(125.0)?]),
            true,
        ),
        Notation::Lch => {
            let (x, y) = flat(b.of(150.0)?, c.hue()?);
            (from_lab([a.of(100.0)?.clamp(0.0, 100.0), x, y]), true)
        }
        Notation::Hex | Notation::Named => return None,
    };
    // A rounding error is not a colour outside sRGB.
    let clipped = wide && rgb.iter().any(|v| !(-0.002..=1.002).contains(v));
    let rgb = rgb.map(|v| v.clamp(0.0, 1.0));
    Some((notation, Colour { rgb, alpha }, clipped))
}

fn flat(chroma: f64, hue: f64) -> (f64, f64) {
    let (sin, cos) = hue.to_radians().sin_cos();
    (chroma.max(0.0) * cos, chroma.max(0.0) * sin)
}

/// Chroma and hue; the hue of a grey is 0.
fn polar(x: f64, y: f64) -> (f64, f64) {
    let chroma = x.hypot(y);
    if chroma < 0.000_05 {
        (0.0, 0.0)
    } else {
        (chroma, y.atan2(x).to_degrees().rem_euclid(360.0))
    }
}

fn from_hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

/// Hue in degrees, saturation and lightness from 0 to 1.
pub fn to_hsl([r, g, b]: [f64; 3]) -> (f64, f64, f64) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d < 1e-9 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max <= r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max <= g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn linear(v: f64) -> f64 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn gamma(v: f64) -> f64 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn times(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

// The matrices of OKLab (Björn Ottosson) and of CSS Color 4.
fn from_oklab(lab: [f64; 3]) -> [f64; 3] {
    let lms = times(
        [
            [1.0, 0.396_337_777_4, 0.215_803_757_3],
            [1.0, -0.105_561_345_8, -0.063_854_172_8],
            [1.0, -0.089_484_177_5, -1.291_485_548_0],
        ],
        lab,
    );
    times(
        [
            [4.076_741_662_1, -3.307_711_591_3, 0.230_969_929_2],
            [-1.268_438_004_6, 2.609_757_401_1, -0.341_319_396_5],
            [-0.004_196_086_3, -0.703_418_614_7, 1.707_614_701_0],
        ],
        lms.map(|v| v * v * v),
    )
    .map(gamma)
}

fn to_oklab(rgb: [f64; 3]) -> [f64; 3] {
    let lms = times(
        [
            [0.412_221_470_8, 0.536_332_536_3, 0.051_445_992_9],
            [0.211_903_498_2, 0.680_699_545_1, 0.107_396_956_6],
            [0.088_302_461_9, 0.281_718_837_6, 0.629_978_700_5],
        ],
        rgb.map(linear),
    );
    times(
        [
            [0.210_454_255_3, 0.793_617_785_0, -0.004_072_046_8],
            [1.977_998_495_1, -2.428_592_205_0, 0.450_593_709_9],
            [0.025_904_037_1, 0.782_771_766_2, -0.808_675_766_0],
        ],
        lms.map(f64::cbrt),
    )
}

/// From CIE Lab under D50, as CSS has it.
fn from_lab([l, a, b]: [f64; 3]) -> [f64; 3] {
    let (e, k) = (216.0 / 24389.0, 24389.0 / 27.0);
    let fy = (l + 16.0) / 116.0;
    let back = |f: f64| {
        if f.powi(3) > e {
            f.powi(3)
        } else {
            (116.0 * f - 16.0) / k
        }
    };
    let y = if l > k * e { fy.powi(3) } else { l / k };
    let xyz = [
        back(a / 500.0 + fy) * 0.964_295_676_4,
        y,
        back(fy - b / 200.0) * 0.825_104_602_5,
    ];
    times(
        [
            [3.134_135_852, -1.617_385_998, -0.490_662_218],
            [-0.978_795_478, 1.916_254_414, 0.033_442_872],
            [0.071_955_392, -0.228_976_76, 1.405_386_038],
        ],
        xyz,
    )
    .map(gamma)
}

/// The names of CSS, sorted.
#[rustfmt::skip]
const NAMES: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(text: &str) -> [u8; 4] {
        let read = read(text).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(read.len, text.len(), "{text}");
        read.colour.bytes()
    }

    #[test]
    fn every_notation_reads_the_same_colour() {
        for text in [
            "#639",
            "#663399",
            "#663399FF",
            "rebeccapurple",
            "RebeccaPurple",
            "rgb(102, 51, 153)",
            "rgba(102,51,153,1)",
            "rgb(102 51 153 / 100%)",
            "rgb(40% 20% 60%)",
            "hsl(270, 50%, 40%)",
            "hsl(270deg 50% 40%)",
            "hsl(0.75turn 50 40 / 1)",
            "hwb(270 20% 40%)",
            "oklch(44.03% 0.1603 303.373)",
            "oklab(0.4403 0.0882 -0.1339)",
            "lab(32.393 38.429 -47.685)",
            "lch(32.393 61.244 308.865)",
        ] {
            assert_eq!(bytes(text), [102, 51, 153, 255], "{text}");
        }
        assert_eq!(bytes("#0008"), [0, 0, 0, 136]);
        assert_eq!(bytes("rgb(255 0 0 / .5)"), [255, 0, 0, 128]);
        assert_eq!(bytes("transparent"), [0, 0, 0, 0]);
        assert_eq!(bytes("hsl(-120 100% 50%)"), [0, 0, 255, 255]);
        assert_eq!(bytes("hwb(0 80% 80%)"), [128, 128, 128, 255]);
        assert_eq!(bytes("rgb(none 300 0)"), [0, 255, 0, 255]);
        assert_eq!(bytes("lab(100 0 0)"), [255; 4]);
    }

    #[test]
    fn what_is_not_a_fixed_colour_is_none() {
        for text in [
            "#12",
            "#12345",
            "#fffz",
            "#add-button",
            "#",
            "rgb(var(--r) 0 0)",
            "rgb(from red r g b)",
            "rgb(calc(1 + 2) 0 0)",
            "rgb(1 2)",
            "rgb(1, 2, 3 / 4)",
            "rgb(1 2 3 / 4 / 5)",
            "rgb(inf 0 0)",
            "rgb(nan 0 0)",
            "rgb(1deg 2 3)",
            "rgb(1 2 3",
            "hsl(10, 20, 30)",
            "lab(1, 2, 3)",
            "color(display-p3 1 0 0)",
            "redder",
            "red-500",
            "redé",
            "",
            "日本",
        ] {
            let found = read(text);
            // A name that goes on in other letters is for the scanner.
            assert!(found.is_none() || text == "redé", "{text}: {found:?}");
        }
    }

    #[test]
    fn a_colour_outside_srgb_says_so() {
        assert!(read("oklch(0.7 0.4 150)").unwrap().clipped);
        assert!(read("lab(50 120 0)").unwrap().clipped);
        assert!(!read("oklch(0.628 0.2577 29.23)").unwrap().clipped, "red");
    }

    #[test]
    fn writing_and_reading_again_gives_the_same_colour() {
        for (name, code) in NAMES {
            let [_, r, g, b] = code.to_be_bytes();
            let colour = read(name).unwrap().colour;
            assert_eq!(colour.bytes(), [r, g, b, 255], "{name}");
            for notation in [
                Notation::Hex,
                Notation::Rgb,
                Notation::Hsl,
                Notation::Hwb,
                Notation::Oklab,
                Notation::Oklch,
                Notation::Named,
            ] {
                let text = colour.write(notation).unwrap();
                assert_eq!(bytes(&text), [r, g, b, 255], "{name}: {text}");
            }
        }
        let half = read("#33669980").unwrap().colour;
        for notation in [Notation::Hex, Notation::Rgb, Notation::Hsl, Notation::Oklch] {
            let text = half.write(notation).unwrap();
            assert_eq!(bytes(&text), [0x33, 0x66, 0x99, 0x80], "{text}");
        }
        assert_eq!(half.write(Notation::Named), None);
    }

    #[test]
    fn contrast_is_that_of_wcag() {
        let of = |text: &str| read(text).unwrap().colour;
        let ratio = |a: &str, b: &str| (of(a).contrast(of(b)) * 100.0).round() / 100.0;
        assert_eq!(ratio("black", "white").to_bits(), 21f64.to_bits());
        assert_eq!(ratio("#777", "white").to_bits(), 4.48f64.to_bits());
        let over = of("#00000080").over(of("white"));
        assert_eq!(over.bytes(), [127, 127, 127, 255]);
    }
}
