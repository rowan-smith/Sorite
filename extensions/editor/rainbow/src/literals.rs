//! Literal Hints (`sorite.literal-hints/numbers`, P4E-040): what a whole
//! number in code means, where the name it is given to says so.
//!
//! The name decides, never the number alone: `1700000000` by itself stays
//! plain, `created_at_ms = 1700000000000` is a point in time. A name that
//! could mean two things (`time_ms`, `size`, `timestamp` without a unit)
//! gives no hint; Explain Number… answers for those when asked.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, ScanContext, ScanProvider, ScanState, Unresolved,
};
use ide_contracts::quantity::{self, Meaning, Scale};

use crate::lexical::{self, Event, Reading};

pub const ID: &str = "sorite.literal-hints/numbers";

const SAMPLE: &str = "const TIMEOUT_MS: u64 = 90_000;\nconst MAX_BYTES: usize = 10 * 1024 * 1024;\n\nlet created_at_seconds = 1_700_000_000;\nif response.status_code == 429 {\n    sleep(Duration::from_secs(5400));\n}\n";

#[derive(Debug, Default)]
pub struct Literals;

fn rules(language: &str) -> Option<&'static lexical::Rules> {
    lexical::rules(match language {
        "javascriptreact" => "javascript",
        "typescriptreact" => "typescript",
        other => other,
    })
}

impl ScanProvider for Literals {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        rules(language).is_some()
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("rust", SAMPLE))
    }

    fn initial(&self, _cx: &ScanContext) -> ScanState {
        lexical::encode(&[Reading::start()])
            .and_then(|bytes| ScanState::new(bytes).ok())
            .unwrap_or_default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let rules = rules(cx.language).ok_or(Unresolved)?;
        let readings = lexical::decode(state.bytes()).ok_or(Unresolved)?;
        let chars: Vec<char> = line.text.chars().collect();
        let (next, events) =
            lexical::line(rules, &chars, &readings, [false; 3]).ok_or(Unresolved)?;
        *state = ScanState::new(lexical::encode(&next).ok_or(Unresolved)?)?;
        let Some(out) = out else {
            return Ok(());
        };
        for (from, to, value) in products(&chars, &events) {
            let Some(meaning) = meaning(&chars[..from], cx.language) else {
                continue;
            };
            let setting = match meaning {
                Meaning::Status => "statuses",
                Meaning::Instant(_) => "times",
                Meaning::Span(_) => "durations",
                Meaning::Bytes(_) => "sizes",
            };
            if cx.bool(setting, true) && meaning.explain(i128::from(value)).is_some() {
                out.push(ComputedDecoration {
                    range: line.start + from..line.start + to,
                    kind: ComputedKind::Explained { meaning, value },
                });
            }
        }
        Ok(())
    }
}

/// The whole numbers of a line and the products of them (`10 * 1024`) that
/// are the whole of a value: where they stand, and what they come to.
fn products(chars: &[char], events: &[Event]) -> Vec<(usize, usize, i64)> {
    let mut numbers: Vec<(usize, usize)> = events
        .iter()
        .filter_map(|e| match e {
            Event::Number { from, to } => Some((*from, *to)),
            _ => None,
        })
        .collect();
    numbers.sort_unstable();
    let mut found = Vec::new();
    let mut i = 0;
    while let Some(&(from, mut to)) = numbers.get(i) {
        i += 1;
        let value =
            |from: usize, to: usize| quantity::integer(&chars[from..to].iter().collect::<String>());
        let mut product = value(from, to);
        while let Some(&(next, end)) = numbers.get(i)
            && between(chars, to, next) == "*"
        {
            product = product
                .zip(value(next, end))
                .and_then(|(a, b)| a.checked_mul(b));
            to = end;
            i += 1;
        }
        let whole = ends_value(&chars[to..]) && starts_value(&chars[..from]);
        if let Some(value) = product
            .and_then(|p| i64::try_from(p).ok())
            .filter(|_| whole)
        {
            found.push((from, to, value));
        }
    }
    found
}

/// What stands between two places, without blanks.
fn between(chars: &[char], from: usize, to: usize) -> String {
    chars[from..to]
        .iter()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// Nothing goes on calculating with the number.
fn ends_value(after: &[char]) -> bool {
    let mut rest = after.iter().skip_while(|c| c.is_whitespace());
    match rest.next() {
        None | Some(',' | ';' | ')' | ']' | '}' | '{' | ':' | '#') => true,
        // A comment, `&&` and `||`; not a division or a bit.
        Some(c @ ('/' | '&' | '|')) => rest
            .next()
            .is_some_and(|d| d == c || (*c == '/' && *d == '*')),
        // `404 and`, `404 then`, `200 ?`
        Some('?') => true,
        Some(c) => c.is_alphabetic() && after.first().is_some_and(|c| c.is_whitespace()),
    }
}

/// No sign and no point before it.
fn starts_value(before: &[char]) -> bool {
    !matches!(before.last(), Some('.' | '-' | '+' | '~' | '$' | '#' | '@'))
}

/// The unit that the last word of a name says.
fn scale(word: &str) -> Option<Scale> {
    Some(match word {
        "ns" | "nanos" | "nano" | "nanosecond" | "nanoseconds" | "nsec" | "nsecs" => {
            Scale::Nanoseconds
        }
        "us" | "micros" | "micro" | "microsecond" | "microseconds" | "usec" | "usecs" => {
            Scale::Microseconds
        }
        "ms" | "millis" | "milli" | "millisecond" | "milliseconds" | "msec" | "msecs" => {
            Scale::Milliseconds
        }
        "secs" | "sec" | "second" | "seconds" => Scale::Seconds,
        "mins" | "minute" | "minutes" => Scale::Minutes,
        "hour" | "hours" | "hrs" => Scale::Hours,
        "days" => Scale::Days,
        _ => return None,
    })
}

/// Words that make a number with a unit of time a point in time.
const POINTS: &[&str] = &[
    "at",
    "timestamp",
    "epoch",
    "unix",
    "expires",
    "expiry",
    "created",
    "modified",
    "updated",
    "mtime",
    "ctime",
    "atime",
    "birthtime",
];

/// Words with which a unit of time says neither.
const UNCLEAR: &[&str] = &["time", "per", "since", "until", "date", "of"];

/// What the number after `before` counts, from the name it is given to.
fn meaning(before: &[char], language: &str) -> Option<Meaning> {
    // A name is near: what is further away is another thing.
    let text: String = before[before.len().saturating_sub(200)..].iter().collect();
    let (name, place) = name_before(&text)?;
    let words = words(name);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let has = |any: &[&str]| words.iter().any(|w| any.contains(w));
    let last = *words.last()?;

    if has(&["status", "statuscode"])
        || (words.first() == Some(&"http") && last == "code")
        || (name == "from_u16" && text.contains("StatusCode::"))
    {
        let other = has(&["exit", "process", "wait", "return", "order", "line", "bar"]);
        return (!other && matches!(last, "status" | "code" | "statuscode" | "u16"))
            .then_some(Meaning::Status);
    }
    // Claims of a JSON Web Token are seconds (RFC 7519); the names are
    // short, so only as a key.
    if matches!(name, "iat" | "exp" | "nbf") && place == Place::Key {
        return is_key(&text, name).then_some(Meaning::Instant(Scale::Seconds));
    }
    if place == Place::Call {
        let known = match (language, name) {
            ("python", "sleep") => Some(Meaning::Span(Scale::Seconds)),
            ("python", "fromtimestamp" | "utcfromtimestamp") => {
                Some(Meaning::Instant(Scale::Seconds))
            }
            ("java", "sleep") | ("csharp", "Sleep" | "Delay") => {
                Some(Meaning::Span(Scale::Milliseconds))
            }
            ("javascript" | "typescript" | "javascriptreact" | "typescriptreact", "Date")
                if text.contains("new Date") =>
            {
                Some(Meaning::Instant(Scale::Milliseconds))
            }
            _ => None,
        };
        if known.is_some() {
            return known;
        }
    }
    if let Some(scale) = scale(last) {
        if has(POINTS) {
            return Some(Meaning::Instant(scale));
        }
        return (!has(UNCLEAR)).then_some(Meaning::Span(scale));
    }
    if has(&["per"]) {
        return None;
    }
    match last {
        "bytes" => Some(Meaning::Bytes(1)),
        "kib" => Some(Meaning::Bytes(1 << 10)),
        "mib" => Some(Meaning::Bytes(1 << 20)),
        "gib" => Some(Meaning::Bytes(1 << 30)),
        _ => None,
    }
}

/// How a name and its number stand together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// `name = 5`, `name == 5`, `name < 5`.
    Value,
    /// `name: 5`, `"name": 5`.
    Key,
    /// `name(5`.
    Call,
}

/// `iat: 5` in an object, not `exp:` of a type.
fn is_key(text: &str, name: &str) -> bool {
    let before = text.trim_end().trim_end_matches(':').trim_end();
    let before = before.trim_end_matches(['"', '\'']);
    let before = before.strip_suffix(name).unwrap_or("");
    matches!(
        before
            .trim_end_matches(['"', '\''])
            .trim_end()
            .chars()
            .last(),
        None | Some('{' | ',')
    )
}

/// The name that the number after `before` belongs to.
fn name_before(before: &str) -> Option<(&str, Place)> {
    let before = before.trim_end();
    let (rest, place) = if let Some(rest) = before.strip_suffix('(') {
        (rest, Place::Call)
    } else if let Some(rest) = before.strip_suffix(':') {
        (rest, Place::Key)
    } else {
        let rest = before.trim_end_matches(['=', '<', '>', '!']);
        if rest.len() == before.len() || before.len() - rest.len() > 3 {
            return None;
        }
        // `x += 5` and the like change a value by this much; `=>` gives an
        // answer, not a value.
        if rest.ends_with(['+', '-', '*', '/', '%', '&', '|', '^', '?', ':'])
            || before.ends_with("=>")
            || before.ends_with("<<")
            || before.ends_with(">>")
        {
            return None;
        }
        (rest, Place::Value)
    };
    let rest = rest.trim_end();
    let name = last_name(rest)?;
    // `NAME: u64 = 5`: the name is before its type.
    if place == Place::Value
        && let Some(typed) = rest[..rest.len() - name.len()].trim_end().strip_suffix(':')
        && !typed.ends_with(':')
    {
        return last_name(typed.trim_end()).map(|n| (n, place));
    }
    Some((name, place))
}

/// The name at the end of `text`, without the quotes of a key.
fn last_name(text: &str) -> Option<&str> {
    let text = text.trim_end_matches('?').trim_end_matches(['"', '\'']);
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || matches!(c, '_' | '-' | '$'))
        .last()?
        .0;
    Some(&text[start..])
}

/// `requestTimeoutMs`, `request_timeout_ms`, `request-timeout-ms` and
/// `REQUEST_TIMEOUT_MS`, each as its words in small letters.
fn words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for (i, c) in chars.iter().enumerate() {
        let after = chars.get(i + 1);
        let before = i.checked_sub(1).and_then(|i| chars.get(i));
        // `timeoutMs`, `HTTPStatus`; `MiB` and `KiB` are one word.
        let begins = c.is_uppercase()
            && before.is_some_and(|b| {
                b.is_lowercase() && !(*c == 'B' && *b == 'i')
                    || b.is_uppercase() && after.is_some_and(|a| a.is_lowercase() && *a != 's')
            });
        if begins || !c.is_alphanumeric() {
            words.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
    }
    words.extend((!word.is_empty()).then_some(word));
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hints(language: &str, text: &str) -> Vec<String> {
        let settings = |_: &str| None;
        let cx = ScanContext {
            language,
            tab_size: 4,
            comments: Default::default(),
            settings: &settings,
        };
        let mut state = Literals.initial(&cx);
        let mut out = Vec::new();
        let mut start = 0;
        for (number, line) in text.split('\n').enumerate() {
            let line = Line {
                number,
                text: line,
                start,
            };
            Literals
                .scan(&cx, line, &mut state, Some(&mut out))
                .unwrap();
            start += line.text.chars().count() + 1;
        }
        let chars: Vec<char> = text.chars().collect();
        out.into_iter()
            .map(|d| match d.kind {
                ComputedKind::Explained { meaning, value } => {
                    let source: String = chars[d.range].iter().collect();
                    format!("{source} {}", meaning.explain(value.into()).unwrap())
                }
                _ => unreachable!(),
            })
            .collect()
    }

    fn one(language: &str, text: &str) -> String {
        hints(language, text).join("; ")
    }

    #[test]
    fn names_say_what_a_number_is() {
        for (language, text, expected) in [
            (
                "rust",
                "const TIMEOUT_MS: u64 = 90_000;",
                "90_000 1 min 30 s",
            ),
            (
                "rust",
                "let max_bytes = 10 * 1024 * 1024;",
                "10 * 1024 * 1024 10 MiB",
            ),
            ("rust", "Duration::from_secs(5400)", "5400 1 h 30 min"),
            ("rust", "StatusCode::from_u16(404)", "404 Not Found"),
            ("rust", "if r.status_code() == 1 {}", ""),
            ("cpp", "long delay_us = 1'500'000;", "1'500'000 1 s 500 ms"),
            ("java", "long timeoutMillis = 90000L;", "90000L 1 min 30 s"),
            ("java", "Thread.sleep(90000);", "90000 1 min 30 s"),
            ("csharp", "TimeSpan.FromSeconds(3600)", "3600 1 h"),
            ("csharp", "await Task.Delay(60000);", "60000 1 min"),
            ("python", "time.sleep(3600)  # wait", "3600 1 h"),
            (
                "python",
                "expires_at_ms: int = 1700000000000",
                "1700000000000 2023-11-14 22:13:20 UTC",
            ),
            (
                "python",
                "raise HTTPException(status_code=422)",
                "422 Unprocessable Content",
            ),
            (
                "json",
                "{\"iat\": 1700000000, \"maxMiB\": 2048}",
                "1700000000 2023-11-14 22:13:20 UTC; 2048 2 GiB",
            ),
            (
                "javascript",
                "if (res.status === 404 && x) {}",
                "404 Not Found",
            ),
            ("javascript", "res.status(201).json(x)", "201 Created"),
            (
                "javascript",
                "new Date(1700000000000)",
                "1700000000000 2023-11-14 22:13:20 UTC",
            ),
            ("typescriptreact", "const cacheSeconds = 86400", "86400 1 d"),
        ] {
            assert_eq!(one(language, text), expected, "{text}");
        }
    }

    #[test]
    fn a_number_alone_or_an_unclear_name_says_nothing() {
        for (language, text) in [
            ("rust", "let x = 1700000000;"),
            ("rust", "let timestamp = 1700000000;"),
            ("rust", "let time_ms = 1700000000000;"),
            ("rust", "let bytes_per_second = 90000;"),
            ("rust", "let size = 1048576;"),
            ("rust", "let exit_status = 101;"),
            ("rust", "let exp = 1700000000;"),
            ("rust", "let timeout_ms = 90_000 + x;"),
            ("rust", "let timeout_ms = -90_000;"),
            ("rust", "let timeout_ms = 90000.5;"),
            ("rust", "timeout_ms += 90_000;"),
            ("rust", "// timeout_ms = 90_000"),
            ("rust", "let s = \"timeout_ms = 90_000\";"),
            ("rust", "let timeout_ms = [90_000];"),
            ("rust", "let timeout_ms = 90_000 / 2;"),
            ("rust", "let timeout_ms = 250;"),
            ("json", "{\"timeout_ms\": \"90000\"}"),
            ("c", "int mask_bytes = 1 << 20;"),
            ("javascript", "const f = (statusCode) => 404"),
        ] {
            assert_eq!(one(language, text), "", "{text}");
        }
    }

    #[test]
    fn names_fall_into_words() {
        for (name, expected) in [
            ("requestTimeoutMs", "request timeout ms"),
            ("REQUEST_TIMEOUT_MS", "request timeout ms"),
            ("HTTPStatusCode", "http status code"),
            ("timeoutMS", "timeout ms"),
            ("max-MiB", "max mib"),
            ("maxKiB", "max kib"),
        ] {
            assert_eq!(words(name).join(" "), expected);
        }
    }

    #[test]
    fn any_text_is_read_without_failing() {
        for text in [
            "=5",
            "(5",
            ":5",
            "ü=5",
            "\"=5",
            "é_ms:ü=5",
            "_=5",
            "5*",
            "ms=5*5*",
            "ms=9*9*9*99999999999999999999",
        ] {
            for language in ["rust", "cpp", "javascript", "json", "python"] {
                hints(language, text);
            }
        }
    }
}
