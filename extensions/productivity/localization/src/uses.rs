//! Where a program asks for a text, as far as its source alone says:
//! `t("title")`, `Strings.Title`, `R.string.title`, `_("Title")`. This is
//! found in the text and not by a compiler, so it can be wrong.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

/// A place where a key is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub key: String,
    /// Bytes of the key, without quotes.
    pub at: Range<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Uses {
    pub lookups: Vec<Lookup>,
    /// How often the key is only known while the program runs.
    pub dynamic: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Web,
    DotNet,
    Java,
    /// gettext, in Python, C and templates.
    Gettext,
    Php,
    Xml,
}

fn families(ending: &str) -> &'static [Family] {
    use Family::{DotNet, Gettext, Java, Php, Web, Xml};
    match ending {
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts" | "vue" | "svelte" => &[Web],
        "dart" => &[Web],
        "cs" | "vb" | "cshtml" | "razor" | "xaml" | "axaml" => &[DotNet],
        "java" | "kt" | "kts" => &[Java],
        "xml" => &[Xml],
        "html" => &[Web, Gettext, Xml],
        "py" | "c" | "h" | "cc" | "cpp" | "jinja" | "jinja2" | "j2" | "txt" => &[Gettext],
        "php" => &[Php],
        _ => &[],
    }
}

/// Whether files with this ending are looked at.
pub fn reads_source(ending: &str) -> bool {
    !families(ending).is_empty()
}

/// Up to where the key begins.
fn before(family: Family) -> Option<&'static Regex> {
    macro_rules! made {
        ($text:literal) => {{
            static MADE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new($text).ok());
            MADE.as_ref()
        }};
    }
    match family {
        Family::Web => made!(
            r"(?:(?:^|[^\w$.])t\(|\$t[ce]?\(|\b(?:i18n|i18next|intl)\.(?:t|get|exists)\(|\bi18n\.getMessage\(|\b[Tt]ranslat(?:e|ion|ions|eService|ionService)\.(?:get|instant|stream|t)\(|\bformatMessage\(\s*\{\s*id:|\bi18nKey=\{?|<FormattedMessage\s+id=\{?)\s*"
        ),
        Family::DotNet => made!(r"(?:[Ll]ocalizer\w*\[|\bL\[|\.GetString\()\s*"),
        Family::Java => made!(r"(?:\.getString\(|\.getMessage\()\s*"),
        Family::Gettext => made!(
            r"(?:(?:^|[^\w.])(?:_|N_|gettext|gettext_lazy|gettext_noop|ngettext|ngettext_lazy)\(|\{%-?\s*(?:trans|translate)\s)\s*"
        ),
        Family::Php => made!(r"(?:^|[^\w>])(?:__|trans|trans_choice|_)\(\s*"),
        Family::Xml => None,
    }
}

/// Keys that stand there without quotes.
fn plain(family: Family) -> Option<&'static Regex> {
    macro_rules! made {
        ($text:literal) => {{
            static MADE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new($text).ok());
            MADE.as_ref()
        }};
    }
    match family {
        // `{{ 'title' | translate }}`
        Family::Web => made!(r#"['"]([^'"\n]+)['"]\s*\|\s*(?:translate|transloco|t)\b"#),
        Family::Java => {
            made!(r#"(?:\bR\.(?:string|plurals|array)\.(\w+)|message\s*=\s*"\{([\w.]+)\}")"#)
        }
        Family::Xml => made!(r"(?:@(?:string|plurals|array)/(\w+)|#\{\s*([\w.]+))"),
        _ => None,
    }
}

/// The keys that a source asks for. `classes` are the names of the classes
/// that .NET makes from resources.
pub fn uses(ending: &str, text: &str, classes: &[String]) -> Uses {
    let mut out = Uses::default();
    for family in families(ending) {
        for m in before(*family).iter().flat_map(|p| p.find_iter(text)) {
            match literal(text, m.end()) {
                Some((key, at)) => out.lookups.push(Lookup { key, at }),
                // A declaration, or a call without anything.
                None if text[m.end()..].starts_with([')', ']', ':']) => {}
                None => out.dynamic += 1,
            }
        }
        for found in plain(*family).iter().flat_map(|p| p.captures_iter(text)) {
            if let Some(key) = found.get(1).or(found.get(2)) {
                out.lookups.push(Lookup {
                    key: key.as_str().to_owned(),
                    at: key.range(),
                });
            }
        }
        if *family == Family::DotNet {
            out.lookups.extend(members(text, classes));
        }
    }
    out.lookups.sort_by_key(|l| l.at.start);
    out.lookups.dedup();
    out
}

/// `Strings.Title`.
fn members(text: &str, classes: &[String]) -> Vec<Lookup> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    for class in classes {
        for (at, _) in text.match_indices(class.as_str()) {
            let end = at + class.len();
            let Some(rest) = text[end..].strip_prefix('.') else {
                continue;
            };
            let len = rest.find(|c| !word(c)).unwrap_or(rest.len());
            let called = rest[len..].trim_start().starts_with('(');
            let other = ["ResourceManager", "Culture", "resx", "Designer"].contains(&&rest[..len]);
            if len == 0 || called || other || text[..at].ends_with(word) {
                continue;
            }
            out.push(Lookup {
                key: rest[..len].to_owned(),
                at: end + 1..end + 1 + len,
            });
        }
    }
    out
}

/// A text between quotes that is all of the value.
fn literal(text: &str, from: usize) -> Option<(String, Range<usize>)> {
    let rest = &text[from..];
    let marks = rest.len() - rest.trim_start_matches(['@', 'r', 'u', 'b']).len();
    let quote = rest[marks..]
        .chars()
        .next()
        .filter(|c| "'\"`".contains(*c))?;
    // `v-t="'title'"` and `"""` are not read.
    let begun = from + marks + 1;
    let raw = marks > 0;
    let (mut key, mut end) = (String::new(), None);
    let mut chars = text[begun..].char_indices();
    while let Some((n, c)) = chars.next() {
        match c {
            c if c == quote => {
                end = Some(begun + n);
                break;
            }
            '\n' if quote != '`' => return None,
            '\\' if !raw => match chars.next()?.1 {
                'n' => key.push('\n'),
                't' => key.push('\t'),
                c => key.push(c),
            },
            '$' if quote == '`' && text[begun + n..].starts_with("${") => return None,
            c => key.push(c),
        }
    }
    let end = end?;
    let after = text[end + 1..].trim_start();
    // Put together with something, or chosen.
    if key.is_empty() || after.starts_with(['+', '.', '?', '%', '"', '\'']) {
        return None;
    }
    Some((key, begun..end))
}
