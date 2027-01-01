//! What a JSON Web Token says (RFC 7519). Decoding one proves nothing: only
//! a signature checked with a key does, and that is done here for keys
//! shared as text (HS256, HS384, HS512). Nothing is kept or sent.

use std::fmt;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::encode::from_base64;

/// Longest token looked at.
pub const MAX_TOKEN: usize = 64 * 1024;

/// A decoded token. Its text is not shown by `Debug`, which ends up in logs.
#[derive(Clone, PartialEq)]
pub struct Token {
    /// Indented JSON.
    pub header: String,
    pub claims: String,
    pub algorithm: String,
    /// Claims that are times: name, what it means, seconds since 1970.
    pub times: Vec<(&'static str, &'static str, i64)>,
    signed: String,
    signature: Vec<u8>,
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token").finish_non_exhaustive()
    }
}

/// Whether a token counts at a moment, by its own times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It names no end.
    Endless,
    Current,
    NotYet,
    Expired,
}

/// What a check of the signature found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signature {
    Matches,
    Differs,
    /// Why it was not checked.
    Unchecked(String),
}

/// Decode `text`, which may begin with `Bearer`.
pub fn decode(text: &str) -> Result<Token, String> {
    let text = text.trim();
    let text = text
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("bearer "))
        .map_or(text, |_| text[7..].trim());
    if text.len() > MAX_TOKEN {
        return Err(format!(
            "A token longer than {} KiB is not read.",
            MAX_TOKEN / 1024
        ));
    }
    let parts: Vec<&str> = text.split('.').collect();
    let [header, claims, signature] = parts[..] else {
        return Err(match parts.len() {
            5 => "This token is encrypted (JWE). It cannot be read without its key.".to_owned(),
            n => format!("A token has three parts with dots between them. This has {n}."),
        });
    };
    let object = |part: &str, name: &str| -> Result<Map<String, Value>, String> {
        let bytes = from_base64(part).map_err(|e| format!("The {name}: {e}"))?;
        serde_json::from_slice(&bytes).map_err(|_| format!("The {name} is not a JSON object."))
    };
    let head = object(header, "header")?;
    let body = object(claims, "claims")?;
    let algorithm = head.get("alg").and_then(Value::as_str).unwrap_or("none");
    let times = [
        ("iat", "issued"),
        ("nbf", "counts from"),
        ("exp", "expires"),
        ("auth_time", "signed in"),
    ]
    .into_iter()
    .filter_map(|(name, meaning)| Some((name, meaning, seconds(body.get(name)?)?)))
    .collect();
    Ok(Token {
        algorithm: algorithm.chars().take(32).collect(),
        header: format!("{:#}", Value::Object(head)),
        claims: format!("{:#}", Value::Object(body)),
        times,
        signed: format!("{header}.{claims}"),
        signature: from_base64(signature).map_err(|e| format!("The signature: {e}"))?,
    })
}

/// A time of a claim; the standard allows parts of a second.
fn seconds(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        let s = value.as_f64()?;
        (s.abs() < 1e15).then_some(s.floor() as i64)
    })
}

impl Token {
    fn time(&self, name: &str) -> Option<i64> {
        self.times.iter().find(|t| t.0 == name).map(|t| t.2)
    }

    /// At `now`, in seconds since 1970.
    pub fn standing(&self, now: i64) -> Standing {
        if self.time("nbf").is_some_and(|from| now < from) {
            return Standing::NotYet;
        }
        match self.time("exp") {
            None => Standing::Endless,
            Some(end) if now < end => Standing::Current,
            Some(_) => Standing::Expired,
        }
    }

    /// Check the signature with a key that both sides know.
    pub fn check(&self, key: &[u8]) -> Signature {
        let signed = self.signed.as_bytes();
        let made = match &*self.algorithm {
            "HS256" => hmac::<Sha256>(key, signed, 64),
            "HS384" => hmac::<Sha384>(key, signed, 128),
            "HS512" => hmac::<Sha512>(key, signed, 128),
            "none" => {
                return Signature::Unchecked("This token is not signed.".to_owned());
            }
            other => {
                return Signature::Unchecked(format!(
                    "Signatures made with {other} are not checked here, only HS256, HS384 and HS512."
                ));
            }
        };
        if made == self.signature {
            Signature::Matches
        } else {
            Signature::Differs
        }
    }
}

/// RFC 2104; `block` is the block length of the hash.
fn hmac<D: Digest>(key: &[u8], text: &[u8], block: usize) -> Vec<u8> {
    let mut padded = if key.len() > block {
        D::digest(key).to_vec()
    } else {
        key.to_vec()
    };
    padded.resize(block, 0);
    let with = |x: u8| padded.iter().map(|b| b ^ x).collect::<Vec<u8>>();
    let inner = D::new()
        .chain_update(with(0x36))
        .chain_update(text)
        .finalize();
    D::new()
        .chain_update(with(0x5c))
        .chain_update(inner)
        .finalize()
        .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::{Encoding, encode, hex};

    fn token(head: &str, claims: &str, key: &[u8]) -> String {
        let part = |t: &str| encode(t, Encoding::Base64Url);
        let signed = format!("{}.{}", part(head), part(claims));
        let mac = hmac::<Sha256>(key, signed.as_bytes(), 64);
        let bytes: String = encode("", Encoding::Base64Url) + &url64(&mac);
        format!("{signed}.{bytes}")
    }

    /// Base64 of bytes that are no text.
    fn url64(bytes: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let bits: String = bytes.iter().map(|b| format!("{b:08b}")).collect();
        bits.as_bytes()
            .chunks(6)
            .map(|c| {
                let c = format!("{:0<6}", std::str::from_utf8(c).unwrap());
                char::from(A[usize::from_str_radix(&c, 2).unwrap()])
            })
            .collect()
    }

    #[test]
    fn hmac_makes_the_published_example() {
        // RFC 4231, test cases 2 and 6.
        assert_eq!(
            hex(&hmac::<Sha256>(
                b"Jefe",
                b"what do ya want for nothing?",
                64
            )),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        let long = b"Test Using Larger Than Block-Size Key - Hash Key First";
        assert_eq!(
            hex(&hmac::<Sha256>(&[0xaa; 131], long, 64)),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn a_token_is_read_judged_and_checked() {
        let text = token(
            r#"{"alg":"HS256","typ":"JWT"}"#,
            r#"{"sub":"ada","iat":1000,"exp":2000.5}"#,
            b"key",
        );
        let t = decode(&format!("Bearer {text}\n")).unwrap();
        assert!(t.claims.contains("\"sub\": \"ada\""));
        assert_eq!(t.times, [("iat", "issued", 1000), ("exp", "expires", 2000)]);
        assert_eq!(t.standing(1999), Standing::Current);
        assert_eq!(t.standing(2000), Standing::Expired);
        assert_eq!(t.check(b"key"), Signature::Matches);
        assert_eq!(t.check(b"other"), Signature::Differs);
        assert!(!format!("{t:?}").contains("ada"), "not for logs");
    }

    #[test]
    fn what_is_no_token_says_why() {
        assert!(decode("a.b").unwrap_err().contains("This has 2"));
        assert!(decode("a.b.c.d.e").unwrap_err().contains("encrypted"));
        assert!(decode("YQ.YQ.YQ").unwrap_err().contains("header is not"));
        let t = decode(&token(r#"{"alg":"RS256"}"#, r#"{"nbf":5}"#, b"")).unwrap();
        assert!(matches!(t.check(b"x"), Signature::Unchecked(w) if w.contains("RS256")));
        assert_eq!(t.standing(4), Standing::NotYet);
        assert_eq!(t.standing(5), Standing::Endless);
    }
}
