//! Texts in JSON: flat keys, nested ones, `.arb` of Flutter and
//! `messages.json` of browser extensions.

use std::ops::Range;

use crate::{Edit, Entry, New, Texts, indent, line_end};

/// Deeper files are not read.
const MAX_DEPTH: usize = 64;

#[derive(Debug)]
struct Member {
    key: String,
    /// With its quotes.
    key_at: Range<usize>,
    value: Node,
}

impl Member {
    fn at(&self) -> Range<usize> {
        self.key_at.start..self.value.at.end
    }
}

#[derive(Debug)]
struct Node {
    at: Range<usize>,
    what: What,
}

#[derive(Debug)]
enum What {
    Object(Vec<Member>),
    List(Vec<Node>),
    Text(String),
    /// A number, or nothing.
    Other,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

type Fault = (Range<usize>, String);

impl Reader<'_> {
    fn next(&mut self) -> Option<u8> {
        let bytes = self.text.as_bytes();
        while bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        bytes.get(self.at).copied()
    }

    fn fault(&self, why: &str) -> Fault {
        let rest = &self.text[self.at..];
        let end = self.at + rest.chars().next().map_or(0, char::len_utf8);
        (self.at..end, why.to_owned())
    }

    fn string(&mut self) -> Result<(String, Range<usize>), Fault> {
        let from = self.at;
        let bytes = self.text.as_bytes();
        let mut end = from + 1;
        loop {
            match bytes.get(end) {
                Some(b'"') => break,
                Some(b'\\') => end += 2,
                Some(b'\n') | None => return Err(self.fault("This text is not closed.")),
                Some(_) => end += 1,
            }
        }
        let at = from..end + 1;
        self.at = at.end;
        match serde_json::from_str(&self.text[at.clone()]) {
            Ok(said) => Ok((said, at)),
            Err(_) => Err((at, "This is no text that JSON allows.".into())),
        }
    }

    fn node(&mut self, depth: usize) -> Result<Node, Fault> {
        if depth > MAX_DEPTH {
            return Err(self.fault("This is nested too deeply."));
        }
        let first = self.next();
        let from = self.at;
        let what = match first {
            Some(b'"') => What::Text(self.string()?.0),
            Some(b'{') => {
                self.at += 1;
                let mut all = Vec::new();
                while self.next() != Some(b'}') {
                    if !all.is_empty() {
                        if self.next() != Some(b',') {
                            return Err(self.fault("A comma or } is missing here."));
                        }
                        self.at += 1;
                    }
                    if self.next() != Some(b'"') {
                        return Err(self.fault("A key stands between quotes."));
                    }
                    let (key, key_at) = self.string()?;
                    if self.next() != Some(b':') {
                        return Err(self.fault("A colon is missing here."));
                    }
                    self.at += 1;
                    let value = self.node(depth + 1)?;
                    all.push(Member { key, key_at, value });
                }
                self.at += 1;
                What::Object(all)
            }
            Some(b'[') => {
                self.at += 1;
                let mut all = Vec::new();
                while self.next() != Some(b']') {
                    if !all.is_empty() {
                        if self.next() != Some(b',') {
                            return Err(self.fault("A comma or ] is missing here."));
                        }
                        self.at += 1;
                    }
                    all.push(self.node(depth + 1)?);
                }
                self.at += 1;
                What::List(all)
            }
            _ => {
                let rest = &self.text[self.at..];
                let end = rest.find([',', '}', ']']).unwrap_or(rest.len());
                let word = rest[..end].trim_end();
                if word.is_empty() || serde_json::from_str::<serde_json::Value>(word).is_err() {
                    return Err(self.fault("A value is missing here."));
                }
                self.at += word.len();
                What::Other
            }
        };
        Ok(Node {
            at: from..self.at,
            what,
        })
    }
}

fn parse(text: &str) -> Result<Vec<Member>, Fault> {
    let mut reader = Reader { text, at: 0 };
    let root = reader.node(0)?;
    if reader.next().is_some() {
        return Err(reader.fault("The file goes on after its end."));
    }
    match root.what {
        What::Object(all) => Ok(all),
        _ => Err((root.at, "The file is no list of keys with texts.".into())),
    }
}

fn member<'a>(all: &'a [Member], key: &str) -> Option<&'a Member> {
    all.iter().find(|m| m.key == key)
}

fn text_of<'a>(all: &'a [Member], key: &str) -> Option<&'a str> {
    match &member(all, key)?.value.what {
        What::Text(text) => Some(text),
        _ => None,
    }
}

/// Every key has an object with its text under `message`.
fn of_browser(all: &[Member]) -> bool {
    !all.is_empty()
        && all.iter().all(|m| match &m.value.what {
            What::Object(of) => text_of(of, "message").is_some(),
            _ => false,
        })
}

pub(crate) fn read(text: &str) -> Texts {
    let mut out = Texts::default();
    let all = match parse(text) {
        Ok(all) => all,
        Err(fault) => {
            out.faults.push(fault);
            return out;
        }
    };
    let entry = |key: String, text: &str, key_at: &Range<usize>, text_at: &Range<usize>| Entry {
        key,
        form: None,
        text: text.to_owned(),
        note: None,
        plural: None,
        unsure: false,
        fixed: false,
        rich: false,
        syntax: None,
        key_at: key_at.clone(),
        text_at: text_at.clone(),
        at: key_at.start..text_at.end,
    };
    if of_browser(&all) {
        for m in &all {
            let What::Object(of) = &m.value.what else {
                continue;
            };
            let Some(message) = member(of, "message") else {
                continue;
            };
            let What::Text(said) = &message.value.what else {
                continue;
            };
            let mut entry = entry(m.key.clone(), said, &m.key_at, &message.value.at);
            entry.note = text_of(of, "description").map(str::to_owned);
            out.entries.push(entry);
        }
        return out;
    }
    out.language = text_of(&all, "@@locale").map(str::to_owned);
    let notes: Vec<(&str, &str)> = (all.iter())
        .filter_map(|m| match (&m.value.what, m.key.strip_prefix('@')) {
            (What::Object(of), Some(key)) => Some((key, text_of(of, "description")?)),
            _ => None,
        })
        .collect();
    // Each list of members with what stands before its keys.
    let mut left: Vec<(String, &Member)> = (all.iter().rev())
        .filter(|m| !m.key.starts_with('@'))
        .map(|m| (m.key.clone(), m))
        .collect();
    while let Some((key, m)) = left.pop() {
        match &m.value.what {
            What::Text(said) => {
                let mut entry = entry(key, said, &m.key_at, &m.value.at);
                let note = notes.iter().find(|(k, _)| *k == entry.key);
                entry.note = note.map(|(_, n)| (*n).to_owned());
                out.entries.push(entry);
            }
            What::Object(of) => {
                left.extend(of.iter().rev().map(|m| (format!("{key}.{}", m.key), m)));
            }
            What::List(of) => {
                for (n, node) in of.iter().enumerate() {
                    if let What::Text(said) = &node.what {
                        let mut entry = entry(key.clone(), said, &m.key_at, &node.at);
                        entry.form = Some(n.to_string());
                        out.entries.push(entry);
                    }
                }
            }
            What::Other => {}
        }
    }
    out
}

/// A text with its quotes. A file that writes other letters as `\u00e4`
/// goes on doing so.
pub(crate) fn literal(value: &str, file: &str) -> String {
    let said = serde_json::Value::from(value).to_string();
    if !(file.is_ascii() && file.contains("\\u")) {
        return said;
    }
    let mut out = String::new();
    for c in said.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out += &format!("\\u{unit:04x}");
            }
        }
    }
    out
}

/// Whether a dot is a part of the keys and no step into an object.
fn is_flat(all: &[Member]) -> bool {
    let nested = all.iter().any(|m| matches!(m.value.what, What::Object(_)));
    !nested && all.iter().any(|m| m.key.contains('.'))
}

pub(crate) fn add(text: &str, new: &New, after: Option<&Entry>) -> Result<Vec<Edit>, String> {
    let all = parse(text).map_err(|(_, why)| why)?;
    let [(None, value)] = new.texts.as_slice() else {
        return Err("This format has one text for a key.".into());
    };
    let end = line_end(text);
    let browser = of_browser(&all);
    let flat = browser || is_flat(&all);
    let mut path: Vec<&str> = match flat {
        true => vec![&new.key],
        false => new.key.split('.').collect(),
    };
    // Into the innermost object that is there.
    let open = text.find('{').ok_or("The file has no {.")?;
    let close = text.rfind('}').ok_or("The file has no }.")?;
    let (mut into, mut at) = (&all, open..close + 1);
    while path.len() > 1 {
        let Some(m) = member(into, path[0]) else {
            break;
        };
        let What::Object(of) = &m.value.what else {
            return Err(format!(
                "{} is a text here, so nothing can be written under it.",
                m.key
            ));
        };
        (into, at) = (of, m.value.at.clone());
        path.remove(0);
    }
    if let [last] = path.as_slice()
        && member(into, last).is_some()
    {
        return Err("The file has more under this key, so it cannot be a text.".into());
    }
    let step = all.first().map(|m| indent(text, m.key_at.start));
    let step = step.filter(|s| !s.is_empty()).unwrap_or("  ");
    let many = text[at.clone()].contains('\n') || into.is_empty();
    let outer = indent(text, at.start).to_owned();
    let inner = (into.first()).map_or_else(
        || format!("{outer}{step}"),
        |m| indent(text, m.key_at.start).to_owned(),
    );
    let mut said = literal(value, text);
    if browser {
        let note = new
            .note
            .as_ref()
            .map(|n| format!(",{end}{inner}{step}\"description\": {}", literal(n, text)));
        said = format!(
            "{{{end}{inner}{step}\"message\": {said}{}{end}{inner}}}",
            note.unwrap_or_default()
        );
    }
    for (depth, key) in path.iter().enumerate().skip(1).rev() {
        let (of, closes) = (step.repeat(depth), step.repeat(depth - 1));
        said = format!(
            "{{{end}{inner}{of}{}: {said}{end}{inner}{closes}}}",
            literal(key, text)
        );
    }
    let line = format!("{}: {said}", literal(path[0], text));
    let beside = after.and_then(|e| {
        into.iter().find(|m| {
            let at = m.at();
            at.start <= e.key_at.start && e.key_at.end <= at.end
        })
    });
    Ok(vec![match beside.or(into.last()) {
        Some(m) => Edit {
            at: m.value.at.end..m.value.at.end,
            with: match many {
                true => format!(",{end}{inner}{line}"),
                false => format!(", {line}"),
            },
        },
        None => Edit {
            at: at.start + 1..at.end - 1,
            with: format!("{end}{inner}{line}{end}{outer}"),
        },
    }])
}

pub(crate) fn remove(text: &str, key: &str) -> Result<Vec<Edit>, String> {
    let all = parse(text).map_err(|(_, why)| why)?;
    let flat = of_browser(&all) || is_flat(&all);
    let mut found: Vec<(&[Member], usize)> = Vec::new();
    let mut left: Vec<(String, &[Member])> = vec![(String::new(), &all)];
    while let Some((before, of)) = left.pop() {
        for (n, m) in of.iter().enumerate() {
            let name = format!("{before}{}", m.key);
            if name == key {
                found.push((of, n));
            } else if let What::Object(inner) = &m.value.what
                && !flat
                && key.starts_with(&name)
            {
                left.push((format!("{name}."), inner));
            }
        }
    }
    let [(of, n)] = found.as_slice() else {
        return Err(match found.is_empty() {
            true => "The file does not have this key.".into(),
            false => "The file has this key twice. Take one away by hand.".into(),
        });
    };
    let at = match (n.checked_sub(1).map(|p| &of[p]), of.get(n + 1)) {
        (_, Some(next)) => of[*n].key_at.start..next.key_at.start,
        (Some(last), None) => last.value.at.end..of[*n].value.at.end,
        (None, None) => of[*n].at(),
    };
    Ok(vec![Edit {
        at,
        with: String::new(),
    }])
}

/// The last part of a key under its new name, when the others stay.
pub(crate) fn renamed(written: &str, key: &str, name: &str, flat: bool) -> Result<String, String> {
    let last: String = serde_json::from_str(written).map_err(|e| e.to_string())?;
    let before = key.strip_suffix(&last).unwrap_or("");
    match name.strip_prefix(before) {
        Some(rest) if !rest.is_empty() && (flat || !rest.contains('.')) => Ok(literal(rest, "")),
        _ => Err("Only the last part of a nested key can be renamed here.".into()),
    }
}

/// See [`is_flat`], for a text.
pub(crate) fn flat(text: &str) -> bool {
    parse(text).is_ok_and(|all| of_browser(&all) || is_flat(&all))
}
