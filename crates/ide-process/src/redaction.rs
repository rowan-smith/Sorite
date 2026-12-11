//! The one redaction module (PF-012, ADR 0053).
//!
//! One rule set masks values that look like credentials. Callers choose a
//! [`Profile`], which picks only the marker, never the patterns:
//!
//! - private key blocks (`-----BEGIN … PRIVATE KEY-----` to `-----END`);
//! - user information in URLs (`https://user:token@host`; the conventional
//!   SSH user `git` without a password is kept);
//! - `Authorization:` header values and bearer tokens;
//! - well-known token formats wherever they appear (GitHub, GitLab, AWS
//!   access key ids, OpenAI-style `sk-`, Slack, Google API keys);
//! - values assigned to secret-named keys (`token=…`, `"password": "…"`,
//!   `API_KEY: …`, typed declarations such as `const PASSWORD: &str = "…"`),
//!   but not code (`token = next_token()`).
//!
//! It is pattern-based and is **not a guarantee**: a secret in an unknown
//! format, split across lines, or encoded is not found. Applied at
//! boundaries (process output shown or logged, text entering model
//! context, error messages crossing to a frontend), never on the typing
//! path. Linear in the input: each rule is one pass over a line. Applying
//! it twice changes nothing more (tested).

use std::sync::LazyLock;

use regex::Regex;

/// Where the redacted text goes; decides the marker only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Process output and diagnostics logs.
    Log,
    /// Messages shown to the person (errors crossing to a frontend).
    UserInterface,
    /// Text sent to a model.
    ModelContext,
}

impl Profile {
    pub fn marker(self) -> &'static str {
        match self {
            Profile::Log | Profile::UserInterface => "[redacted]",
            Profile::ModelContext => "[REDACTED]",
        }
    }

    fn key_marker(self) -> &'static str {
        match self {
            Profile::Log | Profile::UserInterface => "[redacted private key]",
            Profile::ModelContext => "[REDACTED PRIVATE KEY]",
        }
    }
}

/// Redact `text` (any number of lines). Returns the text and how many
/// values were replaced.
pub fn redact(text: &str, profile: Profile) -> (String, usize) {
    let mut count = 0;
    let mut out = String::with_capacity(text.len());
    let mut in_key = false;
    for line in text.split_inclusive('\n') {
        let ending = &line[line.trim_end_matches(['\r', '\n']).len()..];
        let body = &line[..line.len() - ending.len()];
        if in_key {
            if body.contains("-----END") {
                in_key = false;
            }
            continue;
        }
        if body.contains("-----BEGIN") && body.contains("PRIVATE KEY") {
            out.push_str(profile.key_marker());
            out.push_str(ending);
            count += 1;
            in_key = !body.contains("-----END");
            continue;
        }
        let (line, n) = redact_line(body, profile.marker());
        count += n;
        out.push_str(&line);
        out.push_str(ending);
    }
    (out, count)
}

/// Redact one line for a log (the marker `[redacted]`).
pub fn redact_log_line(line: &str) -> String {
    redact(line, Profile::Log).0
}

static USERINFO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)([a-z][a-z0-9+.-]*://)([^/\s@]+)@").expect("valid regex"));
static AUTHORIZATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(authorization\s*[:=]\s*)(.*)$").expect("valid regex"));
static BEARER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)(bearer\s+)([^\s"']+)"#).expect("valid regex"));
static SECRET_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)client_secret|private_key|access_key|api[_-]?key|apikey|secret|password|passwd|pwd|token|auth|credential",
    )
    .expect("valid regex")
});

fn redact_line(line: &str, marker: &str) -> (String, usize) {
    let mut count = 0;
    // User information in URLs.
    let line = USERINFO.replace_all(line, |caps: &regex::Captures<'_>| {
        let user = &caps[2];
        if user == "git" || user == marker {
            return caps[0].to_owned();
        }
        count += 1;
        format!("{}{marker}@", &caps[1])
    });
    // The rest of an `Authorization` header.
    let line = AUTHORIZATION.replace_all(&line, |caps: &regex::Captures<'_>| {
        let value = caps[2].trim();
        if value.is_empty() || value == marker {
            return caps[0].to_owned();
        }
        count += 1;
        format!("{}{marker}", &caps[1])
    });
    // Bearer tokens.
    let line = BEARER.replace_all(&line, |caps: &regex::Captures<'_>| {
        if &caps[2] == marker || caps[2].starts_with('[') {
            return caps[0].to_owned();
        }
        count += 1;
        format!("{}{marker}", &caps[1])
    });
    // Known token formats anywhere.
    let mut rebuilt = String::with_capacity(line.len());
    let mut word = String::new();
    let mut flush = |word: &mut String, rebuilt: &mut String| {
        if looks_like_token(word) {
            rebuilt.push_str(marker);
            count += 1;
        } else {
            rebuilt.push_str(word);
        }
        word.clear();
    };
    for c in line.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
            word.push(c);
        } else {
            flush(&mut word, &mut rebuilt);
            rebuilt.push(c);
        }
    }
    flush(&mut word, &mut rebuilt);
    let (line, n) = redact_assignments(rebuilt, marker);
    (line, count + n)
}

/// Values assigned to secret-named keys, each assignment on the line.
fn redact_assignments(mut line: String, marker: &str) -> (String, usize) {
    let mut count = 0;
    let mut from = 0;
    while let Some(key) = SECRET_KEY.find_at(&line, from) {
        from = key.end();
        let key_end = key.end();
        let Some(sep) = line[key_end..].find(['=', ':']).map(|s| key_end + s) else {
            break;
        };
        let between = &line[key_end..sep];
        // `token=…` or `password :` directly after the key name.
        let strict = between.chars().all(|c| c == ' ' || c == '\t');
        if !between
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '"' | '\'' | ' ' | '\t'))
        {
            continue;
        }
        // `PASSWORD: &str = "..."`, `token: String = ...`: the value follows
        // the `=` after the type.
        let mut sep = sep;
        if line[sep..].starts_with(':') {
            let after = &line[sep + 1..];
            if let Some(eq) = after.find('=')
                && !after[..eq].trim().is_empty()
                && !after[..eq].trim_start().starts_with(['"', '\''])
                && after[..eq].chars().all(|c| {
                    c.is_ascii_alphanumeric()
                        || matches!(
                            c,
                            ' ' | '\t' | '&' | '\'' | '<' | '>' | ':' | '_' | '[' | ']'
                        )
                })
            {
                sep += 1 + eq;
            }
        }
        let value_start = sep + 1 + (line[sep + 1..].len() - line[sep + 1..].trim_start().len());
        let rest = &line[value_start..];
        if let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') {
            if let Some(close) = rest[1..].find(quote)
                && close > 0
                && !rest[1..1 + close].contains(marker)
            {
                line.replace_range(value_start + 1..value_start + 1 + close, marker);
                count += 1;
                from = value_start + 1 + marker.len() + 1;
            }
            continue;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, ';' | ','))
            .unwrap_or(rest.len());
        let value = &rest[..end];
        if value.is_empty() || value.contains(marker) || value.starts_with('[') {
            continue;
        }
        // `token = next_token()` is code, not a value.
        let call = value.contains('(');
        // `token_kind: Token` names a type.
        let type_name = value.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && value.chars().all(|c| c.is_ascii_alphanumeric())
            && value.len() < 24;
        let literal = value.len() >= 8
            && value.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '+' | '=')
            });
        // Directly assigned: anything but a call. Otherwise only a literal
        // that does not look like a type name.
        let secret = if strict {
            !call
        } else {
            literal && !call && !type_name
        };
        if secret {
            line.replace_range(value_start..value_start + end, marker);
            count += 1;
            from = value_start + marker.len();
        }
    }
    (line, count)
}

fn looks_like_token(word: &str) -> bool {
    let alnum = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric());
    let after = |prefix: &str, min: usize, extra: &[char]| {
        word.strip_prefix(prefix).is_some_and(|rest| {
            rest.len() >= min
                && rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
        })
    };
    (word.len() == 20 && word.starts_with("AKIA") && alnum(word))
        || ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"]
            .iter()
            .any(|p| after(p, 20, &[]))
        || after("github_pat_", 20, &['_'])
        || after("glpat-", 20, &['_', '-'])
        || word.starts_with("sk-") && word.len() >= 24
        || word.starts_with("xox") && word.len() >= 20 && word.as_bytes().get(4) == Some(&b'-')
        || word.starts_with("AIza") && word.len() == 39
}

/// Replace every occurrence of one known secret value (an API key the
/// session holds) in `text`. Values shorter than 4 bytes are left alone:
/// they would mask ordinary text.
pub fn scrub_value(text: &str, value: &str, marker: &str) -> String {
    if value.len() < 4 {
        return text.to_owned();
    }
    text.replace(value, marker)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(line: &str) -> String {
        redact_log_line(line)
    }

    fn model(text: &str) -> (String, usize) {
        redact(text, Profile::ModelContext)
    }

    /// The process-output suite (formerly `ide_process::redact`).
    #[test]
    fn log_suite() {
        assert_eq!(log("token=abc123 ok"), "token=[redacted] ok");
        assert_eq!(
            log("Authorization: Bearer eyJhbGci.x"),
            "Authorization: [redacted]"
        );
        assert_eq!(log("sent bearer abc.def"), "sent bearer [redacted]");
        assert_eq!(log("API_KEY: sk-1"), "API_KEY: [redacted]");
        assert_eq!(log("plain text"), "plain text");
        assert_eq!(
            log("fatal: unable to access 'https://bob:s3cret@host/r.git/'"),
            "fatal: unable to access 'https://[redacted]@host/r.git/'"
        );
        assert_eq!(log("ssh://git@host/r"), "ssh://git@host/r");
        assert_eq!(log("ssh://alice@host/r"), "ssh://[redacted]@host/r");
        assert_eq!(
            log("remote: ghp_abcdefghijklmnopqrstuvwxyz0123 rejected"),
            "remote: [redacted] rejected"
        );
        assert_eq!(
            log("using glpat-ABCDEFGHIJKLMNOPQRST12"),
            "using [redacted]"
        );
        assert_eq!(log("branch ghp_short"), "branch ghp_short");
    }

    /// The model-context suite (formerly `ide_ai::context::redact`).
    #[test]
    fn model_context_suite() {
        let text = "let api_key = \"abc123secretvalue\";\n\
                    AWS=AKIAABCDEFGHIJKLMNOP\n\
                    -----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----\n\
                    Authorization: Bearer abcdefghijklmnop\n\
                    password=hunter2hunter2\n\
                    let token = next_token();\n\
                    fn password(user: &User) -> Password {}\n";
        let (out, count) = model(text);
        assert!(!out.contains("abc123secretvalue"), "{out}");
        assert!(!out.contains("AKIAABCDEFGHIJKLMNOP"));
        assert!(!out.contains("MIIEow"));
        assert!(!out.contains("abcdefghijklmnop"));
        assert!(!out.contains("hunter2hunter2"));
        assert!(out.contains("next_token()"), "code is kept: {out}");
        assert!(out.contains("-> Password"), "{out}");
        assert_eq!(count, 5, "{out}");

        for line in [
            "pub const PASSWORD: &str = \"hunter2-synthetic\";",
            "let api_key: String = \"sk-synthetic-value\".into();",
            "static TOKEN: &'static str = \"abc123synthetic\";",
        ] {
            let (out, n) = model(line);
            assert_eq!(n, 1, "{line} -> {out}");
            assert!(!out.contains("synthetic"), "{out}");
        }
        assert_eq!(model("fn token(&self) -> Token { todo!() }").1, 0);
        assert_eq!(model("let password: Secret = read_password();").1, 0);
    }

    /// Cases from both suites hold in every profile, and the merged set
    /// covers what each old set covered.
    #[test]
    fn the_merged_set_covers_both() {
        for profile in [Profile::Log, Profile::UserInterface, Profile::ModelContext] {
            let m = profile.marker();
            let (out, _) = redact("AWS=AKIAABCDEFGHIJKLMNOP", profile);
            assert_eq!(out, format!("AWS={m}"));
            let (out, _) = redact("x https://u:p@h/ y token=abc", profile);
            assert_eq!(out, format!("x https://{m}@h/ y token={m}"));
            let (out, n) = redact(
                "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\nok",
                profile,
            );
            assert!(
                !out.contains("AAAA") && out.ends_with("\nok") && n == 1,
                "{out}"
            );
        }
        // Two assignments on one line, and multi-line text in logs.
        assert_eq!(
            log("token=aaa password=bbb"),
            "token=[redacted] password=[redacted]"
        );
        assert_eq!(log("a\nsecret: xyz\n"), "a\nsecret: [redacted]\n");
        assert_eq!(log(r#"{"apiKey": "k-123"}"#), r#"{"apiKey": "[redacted]"}"#);
        // Everything the old log rules masked stays masked.
        assert_eq!(log("secret: Hunter2"), "secret: [redacted]");
        assert_eq!(log("token=x"), "token=[redacted]");
    }

    #[test]
    fn redaction_is_idempotent() {
        let fragments = [
            "token=abc123",
            " ",
            "Authorization: Bearer abc.def",
            "https://bob:pw@host/x",
            "ssh://git@host",
            "ghp_abcdefghijklmnopqrstuvwxyz0123",
            "let password = read();",
            "\n",
            "\"secret\": \"value-here\"",
            "-----BEGIN PRIVATE KEY-----\nAAA\n-----END PRIVATE KEY-----\n",
            "API_KEY: sk-1",
            "plain words",
            "const PASSWORD: &str = \"x\";",
            "[redacted]",
            "[REDACTED]",
            "author: Bob",
        ];
        // A small deterministic generator: every sequence of up to four
        // fragments from a linear congruential walk.
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        for _ in 0..2_000 {
            let mut text = String::new();
            for _ in 0..4 {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                text.push_str(fragments[(seed >> 33) as usize % fragments.len()]);
            }
            for profile in [Profile::Log, Profile::ModelContext] {
                let (once, _) = redact(&text, profile);
                let (twice, n) = redact(&once, profile);
                assert_eq!(once, twice, "{text:?}");
                assert_eq!(n, 0, "{text:?} -> {once:?}");
            }
        }
    }

    #[test]
    fn known_values_are_scrubbed() {
        assert_eq!(
            scrub_value("bad key abcd1234!", "abcd1234", "<redacted>"),
            "bad key <redacted>!"
        );
        assert_eq!(scrub_value("abc", "ab", "<redacted>"), "abc");
    }
}
