//! What the files of a project say about components, brought together
//! (P4E-031): which component a name means, through imports, other names
//! and what a module gives on. Functions over what was read; no file is
//! opened here.

use std::collections::{HashMap, HashSet};

use ide_languages::components::{ComponentFile, ModuleNames, Prop, Reference, Shape, Spot, When};
use ide_languages::frameworks::relative_import;

/// How often one name is followed to another.
const MAX_STEPS: usize = 32;
/// Files that could not be read well and are named.
const MAX_GAPS: usize = 20;

/// Who uses a component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum By {
    /// Index into [`Components::items`].
    Item(usize),
    /// Outside every component: index into [`Components::files`].
    File(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum What {
    /// Index into [`Components::items`].
    Item(usize),
    /// A value is given to all that is under it: index into
    /// [`Components::contexts`].
    Context(usize),
    /// A package that is not part of the project has it.
    Package { package: String, name: String },
    /// Why it is not known.
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    pub by: By,
    pub what: What,
    pub written: String,
    /// Index into [`Components::files`].
    pub file: usize,
    pub at: Spot,
    pub when: When,
    pub given: Vec<String>,
    pub spreads: bool,
    /// What was done to the component on the way here (`lazy`).
    pub through: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub name: String,
    pub at: Spot,
    /// What it is asked about, when that is known.
    pub about: Option<What>,
    /// The package that it is from, when it is not the project's own.
    pub package: Option<String>,
}

/// A path or an example, and where it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    pub file: usize,
    pub at: Spot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub file: usize,
    pub at: Spot,
    pub form: String,
    pub props_type: Option<String>,
    pub props: Vec<Prop>,
    /// The file that each prop is written in.
    pub props_in: Vec<usize>,
    /// What else can be given and could not be read.
    pub unread: Vec<String>,
    pub hooks: Vec<Asked>,
    /// Indexes into [`Components::uses`].
    pub uses: Vec<usize>,
    pub used_by: Vec<usize>,
    pub routes: Vec<Shown>,
    pub stories: Vec<Shown>,
    /// It is only there to try others out.
    pub trial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub name: String,
    pub file: usize,
    pub at: Spot,
    /// Who gives it a value: indexes into [`Components::uses`].
    pub given: Vec<usize>,
    /// Who reads it: items.
    pub read_by: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Components {
    /// The files, from the project's folder.
    pub files: Vec<String>,
    pub items: Vec<Item>,
    pub uses: Vec<Used>,
    pub contexts: Vec<Context>,
    /// What could not be read, in a sentence each.
    pub gaps: Vec<String>,
    /// What the framework calls that which a component asks for.
    pub hooks_title: &'static str,
}

impl Components {
    /// Items by which an application begins: a file of it
    /// shows them, or nobody was found who uses them.
    pub fn first(&self) -> Vec<usize> {
        let from_file = |i: &Item| {
            (i.used_by.iter()).any(|u| {
                let u = &self.uses[*u];
                matches!(u.by, By::File(_)) && !self.is_trial(u)
            })
        };
        let all = self.items.iter().enumerate().filter(|(_, i)| !i.trial);
        all.filter(|(n, i)| from_file(i) || !self.has_user(*n))
            .map(|(n, _)| n)
            .collect()
    }

    /// Whether anybody was found who uses an item: another component or a
    /// file, not for trying out.
    pub fn has_user(&self, item: usize) -> bool {
        (self.items[item].used_by.iter()).any(|u| {
            let u = &self.uses[*u];
            u.by != By::Item(item) && !self.is_trial(u)
        })
    }

    /// Whether a use is only for trying out.
    pub fn is_trial(&self, used: &Used) -> bool {
        match used.by {
            By::Item(i) => self.items[i].trial,
            By::File(f) => is_trial_name(&self.files[f]),
        }
    }
}

fn is_trial_name(rel: &str) -> bool {
    let file = rel.rsplit('/').next().unwrap_or(rel);
    [".test.", ".spec.", ".stories.", ".story.", ".cy."]
        .iter()
        .any(|m| file.contains(m))
        || rel.split('/').any(|f| f == "__tests__")
}

/// One file as read.
#[derive(Debug, Default)]
pub struct Read {
    pub rel: String,
    pub says: ComponentFile,
}

/// A file that says how modules are named.
#[derive(Debug, Default)]
pub struct Settings {
    pub rel: String,
    pub names: ModuleNames,
}

/// `to` from `folder`, both from the project's folder. Nothing when it
/// leads outside.
fn at(folder: &str, to: &str) -> Option<String> {
    let to = to.trim_start_matches("./");
    relative_import(&format!("{folder}/x"), &format!("./{to}"))
        .map(|p| p.trim_start_matches('/').to_owned())
}

fn folder(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(f, _)| f)
}

/// The value of `*` when `name` fits `pattern`.
fn fits<'n>(pattern: &str, name: &'n str) -> Option<&'n str> {
    match pattern.split_once('*') {
        Some((before, after)) => name.strip_prefix(before)?.strip_suffix(after),
        None => (pattern == name).then_some(""),
    }
}

/// `@acme/ui/button` is of `@acme/ui`.
fn package_of(module: &str) -> String {
    let parts = if module.starts_with('@') { 2 } else { 1 };
    module.split('/').take(parts).collect::<Vec<_>>().join("/")
}

enum Where {
    File(usize),
    Package(String),
    /// It is beside the others and holds no components (a picture).
    Nowhere,
}

/// Why a name led to nothing.
enum Miss {
    Package { package: String, name: String },
    Unknown(String),
}

/// Props, what more there is, and the file of each prop.
type Props = (Vec<Prop>, Vec<String>, Vec<usize>);

struct Joiner<'a> {
    files: &'a [Read],
    by_rel: HashMap<&'a str, usize>,
    /// The settings by their path.
    settings: HashMap<&'a str, &'a ModuleNames>,
    /// The settings of a folder.
    in_folder: HashMap<&'a str, Vec<&'a Settings>>,
    packages: HashMap<&'a str, (&'a str, &'a [String])>,
    extensions: &'static [&'static str],
}

impl<'a> Joiner<'a> {
    fn new(
        files: &'a [Read],
        settings: &'a [Settings],
        extensions: &'static [&'static str],
    ) -> Self {
        let mut in_folder: HashMap<&str, Vec<&Settings>> = HashMap::new();
        let mut packages = HashMap::new();
        for s in settings {
            in_folder.entry(folder(&s.rel)).or_default().push(s);
            if let Some((name, entries)) = &s.names.package {
                packages.insert(name.as_str(), (folder(&s.rel), entries.as_slice()));
            }
        }
        Self {
            files,
            by_rel: files
                .iter()
                .enumerate()
                .map(|(i, f)| (f.rel.as_str(), i))
                .collect(),
            settings: settings
                .iter()
                .map(|s| (s.rel.as_str(), &s.names))
                .collect(),
            in_folder,
            packages,
            extensions,
        }
    }

    /// The file that a path means: itself, with an extension, or the one of
    /// a folder. TypeScript writes `./a.js` for `./a.ts`.
    fn file(&self, path: &str) -> Option<usize> {
        if let Some(i) = self.by_rel.get(path) {
            return Some(*i);
        }
        let plain = match path.rsplit_once('.') {
            Some((stem, ext)) if self.extensions.contains(&ext) => stem,
            _ => path,
        };
        let begin = match path.is_empty() {
            true => String::new(),
            false => format!("{plain}/"),
        };
        let with = |p: String| self.by_rel.get(p.as_str()).copied();
        let exts = self.extensions.iter();
        exts.clone()
            .find_map(|e| with(format!("{plain}.{e}")))
            .or_else(|| exts.clone().find_map(|e| with(format!("{begin}index.{e}"))))
    }

    /// The names of modules that settings say, also those that they take
    /// from others, each with the folder that they count from.
    fn paths(&self, settings: &'a Settings) -> (&'a [(String, Vec<String>)], String, bool) {
        let (mut rel, mut names) = (settings.rel.as_str(), &settings.names);
        for _ in 0..4 {
            if !names.paths.is_empty() || names.base.is_some() {
                break;
            }
            let over = names.extends.as_ref().and_then(|e| at(folder(rel), e));
            let over = over.and_then(|p| {
                let with = format!("{p}.json");
                self.settings
                    .get_key_value(p.as_str())
                    .or_else(|| self.settings.get_key_value(with.as_str()))
            });
            match over {
                Some((r, n)) => (rel, names) = (r, n),
                None => break,
            }
        }
        let base = names.base.as_deref();
        let from = at(folder(rel), base.unwrap_or(".")).unwrap_or_default();
        (&names.paths, from, base.is_some())
    }

    fn module(&self, from: &str, module: &str) -> Where {
        if module.starts_with('.') {
            // `..` and `.` name the file of a folder.
            let module = match module.ends_with('.') {
                true => format!("{module}/"),
                false => module.to_owned(),
            };
            let path = relative_import(from, &module);
            return match path.and_then(|p| self.file(&p)) {
                Some(i) => Where::File(i),
                None => Where::Nowhere,
            };
        }
        let mut near = Some(folder(from));
        while let Some(here) = near {
            for settings in self.in_folder.get(here).into_iter().flatten() {
                let (paths, base, looks) = self.paths(settings);
                let found = paths.iter().find_map(|(pattern, to)| {
                    let star = fits(pattern, module)?;
                    to.iter()
                        .find_map(|t| self.file(&at(&base, &t.replacen('*', star, 1))?))
                });
                let found = found.or_else(|| {
                    let path = looks.then(|| at(&base, module)).flatten();
                    path.and_then(|p| self.file(&p))
                });
                if let Some(i) = found {
                    return Where::File(i);
                }
            }
            near = match here.is_empty() {
                true => None,
                false => Some(folder(here)),
            };
        }
        let package = package_of(module);
        if let Some((folder, entries)) = self.packages.get(package.as_str()) {
            let inside = module[package.len()..].trim_start_matches('/');
            let found = match inside.is_empty() {
                true => entries.iter().find_map(|e| self.file(&at(folder, e)?)),
                false => ["", "src/"]
                    .iter()
                    .find_map(|f| self.file(&at(folder, &format!("{f}{inside}"))?)),
            };
            if let Some(i) = found {
                return Where::File(i);
            }
        }
        Where::Package(package)
    }

    /// Follow a name to what `local` knows in a file. What was done to it
    /// on the way is added to `through`.
    fn follow<T>(
        &self,
        file: usize,
        reference: &Reference,
        through: &mut Vec<String>,
        local: &dyn Fn(usize, &str) -> Option<T>,
    ) -> Result<(T, Option<String>), Miss> {
        let mut seen = HashSet::new();
        self.step(file, reference, through, local, (&mut seen, 0))
    }

    fn step<T>(
        &self,
        file: usize,
        reference: &Reference,
        through: &mut Vec<String>,
        local: &dyn Fn(usize, &str) -> Option<T>,
        (seen, steps): (&mut HashSet<(usize, Reference)>, usize),
    ) -> Result<(T, Option<String>), Miss> {
        let unknown = |why: String| Err(Miss::Unknown(why));
        if steps > MAX_STEPS || !seen.insert((file, reference.clone())) {
            return unknown("its names lead in a circle".into());
        }
        let says = &self.files[file].says;
        let Some(module) = &reference.module else {
            if reference.name.is_empty() {
                return unknown("it is chosen when the program runs".into());
            }
            if let Some(found) = local(file, &reference.name) {
                return Ok((found, reference.part.clone()));
            }
            let Some(alias) = says.locals.iter().find(|a| a.name == reference.name) else {
                return unknown(format!(
                    "{} is not declared here as a component that Sorite can read",
                    reference.name
                ));
            };
            through.extend(alias.through.clone());
            return self.step(
                file,
                &part_of(&alias.of, &reference.part),
                through,
                local,
                (&mut *seen, steps + 1),
            );
        };
        let to = match self.module(&self.files[file].rel, module) {
            Where::File(to) => to,
            Where::Package(package) => {
                let part = reference.part.as_ref();
                let name = match (reference.name.as_str(), part) {
                    ("*" | "default", Some(part)) => part.clone(),
                    (name, Some(part)) => format!("{name}.{part}"),
                    (name, None) => name.to_owned(),
                };
                return Err(Miss::Package { package, name });
            }
            Where::Nowhere => return unknown(format!("{module} is no file that Sorite reads")),
        };
        let other = &self.files[to].says;
        let (name, part) = match (reference.name.as_str(), &reference.part) {
            ("*", Some(part)) => match part.split_once('.') {
                Some((name, rest)) => (name.to_owned(), Some(rest.to_owned())),
                None => (part.clone(), None),
            },
            (name, part) => (name.to_owned(), part.clone()),
        };
        if let Some(export) = other.exports.iter().find(|e| e.name == name) {
            through.extend(export.through.clone());
            return self.step(
                to,
                &part_of(&export.of, &part),
                through,
                local,
                (&mut *seen, steps + 1),
            );
        }
        let mut package = None;
        for star in other.stars.iter().filter(|_| name != "default") {
            let next = Reference {
                part: part.clone(),
                ..Reference::of(star.clone(), name.clone())
            };
            match self.step(to, &next, through, local, (&mut *seen, steps + 1)) {
                Ok(found) => return Ok(found),
                Err(miss @ Miss::Package { .. }) => package = Some(miss),
                Err(Miss::Unknown(_)) => {}
            }
        }
        Err(package.unwrap_or_else(|| {
            Miss::Unknown(format!("{} does not give {name}", self.files[to].rel))
        }))
    }

    /// Add the props that `shape` has in `file`, also from other shapes.
    fn props(
        &self,
        file: usize,
        shape: &Shape,
        depth: usize,
        seen: &mut HashSet<(usize, usize)>,
        out: &mut Props,
    ) {
        for p in &shape.props {
            if !out.0.iter().any(|o| o.name == p.name) {
                out.0.push(p.clone());
                out.2.push(file);
            }
        }
        out.1.extend(shape.unread.iter().cloned());
        for also in &shape.also {
            let local = |f: usize, name: &str| {
                let all = &self.files[f].says.shapes;
                all.iter().position(|s| s.name == name).map(|n| (f, n))
            };
            match self.follow(file, also, &mut Vec::new(), &local) {
                Ok((at, None)) if depth < MAX_STEPS => {
                    if seen.insert(at) {
                        let shape = &self.files[at.0].says.shapes[at.1].shape;
                        self.props(at.0, shape, depth + 1, seen, out);
                    }
                }
                Err(Miss::Package { package, name }) => out.1.push(format!("{name} of {package}")),
                _ => out.1.push(also.name.clone()),
            }
        }
    }
}

/// A reference with a part of what it means.
fn part_of(of: &Reference, part: &Option<String>) -> Reference {
    let part = match (&of.part, part) {
        (Some(a), Some(b)) => Some(format!("{a}.{b}")),
        (a, b) => a.clone().or_else(|| b.clone()),
    };
    Reference { part, ..of.clone() }
}

/// Bring together what the files of a project say.
pub fn join(
    files: &[Read],
    settings: &[Settings],
    extensions: &'static [&'static str],
    hooks_title: &'static str,
) -> Components {
    let joiner = Joiner::new(files, settings, extensions);
    let mut out = Components {
        files: files.iter().map(|f| f.rel.clone()).collect(),
        hooks_title,
        ..Components::default()
    };
    // Where the components and contexts of each file begin in the lists.
    let (mut items_of, mut contexts_of) = (Vec::new(), Vec::new());
    for (file, read) in files.iter().enumerate() {
        items_of.push(out.items.len());
        contexts_of.push(out.contexts.len());
        for gap in &read.says.gaps {
            if out.gaps.len() < MAX_GAPS {
                out.gaps.push(format!("{}: {gap}.", read.rel));
            }
        }
        for c in &read.says.components {
            let mut props = Props::default();
            joiner.props(file, &c.shape, 0, &mut HashSet::new(), &mut props);
            let (mut props, mut unread, props_in) = props;
            for (name, value) in &c.defaults {
                if let Some(p) = props.iter_mut().find(|p| p.name == *name) {
                    p.default = Some(value.clone());
                }
            }
            unread.dedup();
            out.items.push(Item {
                name: c.name.clone(),
                file,
                at: c.at,
                form: c.form.clone(),
                props_type: c.props_type.clone(),
                props,
                props_in,
                unread,
                hooks: Vec::new(),
                uses: Vec::new(),
                used_by: Vec::new(),
                routes: Vec::new(),
                stories: Vec::new(),
                trial: read.says.trial,
            });
        }
        let contexts = read.says.contexts.iter().map(|c| Context {
            name: c.name.clone(),
            file,
            at: c.at,
            given: Vec::new(),
            read_by: Vec::new(),
        });
        out.contexts.extend(contexts);
    }
    let local = |f: usize, name: &str| {
        let says = &files[f].says;
        let item = says.components.iter().position(|c| c.name == name);
        let context = || says.contexts.iter().position(|c| c.name == name);
        item.map(|n| What::Item(items_of[f] + n))
            .or_else(|| context().map(|n| What::Context(contexts_of[f] + n)))
    };
    let find = |file: usize, reference: &Reference| {
        let mut through = Vec::new();
        let what = match joiner.follow(file, reference, &mut through, &local) {
            Ok((what, _)) => what,
            Err(Miss::Package { package, name }) => What::Package { package, name },
            Err(Miss::Unknown(why)) => What::Unknown(why),
        };
        (what, through)
    };
    for (file, read) in files.iter().enumerate() {
        for u in &read.says.uses {
            let (what, through) = find(file, &u.what);
            if u.maybe && !matches!(what, What::Item(_)) {
                continue;
            }
            let n = out.uses.len();
            let by = match u.by {
                Some(c) => By::Item(items_of[file] + c),
                None => By::File(file),
            };
            if let By::Item(i) = by {
                out.items[i].uses.push(n);
            }
            match &what {
                What::Item(i) => out.items[*i].used_by.push(n),
                What::Context(c) => out.contexts[*c].given.push(n),
                _ => {}
            }
            out.uses.push(Used {
                by,
                what,
                written: u.written.clone(),
                file,
                at: u.at,
                when: u.when,
                given: u.given.clone(),
                spreads: u.spreads,
                through,
            });
        }
        for h in &read.says.hooks {
            let by = items_of[file] + h.by;
            let about = h.about.as_ref().map(|a| find(file, a).0);
            if let Some(What::Context(c)) = about {
                let readers = &mut out.contexts[c].read_by;
                if !readers.contains(&by) {
                    readers.push(by);
                }
            }
            let module = h.from.as_ref().and_then(|f| f.module.as_ref());
            let package = module.and_then(|m| match joiner.module(&read.rel, m) {
                Where::Package(package) => Some(package),
                _ => None,
            });
            out.items[by].hooks.push(Asked {
                name: h.name.clone(),
                at: h.at,
                about,
                package,
            });
        }
        let says = &read.says;
        let routes = says.routes.iter().map(|r| (&r.path, &r.of, r.at, true));
        let stories = says.stories.iter().map(|s| (&s.name, &s.of, s.at, false));
        for (name, of, at, route) in routes.chain(stories) {
            let name = name.clone();
            if let What::Item(i) = find(file, of).0 {
                let item = &mut out.items[i];
                let to = if route {
                    &mut item.routes
                } else {
                    &mut item.stories
                };
                to.push(Shown { name, file, at });
            }
        }
    }
    out
}
