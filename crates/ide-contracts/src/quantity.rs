//! What a bare number means once its unit is known: HTTP statuses, points
//! in time, lengths of time and sizes in bytes. Exact integer arithmetic;
//! what does not fit gives no answer. Shared by the scan that writes it
//! beside the number and by the popup that explains one (P4E-040).

/// A unit of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scale {
    Nanoseconds,
    Microseconds,
    Milliseconds,
    Seconds,
    Minutes,
    Hours,
    Days,
}

impl Scale {
    /// Nanoseconds in one.
    const fn nanos(self) -> i128 {
        match self {
            Scale::Nanoseconds => 1,
            Scale::Microseconds => 1_000,
            Scale::Milliseconds => 1_000_000,
            Scale::Seconds => 1_000_000_000,
            Scale::Minutes => 60 * 1_000_000_000,
            Scale::Hours => 3_600 * 1_000_000_000,
            Scale::Days => 86_400 * 1_000_000_000,
        }
    }
}

/// What a number counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Meaning {
    /// A status of HTTP.
    Status,
    /// Time since the start of 1970 in UTC.
    Instant(Scale),
    /// A length of time.
    Span(Scale),
    /// A size in units of this many bytes.
    Bytes(u64),
}

impl Meaning {
    /// `value` in words people read, or `None` where there is nothing to
    /// say: out of range, or already as short as it gets.
    pub fn explain(self, value: i128) -> Option<String> {
        match self {
            Meaning::Status => status(value).map(str::to_owned),
            Meaning::Instant(scale) => instant(value.checked_mul(scale.nanos())?),
            Meaning::Span(scale) => {
                let text = span(value.checked_mul(scale.nanos())?)?;
                (text != span_in(value, scale)).then_some(text)
            }
            Meaning::Bytes(unit) => bytes(value.checked_mul(i128::from(unit))?),
        }
    }
}

/// The registered name of an HTTP status (IANA's registry).
pub fn status(code: i128) -> Option<&'static str> {
    Some(match code {
        100 => "Continue",
        101 => "Switching Protocols",
        102 => "Processing",
        103 => "Early Hints",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        207 => "Multi-Status",
        208 => "Already Reported",
        226 => "IM Used",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        305 => "Use Proxy",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Content Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        417 => "Expectation Failed",
        421 => "Misdirected Request",
        422 => "Unprocessable Content",
        423 => "Locked",
        424 => "Failed Dependency",
        425 => "Too Early",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        506 => "Variant Also Negotiates",
        507 => "Insufficient Storage",
        508 => "Loop Detected",
        511 => "Network Authentication Required",
        _ => return None,
    })
}

/// Year, month and day of a day counted from 1970-01-01 (proleptic
/// Gregorian calendar; the usual conversion with years that start in
/// March).
fn date(days: i128) -> (i128, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let m = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    (year, month as u8, day as u8)
}

/// The day counted from 1970-01-01, or `None` for a date that is none.
fn day(year: i128, month: u8, day: u8) -> Option<i128> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - i128::from(month <= 2);
    let m = i128::from(month);
    let of_year = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i128::from(day) - 1;
    let of_era = y.rem_euclid(400);
    let days =
        y.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    (date(days) == (year, month, day)).then_some(days)
}

/// A point in time in UTC, from nanoseconds since 1970: years 1 to 9999.
pub fn instant(nanos: i128) -> Option<String> {
    let seconds = nanos.div_euclid(1_000_000_000);
    let rest = nanos.rem_euclid(1_000_000_000);
    let (year, month, day) = date(seconds.div_euclid(86_400));
    if !(1..=9999).contains(&year) {
        return None;
    }
    let of_day = seconds.rem_euclid(86_400);
    let (h, m, s) = (of_day / 3_600, of_day / 60 % 60, of_day % 60);
    let fraction = match rest {
        0 => String::new(),
        _ => {
            let digits = format!("{rest:09}");
            format!(".{}", digits.trim_end_matches('0'))
        }
    };
    Some(format!(
        "{year:04}-{month:02}-{day:02} {h:02}:{m:02}:{s:02}{fraction} UTC"
    ))
}

const UNITS: [(Scale, &str); 7] = [
    (Scale::Days, "d"),
    (Scale::Hours, "h"),
    (Scale::Minutes, "min"),
    (Scale::Seconds, "s"),
    (Scale::Milliseconds, "ms"),
    (Scale::Microseconds, "µs"),
    (Scale::Nanoseconds, "ns"),
];

/// A length of time in its largest units, exact: `1 h 30 min`.
pub fn span(nanos: i128) -> Option<String> {
    if nanos <= 0 {
        return None;
    }
    let mut rest = nanos;
    let mut parts = Vec::new();
    for (scale, name) in UNITS {
        let count = rest / scale.nanos();
        rest %= scale.nanos();
        if count > 0 {
            parts.push(format!("{count} {name}"));
        }
    }
    Some(parts.join(" "))
}

/// The same as the source says it.
fn span_in(value: i128, scale: Scale) -> String {
    let name = UNITS.iter().find(|(s, _)| *s == scale).map_or("", |u| u.1);
    format!("{value} {name}")
}

const BINARY: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
const DECIMAL: [&str; 6] = ["kB", "MB", "GB", "TB", "PB", "EB"];

/// A size that is a whole number (below 1,024 or 1,000) of a larger unit.
fn whole(value: i128, base: i128, names: [&str; 6]) -> Option<String> {
    let mut unit = 1;
    for name in names {
        unit *= base;
        if value % unit == 0 && value / unit < base && value >= unit {
            return Some(format!("{} {name}", value / unit));
        }
    }
    None
}

/// A size rounded to two places in the largest unit it reaches.
fn rounded(value: i128, base: i128, names: [&str; 6]) -> Option<String> {
    let power = (1..=6).rev().find(|p| value >= base.pow(*p))?;
    let unit = base.pow(power);
    let hundredths = (value.checked_mul(100)? + unit / 2) / unit;
    Some(format!(
        "≈ {}.{:02} {}",
        hundredths / 100,
        hundredths % 100,
        names[power as usize - 1]
    ))
}

/// A size in bytes: in units of 1,024 or of 1,000, whichever is exact,
/// else rounded in units of 1,024. `None` below 1,000.
pub fn bytes(value: i128) -> Option<String> {
    whole(value, 1024, BINARY)
        .or_else(|| whole(value, 1000, DECIMAL))
        .or_else(|| rounded(value, 1024, BINARY))
}

/// Both readings of a size, for the popup.
pub fn bytes_both(value: i128) -> [Option<String>; 2] {
    let of = |base, names| whole(value, base, names).or_else(|| rounded(value, base, names));
    [of(1024, BINARY), of(1000, DECIMAL)]
}

/// The whole number that `text` writes in code: `90_000`, `1'000`, `0xFF`, `0b101`,
/// with the type it may carry (`90u64`, `5L`, `9n`).
pub fn integer(text: &str) -> Option<i128> {
    const SUFFIXES: &[&str] = &[
        "usize", "isize", "u128", "i128", "u64", "i64", "u32", "i32", "u16", "i16", "u8", "i8",
        "ull", "ul", "lu", "ll", "u", "l", "n", "",
    ];
    let text = text.to_ascii_lowercase();
    let (radix, body) = [("0x", 16), ("0b", 2), ("0o", 8)]
        .into_iter()
        .find_map(|(prefix, radix)| Some((radix, text.strip_prefix(prefix)?)))
        .unwrap_or((10, text.as_str()));
    // `010` is eight in C and Java: say nothing.
    if radix == 10 && body.len() > 1 && body.starts_with('0') {
        return None;
    }
    SUFFIXES.iter().find_map(|suffix| {
        let digits = body.strip_suffix(suffix)?;
        let digits: String = digits
            .chars()
            .filter(|c| !matches!(c, '_' | '\''))
            .collect();
        let plain = !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
        plain.then(|| i128::from_str_radix(&digits, radix).ok())?
    })
}

/// A date and time as ISO 8601 and RFC 3339 write it, with its distance
/// from UTC: nanoseconds since 1970. Without one (`None` inside), the
/// number is for the case that it means UTC.
pub fn moment(text: &str) -> Option<(i128, Option<i32>)> {
    let bytes = text.as_bytes();
    if !text.is_ascii() || bytes.len() < 16 || bytes.len() > 40 {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<i128> {
        let part = text.get(range)?;
        let plain = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        plain.then(|| part.parse().ok())?
    };
    let is = |at: usize, any: &[u8]| bytes.get(at).is_some_and(|b| any.contains(b));
    if !(is(4, b"-") && is(7, b"-") && is(10, b"Tt ") && is(13, b":")) {
        return None;
    }
    let days = day(
        number(0..4)?,
        number(5..7)?.try_into().ok()?,
        number(8..10)?.try_into().ok()?,
    )?;
    let (hour, minute) = (number(11..13)?, number(14..16)?);
    let mut at = 16;
    let mut second = 0;
    let mut nanos = 0;
    if is(at, b":") {
        second = number(17..19)?;
        at = 19;
        if is(at, b".,") {
            let digits = text[20..].bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 || digits > 9 {
                return None;
            }
            nanos = number(20..20 + digits)? * 10_i128.pow(9 - digits as u32);
            at = 20 + digits;
        }
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let offset = match &text[at..] {
        "" => None,
        "Z" | "z" => Some(0),
        zone => {
            let sign = match zone.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let digits: String = zone[1..].chars().filter(|c| *c != ':').collect();
            let (h, m) = match digits.len() {
                2 => (digits.parse::<i32>().ok()?, 0),
                4 => (digits[..2].parse().ok()?, digits[2..].parse().ok()?),
                _ => return None,
            };
            if h > 23 || m > 59 {
                return None;
            }
            Some(sign * (h * 60 + m))
        }
    };
    let seconds =
        days * 86_400 + hour * 3_600 + minute * 60 + second - i128::from(offset.unwrap_or(0)) * 60;
    Some((seconds * 1_000_000_000 + nanos, offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_in_time() {
        let s = |n| Meaning::Instant(Scale::Seconds).explain(n);
        assert_eq!(s(0).unwrap(), "1970-01-01 00:00:00 UTC");
        assert_eq!(s(-1).unwrap(), "1969-12-31 23:59:59 UTC");
        assert_eq!(s(951_782_400).unwrap(), "2000-02-29 00:00:00 UTC");
        assert_eq!(s(1_700_000_000).unwrap(), "2023-11-14 22:13:20 UTC");
        assert_eq!(s(253_402_300_799).unwrap(), "9999-12-31 23:59:59 UTC");
        assert_eq!(s(253_402_300_800), None);
        assert_eq!(s(i128::MAX), None);
        assert_eq!(
            Meaning::Instant(Scale::Milliseconds)
                .explain(1_700_000_000_120)
                .unwrap(),
            "2023-11-14 22:13:20.12 UTC"
        );
    }

    #[test]
    fn every_day_goes_there_and_back() {
        for days in -800_000..800_000 {
            let (y, m, d) = date(days);
            assert_eq!(day(y, m, d), Some(days));
        }
        for (y, m, d) in [(2023, 2, 29), (1900, 2, 29), (2023, 4, 31), (2023, 13, 1)] {
            assert_eq!(day(y, m, d), None);
        }
    }

    #[test]
    fn lengths_and_sizes() {
        let ms = |n| Meaning::Span(Scale::Milliseconds).explain(n);
        assert_eq!(ms(90_000).unwrap(), "1 min 30 s");
        assert_eq!(ms(86_400_001).unwrap(), "1 d 1 ms");
        assert_eq!(ms(250), None, "it says so itself");
        assert_eq!(ms(0), None);
        assert_eq!(ms(-5), None);
        assert_eq!(bytes(1_048_576).unwrap(), "1 MiB");
        assert_eq!(bytes(5_000_000).unwrap(), "5 MB");
        assert_eq!(bytes(10_000).unwrap(), "10 kB");
        assert_eq!(bytes(1_500_001).unwrap(), "≈ 1.43 MiB");
        assert_eq!(bytes(1_536).unwrap(), "≈ 1.50 KiB");
        assert_eq!(bytes(999), None);
        assert_eq!(bytes(i128::MAX), None);
        assert_eq!(Meaning::Bytes(1024).explain(2048).unwrap(), "2 MiB");
        assert_eq!(
            bytes_both(1_048_576),
            [Some("1 MiB".into()), Some("≈ 1.05 MB".into())]
        );
    }

    #[test]
    fn numbers_as_code_writes_them() {
        for (text, value) in [
            ("90_000", Some(90_000)),
            ("90_000u64", Some(90_000)),
            ("5L", Some(5)),
            ("9007199254740993n", Some(9_007_199_254_740_993)),
            ("0xFF", Some(255)),
            ("0b101", Some(5)),
            ("0", Some(0)),
            ("010", None),
            ("1e3", None),
            ("5f32", None),
            ("_", None),
            ("x", None),
        ] {
            assert_eq!(integer(text), value, "{text}");
        }
    }

    #[test]
    fn moments_with_and_without_a_zone() {
        let at = |t| moment(t).map(|(n, z)| (instant(n).unwrap(), z));
        assert_eq!(
            at("2027-03-28T02:30:00+01:00"),
            Some(("2027-03-28 01:30:00 UTC".into(), Some(60)))
        );
        assert_eq!(
            at("2027-03-28 02:30"),
            Some(("2027-03-28 02:30:00 UTC".into(), None))
        );
        assert_eq!(
            at("2027-03-28T02:30:00.250Z"),
            Some(("2027-03-28 02:30:00.25 UTC".into(), Some(0)))
        );
        for no in [
            "2027-02-30T00:00:00Z",
            "2027-03-28T25:00:00Z",
            "2027-03-28T02:30:00+1",
            "2027-03-28T02:30:00 Europe/Berlin",
            "2027-03-28",
            "not a date at all",
        ] {
            assert_eq!(moment(no), None, "{no}");
        }
    }
}
