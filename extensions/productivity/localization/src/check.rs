//! What does not fit between the languages of a group.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::xml::is_number;
use crate::{Entry, Format, Holes, Locale, Syntax, Texts, holes, plural_forms, syntax_of};

/// One of the languages of a group.
#[derive(Debug, Clone, Copy)]
pub struct Language<'a> {
    /// `None` for the texts that are used when nothing else has one.
    pub locale: Option<&'a Locale>,
    pub texts: &'a Texts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// There is no text, and none of a wider language that is used instead.
    Missing,
    /// gettext: somebody has to look at a text that was guessed.
    Unsure,
    Empty,
    /// The language that all are compared with does not have it.
    Extra,
    /// The same key twice in a file.
    Twice,
    /// Other places for values than in the language it is compared with.
    Values,
    /// A form is missing that the language has.
    Forms,
    /// The message cannot be read.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: Kind,
    /// Into the languages.
    pub language: usize,
    pub key: String,
    pub form: Option<String>,
    /// Into the entries of the language. `None` when it has none.
    pub entry: Option<usize>,
    pub says: String,
}

type ByKey<'a> = HashMap<&'a str, Vec<(usize, &'a Entry)>>;

const SUFFIXES: [&str; 6] = ["_zero", "_one", "_two", "_few", "_many", "_other"];

/// i18next: the key without the form at its end.
fn counted(key: &str) -> Option<(&str, &str)> {
    let suffix = SUFFIXES.iter().find(|s| key.ends_with(**s))?;
    let base = key.strip_suffix(suffix)?;
    (!base.is_empty()).then_some((base, &suffix[1..]))
}

type Sets<'a> = BTreeMap<&'a str, BTreeSet<&'a str>>;

fn in_set<'k>(sets: &Sets<'_>, key: &'k str) -> Option<(&'k str, &'k str)> {
    counted(key).filter(|(base, _)| sets.contains_key::<str>(base))
}

fn has_text(all: Option<&Vec<(usize, &Entry)>>) -> bool {
    all.is_some_and(|all| all.iter().any(|(_, e)| !e.text.trim().is_empty()))
}

/// The language whose text is used for a key that `language` does not
/// have: `de` for `de-AT`. The one that all are compared with does not
/// count, unless it is the wider one.
pub fn falls_back_to(all: &[Language<'_>], language: usize, key: &str) -> Option<usize> {
    let own = all[language].locale?;
    let mut wider: Vec<(usize, &Locale)> = (all.iter().enumerate())
        .filter_map(|(n, l)| Some((n, l.locale?)))
        .filter(|(_, l)| own.is_within(l))
        .collect();
    wider.sort_by_key(|(_, l)| std::cmp::Reverse(l.tag().len()));
    let has = |n: usize| all[n].texts.of(key).any(|e| !e.text.trim().is_empty());
    wider.into_iter().map(|(n, _)| n).find(|n| has(*n))
}

fn listed(names: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let names: Vec<String> = names.into_iter().map(|n| n.as_ref().to_owned()).collect();
    names.join(", ")
}

/// Shown as they are written in the text.
fn places(syntax: Syntax, names: &[&String]) -> String {
    listed(names.iter().map(|n| match syntax {
        Syntax::Numbered | Syntax::Braces | Syntax::Icu => format!("{{{n}}}"),
        Syntax::Double => format!("{{{{{n}}}}}"),
        Syntax::Percent => format!("%{{{n}}}"),
        Syntax::Python if !n.contains(':') => format!("%({n})s"),
        Syntax::Printf | Syntax::Python => match n.split_once(':') {
            Some((at, kind)) => format!("%{at}${kind}"),
            None => (*n).clone(),
        },
    }))
}

/// gettext: the file of the language that the source is written in, which
/// stays empty.
fn of_source(language: &Language<'_>) -> bool {
    language.locale.is_none_or(|l| l.language == "en")
        && !language.texts.entries.is_empty()
        && language.texts.entries.iter().all(|e| e.text.is_empty())
}

/// What the languages of a group are compared with: the file without a
/// language, the template of gettext, the `wanted` language, English, or
/// the one with the most texts.
pub fn reference(format: Format, all: &[Language<'_>], wanted: &str) -> Option<usize> {
    let at = |is: &dyn Fn(&Language<'_>) -> bool| all.iter().position(is);
    if format == Format::Po {
        return at(&|l| l.locale.is_none()).or_else(|| at(&of_source));
    }
    let named = |tag: &str| {
        at(&|l| l.locale.is_some_and(|l| l.tag() == tag))
            .or_else(|| at(&|l| l.locale.is_some_and(|l| l.language == tag)))
    };
    at(&|l| l.locale.is_none())
        .or_else(|| named(wanted))
        .or_else(|| named("en"))
        .or_else(|| (0..all.len()).max_by_key(|n| (all[*n].texts.entries.len(), all.len() - n)))
}

/// Everything that is not as it should be. `reference` is the language that
/// the others are compared with; with gettext, where the key is the text of
/// the source, it is the template if there is one.
pub fn check(format: Format, all: &[Language<'_>], reference: Option<usize>) -> Vec<Finding> {
    let mut out = Vec::new();
    let by_key: Vec<ByKey<'_>> = (all.iter())
        .map(|l| {
            let mut by: ByKey<'_> = HashMap::new();
            for (n, entry) in l.texts.entries.iter().enumerate() {
                by.entry(&entry.key).or_default().push((n, entry));
            }
            by
        })
        .collect();
    let syntax = syntax_of(format, all.iter().flat_map(|l| &l.texts.entries));
    // What the reference has for several numbers, and in what forms.
    let mut sets: Sets<'_> = BTreeMap::new();
    if let Some(r) = reference.filter(|_| format == Format::Json) {
        for (base, form) in all[r].texts.entries.iter().filter_map(|e| counted(&e.key)) {
            sets.entry(base).or_default().insert(form);
        }
        sets.retain(|_, forms| forms.contains("other"));
    }
    for (n, language) in all.iter().enumerate() {
        let own = &by_key[n];
        for (key, entries) in own {
            let mut seen = BTreeSet::new();
            for (at, entry) in entries {
                if !seen.insert(&entry.form) {
                    out.push(Finding {
                        kind: Kind::Twice,
                        language: n,
                        key: (*key).to_owned(),
                        form: entry.form.clone(),
                        entry: Some(*at),
                        says: "The file has this key twice. Only one of the texts is used.".into(),
                    });
                }
            }
        }
        let forms = language.locale.and_then(|l| plural_forms(&l.language));
        if format == Format::Po {
            check_gettext(language, n, reference == Some(n), &mut out);
        } else if reference == Some(n) {
            if syntax == Some(Syntax::Icu) {
                for (at, entry) in language.texts.entries.iter().enumerate() {
                    if let Err(why) = holes(Syntax::Icu, &entry.text) {
                        out.push(found(Kind::Broken, n, at, entry, why));
                    }
                }
            }
            continue;
        }
        let Some(r) = reference.filter(|r| *r != n) else {
            continue;
        };
        for base in sets.keys() {
            let has = |form: &str| has_text(own.get(format!("{base}_{form}").as_str()));
            let any = SUFFIXES.iter().any(|s| has(&s[1..]));
            let other = format!("{base}_other");
            if !any {
                if falls_back_to(all, n, &other).is_none() {
                    out.push(missing(n, &other));
                }
                continue;
            }
            for form in forms.map_or(&[][..], |f| f.0).iter().filter(|f| !has(f)) {
                out.push(Finding {
                    kind: Kind::Forms,
                    language: n,
                    key: format!("{base}_{form}"),
                    form: None,
                    entry: None,
                    says: format!(
                        "The language has a form of its own for “{form}”, and it has no text."
                    ),
                });
            }
        }
        for (key, theirs) in &by_key[r] {
            if in_set(&sets, key).is_some() {
                continue;
            }
            let Some(mine) = own.get(key) else {
                if !theirs.iter().any(|(_, e)| e.fixed)
                    && (format == Format::Po || has_text(Some(theirs)))
                    && falls_back_to(all, n, key).is_none()
                {
                    out.push(missing(n, key));
                }
                continue;
            };
            if format == Format::Po {
                continue;
            }
            let have: BTreeSet<&str> = mine.iter().filter_map(|(_, e)| e.form.as_deref()).collect();
            let need: BTreeSet<&str> = theirs
                .iter()
                .filter_map(|(_, e)| e.form.as_deref())
                .collect();
            let lists = need.iter().chain(&have).any(|f| is_number(f));
            let gone: Vec<&str> = match forms {
                _ if need.is_empty() || have.is_empty() => Vec::new(),
                _ if lists => need.difference(&have).copied().collect(),
                Some((all, _)) => {
                    let all = all.iter().chain(&["other"]).copied();
                    let all: BTreeSet<&str> = all.collect();
                    all.difference(&have).copied().collect()
                }
                None => Vec::new(),
            };
            if !gone.is_empty() {
                let (at, entry) = mine[0];
                let says = match lists {
                    true => format!(
                        "The list has {} entries here and {} there.",
                        have.len(),
                        need.len()
                    ),
                    false => format!("The language also needs a text for: {}.", listed(gone)),
                };
                out.push(found(Kind::Forms, n, at, entry, says));
            }
            for (at, entry) in mine {
                let their = theirs.iter().find(|(_, e)| e.form == entry.form);
                let their = their.or_else(|| theirs.last()).map(|(_, e)| *e);
                let Some(their) = their else { continue };
                if entry.text.trim().is_empty() {
                    if !their.text.trim().is_empty() {
                        let says = "There is no text, and it is shown like this.".to_owned();
                        out.push(found(Kind::Empty, n, *at, entry, says));
                    }
                    continue;
                }
                if let Some(syntax) = syntax {
                    let small = entry
                        .form
                        .as_deref()
                        .is_some_and(|f| f != "other" && !is_number(f));
                    compare(
                        syntax,
                        &[&their.text],
                        entry,
                        small,
                        forms,
                        (n, *at),
                        &mut out,
                    );
                }
            }
        }
        for (at, entry) in language.texts.entries.iter().enumerate() {
            if let Some((base, form)) = in_set(&sets, &entry.key) {
                let their = by_key[r].get(format!("{base}_other").as_str());
                if let (Some(syntax), Some(their)) = (syntax, their) {
                    let their = &their[0].1.text;
                    compare(
                        syntax,
                        &[their],
                        entry,
                        form != "other",
                        None,
                        (n, at),
                        &mut out,
                    );
                }
                continue;
            }
            if by_key[r].contains_key(entry.key.as_str()) {
                continue;
            }
            // Said once for a key with several forms.
            if own[entry.key.as_str()][0].0 == at {
                let says = match format {
                    Format::Po => "The template does not have this text any more.",
                    _ => "The language that all are compared with does not have this key.",
                };
                out.push(found(Kind::Extra, n, at, entry, says.into()));
            }
        }
    }
    out.sort_by(|a, b| {
        let key = |f: &Finding| (f.language, f.kind, f.entry, f.key.clone(), f.form.clone());
        key(a).cmp(&key(b))
    });
    out
}

fn found(kind: Kind, language: usize, at: usize, entry: &Entry, says: String) -> Finding {
    Finding {
        kind,
        language,
        key: entry.key.clone(),
        form: entry.form.clone(),
        entry: Some(at),
        says,
    }
}

fn missing(language: usize, key: &str) -> Finding {
    Finding {
        kind: Kind::Missing,
        language,
        key: key.to_owned(),
        form: None,
        entry: None,
        says: "There is no text in this language.".into(),
    }
}

fn check_gettext(language: &Language<'_>, n: usize, template: bool, out: &mut Vec<Finding>) {
    let texts = language.texts;
    if template || of_source(language) {
        return;
    }
    let mut forms: HashMap<&str, usize> = HashMap::new();
    for entry in texts.entries.iter().filter(|e| e.form.is_some()) {
        *forms.entry(&entry.key).or_default() += 1;
    }
    let mut said = BTreeSet::new();
    for (at, entry) in texts.entries.iter().enumerate() {
        if entry.text.is_empty() {
            if said.insert((entry.key.as_str(), 0)) {
                let says = "There is no text in this language.".to_owned();
                out.push(found(Kind::Missing, n, at, entry, says));
            }
            continue;
        }
        if entry.unsure {
            if said.insert((entry.key.as_str(), 1)) {
                let says =
                    "The text was guessed (fuzzy). It is not used until somebody has looked at it.";
                out.push(found(Kind::Unsure, n, at, entry, says.into()));
            }
            continue;
        }
        if let (Some(count), Some(need)) = (forms.get(entry.key.as_str()), texts.forms)
            && *count != need
            && said.insert((entry.key.as_str(), 2))
        {
            let says = format!(
                "The head of the file says that the language has {need} forms, and here are {count}."
            );
            out.push(found(Kind::Forms, n, at, entry, says));
        }
        if let Some(syntax) = entry.syntax {
            let id = entry
                .key
                .rsplit(crate::CONTEXT)
                .next()
                .unwrap_or(&entry.key);
            let mut theirs = vec![id];
            theirs.extend(entry.plural.as_deref());
            let small = entry.form.is_some();
            compare(syntax, &theirs, entry, small, None, (n, at), out);
        }
    }
}

/// Compare the places for values. A form for few numbers may leave the
/// number out.
fn compare(
    syntax: Syntax,
    theirs: &[&str],
    entry: &Entry,
    small: bool,
    forms: Option<(&[&str], &[&str])>,
    (language, at): (usize, usize),
    out: &mut Vec<Finding>,
) {
    let mine = match holes(syntax, &entry.text) {
        Ok(mine) => mine,
        Err(why) => {
            out.push(found(Kind::Broken, language, at, entry, why));
            return;
        }
    };
    let mut known = Holes::default();
    for text in theirs {
        let Ok(their) = holes(syntax, text) else {
            return;
        };
        known.names.extend(their.names);
        known.counted.extend(their.counted);
    }
    let gone: Vec<&String> = known
        .names
        .difference(&mine.names)
        .filter(|_| !small)
        .collect();
    let new: Vec<&String> = mine.names.difference(&known.names).collect();
    let says = match (gone.is_empty(), new.is_empty()) {
        (true, true) => None,
        (false, true) => Some(format!("{} is not in this text.", places(syntax, &gone))),
        (true, false) => Some(format!("{} has no value here.", places(syntax, &new))),
        (false, false) => Some(format!(
            "{} is not in this text, and {} has no value here.",
            places(syntax, &gone),
            places(syntax, &new)
        )),
    };
    if let Some(says) = says {
        out.push(found(Kind::Values, language, at, entry, says));
    }
    for (name, has) in &mine.counted {
        let need = forms.map_or(&[][..], |f| f.0).iter();
        let gone: Vec<&&str> = need.filter(|f| !has.iter().any(|h| h == *f)).collect();
        if !gone.is_empty() {
            let says = format!(
                "The language also needs a text of {name} for: {}.",
                listed(gone)
            );
            out.push(found(Kind::Forms, language, at, entry, says));
        }
    }
}
