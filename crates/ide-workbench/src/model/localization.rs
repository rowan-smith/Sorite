//! The Translations window (P4E-022): what was read of the translation files
//! ([`ide_core::localization::Book`]) as a table of one group of files, with
//! one language beside the one that all are compared with. Made again only
//! when the book or the choice changed. What is written and not saved yet
//! stays until it is the same as in the file.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ide_core::frameworks::Place;
use ide_core::localization::{
    Book, Change, Format, Group, Kind, Tongue, Use, plural_forms, shown_key,
};

/// What the table lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    #[default]
    All,
    /// Keys that the chosen language has no text for.
    Missing,
    /// What does not fit, in every language.
    Problems,
    /// Keys that no source was found to ask for.
    NoUse,
    /// What sources ask for and no file has.
    NotFound,
}

pub const LISTS: [(List, &str); 5] = [
    (List::All, "All"),
    (List::Missing, "Missing"),
    (List::Problems, "Problems"),
    (List::NoUse, "No Use Found"),
    (List::NotFound, "Not in a File"),
];

/// Places and languages that are told of one key.
const MAX_TOLD: usize = 8;
const MAX_LANGUAGES: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    None,
    /// It does not fit.
    Wrong,
    /// There is no text, or a guess.
    Open,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What it is known by.
    pub key: String,
    pub name: String,
    /// The text that all are compared with.
    pub source: String,
    /// What the chosen language says, or what is wrong.
    pub text: String,
    pub sign: Sign,
    /// Another language than the chosen one, which choosing it chooses.
    language: Option<String>,
}

impl Row {
    /// All of it, for a screen reader.
    pub fn said(&self) -> String {
        let parts = [&self.name, &self.source, &self.text];
        let parts = parts.into_iter().filter(|p| !p.is_empty());
        parts.map(String::as_str).collect::<Vec<_>>().join(", ")
    }
}

/// A text of the chosen language that can be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub form: Option<String>,
    pub text: String,
}

/// What is chosen, to be read and changed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Detail {
    pub title: String,
    /// What the files say about it to translators.
    pub note: Option<String>,
    /// The texts that all are compared with, each with its form.
    pub source: Vec<(String, String)>,
    /// The chosen language.
    pub language: String,
    /// What is wrong or missing there.
    pub said: Vec<String>,
    /// Why its text cannot be written here.
    pub closed: Option<String>,
    /// Whether saving would change something.
    pub changed: bool,
    /// A guess that counts once it is saved.
    pub unsure: bool,
    /// The other languages with their texts. `None` is for none.
    pub others: Vec<(String, Option<String>)>,
    /// Its places in the files, with the words of each button.
    pub files: Vec<(String, Place)>,
    /// Places in sources that ask for it.
    pub places: Vec<(String, Place)>,
    /// How many places ask for it, in words.
    pub uses: String,
    /// It is in the files, and can be renamed and removed.
    pub there: bool,
}

/// A question that the window asks before a change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Asking {
    #[default]
    Nothing,
    Key {
        name: String,
        text: String,
    },
    Rename {
        key: String,
        name: String,
    },
    Language {
        code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    group: Option<String>,
    language: Option<String>,
    list: List,
    filter: String,
}

/// The text of a key that was written and not saved: group, language, key.
type Of = (String, String, String);

#[derive(Debug, Default)]
pub struct TranslationsModel {
    pub list: List,
    pub filter: String,
    pub asking: Asking,
    group: Option<String>,
    language: Option<String>,
    chosen: Option<String>,
    /// As the person wrote them.
    pub fields: Vec<Field>,
    fields_of: Option<Of>,
    /// As they are in the file.
    saved: Vec<Field>,
    written: HashMap<Of, Vec<Field>>,
    rows: Vec<Row>,
    rows_of: Option<(Arc<Book>, Asked)>,
    detail: Option<Detail>,
}

fn counted(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// A text on one line.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a language says for a key, its forms after another.
fn told(language: &Tongue, key: &str) -> Option<String> {
    let all = language.texts().of(key).map(|e| flat(&e.text));
    let all: Vec<String> = all.filter(|t| !t.is_empty()).collect();
    (!all.is_empty()).then(|| all.join(" / "))
}

/// Languages that a person can write: not the template of gettext.
fn written_in(group: &Group) -> impl Iterator<Item = &Tongue> {
    group.languages.iter().filter(|l| !l.template)
}

/// What was read, in one line.
pub fn summary(book: &Book, group: &Group, language: &Tongue) -> String {
    let wrong = group.findings.len();
    let missing = match language.missing.len() {
        0 => "a text for all".to_owned(),
        n => format!("no text for {n}"),
    };
    let mut out = format!(
        "{} in {}. {} has {missing}.",
        counted(group.keys.len(), "key", "keys"),
        counted(written_in(group).count(), "language", "languages"),
        language.name(),
    );
    if wrong > 0 {
        out += &format!(" {}.", counted(wrong, "problem", "problems"));
    }
    if book.groups.len() > 1 {
        out += &format!(" {} sets of files were read.", book.groups.len());
    }
    out
}

/// What was not read, or cannot be said.
pub fn gaps(book: &Book, list: List) -> Vec<String> {
    let mut out = Vec::new();
    if book.groups.is_empty() && book.cut.is_none() {
        out.push("There are no translation files that Sorite knows in this folder.".to_owned());
    }
    out.extend(book.cut.map(str::to_owned));
    if !book.unread.is_empty() {
        let files = counted(
            book.unread.len(),
            "file is over 4 MiB, or",
            "files are over 4 MiB, or",
        );
        out.push(format!("{files} could not be read: {}", book.unread[0]));
    }
    let faulty = book.groups.iter().flat_map(|g| &g.languages);
    let faulty: Vec<&Tongue> = faulty.filter(|l| !l.texts().whole()).collect();
    if let Some(first) = faulty.first() {
        let files = counted(faulty.len(), "file is", "files are");
        out.push(format!("{files} not as it should be: {}", first.label));
    }
    if matches!(list, List::NoUse | List::NotFound) {
        let more = match book.dynamic() {
            0 => String::new(),
            n => format!(
                " {} the key together while the program runs, which is not known here.",
                counted(n, "place puts", "places put")
            ),
        };
        out.push(format!(
            "Found in the text of the sources, not by a compiler.{more}"
        ));
    }
    out
}

impl TranslationsModel {
    /// Bring everything up to date.
    pub fn view(&mut self, book: &Arc<Book>) {
        let group = self.group.as_ref().and_then(|id| book.group(id));
        let Some(group) = group.or(book.groups.first()) else {
            (self.rows, self.detail, self.rows_of) = (Vec::new(), None, None);
            return;
        };
        self.group = Some(group.id.clone());
        let known = written_in(group).any(|l| Some(l.name()) == self.language);
        if !known {
            let first = written_in(group).nth(1).or(written_in(group).next());
            self.language = first.map(Tongue::name);
        }
        let asked = Asked {
            group: self.group.clone(),
            language: self.language.clone(),
            list: self.list,
            filter: self.filter.trim().to_lowercase(),
        };
        let same = self.rows_of.as_ref();
        if !same.is_some_and(|(of, by)| Arc::ptr_eq(of, book) && *by == asked) {
            self.rows = self.made(book, group, &asked.filter);
            self.rows_of = Some((Arc::clone(book), asked));
            self.detail = None;
        }
        if self.detail.is_none() {
            self.keep();
            self.detail = self.told_of(book, group);
        }
    }

    fn made(&self, book: &Book, group: &Group, words: &str) -> Vec<Row> {
        let fits = |row: &Row| {
            words.is_empty()
                || [&row.name, &row.source, &row.text]
                    .iter()
                    .any(|t| t.to_lowercase().contains(words))
        };
        if self.list == List::NotFound {
            let all = book.unknown.iter().map(|(key, uses)| Row {
                key: key.clone(),
                name: key.clone(),
                source: String::new(),
                text: place_of(book, &uses[0]).name + &more(uses.len() - 1),
                sign: Sign::Open,
                language: None,
            });
            return all.filter(fits).collect();
        }
        let Some(language) = self.tongue(group) else {
            return Vec::new();
        };
        let first = &group.languages[0];
        // The two that are shown, by their keys.
        let texts = |of: &Tongue| {
            let mut out: HashMap<String, String> = HashMap::new();
            for entry in of.texts().entries.iter().filter(|e| !e.text.is_empty()) {
                let text = flat(&entry.text);
                out.entry(entry.key.clone())
                    .and_modify(|t| *t = format!("{t} / {text}"))
                    .or_insert(text);
            }
            out
        };
        let source = match group.compared && !first.template {
            true => texts(first),
            false => HashMap::new(),
        };
        let row = |key: &String, text: String, sign: Sign| Row {
            key: key.clone(),
            name: shown_key(key),
            source: source.get(key).cloned().unwrap_or_default(),
            text,
            sign,
            language: None,
        };
        if self.list == List::Problems {
            let all = group.findings.iter().map(|f| {
                let name = group.languages[f.language].name();
                let sign = match f.kind {
                    Kind::Unsure | Kind::Extra => Sign::Open,
                    _ => Sign::Wrong,
                };
                Row {
                    language: Some(name.clone()),
                    ..row(&f.key, format!("{name}: {}", f.says), sign)
                }
            });
            return all.filter(fits).collect();
        }
        let own = texts(language);
        let wrong: HashMap<&str, Kind> = (group.findings.iter())
            .filter(|f| group.languages[f.language].path == language.path)
            .map(|f| (f.key.as_str(), f.kind))
            .collect();
        let listed = group.keys.iter().filter(|key| match self.list {
            List::Missing => language.missing.contains(*key),
            List::NoUse => !used(book, key),
            _ => true,
        });
        let all = listed.map(|key| {
            let sign = match wrong.get(key.as_str()) {
                _ if language.missing.contains(key) => Sign::Open,
                Some(Kind::Unsure | Kind::Extra) => Sign::Open,
                Some(_) => Sign::Wrong,
                None => Sign::None,
            };
            let text =
                own.get(key)
                    .cloned()
                    .unwrap_or_else(|| match language.missing.contains(key) {
                        true => "No text".into(),
                        false => String::new(),
                    });
            row(key, text, sign)
        });
        all.filter(fits).collect()
    }

    fn tongue<'a>(&self, group: &'a Group) -> Option<&'a Tongue> {
        (group.languages.iter()).find(|l| Some(l.name()) == self.language)
    }

    /// Put what was written aside, or forget it when it is in the file.
    fn keep(&mut self) {
        if let Some(of) = self.fields_of.take() {
            match self.fields == self.saved {
                true => self.written.remove(&of),
                false => self.written.insert(of, std::mem::take(&mut self.fields)),
            };
        }
        (self.fields, self.saved) = (Vec::new(), Vec::new());
    }

    fn told_of(&mut self, book: &Book, group: &Group) -> Option<Detail> {
        let key = self.chosen.clone()?;
        if !group.keys.contains(&key) {
            let uses = book.unknown.get(&key)?;
            return Some(Detail {
                title: key,
                uses: "No translation file has this key.".into(),
                places: places_of(book, uses),
                ..Detail::default()
            });
        }
        let tongue = self.tongue(group)?;
        let at = group.languages.iter().position(|l| l.path == tongue.path)?;
        let first = &group.languages[0];
        let mut out = Detail {
            title: shown_key(&key),
            language: tongue.name(),
            there: true,
            ..Detail::default()
        };
        let all = group.languages.iter().flat_map(|l| l.texts().of(&key));
        out.note = all.into_iter().find_map(|e| e.note.clone());
        if group.compared && at != 0 && !first.template {
            let all = first.texts().of(&key);
            out.source = all
                .map(|e| (e.form.clone().unwrap_or_default(), e.text.clone()))
                .collect();
        }
        if let Some(entry) = tongue.texts().of(&key).find(|e| e.plural.is_some()) {
            let many = entry.plural.clone().unwrap_or_default();
            out.source = vec![("for several".into(), many)];
        }
        // What is there, and what the language needs.
        let own: Vec<_> = tongue.texts().of(&key).collect();
        out.unsure = own.iter().any(|e| e.unsure);
        if own.iter().any(|e| e.rich) {
            out.closed = Some("It has tags or other parts in it. Change it in the file.".into());
        } else if !tongue.texts().whole() {
            out.closed = Some("The file is not as it should be. Mend it first.".into());
        }
        let field = |form: Option<String>, text: &str| Field {
            form,
            text: text.to_owned(),
        };
        self.saved = own.iter().map(|e| field(e.form.clone(), &e.text)).collect();
        if self.saved.is_empty() {
            let forms: Vec<String> = first
                .texts()
                .of(&key)
                .filter_map(|e| e.form.clone())
                .collect();
            let plural = group.format == Format::Android && forms.iter().any(|f| f == "other");
            let needed = (tongue.locale.as_ref())
                .filter(|_| plural)
                .and_then(|l| plural_forms(&l.language))
                .map(|(all, _)| {
                    // Android wants this one in every language.
                    let more = (!all.contains(&"other")).then_some(&"other");
                    all.iter().chain(more).map(|f| (*f).to_owned()).collect()
                });
            let forms: Vec<String> = needed.unwrap_or(forms);
            self.saved = match forms.is_empty() {
                true => vec![field(None, "")],
                false => forms.into_iter().map(|f| field(Some(f), "")).collect(),
            };
        }
        let of = (group.id.clone(), tongue.name(), key.clone());
        let same_forms = |w: &Vec<Field>| {
            w.len() == self.saved.len() && w.iter().zip(&self.saved).all(|(a, b)| a.form == b.form)
        };
        self.fields = (self.written.remove(&of).filter(same_forms)).unwrap_or(self.saved.clone());
        self.fields_of = Some(of);
        let wrong = group.findings.iter();
        let wrong = wrong.filter(|f| f.language == at && f.key == key);
        out.said = wrong.map(|f| f.says.clone()).collect();
        if told(tongue, &key).is_none() && out.said.is_empty() {
            out.said.push(match group.used_instead(at, &key) {
                Some(wider) => format!(
                    "It has no text. That of {} is used.",
                    group.languages[wider].name()
                ),
                None => "It has no text.".into(),
            });
        }
        let others = group.languages.iter().enumerate();
        let others =
            others.filter(|(n, l)| *n != at && !l.template && (*n != 0 || !group.compared));
        out.others = others
            .take(MAX_LANGUAGES)
            .map(|(_, l)| (l.name(), told(l, &key)))
            .collect();
        for language in [Some(tongue), (at != 0).then_some(first)]
            .into_iter()
            .flatten()
        {
            if let Some(entry) = language.texts().of(&key).next() {
                let (line, character) = language.place(entry);
                let to = place(&language.path, line, character, &language.label);
                out.files.push((format!("Go to {}", to.name), to));
            }
        }
        let uses = uses_of(book, &key);
        out.uses = match uses.len() {
            0 => "No source was found that asks for it.".into(),
            n => format!("{} in sources:", counted(n, "place", "places")),
        };
        out.places = places_of(book, uses);
        Some(out)
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    /// Show a group, and a language of it when one is named.
    pub fn open(&mut self, group: &str, language: Option<String>) {
        if self.group.as_deref() != Some(group) {
            self.chosen = None;
            self.asking = Asking::Nothing;
            self.group = Some(group.to_owned());
        }
        if language.is_some() {
            self.language = language;
        }
        self.detail = None;
    }

    pub fn speak(&mut self, language: &str) {
        self.language = Some(language.to_owned());
        self.detail = None;
    }

    pub fn is_chosen(&self, row: &Row) -> bool {
        self.chosen.as_ref() == Some(&row.key)
            && (row.language.is_none() || row.language == self.language)
    }

    pub fn choose(&mut self, row: &Row) {
        self.chosen = Some(row.key.clone());
        if row.language.is_some() {
            self.language.clone_from(&row.language);
        }
        self.asking = Asking::Nothing;
        self.detail = None;
    }

    /// Choose the row after or before the chosen one.
    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| self.is_chosen(r));
        let last = self.rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        if let Some(row) = self.rows.get(to).cloned() {
            self.choose(&row);
        }
    }

    /// The chosen key, when there is more to say.
    pub fn detail(&self) -> Option<Detail> {
        let mut detail = self.detail.clone()?;
        detail.changed = self.fields != self.saved;
        Some(detail)
    }

    /// The change that saves what was written for the chosen key.
    pub fn save(&self) -> Option<Change> {
        let (_, language, key) = self.fields_of.as_ref()?;
        let texts = self.fields.iter().map(|f| (f.form.clone(), f.text.clone()));
        Some(Change::Text {
            language: language.clone(),
            key: key.clone(),
            texts: texts.collect(),
        })
    }

    /// The change that the question is about, once it is answered.
    pub fn answer(&self) -> Option<Change> {
        let filled = |t: &String| !t.trim().is_empty();
        match &self.asking {
            Asking::Key { name, text } if filled(name) => Some(Change::Key {
                key: name.trim().into(),
                text: text.clone(),
            }),
            Asking::Rename { key, name } if filled(name) && name.trim() != key => {
                Some(Change::Rename {
                    key: key.clone(),
                    name: name.trim().into(),
                })
            }
            Asking::Language { code } if filled(code) => Some(Change::Language {
                code: code.trim().into(),
            }),
            _ => None,
        }
    }

    /// Ask for the new name of the chosen key.
    pub fn rename(&mut self) {
        if let Some(key) = self.chosen.clone() {
            self.asking = Asking::Rename {
                name: key.clone(),
                key,
            };
        }
    }

    pub fn remove(&self) -> Option<Change> {
        self.chosen.clone().map(|key| Change::Remove { key })
    }
}

/// Where sources ask for a key: i18next asks without the form at its end,
/// and gettext without the context.
fn uses_of<'a>(book: &'a Book, key: &str) -> &'a [Use] {
    let text = key.split(ide_core::localization::CONTEXT).next_back();
    let base = key.rsplit_once('_').map(|(b, _)| b);
    let all = [Some(key), text, base].into_iter().flatten();
    let mut all = all.map(|k| book.uses(k));
    all.find(|u| !u.is_empty()).unwrap_or(&[])
}

fn used(book: &Book, key: &str) -> bool {
    !uses_of(book, key).is_empty()
}

fn place_of(book: &Book, u: &Use) -> Place {
    let source = &book.sources[u.source];
    place(&source.path, u.line, u.character, &source.label)
}

fn places_of(book: &Book, uses: &[Use]) -> Vec<(String, Place)> {
    let all = uses.iter().take(MAX_TOLD).map(|u| {
        let to = place_of(book, u);
        (to.name.clone(), to)
    });
    all.collect()
}

fn more(n: usize) -> String {
    match n {
        0 => String::new(),
        n => format!(" and {}", counted(n, "other place", "other places")),
    }
}

fn place(path: &Path, line: u32, character: u32, label: &str) -> Place {
    Place {
        path: path.to_path_buf(),
        line,
        character,
        name: format!("{label}:{}", line + 1),
    }
}
