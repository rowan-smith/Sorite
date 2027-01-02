//! `.po` and `.pot` of gettext.

use std::ops::Range;

use crate::{CONTEXT, Edit, Entry, Locale, New, Syntax, Texts, line_end};

#[derive(Default)]
struct Open {
    at: Option<usize>,
    end: usize,
    context: Option<String>,
    id: Option<(String, Range<usize>)>,
    plural: Option<String>,
    texts: Vec<(Option<String>, String, Range<usize>)>,
    notes: Vec<String>,
    unsure: bool,
    syntax: Option<Syntax>,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    None,
    Context,
    Id,
    Plural,
    Text,
}

pub(crate) fn read(text: &str) -> Texts {
    let mut out = Texts::default();
    let (mut open, mut part) = (Open::default(), Part::None);
    let mut from = 0;
    while from < text.len() {
        let end = text[from..].find('\n').map_or(text.len(), |n| from + n);
        let line = text[from..end].trim_end();
        let said = line.trim_start();
        let at = from + line.len() - said.len()..from + line.len();
        from = end + 1;
        if said.is_empty() || said.starts_with("#~") {
            continue;
        }
        let begins = said.starts_with('#')
            || said.starts_with("msgctxt")
            || (said.starts_with("msgid")
                && !said.starts_with("msgid_plural")
                && part != Part::Context);
        if begins && part == Part::Text {
            close(&mut out, std::mem::take(&mut open));
            part = Part::None;
        }
        open.at.get_or_insert(at.start);
        open.end = at.end;
        if let Some(flags) = said.strip_prefix("#,") {
            for flag in flags.split(',').map(str::trim) {
                match flag {
                    "fuzzy" => open.unsure = true,
                    "python-brace-format" | "perl-brace-format" => {
                        open.syntax = Some(Syntax::Braces)
                    }
                    "python-format" => open.syntax = Some(Syntax::Python),
                    "csharp-format" | "java-format" => open.syntax = Some(Syntax::Numbered),
                    f if f.ends_with("-format") && !f.starts_with("no-") => {
                        open.syntax = Some(Syntax::Printf);
                    }
                    _ => {}
                }
            }
            continue;
        }
        if let Some(note) = said.strip_prefix("#.") {
            open.notes.push(note.trim().to_owned());
            continue;
        }
        if said.starts_with('#') {
            continue;
        }
        let (word, literal) = match said.find('"') {
            Some(n) => (said[..n].trim(), &said[n..]),
            None => (said, ""),
        };
        let literal_at = at.end - literal.len()..at.end;
        let Some(value) = unquoted(literal) else {
            out.faults
                .push((at, "A text stands between quotes.".into()));
            continue;
        };
        match word {
            "" => {
                let more = match part {
                    Part::Context => open.context.as_mut().map(|c| c.push_str(&value)),
                    Part::Id => open.id.as_mut().map(|(s, r)| {
                        s.push_str(&value);
                        r.end = at.end;
                    }),
                    Part::Plural => open.plural.as_mut().map(|s| s.push_str(&value)),
                    Part::Text => open.texts.last_mut().map(|(_, s, r)| {
                        s.push_str(&value);
                        r.end = at.end;
                    }),
                    Part::None => None,
                };
                if more.is_none() {
                    out.faults
                        .push((at, "This text belongs to nothing.".into()));
                }
            }
            "msgctxt" => (part, open.context) = (Part::Context, Some(value)),
            "msgid" => (part, open.id) = (Part::Id, Some((value, literal_at))),
            "msgid_plural" => (part, open.plural) = (Part::Plural, Some(value)),
            _ if word.starts_with("msgstr") => {
                let form = word
                    .strip_prefix("msgstr[")
                    .and_then(|n| n.strip_suffix(']'));
                part = Part::Text;
                open.texts
                    .push((form.map(str::to_owned), value, literal_at));
            }
            _ => out
                .faults
                .push((at, format!("{word} is no word of this format."))),
        }
    }
    close(&mut out, open);
    out
}

fn close(out: &mut Texts, open: Open) {
    let (Some(from), Some((id, key_at))) = (open.at, open.id) else {
        return;
    };
    if id.is_empty() && open.context.is_none() {
        for line in open.texts.iter().flat_map(|(_, t, _)| t.lines()) {
            let (name, value) = line.split_once(':').unwrap_or((line, ""));
            match name.trim().to_ascii_lowercase().as_str() {
                "language" => {
                    out.language = Some(value.trim().to_owned()).filter(|l| !l.is_empty())
                }
                "plural-forms" => {
                    let count = value
                        .split(';')
                        .find_map(|p| p.trim().strip_prefix("nplurals"));
                    let count = count.map(|c| c.trim().trim_start_matches('=').trim());
                    out.forms = count.and_then(|c| c.parse().ok());
                }
                _ => {}
            }
        }
        return;
    }
    if open.texts.is_empty() {
        out.faults.push((key_at, "This text has no msgstr.".into()));
        return;
    }
    let key = match &open.context {
        Some(context) => format!("{context}{CONTEXT}{id}"),
        None => id,
    };
    let note = Some(open.notes.join("\n")).filter(|n| !n.is_empty());
    for (form, text, text_at) in open.texts {
        out.entries.push(Entry {
            key: key.clone(),
            form,
            text,
            note: note.clone(),
            plural: open.plural.clone(),
            unsure: open.unsure,
            fixed: false,
            rich: false,
            syntax: open.syntax,
            key_at: key_at.clone(),
            text_at,
            at: from..open.end,
        });
    }
}

fn unquoted(literal: &str) -> Option<String> {
    let inner = literal.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return None,
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    Some(out)
}

fn quoted(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out + "\""
}

/// In one line, or as gettext does with each line of the text in its own.
pub(crate) fn literal(value: &str) -> String {
    if !value.trim_end_matches('\n').contains('\n') {
        return quoted(value);
    }
    let lines: Vec<String> = value.split_inclusive('\n').map(quoted).collect();
    format!("\"\"\n{}", lines.join("\n"))
}

/// Take away what says that the text was guessed.
pub(crate) fn sure(text: &str, entry: &Entry) -> Vec<Edit> {
    let mut out = Vec::new();
    let mut from = entry.at.start;
    for line in text[entry.at.clone()].split_inclusive('\n') {
        let at = from..from + line.len();
        from = at.end;
        let end = &line[line.trim_end().len()..];
        let with = match line.strip_prefix("#,") {
            _ if line.starts_with("#|") => String::new(),
            Some(flags) if flags.contains("fuzzy") => {
                let left: Vec<&str> = (flags.split(',').map(str::trim))
                    .filter(|f| *f != "fuzzy" && !f.is_empty())
                    .collect();
                match left.is_empty() {
                    true => String::new(),
                    false => format!("#, {}{end}", left.join(", ")),
                }
            }
            _ => continue,
        };
        out.push(Edit { at, with });
    }
    out
}

pub(crate) fn add(file: &str, new: &New) -> Edit {
    let end = line_end(file);
    let (context, id) = match new.key.split_once(CONTEXT) {
        Some((context, id)) => (Some(context), id),
        None => (None, new.key.as_str()),
    };
    let mut with = String::new();
    if !file.is_empty() {
        with += if file.ends_with('\n') { end } else { "\n\n" };
    }
    for line in new.note.iter().flat_map(|n| n.lines()) {
        with += &format!("#. {line}{end}");
    }
    if let Some(context) = context {
        with += &format!("msgctxt {}{end}", literal(context));
    }
    with += &format!("msgid {}{end}", literal(id));
    for (form, value) in &new.texts {
        let word = form
            .as_ref()
            .map_or("msgstr".to_owned(), |f| format!("msgstr[{f}]"));
        with += &format!("{word} {}{end}", literal(value));
    }
    Edit {
        at: file.len()..file.len(),
        with,
    }
}

/// The same texts without their translations.
pub(crate) fn blank(like: &str, language: &Locale) -> String {
    let all = read(like);
    let mut out = like.to_owned();
    let mut edits: Vec<Edit> = Vec::new();
    for entry in &all.entries {
        if entry.unsure && edits.last().is_none_or(|e| e.at.end <= entry.at.start) {
            edits.extend(sure(like, entry));
        }
        edits.push(Edit {
            at: entry.text_at.clone(),
            with: "\"\"".into(),
        });
    }
    // The head says the language; who wrote the other one is not copied.
    let head = like
        .find("msgid \"\"")
        .and_then(|n| like[n..].find("msgstr").map(|m| n + m));
    if let Some(head) = head {
        let mut from = head;
        for line in like[head..].split_inclusive('\n') {
            let at = from..from + line.trim_end().len();
            from += line.len();
            if line.trim().is_empty() {
                break;
            }
            let mine = |name: &str| line.starts_with(&format!("\"{name}:"));
            let with = if mine("Language") {
                format!("\"Language: {}\\n\"", language.tag().replace('-', "_"))
            } else if mine("Plural-Forms") {
                match plural_rule(&language.language) {
                    Some(rule) => format!("\"Plural-Forms: {rule}\\n\""),
                    None => "\"Plural-Forms: nplurals=INTEGER; plural=EXPRESSION;\\n\"".into(),
                }
            } else if mine("Last-Translator") {
                "\"Last-Translator: FULL NAME <EMAIL@ADDRESS>\\n\"".into()
            } else if mine("PO-Revision-Date") {
                "\"PO-Revision-Date: YEAR-MO-DA HO:MI+ZONE\\n\"".into()
            } else {
                continue;
            };
            edits.push(Edit { at, with });
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.at.start));
    for edit in edits {
        out.replace_range(edit.at, &edit.with);
    }
    out
}

/// The rule that gettext documents for the languages it names.
fn plural_rule(language: &str) -> Option<&'static str> {
    let has = |list: &str| list.split(' ').any(|l| l == language);
    Some(if has("ja vi ko th zh id ms lo km my") {
        "nplurals=1; plural=0;"
    } else if has("en de nl sv da no nb nn fo es pt it bg el fi et he eo hu tr eu ca gl") {
        "nplurals=2; plural=(n != 1);"
    } else if has("fr") {
        "nplurals=2; plural=(n > 1);"
    } else if has("lv") {
        "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n != 0 ? 1 : 2);"
    } else if has("ga") {
        "nplurals=3; plural=n==1 ? 0 : n==2 ? 1 : 2;"
    } else if has("ro") {
        "nplurals=3; plural=(n==1 ? 0 : (n==0 || (n%100 > 0 && n%100 < 20)) ? 1 : 2);"
    } else if has("lt") {
        "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && (n%100<10 || n%100>=20) ? 1 : 2);"
    } else if has("ru uk be sr hr bs") {
        "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);"
    } else if has("cs sk") {
        "nplurals=3; plural=(n==1) ? 0 : (n>=2 && n<=4) ? 1 : 2;"
    } else if has("pl") {
        "nplurals=3; plural=(n==1 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);"
    } else if has("sl") {
        "nplurals=4; plural=(n%100==1 ? 0 : n%100==2 ? 1 : n%100==3 || n%100==4 ? 2 : 3);"
    } else if has("ar") {
        "nplurals=6; plural=n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n%100>=3 && n%100<=10 ? 3 : n%100>=11 ? 4 : 5;"
    } else {
        return None;
    })
}
