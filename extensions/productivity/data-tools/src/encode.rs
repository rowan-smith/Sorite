//! Writing text in another way, and back.

/// The ways known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Encoding {
    Base64,
    /// With `-` and `_`, and without padding.
    Base64Url,
    /// `%20`, as in one part of an address.
    Url,
    Hex,
    /// `&lt;`.
    Html,
    /// As inside the quotes of a JSON string.
    JsonText,
}

impl Encoding {
    pub const ALL: [Self; 6] = [
        Self::Base64,
        Self::Base64Url,
        Self::Url,
        Self::Hex,
        Self::Html,
        Self::JsonText,
    ];

    pub fn called(self) -> &'static str {
        match self {
            Self::Base64 => "Base64",
            Self::Base64Url => "Base64 for URLs",
            Self::Url => "URL",
            Self::Hex => "Hex",
            Self::Html => "HTML",
            Self::JsonText => "JSON text",
        }
    }
}

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const FOR_URLS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn encode(text: &str, encoding: Encoding) -> String {
    match encoding {
        Encoding::Base64 => base64(text.as_bytes(), STANDARD, true),
        Encoding::Base64Url => base64(text.as_bytes(), FOR_URLS, false),
        Encoding::Url => url(text),
        Encoding::Hex => hex(text.as_bytes()),
        Encoding::Html => html(text),
        Encoding::JsonText => {
            let quoted = serde_json::Value::from(text).to_string();
            quoted[1..quoted.len() - 1].to_owned()
        }
    }
}

/// The text that `text` stands for, or what is wrong with it.
pub fn decode(text: &str, encoding: Encoding) -> Result<String, String> {
    let bytes = match encoding {
        Encoding::Base64 | Encoding::Base64Url => from_base64(text)?,
        Encoding::Url => from_url(text)?,
        Encoding::Hex => from_hex(text)?,
        Encoding::Html => return Ok(from_html(text)),
        Encoding::JsonText => {
            return serde_json::from_str(&format!("\"{text}\""))
                .map_err(|_| "This is not the inside of a JSON string.".to_owned());
        }
    };
    String::from_utf8(bytes).map_err(|e| {
        let n = e.as_bytes().len();
        format!("It decodes to {n} bytes that are not text.")
    })
}

fn base64(bytes: &[u8], alphabet: &[u8; 64], padded: bool) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(alphabet[(n >> (18 - 6 * i)) as usize & 63]));
            } else if padded {
                out.push('=');
            }
        }
    }
    out
}

/// Both alphabets, with or without padding; blanks and line ends between
/// are allowed.
pub(crate) fn from_base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits, mut count, mut padding) = (0_u32, 0, 0_usize, 0_usize);
    for (at, c) in text.chars().enumerate() {
        let value = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' | '-' => 62,
            '/' | '_' => 63,
            '=' => {
                padding += 1;
                continue;
            }
            c if c.is_ascii_whitespace() => continue,
            _ => return Err(format!("Character {} is not one of Base64.", at + 1)),
        };
        if padding > 0 {
            return Err(format!("Character {} stands after the end.", at + 1));
        }
        count += 1;
        held = held << 6 | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    if count % 4 == 1 || padding > 0 && !(count + padding).is_multiple_of(4) {
        return Err("The Base64 is cut off.".to_owned());
    }
    Ok(out)
}

fn url(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn from_url(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let pair = bytes.get(i + 1..i + 3);
            let value = pair.and_then(|p| Some(digit(p[0])? << 4 | digit(p[1])?));
            let at = text[..i].chars().count() + 1;
            out.push(value.ok_or_else(|| format!("No two hex digits follow the % at {at}."))?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Ok(out)
}

fn digit(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).map(|d| d as u8)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    let text = text.strip_prefix("0x").unwrap_or(text);
    let mut digits = Vec::with_capacity(text.len());
    for (at, c) in text.chars().enumerate() {
        if c.is_ascii_whitespace() || c == ':' {
            continue;
        }
        let d = u8::try_from(c).ok().and_then(digit);
        digits.push(d.ok_or_else(|| format!("Character {} is not a hex digit.", at + 1))?);
    }
    if digits.len() % 2 == 1 {
        return Err("The number of hex digits is odd.".to_owned());
    }
    Ok(digits.chunks(2).map(|p| p[0] << 4 | p[1]).collect())
}

fn html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The five names every page needs, a few more, and numbers. Others stay as
/// they are, as a browser leaves names it does not know.
fn from_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let known = rest[1..]
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| {
                let name = &rest[1..=end];
                Some((entity(name)?, end + 2))
            });
        let (c, taken) = known.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[taken..];
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).filter(|c| *c != '\0');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '©',
        "reg" => '®',
        "euro" => '€',
        "pound" => '£',
        "hellip" => '…',
        "ndash" => '–',
        "mdash" => '—',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_encoding_comes_back() {
        for text in ["", "f", "fo", "foo", "foob", "a b/c?d=é&<\"'>\n\\ 𝄞"] {
            for e in Encoding::ALL {
                assert_eq!(decode(&encode(text, e), e).as_deref(), Ok(text), "{e:?}");
            }
        }
        // RFC 4648.
        assert_eq!(encode("foob", Encoding::Base64), "Zm9vYg==");
        assert_eq!(encode("foob", Encoding::Base64Url), "Zm9vYg");
        assert_eq!(encode("a b/é", Encoding::Url), "a%20b%2F%C3%A9");
        assert_eq!(encode("é", Encoding::Hex), "c3a9");
    }

    #[test]
    fn what_cannot_be_decoded_says_why() {
        let base = |t| decode(t, Encoding::Base64).unwrap_err();
        assert!(base("Zm9*").contains("Character 4"));
        assert!(base("Zm9vY").contains("cut off"));
        assert!(base("Zg=").contains("cut off"));
        assert!(base("Zg==Zg==").contains("after the end"));
        assert!(base("/w==").contains("1 bytes that are not text"));
        assert!(decode("a%2", Encoding::Url).unwrap_err().contains("at 2"));
        assert!(decode("a%zz", Encoding::Url).is_err());
        assert!(decode("abc", Encoding::Hex).unwrap_err().contains("odd"));
        assert!(decode("a\"", Encoding::JsonText).is_err());
        assert_eq!(
            decode("&lt;&#x41;&#66;&none; & &;", Encoding::Html).as_deref(),
            Ok("<AB&none; & &;")
        );
    }
}
