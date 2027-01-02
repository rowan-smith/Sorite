//! insta: a head between two lines of `---`, then the value.

/// A `.snap` or `.snap.new` file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot<'a> {
    /// The source file, from the folder of the Cargo workspace.
    pub source: Option<String>,
    /// What was written in the assertion.
    pub expression: Option<String>,
    /// The assertion's line (1-based). Only a pending file says it.
    pub line: Option<u32>,
    /// The value is in a file beside this one.
    pub binary: bool,
    /// The value, without the line end that closes the file.
    pub body: &'a str,
}

/// Where the head and the value are.
fn parts(text: &str) -> Option<(&str, &str)> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        let next = at + line.len();
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return Some((&rest[..at], &rest[next..]));
        }
        at = next;
    }
    None
}

/// A scalar of the head: plain, or in one of the two kinds of quotes.
fn scalar(value: &str) -> String {
    let value = value.trim();
    if value.starts_with('"') {
        serde_json::from_str(value).unwrap_or_else(|_| value.to_owned())
    } else if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        inner.replace("''", "'")
    } else {
        value.to_owned()
    }
}

pub fn read(text: &str) -> Option<Snapshot<'_>> {
    let (head, body) = parts(text)?;
    let field = |name: &str| {
        head.lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
            .map(scalar)
    };
    Some(Snapshot {
        source: field("source").map(|s| s.replace('\\', "/")),
        expression: field("expression"),
        line: field("assertion_line").and_then(|l| l.parse().ok()),
        binary: field("snapshot_kind").is_some_and(|k| k == "binary"),
        body: body
            .strip_suffix('\n')
            .map_or(body, |b| b.strip_suffix('\r').unwrap_or(b)),
    })
}

/// What `cargo insta accept` makes of a pending file: the same without the
/// line of the assertion, which would change with every edit above it.
pub fn accepted(pending: &str) -> Option<String> {
    let (head, _) = parts(pending)?;
    let start = pending.find(head)?;
    let mut out = pending[..start].to_owned();
    for line in head.split_inclusive('\n') {
        if !line.starts_with("assertion_line:") {
            out.push_str(line);
        }
    }
    out.push_str(&pending[start + head.len()..]);
    Some(out)
}

/// A value that stands in the source itself and differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    /// Line of the assertion (1-based).
    pub line: u32,
    pub name: Option<String>,
    pub old: String,
    pub new: String,
}

/// The newest entry for each assertion of a `.<file>.pending-snap`.
pub fn inline(text: &str) -> Vec<Inline> {
    let mut found: Vec<Inline> = Vec::new();
    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(at) = entry["line"].as_u64().and_then(|l| u32::try_from(l).ok()) else {
            continue;
        };
        found.retain(|f| f.line != at);
        // Without a new value the assertion holds again.
        if let Some(new) = entry["new"]["snapshot"].as_str() {
            found.push(Inline {
                line: at,
                name: entry["new"]["snapshot_name"].as_str().map(str::to_owned),
                old: entry["old"]["snapshot"].as_str().unwrap_or("").to_owned(),
                new: new.to_owned(),
            });
        }
    }
    found
}
