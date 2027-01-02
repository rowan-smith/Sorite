//! Which test a snapshot belongs to, by the names that the tools make of
//! it. A name that several tests could have made goes to the longest one.

use crate::Tool;

/// The names of an expected and a received file of Verify:
/// `Cart.Total.received.txt` and `Cart.Total.verified.txt`. `None` for
/// every other file.
pub fn verify_pair(file: &str) -> Option<(String, String)> {
    let put = |from: &str, to: &str| {
        let at = file.rfind(from)?;
        let after = &file[at + from.len()..];
        // The extension follows, and nothing else.
        (at > 0 && !after.is_empty() && !after.contains('.'))
            .then(|| format!("{}{to}{after}", &file[..at]))
    };
    if let Some(verified) = put(".received.", ".verified.") {
        Some((verified, file.to_owned()))
    } else {
        Some((file.to_owned(), put(".verified.", ".received.")?))
    }
}

/// The name without the number at its end: `cart total 2`, `cart_total-2`.
fn unnumbered(name: &str, before: char) -> &str {
    match name.rsplit_once(before) {
        Some((rest, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => name,
    }
}

/// `name` is `test`, or `test` and one of `marks` after it.
fn starts(name: &str, test: &str, marks: &[&str]) -> bool {
    name.strip_prefix(test)
        .is_some_and(|rest| rest.is_empty() || marks.iter().any(|m| rest.starts_with(m)))
}

/// Which of `tests` made the snapshot `name`. Each test is given by what
/// stands after the file or project in its id: `cart > total`,
/// `Shop.CartTests.Total`, `tests::total` or `TestCart::test_total`.
pub fn test_of(tool: Tool, name: &str, tests: &[&str]) -> Option<usize> {
    let matches = |test: &str| -> bool {
        match tool {
            Tool::Jest => starts(unnumbered(name, ' '), &test.replace(" > ", " "), &[": "]),
            Tool::Vitest => starts(unnumbered(name, ' '), test, &[" > "]),
            Tool::Insta => {
                // `crate__module__test`, or a name that the test gives.
                let made = unnumbered(name.rsplit("__").next().unwrap_or(name), '-');
                let test = test.rsplit("::").next().unwrap_or(test);
                made == test || test.strip_prefix("test_") == Some(made)
            }
            Tool::Verify => {
                let mut parts = test.rsplitn(3, '.');
                let method = parts.next().unwrap_or_default();
                let class = parts.next().unwrap_or_default();
                let class = class.rsplit('+').next().unwrap_or(class);
                starts(name, &format!("{class}.{method}"), &["_", ".", "#"])
            }
            Tool::Syrupy => {
                let made = name.split('[').next().unwrap_or(name);
                unnumbered(made, '.').replace('.', "::") == test
            }
            // `cart-test-js-cart-total-1-snap`: every sign became a dash.
            Tool::JestImages => {
                let made = unnumbered(name.strip_suffix("-snap").unwrap_or(name), '-');
                made.ends_with(&format!("-{}", dashed(test)))
            }
        }
    };
    (tests.iter().enumerate())
        .filter(|(_, test)| !test.is_empty() && matches(test))
        .max_by_key(|(_, test)| test.len())
        .map(|(i, _)| i)
}

/// As `jest-image-snapshot` names a file: lower case words with dashes.
fn dashed(text: &str) -> String {
    let mut out = String::new();
    let mut lower = false;
    for c in text.chars() {
        if !c.is_alphanumeric() {
            if !out.ends_with('-') && !out.is_empty() {
                out.push('-');
            }
            lower = false;
            continue;
        }
        if c.is_uppercase() && lower {
            out.push('-');
        }
        lower = c.is_lowercase() || c.is_numeric();
        out.extend(c.to_lowercase());
    }
    out.trim_end_matches('-').to_owned()
}

/// Words that the test's source would have to hold, when the snapshot is
/// still made there. `None`: that cannot be said.
pub fn written_as(tool: Tool, name: &str) -> Option<&str> {
    match tool {
        Tool::Insta => {
            let made = unnumbered(name.rsplit("__").next()?, '-');
            (!made.is_empty()).then_some(made)
        }
        _ => None,
    }
}
