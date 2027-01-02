//! What the style sheets and the pages of a folder say together (P4E-045):
//! each variable with who gives it a value and who reads it, each class
//! with its rules and where it is named, each sheet with what it brings in.
//! From what was read only; no file is opened here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use ide_contracts::colour::{self, Colour};
use ide_languages::stylesheets::names::{Named, Names};
use ide_languages::stylesheets::{Made, Sheet};

/// Steps from a variable to the one that it is made of.
const MAX_CHAIN: usize = 16;

/// A place in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    /// Index into [`Explored::files`].
    pub file: usize,
    pub line: u32,
    /// In UTF-16.
    pub character: u32,
    pub bytes: Range<usize>,
}

/// One sheet, or a `<style>` of a component.
pub(super) struct ReadSheet {
    pub(super) file: usize,
    /// What it says, with places in the file.
    pub(super) sheet: Sheet,
    /// Its classes are of this file only.
    pub(super) own: bool,
}

pub(super) struct ReadPage {
    pub(super) file: usize,
    pub(super) names: Names,
    /// Known names that are somewhere in it as words.
    pub(super) words: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Colour,
    Size,
    Font,
    Shadow,
    Time,
    Number,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub variable: usize,
    pub at: Spot,
    pub value: String,
    /// The rule that it is in. Empty outside of every rule.
    pub selector: String,
    pub conditions: Vec<String>,
    pub made: Made,
    /// The variables that its value reads: indexes into the variables.
    pub reads: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub at: Spot,
    /// `color`, `@include`, or nothing in pages and code.
    pub within: String,
    pub selector: String,
    pub fallback: Option<String>,
    /// The variable whose value this is in.
    pub defines: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    /// The sheet that a `$variable` or an `@variable` belongs to.
    pub file: Option<usize>,
    /// Indexes into [`Explored::definitions`].
    pub definitions: Vec<usize>,
    pub uses: Vec<Use>,
    /// Where pages or code give it a value.
    pub given: Vec<Spot>,
    /// Classes that Tailwind makes of it, where they are named.
    pub utilities: Vec<(String, Spot)>,
    pub kind: Kind,
    /// What it comes down to where nothing else is said.
    pub worth: Option<String>,
    /// It is made of itself.
    pub circle: bool,
    /// It is read, and nobody was found who gives it a value.
    pub missing: bool,
}

impl Variable {
    pub fn is_used(&self) -> bool {
        !self.uses.is_empty() || !self.utilities.is_empty()
    }
}

/// A rule whose selector has a class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub at: Spot,
    pub selector: String,
    pub conditions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Class {
    pub name: String,
    /// The sheet or component that keeps it for itself.
    pub file: Option<usize>,
    /// Only the beginning is known.
    pub begins: bool,
    pub rules: Vec<Rule>,
    /// Where it is named, and by what a sheet takes it.
    pub uses: Vec<(Spot, Option<&'static str>)>,
    /// Where a name is made that can be this one.
    pub maybe: Vec<Spot>,
    /// Files that have the word and do not name it as a class.
    pub words: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub target: String,
    pub at: Spot,
    pub with: String,
    pub to: Option<usize>,
    /// It should be in the folder and is not.
    pub missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetFile {
    pub file: usize,
    pub imports: Vec<Imported>,
    pub loaded: Vec<Spot>,
    pub rules: usize,
    pub variables: usize,
    pub classes: usize,
    pub layers: Vec<(String, Spot)>,
    /// Names that hold in a part of the sheet only.
    pub arguments: BTreeSet<String>,
    pub broken: Option<(&'static str, Spot)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Explored {
    /// Paths below their folder, with `/`.
    pub files: Vec<String>,
    pub sheets: Vec<SheetFile>,
    pub definitions: Vec<Definition>,
    pub variables: Vec<Variable>,
    pub classes: Vec<Class>,
    /// `@media (…)` and the like, with every place.
    pub conditions: Vec<(String, Vec<Spot>)>,
    pub layers: Vec<(String, Vec<Spot>)>,
    pub pages: usize,
}

/// The classes that Tailwind makes of a theme variable, by the beginning of
/// its name.
const THEME: &[(&str, &[&str])] = &[
    (
        "--color-",
        &[
            "bg",
            "text",
            "border",
            "border-t",
            "border-r",
            "border-b",
            "border-l",
            "border-x",
            "border-y",
            "border-s",
            "border-e",
            "ring",
            "ring-offset",
            "inset-ring",
            "fill",
            "stroke",
            "from",
            "via",
            "to",
            "accent",
            "caret",
            "decoration",
            "divide",
            "outline",
            "shadow",
            "inset-shadow",
            "drop-shadow",
            "text-shadow",
            "placeholder",
        ],
    ),
    ("--font-weight-", &["font"]),
    ("--font-", &["font"]),
    ("--text-", &["text"]),
    ("--tracking-", &["tracking"]),
    ("--leading-", &["leading"]),
    (
        "--radius-",
        &[
            "rounded",
            "rounded-t",
            "rounded-r",
            "rounded-b",
            "rounded-l",
            "rounded-tl",
            "rounded-tr",
            "rounded-bl",
            "rounded-br",
            "rounded-s",
            "rounded-e",
        ],
    ),
    ("--shadow-", &["shadow"]),
    ("--inset-shadow-", &["inset-shadow"]),
    ("--drop-shadow-", &["drop-shadow"]),
    ("--text-shadow-", &["text-shadow"]),
    ("--blur-", &["blur", "backdrop-blur"]),
    ("--ease-", &["ease"]),
    ("--animate-", &["animate"]),
    ("--aspect-", &["aspect"]),
    ("--perspective-", &["perspective"]),
    ("--container-", &["max-w", "min-w", "w", "basis", "columns"]),
    (
        "--spacing-",
        &[
            "p",
            "px",
            "py",
            "pt",
            "pr",
            "pb",
            "pl",
            "ps",
            "pe",
            "m",
            "mx",
            "my",
            "mt",
            "mr",
            "mb",
            "ml",
            "ms",
            "me",
            "gap",
            "gap-x",
            "gap-y",
            "space-x",
            "space-y",
            "w",
            "h",
            "size",
            "min-w",
            "max-w",
            "min-h",
            "max-h",
            "inset",
            "inset-x",
            "inset-y",
            "top",
            "right",
            "bottom",
            "left",
            "basis",
            "scroll-m",
            "scroll-p",
            "translate-x",
            "translate-y",
        ],
    ),
];

/// A class without `md:`, `!`, `-` and `/50`.
fn bare(class: &str) -> &str {
    let mut depth = 0_usize;
    let mut from = 0;
    for (n, b) in class.bytes().enumerate() {
        match b {
            b'[' | b'(' => depth += 1,
            b']' | b')' => depth = depth.saturating_sub(1),
            b':' if depth == 0 => from = n + 1,
            _ => {}
        }
    }
    let class = class[from..]
        .trim_start_matches(['!', '-'])
        .trim_end_matches('!');
    class.split('/').next().unwrap_or(class)
}

/// The variable when a value is nothing else.
fn whole_variable(value: &str) -> Option<&str> {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) {
        let name = inner.split(',').next()?.trim();
        // `var(--a) var(--b)` begins and ends the same way.
        return (name.starts_with("--") && !name.contains([')', ' '])).then_some(name);
    }
    let name = value.strip_prefix(['$', '@'])?;
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    (!name.is_empty() && name.chars().all(plain)).then_some(value)
}

/// The colour that a whole value is.
pub fn colour_of(value: &str) -> Option<Colour> {
    let value = value.trim();
    let read = colour::read(value)?;
    (read.len == value.len()).then_some(read.colour)
}

fn kind_of(name: &str, value: &str) -> Kind {
    let (name, value) = (name.to_ascii_lowercase(), value.trim().to_ascii_lowercase());
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if colour_of(&value).is_some()
        || [
            "color-mix(",
            "light-dark(",
            "rgb(",
            "rgba(",
            "hsl(",
            "hsla(",
            "oklch(",
            "oklab(",
        ]
        .iter()
        .any(|f| value.starts_with(f))
    {
        return Kind::Colour;
    }
    if has(&["shadow"]) && value.contains(' ') {
        return Kind::Shadow;
    }
    if has(&["font", "family"]) && (value.contains([',', '"', '\'']) || value.contains("serif")) {
        return Kind::Font;
    }
    let digits = value.trim_start_matches(['-', '+']);
    let number = digits.len()
        - digits
            .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
            .len();
    if number > 0 {
        return match &digits[number..] {
            "" => Kind::Number,
            "s" | "ms" => Kind::Time,
            unit if unit == "%" || unit.chars().all(|c| c.is_ascii_alphabetic()) => Kind::Size,
            _ => Kind::Other,
        };
    }
    if ["calc(", "clamp(", "min(", "max("]
        .iter()
        .any(|f| value.starts_with(f))
    {
        return Kind::Size;
    }
    Kind::Other
}

/// `big-one` as code can write it: `bigOne`.
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in name.chars() {
        if c == '-' {
            up = !out.is_empty();
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// `a/b/../c` without its steps back. `None` above the top.
fn tidy(path: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            part => out.push(part),
        }
    }
    Some(out.join("/"))
}

/// The line and the character of a place in a file.
type Locate<'a> = dyn Fn(usize, &Range<usize>) -> (u32, u32) + 'a;

pub(super) struct Joining<'a> {
    pub(super) files: Vec<String>,
    pub(super) sheets: Vec<ReadSheet>,
    pub(super) pages: Vec<ReadPage>,
    /// The place of bytes of a file.
    pub(super) spot: &'a Locate<'a>,
}

/// Where the names of a file can be found: the file, by its path.
struct Paths<'a> {
    of: HashMap<&'a str, usize>,
    /// Files by their last part, for paths that begin with an alias.
    last: HashMap<&'a str, Vec<usize>>,
    files: &'a [String],
}

impl Paths<'_> {
    /// The file that `target` in `from` means, and whether it should be here.
    fn find(&self, from: usize, target: &str) -> (Option<usize>, bool) {
        let target = target.split(['?', '#']).next().unwrap_or(target);
        if target.contains("//") || target.starts_with("sass:") || target.is_empty() {
            return (None, false);
        }
        let folder = self.files[from].rsplit_once('/').map_or("", |(f, _)| f);
        let near = tidy(&format!("{folder}/{}", target.trim_start_matches('/')));
        let top = tidy(
            target
                .trim_start_matches(['~', '@'])
                .trim_start_matches('/'),
        );
        let first = if target.starts_with('/') {
            [&top, &near]
        } else {
            [&near, &top]
        };
        for path in first.into_iter().flatten() {
            if let Some(file) = self.at(path) {
                return (Some(file), true);
            }
        }
        // `@/styles/x.css`: the one file whose path ends so.
        if let Some(rest) = target.strip_prefix("@/").or(target.strip_prefix("~/")) {
            let name = rest.rsplit('/').next().unwrap_or(rest);
            let mut all = self.last.get(name).into_iter().flatten();
            let tail = format!("/{rest}");
            let mut fits = all.by_ref().filter(|f| self.files[**f].ends_with(&tail));
            if let (Some(one), None) = (fits.next(), fits.next()) {
                return (Some(*one), true);
            }
        }
        (None, target.starts_with("./") || target.starts_with("../"))
    }

    fn at(&self, path: &str) -> Option<usize> {
        if let Some(file) = self.of.get(path) {
            return Some(*file);
        }
        let (folder, name) = path.rsplit_once('/').map_or(("", path), |(f, n)| (f, n));
        let below = |name: String| match folder.is_empty() {
            true => name,
            false => format!("{folder}/{name}"),
        };
        for ending in ["", ".scss", ".css", ".less", ".pcss"] {
            for name in [
                below(format!("{name}{ending}")),
                below(format!("_{name}{ending}")),
                format!("{path}/index{ending}"),
                format!("{path}/_index{ending}"),
            ] {
                if let Some(file) = self.of.get(name.as_str()) {
                    return Some(*file);
                }
            }
        }
        None
    }
}

impl Joining<'_> {
    fn at(&self, file: usize, bytes: &Range<usize>) -> Spot {
        let (line, character) = (self.spot)(file, bytes);
        Spot {
            file,
            line,
            character,
            bytes: bytes.clone(),
        }
    }

    pub(super) fn join(self) -> Explored {
        let mut out = Explored {
            files: self.files.clone(),
            pages: self.pages.len(),
            ..Explored::default()
        };
        self.sheet_files(&mut out);
        self.variables(&mut out);
        self.classes(&mut out);
        out
    }

    fn sheet_files(&self, out: &mut Explored) {
        let mut paths = Paths {
            of: HashMap::new(),
            last: HashMap::new(),
            files: &self.files,
        };
        for (n, file) in self.files.iter().enumerate() {
            paths.of.insert(file, n);
            let last = file.rsplit('/').next().unwrap_or(file);
            paths.last.entry(last).or_default().push(n);
        }
        let mut loaded: HashMap<usize, Vec<Spot>> = HashMap::new();
        let mut conditions: BTreeMap<String, Vec<Spot>> = BTreeMap::new();
        for read in &self.sheets {
            let sheet = &read.sheet;
            let imports: Vec<Imported> = (sheet.imports.iter())
                .map(|i| {
                    let at = self.at(read.file, &i.at);
                    let (to, here) = paths.find(read.file, &i.target);
                    if let Some(to) = to {
                        loaded.entry(to).or_default().push(at.clone());
                    }
                    Imported {
                        target: i.target.clone(),
                        at,
                        with: i.with.clone(),
                        to,
                        missing: here && to.is_none(),
                    }
                })
                .collect();
            let layers: Vec<(String, Spot)> = (sheet.layers.iter())
                .map(|(name, at)| (name.clone(), self.at(read.file, at)))
                .collect();
            for (name, at) in &layers {
                match out.layers.iter_mut().find(|(n, _)| n == name) {
                    Some((_, all)) => all.push(at.clone()),
                    None => out.layers.push((name.clone(), vec![at.clone()])),
                }
            }
            for (text, at) in &sheet.conditions {
                let all = conditions.entry(text.clone()).or_default();
                all.push(self.at(read.file, at));
            }
            let names: HashSet<&str> = sheet.classes.iter().map(|c| c.name.as_str()).collect();
            out.sheets.push(SheetFile {
                file: read.file,
                imports,
                loaded: Vec::new(),
                rules: sheet.rules,
                variables: sheet.defined.len(),
                classes: names.len(),
                layers,
                arguments: sheet.arguments.clone(),
                broken: (sheet.broken).map(|(why, at)| (why, self.at(read.file, &(at..at)))),
            });
        }
        for page in &self.pages {
            for sheet in &page.names.sheets {
                if let (Some(to), _) = paths.find(page.file, &sheet.target) {
                    let at = self.at(page.file, &sheet.at);
                    loaded.entry(to).or_default().push(at);
                }
            }
        }
        for sheet in &mut out.sheets {
            sheet.loaded = loaded.get(&sheet.file).cloned().unwrap_or_default();
        }
        out.conditions = conditions.into_iter().collect();
    }

    /// The sheets that one brings in, itself first.
    fn reached(out: &Explored, from: usize) -> Vec<usize> {
        let mut all = vec![from];
        let mut at = 0;
        while let Some(file) = all.get(at).copied() {
            at += 1;
            for sheet in out.sheets.iter().filter(|s| s.file == file) {
                for to in sheet.imports.iter().filter_map(|i| i.to) {
                    if !all.contains(&to) {
                        all.push(to);
                    }
                }
            }
        }
        all
    }

    fn variables(&self, out: &mut Explored) {
        let mut known: HashMap<(String, Option<usize>), usize> = HashMap::new();
        let of = |name: &str, file: usize| (!name.starts_with("--")).then_some(file);
        let mut add = |out: &mut Explored, name: &str, file: Option<usize>| {
            *known.entry((name.into(), file)).or_insert_with(|| {
                out.variables.push(Variable {
                    name: name.into(),
                    file,
                    definitions: Vec::new(),
                    uses: Vec::new(),
                    given: Vec::new(),
                    utilities: Vec::new(),
                    kind: Kind::Other,
                    worth: None,
                    circle: false,
                    missing: false,
                });
                out.variables.len() - 1
            })
        };
        // The definitions of each sheet, by their place in it.
        let mut firsts = Vec::new();
        for read in &self.sheets {
            firsts.push(out.definitions.len());
            for d in &read.sheet.defined {
                let variable = add(out, &d.name, of(&d.name, read.file));
                let scope = &read.sheet.scopes[d.scope];
                out.variables[variable]
                    .definitions
                    .push(out.definitions.len());
                out.definitions.push(Definition {
                    variable,
                    at: self.at(read.file, &d.at),
                    value: d.value.clone(),
                    selector: scope.selector.clone(),
                    conditions: scope.conditions.clone(),
                    made: d.made,
                    reads: Vec::new(),
                });
            }
        }
        let mut owners: HashMap<&str, HashSet<usize>> = HashMap::new();
        for read in &self.sheets {
            for d in &read.sheet.defined {
                owners.entry(&d.name).or_default().insert(read.file);
            }
        }
        let mut reaches: HashMap<usize, Vec<usize>> = HashMap::new();
        for (read, first) in self.sheets.iter().zip(firsts) {
            for r in &read.sheet.reads {
                let here = || {
                    owners
                        .get(r.name.as_str())
                        .is_some_and(|o| o.contains(&read.file))
                };
                if r.module.is_none() && read.sheet.arguments.contains(&r.name) && !here() {
                    continue;
                }
                let file = if r.name.starts_with("--") {
                    None
                } else {
                    let owners = owners.get(r.name.as_str());
                    let has = |f: &usize| owners.is_some_and(|o| o.contains(f));
                    let reached = reaches
                        .entry(read.file)
                        .or_insert_with(|| Self::reached(out, read.file));
                    // `palette.$x` is of another sheet, also when this one
                    // has a name like it.
                    let skip = usize::from(r.module.is_some());
                    let found = reached.iter().skip(skip).copied().find(|f| has(f));
                    // What a sheet does not bring in itself, the one that
                    // brings it in can have.
                    let only = || match owners {
                        Some(o) if o.len() == 1 => o.iter().next().copied(),
                        _ => None,
                    };
                    found.or_else(only)
                };
                // One of a package, or one that a sheet gets from the one
                // that brings it in.
                if file.is_none() && !r.name.starts_with("--") {
                    continue;
                }
                let variable = add(out, &r.name, file);
                let defines = r.defines.map(|d| first + d);
                if let Some(d) = defines {
                    let reads = &mut out.definitions[d].reads;
                    if !reads.contains(&variable) {
                        reads.push(variable);
                    }
                }
                let of = defines.map(|d| out.definitions[d].variable);
                let at = self.at(read.file, &r.at);
                let v = &mut out.variables[variable];
                v.missing |= r.fallback.is_none();
                v.uses.push(Use {
                    at,
                    within: r.within.clone(),
                    selector: read.sheet.scopes[r.scope].selector.clone(),
                    fallback: r.fallback.clone(),
                    defines: of,
                });
            }
        }
        for page in &self.pages {
            for v in &page.names.variables {
                let at = self.at(page.file, &v.at);
                // A name that no sheet has can be anything in code.
                let Some(n) = known.get(&(v.name.clone(), None)).copied() else {
                    continue;
                };
                match v.gives {
                    true => out.variables[n].given.push(at),
                    false => out.variables[n].uses.push(Use {
                        at,
                        within: String::new(),
                        selector: String::new(),
                        fallback: None,
                        defines: None,
                    }),
                }
            }
        }
        self.utilities(out, &known);
        for n in 0..out.variables.len() {
            let v = &out.variables[n];
            let missing = v.missing && v.definitions.is_empty() && v.given.is_empty();
            let worth = out.worth_of(n);
            let kind = worth
                .as_deref()
                .map_or(Kind::Other, |w| kind_of(&v.name, w));
            let circle = out.in_circle(n);
            let v = &mut out.variables[n];
            (v.missing, v.worth, v.kind, v.circle) = (missing, worth, kind, circle);
        }
    }

    /// Classes that Tailwind makes of `@theme`.
    fn utilities(&self, out: &mut Explored, known: &HashMap<(String, Option<usize>), usize>) {
        let theme: HashSet<usize> = (out.definitions.iter())
            .filter(|d| d.made == Made::Theme)
            .map(|d| d.variable)
            .collect();
        if theme.is_empty() {
            return;
        }
        let mut give = |class: &str, at: Spot| {
            let name = bare(class);
            for (dash, _) in name.match_indices('-') {
                let (front, rest) = (&name[..dash], &name[dash + 1..]);
                for (start, fronts) in THEME {
                    if !fronts.contains(&front) {
                        continue;
                    }
                    let key = (format!("{start}{rest}"), None);
                    if let Some(n) = known.get(&key).filter(|n| theme.contains(n)) {
                        out.variables[*n].utilities.push((class.into(), at.clone()));
                        return;
                    }
                }
            }
        };
        for page in &self.pages {
            for c in page.names.classes.iter().filter(|c| !c.begins) {
                give(&c.name, self.at(page.file, &c.at));
            }
        }
        for read in &self.sheets {
            for t in read.sheet.taken.iter().filter(|t| t.by == "@apply") {
                give(&t.name, self.at(read.file, &t.at));
            }
        }
    }

    fn classes(&self, out: &mut Explored) {
        let mut all: BTreeMap<(String, Option<usize>, bool), Class> = BTreeMap::new();
        for read in &self.sheets {
            let own = read.own.then_some(read.file);
            for c in &read.sheet.classes {
                let scope = &read.sheet.scopes[c.scope];
                let class = all
                    .entry((c.name.clone(), own, c.begins))
                    .or_insert_with(|| Class {
                        name: c.name.clone(),
                        file: own,
                        begins: c.begins,
                        rules: Vec::new(),
                        uses: Vec::new(),
                        maybe: Vec::new(),
                        words: Vec::new(),
                    });
                class.rules.push(Rule {
                    at: self.at(read.file, &c.at),
                    selector: scope.selector.clone(),
                    conditions: scope.conditions.clone(),
                });
            }
        }
        let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        let keys: Vec<_> = all.keys().cloned().collect();
        let mut classes: Vec<Class> = all.into_values().collect();
        for (n, (name, ..)) in keys.iter().enumerate() {
            by_name.entry(name).or_default().push(n);
        }
        // A name of a page means the classes of all, and those that the
        // component keeps for itself.
        let meant = |classes: &[Class], name: &str, file: usize| -> Vec<usize> {
            let fits = |n: &&usize| {
                let c = &classes[**n];
                !c.begins && c.file.is_none_or(|f| f == file)
            };
            let found = by_name.get(name).into_iter().flatten().filter(fits);
            found.copied().collect()
        };
        let beginning = |classes: &[Class], begin: &str, file: usize| -> Vec<usize> {
            (by_name.range(begin..))
                .take_while(|(n, _)| n.starts_with(begin))
                .flat_map(|(_, all)| all.iter().copied())
                .filter(|n| classes[*n].file.is_none_or(|f| f == file))
                .collect()
        };
        for read in &self.sheets {
            for t in &read.sheet.taken {
                for n in meant(&classes, &t.name, read.file) {
                    let at = self.at(read.file, &t.at);
                    classes[n].uses.push((at, Some(t.by)));
                }
            }
        }
        let begun: Vec<usize> = (0..classes.len()).filter(|n| classes[*n].begins).collect();
        for page in &self.pages {
            let give = |classes: &mut Vec<Class>, c: &Named, found: Vec<usize>, all: Vec<usize>| {
                let at = self.at(page.file, &c.at);
                for n in found {
                    classes[n].uses.push((at.clone(), None));
                }
                for n in all {
                    classes[n].maybe.push(at.clone());
                }
            };
            for c in &page.names.classes {
                if c.begins {
                    let all = match c.name.len() {
                        0 | 1 => Vec::new(),
                        _ => beginning(&classes, &c.name, page.file),
                    };
                    give(&mut classes, c, Vec::new(), all);
                    continue;
                }
                let found = meant(&classes, &c.name, page.file);
                let made = (begun.iter().copied())
                    .filter(|n| classes[*n].name.len() > 1 && c.name.starts_with(&classes[*n].name))
                    .collect();
                give(&mut classes, c, found, made);
            }
            // `styles.card` of the sheet that `styles` is.
            for (sheet, c) in &page.names.members {
                let target = &page.names.sheets[*sheet];
                let at = self.at(page.file, &target.at);
                let to = (out.sheets.iter()).find(|s| {
                    s.loaded
                        .iter()
                        .any(|l| l.file == at.file && l.bytes == at.bytes)
                });
                let Some(file) = to.map(|s| s.file) else {
                    continue;
                };
                let of = (0..classes.len()).filter(|n| classes[*n].file == Some(file));
                let same: Vec<usize> = of
                    .filter(|n| {
                        let name = &classes[*n].name;
                        match c.begins {
                            true => name.starts_with(&c.name),
                            false => *name == c.name || camel(name) == c.name,
                        }
                    })
                    .collect();
                match c.begins {
                    true => give(&mut classes, c, Vec::new(), same),
                    false => give(&mut classes, c, same, Vec::new()),
                }
            }
            for word in &page.words {
                for n in by_name.get(word.as_str()).into_iter().flatten() {
                    classes[*n].words.push(page.file);
                }
            }
        }
        for class in &mut classes {
            if !class.uses.is_empty() {
                class.words.clear();
            }
        }
        out.classes = classes;
    }
}

impl Explored {
    /// The value that holds where nothing else is said: outside of every
    /// condition and of every rule but that of the whole page.
    fn first_value(&self, variable: usize) -> Option<&str> {
        let all = &self.variables[variable].definitions;
        let plain = |d: &&Definition| {
            let whole = [":root", "html", ":host", "body", ""]
                .iter()
                .any(|w| d.selector.split(',').any(|s| s.trim() == *w));
            whole && d.conditions.iter().all(|c| c.starts_with("@layer"))
        };
        let definitions = || all.iter().map(|d| &self.definitions[*d]);
        let given = || definitions().filter(|d| d.made != Made::Registered);
        // The last one of equals wins, a `!default` never does.
        let strong = given().filter(plain).rfind(|d| d.made != Made::Default);
        let chosen = strong.or_else(|| given().find(plain)).or_else(|| {
            if all.len() == 1 {
                definitions().next()
            } else {
                None
            }
        });
        chosen.map(|d| d.value.as_str()).filter(|v| !v.is_empty())
    }

    /// What a value comes down to, through variables that are all of it.
    pub fn worth(&self, value: &str, reads: &[usize]) -> Option<String> {
        let name = match whole_variable(value) {
            Some(name) => name,
            None => return Some(value.into()),
        };
        let n = reads.iter().find(|n| self.variables[**n].name == name)?;
        self.worth_of(*n)
    }

    fn worth_of(&self, mut variable: usize) -> Option<String> {
        for _ in 0..MAX_CHAIN {
            let value = self.first_value(variable)?;
            let Some(name) = whole_variable(value) else {
                return Some(value.into());
            };
            let all = &self.variables[variable].definitions;
            let mut reads = all.iter().flat_map(|d| &self.definitions[*d].reads);
            variable = *reads.find(|n| self.variables[**n].name == name)?;
        }
        None
    }

    /// Whether the value of a custom property needs itself. Only where each
    /// one on the way has one value, so that it is sure.
    fn in_circle(&self, variable: usize) -> bool {
        if !self.variables[variable].name.starts_with("--") {
            return false;
        }
        let mut seen = HashSet::new();
        let mut open = vec![variable];
        while let Some(n) = open.pop() {
            let [only] = self.variables[n].definitions[..] else {
                continue;
            };
            for next in &self.definitions[only].reads {
                if *next == variable {
                    return true;
                }
                if seen.len() < 1_000 && seen.insert(*next) {
                    open.push(*next);
                }
            }
        }
        false
    }

    /// Whether nobody was found who names the class, not even in part.
    pub fn is_unused(&self, class: &Class) -> bool {
        class.uses.is_empty() && class.maybe.is_empty() && class.words.is_empty()
    }

    /// Things that do not work as they are written.
    pub fn problems(&self) -> usize {
        let variables = self.variables.iter().filter(|v| v.missing || v.circle);
        let sheets = self.sheets.iter().map(|s| {
            s.imports.iter().filter(|i| i.missing).count() + usize::from(s.broken.is_some())
        });
        variables.count() + sheets.sum::<usize>()
    }
}
