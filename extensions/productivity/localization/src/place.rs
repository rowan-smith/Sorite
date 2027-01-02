//! Which files hold translations, which of them belong together, and in
//! what language each one is, from their names.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Format, Locale};

/// Folders that translations are in, in small letters.
const FOLDERS: [&str; 12] = [
    "locales",
    "locale",
    "_locales",
    "lang",
    "langs",
    "languages",
    "i18n",
    "l10n",
    "translations",
    "messages",
    "nls",
    "intl",
];

/// Names of bundles that count without another language beside them.
const BUNDLES: [&str; 8] = [
    "messages",
    "strings",
    "labels",
    "translations",
    "i18n",
    "language",
    "validationmessages",
    "resources",
];

/// What the name of a file says. The files of a group differ in the
/// language between `before` and `after`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub format: Format,
    /// Everything of the path before the language, with `/`.
    pub before: String,
    pub after: String,
    /// What stands before the language when there is one: `.` in
    /// `Strings.de.resx`.
    sep: &'static str,
    /// `None` for the file that is used when no other has a text, and for
    /// the template of gettext.
    pub locale: Option<Locale>,
    /// A template of gettext (`.pot`).
    pub template: bool,
}

impl Place {
    /// The files that belong together have the same.
    pub fn group(&self) -> (Format, &str, &str) {
        (self.format, &self.before, &self.after)
    }

    /// What the group is called: its path without the language.
    pub fn name(&self) -> String {
        match (self.format, self.after.strip_prefix('/')) {
            (Format::Resx | Format::Properties | Format::Android, _) => {
                format!("{}{}", self.before, self.after)
            }
            (_, Some(after)) => format!("{}{after}", self.before),
            (_, None) => format!("{}…{}", self.before, self.after),
        }
    }

    /// The path of the same file in another language, which is written like
    /// the others of the group: `like` is one of their codes.
    pub fn path_for(&self, language: &Locale, like: Option<&str>) -> String {
        let tag = language.tag();
        let code = match self.format {
            Format::Android if language.script.is_some() => format!("b+{}", tag.replace('-', "+")),
            Format::Android => match &language.region {
                Some(region) => format!("{}-r{region}", language.language),
                None => tag,
            },
            Format::Po | Format::Properties => tag.replace('-', "_"),
            Format::Json if like.is_some_and(|l| l.contains('_')) => tag.replace('-', "_"),
            Format::Json | Format::Resx => tag,
        };
        format!("{}{}{code}{}", self.before, self.sep, self.after)
    }
}

/// What each of the files is, in the same order. Names are judged together:
/// `de.json` counts beside `en.json`. The paths are written with `/`.
pub fn places(paths: &[&str]) -> Vec<Option<Place>> {
    let mut out: Vec<Option<(Place, bool)>> = paths.iter().map(|p| place(p)).collect();
    // How many languages each group has.
    let mut of: BTreeMap<(Format, String, String), BTreeSet<Option<String>>> = BTreeMap::new();
    for (place, _) in out.iter().flatten() {
        let (format, before, after) = place.group();
        of.entry((format, before.to_owned(), after.to_owned()))
            .or_default()
            .insert(place.locale.as_ref().map(Locale::tag));
    }
    // A template stands beside its languages or above them.
    let known: Vec<(String, String)> = (of.keys())
        .filter(|(format, ..)| *format == Format::Po)
        .map(|(_, before, after)| (before.clone(), after.clone()))
        .collect();
    for (place, sure) in out.iter_mut().flatten() {
        if place.template {
            let (folder, name) = place.before.rsplit_once('/').unwrap_or(("", &place.before));
            let folder = match folder {
                "" => String::new(),
                _ => format!("{folder}/"),
            };
            let ends = format!("/{name}.po");
            let beside =
                |(b, a): &&(String, String)| *b == folder && (a.ends_with(&ends) || a == ".po");
            let named = |(b, a): &&(String, String)| {
                a == ".po"
                    && b.strip_prefix(folder.as_str())
                        .is_some_and(|b| b.trim_end_matches(['-', '_', '.']) == name)
            };
            match known
                .iter()
                .find(beside)
                .or_else(|| known.iter().find(named))
            {
                Some((before, after)) => {
                    (place.before, place.after) = (before.clone(), after.clone());
                }
                None => place.after = ".po".into(),
            }
            continue;
        }
        let (format, before, after) = place.group();
        let many = of
            .get(&(format, before.to_owned(), after.to_owned()))
            .map_or(0, BTreeSet::len);
        *sure |= many > 1;
    }
    out.into_iter()
        .map(|p| p.filter(|(_, sure)| *sure).map(|(p, _)| p))
        .collect()
}

/// The place, and whether its name alone is enough.
fn place(path: &str) -> Option<(Place, bool)> {
    let (folder, name) = path.rsplit_once('/').map_or(("", path), |(f, n)| (f, n));
    let prefix = &path[..path.len() - name.len()];
    let (stem, ending) = name.rsplit_once('.')?;
    let made = |format, before: String, sep, after: String, locale| Place {
        format,
        before,
        after,
        sep,
        locale,
        template: false,
    };
    match ending.to_ascii_lowercase().as_str() {
        "resx" => {
            let (base, locale) = match stem.rsplit_once('.').map(|(b, l)| (b, Locale::of(l))) {
                Some((base, Some(locale))) => (base, Some(locale)),
                _ => (stem, None),
            };
            Some((
                made(
                    Format::Resx,
                    format!("{prefix}{base}"),
                    ".",
                    ".resx".into(),
                    locale,
                ),
                true,
            ))
        }
        "properties" => {
            // The longest end that is a language: `messages_de_AT`.
            let cut = stem.match_indices('_').find_map(|(at, _)| {
                Locale::of(&stem[at + 1..]).map(|locale| (&stem[..at], locale))
            });
            let (base, locale) = match cut {
                Some((base, locale)) if !base.is_empty() => (base, Some(locale)),
                _ => (stem, None),
            };
            let sure = BUNDLES.contains(&base.to_ascii_lowercase().as_str());
            let before = format!("{prefix}{base}");
            Some((
                made(
                    Format::Properties,
                    before,
                    "_",
                    ".properties".into(),
                    locale,
                ),
                sure,
            ))
        }
        "xml" => {
            let (above, values) = folder.rsplit_once('/').unwrap_or(("", folder));
            let rest = values.strip_prefix("values")?;
            let locale = match rest.strip_prefix('-') {
                // `values-night` is no language.
                Some(code) => Some(Locale::of(code)?),
                None if rest.is_empty() => None,
                None => return None,
            };
            let before = match above {
                "" => "values".to_owned(),
                _ => format!("{above}/values"),
            };
            Some((
                made(Format::Android, before, "-", format!("/{name}"), locale),
                true,
            ))
        }
        "pot" => Some((
            Place {
                template: true,
                ..made(
                    Format::Po,
                    format!("{prefix}{stem}"),
                    "",
                    String::new(),
                    None,
                )
            },
            true,
        )),
        "po" => {
            if let Some(locale) = Locale::of(stem) {
                return Some((
                    made(Format::Po, prefix.into(), "", ".po".into(), Some(locale)),
                    true,
                ));
            }
            // `locale/de/LC_MESSAGES/django.po`.
            if let Some((before, after, locale)) = in_folder(path, |_| true) {
                return Some((made(Format::Po, before, "", after, Some(locale)), true));
            }
            let cut = stem.match_indices(['-', '_', '.']).find_map(|(at, _)| {
                Locale::of(&stem[at + 1..]).map(|locale| (&stem[..=at], locale))
            });
            let (base, locale) = cut?;
            Some((
                made(
                    Format::Po,
                    format!("{prefix}{base}"),
                    "",
                    ".po".into(),
                    Some(locale),
                ),
                true,
            ))
        }
        "json" | "arb" => {
            let ending = format!(".{ending}");
            let within = |folder: &str| {
                let small = folder.to_ascii_lowercase();
                FOLDERS.contains(&small.as_str())
            };
            let near = folder.rsplit('/').take(3).any(within) || ending == ".arb";
            if let Some(locale) = Locale::of(stem) {
                let sure = near;
                return Some((
                    made(Format::Json, prefix.into(), "", ending, Some(locale)),
                    sure,
                ));
            }
            if let Some((before, after, locale)) = in_folder(path, within) {
                return Some((made(Format::Json, before, "", after, Some(locale)), true));
            }
            let cut = stem.match_indices(['.', '_', '-']).find_map(|(at, _)| {
                Locale::of(&stem[at + 1..]).map(|locale| (&stem[..=at], locale))
            });
            let (base, locale) = cut?;
            let before = format!("{prefix}{base}");
            Some((made(Format::Json, before, "", ending, Some(locale)), near))
        }
        _ => None,
    }
}

/// A folder of the path that is a language, in one that counts.
fn in_folder(path: &str, counts: impl Fn(&str) -> bool) -> Option<(String, String, Locale)> {
    let mut at = 0;
    let mut above = "";
    let mut found = None;
    for part in path.split('/') {
        let end = at + part.len();
        if end < path.len()
            && counts(above)
            && let Some(locale) = Locale::of(part)
        {
            found = Some((path[..at].to_owned(), path[end..].to_owned(), locale));
        }
        above = part;
        at = end + 1;
    }
    found
}
