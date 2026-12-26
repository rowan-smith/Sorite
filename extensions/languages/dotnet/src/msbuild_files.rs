//! The files that decide what an MSBuild build runs, wherever they lie, for
//! a test run an agent may start (ADR 0118).
//!
//! A project imports files by expressions. The ones that matter in practice
//! are worked out here: the file's own folder, the project's, properties the
//! compared files set, environment variables, and the search for a file in
//! the folders above. An import that cannot be worked out refuses the run,
//! because the approval would not show it. Conditions are not looked at: a
//! file that is imported only sometimes counts always.
//!
//! What the SDK brings along lies in its own folder and is not followed. A
//! file of a restored package that a project imports is compared, and what
//! that file imports in turn is not: NuGet checks a package when it unpacks
//! it and trusts the folder afterwards.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use ide_language_api::build_definition::{BuildDefinition, BuildVariables};
use ide_language_api::prelude::ProviderError;

use crate::providers::{parse_xml, read_small};

const MAX_FILE: u64 = 4 * 1024 * 1024;
/// Results of one expression.
const MAX_VALUES: usize = 500;
const MAX_DEPTH: usize = 12;

/// Found in the folder of a project or one above it.
pub(crate) const ABOVE: [&str; 10] = [
    "Directory.Build.props",
    "Directory.Build.targets",
    "Directory.Build.rsp",
    "Directory.Packages.props",
    "Directory.Solution.props",
    "Directory.Solution.targets",
    "MSBuild.rsp",
    "global.json",
    "NuGet.Config",
    "nuget.config",
];

/// Properties whose value names a file that is imported.
const IMPORTS: [&str; 10] = [
    "alternatecommonprops",
    "beforemicrosoftnetsdktargets",
    "customaftermicrosoftcommonprops",
    "customaftermicrosoftcommontargets",
    "custombeforemicrosoftcommonprops",
    "custombeforemicrosoftcommontargets",
    "directorybuildpropspath",
    "directorybuildtargetspath",
    "directorypackagespropspath",
    "directorysolutionpropspath",
];

/// Beginnings of the names of folders that belong to the SDK, to Visual
/// Studio or to restored packages.
const TOOLS: [&str; 14] = [
    "alternatecommonprops",
    "csharptargetspath",
    "languagetargets",
    "msbuildbinpath",
    "msbuildextensionspath",
    "msbuildframeworktoolspath",
    "msbuildprojectextensionspath",
    "msbuildsdkspath",
    "msbuildtoolspath",
    "msbuilduserextensionspath",
    "netcore",
    "nuget",
    "roslyntargetspath",
    "vstoolspath",
];

/// Why an expression has no value here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Without {
    /// It leads into the tools' own folders.
    Tools,
    Unknown,
}

type Values = Result<BTreeSet<String>, Without>;

fn refuse(text: String) -> ProviderError {
    ProviderError::Invalid(text)
}

fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.to_string_lossy().to_lowercase().ends_with("proj"))
}

/// Whether `name` in `above` is where a project's build writes.
pub(crate) fn is_output(above: &Path, name: &str) -> bool {
    (name.eq_ignore_ascii_case("bin") || name.eq_ignore_ascii_case("obj"))
        && std::fs::read_dir(above)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| is_project(&e.path()))
}

/// Whether `path` lies where a project's build writes. A folder called
/// `bin` without a project beside it is one like any other: `~/bin/work`.
fn in_output(path: &Path) -> bool {
    path.ancestors().any(|dir| {
        dir.file_name()
            .zip(dir.parent())
            .is_some_and(|(name, above)| is_output(above, &name.to_string_lossy()))
    })
}

/// The same for a path that is not known in full, by its names alone.
fn names_output(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|n| n.eq_ignore_ascii_case("bin") || n.eq_ignore_ascii_case("obj"))
}

/// `base` + `path`, with `..` worked out as MSBuild does: by name.
fn at(base: &Path, path: &str) -> PathBuf {
    let path = path.trim();
    if cfg!(windows)
        && let Some(path) = verbatim(path)
    {
        return PathBuf::from(path);
    }
    let mut out = PathBuf::new();
    for part in base.join(path.replace('\\', "/")).components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// A path of Windows' `\\?\` form with `/` and `..` worked out: the system
/// takes both for names there. A folder in this form with more behind it
/// comes from `$(MSBuildThisFileDirectory)..\x`.
fn verbatim(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split(['/', '\\']) {
        match part {
            "" | "." => {}
            // Never above the drive.
            ".." if parts.len() > 1 => {
                parts.pop();
            }
            ".." => {}
            part => parts.push(part),
        }
    }
    // The root of a drive ends in a separator.
    let end = if parts.len() == 1 { "\\" } else { "" };
    Some(format!(r"\\?\{}{end}", parts.join("\\")))
}

struct Files<'a> {
    root: &'a Path,
    variables: &'a BuildVariables<'a>,
    /// Values of properties, with the folder of the file that sets them.
    properties: BTreeMap<String, BTreeSet<(String, PathBuf)>>,
    projects: BTreeSet<PathBuf>,
    /// The folders of packages as NuGet's own files name them.
    named_packages: BTreeSet<(String, PathBuf)>,
    /// Where restored packages lie.
    packages: BTreeSet<PathBuf>,
}

/// Follow what `definition` names already.
pub(crate) fn follow(
    root: &Path,
    variables: &BuildVariables<'_>,
    definition: &mut BuildDefinition,
) -> Result<(), ProviderError> {
    let mut files = Files {
        root,
        variables,
        properties: BTreeMap::new(),
        projects: BTreeSet::new(),
        named_packages: BTreeSet::new(),
        packages: BTreeSet::new(),
    };
    files.packages.extend(
        variables
            .get("NUGET_PACKAGES")
            .map(PathBuf::from)
            .or_else(|| variables.home().map(|h| h.join(".nuget").join("packages")))
            .filter(|p| p.is_absolute()),
    );
    // A property can be set in a file that is found late: go through all of
    // them again until nothing is new.
    let mut known = 0;
    loop {
        let all: Vec<PathBuf> = definition.files.iter().cloned().collect();
        let mut unclear = None;
        for file in &all {
            files.learn(file)?;
        }
        files.find_packages();
        for file in &all {
            files.follow_one(file, definition, &mut unclear)?;
        }
        let size = definition.files.len()
            + files.properties.values().map(BTreeSet::len).sum::<usize>()
            + files.projects.len();
        if size == known {
            return unclear.map_or(Ok(()), |why| Err(refuse(why)));
        }
        known = size;
    }
}

fn is_xml(file: &Path) -> bool {
    is_project(file)
        || file.extension().is_some_and(|e| {
            let e = e.to_string_lossy().to_lowercase();
            // An imported file can have any name.
            !matches!(
                &*e,
                "sln"
                    | "slnf"
                    | "rsp"
                    | "json"
                    | "dll"
                    | "exe"
                    | "sh"
                    | "cmd"
                    | "bat"
                    | "ps1"
                    | "cs"
            )
        })
}

impl Files<'_> {
    /// NuGet writes where it put the packages into the files of `obj`.
    fn find_packages(&mut self) {
        // Worked out without what the build files set: only NuGet's own
        // files and the environment say where packages are.
        let alone = Files {
            root: self.root,
            variables: self.variables,
            properties: BTreeMap::new(),
            projects: BTreeSet::new(),
            named_packages: BTreeSet::new(),
            packages: BTreeSet::new(),
        };
        let mut found = Vec::new();
        for (value, folder) in &self.named_packages {
            if let Ok(values) = alone.expand(value, folder, 0) {
                found.extend(
                    values
                        .iter()
                        .flat_map(|v| v.split(';'))
                        .filter(|v| !v.trim().is_empty())
                        .map(|v| at(folder, v))
                        // The project's own files are followed, whatever
                        // it says.
                        .filter(|p| !self.root.starts_with(p) && !p.starts_with(self.root)),
                );
            }
        }
        self.packages.extend(found);
    }

    fn of_a_package(&self, file: &Path) -> bool {
        self.packages.iter().any(|p| file.starts_with(p))
    }

    fn learn(&mut self, file: &Path) -> Result<(), ProviderError> {
        if !is_xml(file) || self.of_a_package(file) {
            return Ok(());
        }
        let folder = file.parent().unwrap_or(self.root).to_path_buf();
        if is_project(file) {
            self.projects.insert(folder.clone());
        }
        let text = text_of(file)?;
        let Some(doc) = xml(file, &text)? else {
            return Ok(());
        };
        let nugets = folder.ends_with("obj")
            && file.file_name().is_some_and(|n| {
                let n = n.to_string_lossy().to_lowercase();
                n.ends_with(".nuget.g.props") || n.ends_with(".nuget.g.targets")
            });
        for group in doc
            .descendants()
            .filter(|n| n.tag_name().name().eq_ignore_ascii_case("PropertyGroup"))
        {
            for property in group.children().filter(|n| n.is_element()) {
                let name = property.tag_name().name();
                if nugets
                    && ["NuGetPackageRoot", "NuGetPackageFolders"]
                        .iter()
                        .any(|n| name.eq_ignore_ascii_case(n))
                {
                    self.named_packages.insert((
                        property.text().unwrap_or_default().trim().to_owned(),
                        folder.clone(),
                    ));
                }
                self.properties
                    .entry(property.tag_name().name().to_lowercase())
                    .or_default()
                    .insert((
                        property.text().unwrap_or_default().trim().to_owned(),
                        folder.clone(),
                    ));
            }
        }
        Ok(())
    }

    fn follow_one(
        &self,
        file: &Path,
        definition: &mut BuildDefinition,
        unclear: &mut Option<String>,
    ) -> Result<(), ProviderError> {
        if self.of_a_package(file) {
            return Ok(());
        }
        let folder = file.parent().unwrap_or(self.root);
        let named: &str = &file.file_name().unwrap_or_default().to_string_lossy();
        let lower = named.to_lowercase();
        if is_project(file) {
            definition.add_above(folder, &ABOVE)?;
            // MSBuild imports these by itself.
            definition.add_existing(folder, &[&format!("{named}.user")])?;
            let obj = folder.join("obj");
            definition.add_existing(
                &obj,
                &[
                    &format!("{named}.nuget.g.props"),
                    &format!("{named}.nuget.g.targets"),
                    "project.assets.json",
                ],
            )?;
            for entry in std::fs::read_dir(&obj).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if name.starts_with(&format!("{lower}."))
                    && (name.ends_with(".props") || name.ends_with(".targets"))
                    && entry.path().is_file()
                {
                    definition.add(entry.path())?;
                }
            }
        }
        if lower.ends_with(".sln") || lower.ends_with(".slnf") {
            // Project("{type}") = "Name", "folder\Name.csproj", "{id}"
            for path in text_of(file)?.split('"').filter(|t| {
                let t = t.to_lowercase();
                t.ends_with("proj") || t.ends_with(".sln") || t.ends_with(".slnx")
            }) {
                add(definition, at(folder, &path.replace("\\\\", "\\")))?;
            }
            return Ok(());
        }
        if lower.ends_with(".rsp") {
            for path in text_of(file)?
                .lines()
                .filter_map(|l| l.trim().strip_prefix('@'))
            {
                add(definition, at(folder, path.trim_matches('"')))?;
            }
            return Ok(());
        }
        if !is_xml(file) {
            return Ok(());
        }
        let text = text_of(file)?;
        let Some(doc) = xml(file, &text)? else {
            return Ok(());
        };
        let mut doubt = |what: &str| {
            unclear.get_or_insert_with(|| {
                format!(
                    "{} names `{what}`, which Sorite cannot work out, so it cannot tell what the build runs",
                    file.display()
                )
            });
        };
        // Relative paths lead from the project, in an import from the file.
        let mut bases = vec![folder.to_path_buf()];
        if !is_project(file) {
            bases.extend(self.projects.iter().cloned());
        }
        for node in doc.descendants().filter(|n| n.is_element()) {
            let tag = node.tag_name().name().to_lowercase();
            if tag == "import" {
                if let Some(path) = attribute(node, "Project")
                    && attribute(node, "Sdk").is_none()
                {
                    match self.expand(path, folder, 0) {
                        Ok(values) => {
                            for value in values {
                                import(definition, folder, &value)?;
                            }
                        }
                        Err(Without::Tools) => {}
                        Err(Without::Unknown) if self.compared(path, definition) => {}
                        Err(Without::Unknown) => doubt(path),
                    }
                }
                continue;
            }
            if IMPORTS.contains(&&*tag)
                && node
                    .parent()
                    .is_some_and(|p| p.tag_name().name().eq_ignore_ascii_case("PropertyGroup"))
                && let Some(path) = node.text().map(str::trim).filter(|t| !t.is_empty())
            {
                match self.expand(path, folder, 0) {
                    Ok(values) => {
                        for value in values {
                            for base in &bases {
                                import(definition, base, &value)?;
                            }
                        }
                    }
                    Err(Without::Tools) => {}
                    Err(Without::Unknown) if self.compared(path, definition) => {}
                    Err(Without::Unknown) => doubt(path),
                }
            }
            for attribute in node.attributes() {
                let name = attribute.name().to_lowercase();
                // Code that is loaded into the build or the compiler.
                let loaded = (tag == "usingtask" && name == "assemblyfile")
                    || (tag == "analyzer" && name == "include")
                    || (tag == "code" && name == "source");
                let command = tag == "exec" && name == "command";
                for piece in attribute.value().split(';').map(str::trim) {
                    // Lists of things that other elements name.
                    if piece.is_empty() || piece.contains("@(") || piece.contains("%(") {
                        continue;
                    }
                    let project = !command && piece.to_lowercase().ends_with("proj");
                    if !(project || loaded || command)
                        || name == "condition"
                        || name == "exclude"
                        || name == "remove"
                    {
                        continue;
                    }
                    match self.expand(piece, folder, 0) {
                        Ok(values) if command => {
                            for word in values
                                .iter()
                                .flat_map(|v| v.split(|c: char| c.is_whitespace() || c == '"'))
                                .filter(|w| !w.is_empty())
                            {
                                for path in bases.iter().map(|b| at(b, word)) {
                                    if path.is_file() && !in_output(&path) {
                                        definition.add(path)?;
                                    }
                                }
                            }
                        }
                        Ok(values) => {
                            for value in &values {
                                for base in &bases {
                                    import(definition, base, value)?;
                                }
                            }
                        }
                        Err(Without::Tools) => {}
                        // The build makes it, or it cannot be said which
                        // program a command line starts.
                        Err(Without::Unknown)
                            if command || names_output(piece) || in_output(folder) => {}
                        Err(Without::Unknown) if self.compared(piece, definition) => {}
                        Err(Without::Unknown) if tag == "projectreference" || loaded => {
                            doubt(piece);
                        }
                        Err(Without::Unknown) => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether a file whose path ends as `expression` does is compared
    /// already: then it is most likely that one.
    fn compared(&self, expression: &str, definition: &BuildDefinition) -> bool {
        let end = expression
            .rsplit(')')
            .next()
            .unwrap_or("")
            .replace('\\', "/");
        let end = end.trim_start_matches('/').to_lowercase();
        !end.is_empty()
            && !end.contains(['$', '*', '(', '\''])
            && !end.split('/').any(|p| p == "..")
            && definition.files.iter().any(|f| {
                let path = f.to_string_lossy().replace('\\', "/").to_lowercase();
                path.ends_with(&format!("/{end}"))
            })
    }

    /// Every value `text` can have in a file of `folder`.
    fn expand(&self, text: &str, folder: &Path, depth: usize) -> Values {
        if depth > MAX_DEPTH {
            return Err(Without::Unknown);
        }
        let Some(start) = text.find("$(") else {
            return Ok(BTreeSet::from([unescape(text)]));
        };
        let end = closing(text, start + 1).ok_or(Without::Unknown)?;
        let inner = text[start + 2..end].trim();
        let middle = if inner.starts_with('[') {
            self.function(inner, folder, depth + 1)?
        } else {
            self.property(inner, folder, depth + 1)?
        };
        let rest = self.expand(&text[end + 1..], folder, depth)?;
        let mut out = BTreeSet::new();
        for middle in &middle {
            for rest in &rest {
                out.insert(format!("{}{middle}{rest}", unescape(&text[..start])));
                if out.len() > MAX_VALUES {
                    return Err(Without::Unknown);
                }
            }
        }
        Ok(out)
    }

    fn property(&self, name: &str, folder: &Path, depth: usize) -> Values {
        let lower = name.to_lowercase();
        let slash = |p: &Path| format!("{}/", p.display());
        let mut out: BTreeSet<String> = match &*lower {
            "msbuildthisfiledirectory" => return Ok(BTreeSet::from([slash(folder)])),
            "msbuildprojectdirectory" => self
                .projects
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
            "projectdir" => self.projects.iter().map(|p| slash(p)).collect(),
            "solutiondir" => self
                .root
                .ancestors()
                .take(3)
                .chain(self.projects.iter().map(PathBuf::as_path))
                .map(slash)
                .collect(),
            _ => BTreeSet::new(),
        };
        let mut unknown = None;
        for (value, folder) in self.properties.get(&lower).into_iter().flatten() {
            // `<X>$(X);more</X>` adds to what it was.
            if value.to_lowercase().contains(&format!("$({lower})")) {
                unknown = Some(Without::Unknown);
                continue;
            }
            match self.expand(value, folder, depth) {
                Ok(values) => out.extend(values),
                Err(why) => unknown = Some(why),
            }
        }
        // Every variable of the environment is a property, and a property is
        // found by its name in any case: NuGet writes `$(UserProfile)`, and
        // Windows calls it `USERPROFILE`.
        out.extend(self.variables.get(name));
        out.extend(self.variables.get(&name.to_uppercase()));
        match (out.is_empty(), unknown) {
            (false, None | Some(Without::Tools)) => Ok(out),
            (_, Some(why)) => Err(why),
            (true, None) if TOOLS.iter().any(|t| lower.starts_with(t)) => Err(Without::Tools),
            (true, None) => Err(Without::Unknown),
        }
    }

    /// The functions build files use to find another file.
    fn function(&self, call: &str, folder: &Path, depth: usize) -> Values {
        let open = call.find('(').ok_or(Without::Unknown)?;
        let end = closing(call, open).ok_or(Without::Unknown)?;
        if !call[end + 1..].trim().is_empty() {
            return Err(Without::Unknown);
        }
        let mut arguments = Vec::new();
        for text in split(&call[open + 1..end]) {
            arguments.push(self.expand(
                text.trim().trim_matches(['\'', '"', '`']),
                folder,
                depth,
            )?);
        }
        let name = call[..open].to_lowercase();
        let above = |from: &str, name: &str| {
            let from = at(folder, from);
            from.ancestors()
                .map(|dir| at(dir, name))
                .collect::<Vec<_>>()
        };
        let mut out = BTreeSet::new();
        match (&*name, arguments.as_slice()) {
            ("[msbuild]::getpathoffileabove", [names]) => {
                for name in names {
                    // From the folder of the file itself.
                    out.extend(above(".", name));
                }
            }
            ("[msbuild]::getpathoffileabove", [names, from]) => {
                for name in names {
                    for from in from {
                        out.extend(above(from, name));
                    }
                }
            }
            ("[msbuild]::getdirectorynameoffileabove", [from, names]) => {
                for name in names {
                    for from in from {
                        out.extend(
                            above(from, name)
                                .into_iter()
                                .filter(|p| p.is_file())
                                .filter_map(|p| p.parent().map(Path::to_path_buf)),
                        );
                    }
                }
                if out.is_empty() {
                    return Err(Without::Unknown);
                }
            }
            (
                "[msbuild]::normalizepath"
                | "[msbuild]::normalizedirectory"
                | "[msbuild]::ensuretrailingslash"
                | "[system.io.path]::getfullpath"
                | "[system.io.path]::combine",
                parts,
            ) if !parts.is_empty() => {
                let mut found = BTreeSet::from([PathBuf::new()]);
                for part in parts {
                    found = found
                        .iter()
                        .flat_map(|base| {
                            part.iter().map(|p| {
                                // Windows' long form is lost with its `\`.
                                if verbatim(p).is_some() {
                                    base.join(p)
                                } else {
                                    base.join(p.replace('\\', "/"))
                                }
                            })
                        })
                        .take(MAX_VALUES)
                        .collect();
                }
                return Ok(found
                    .into_iter()
                    .map(|p| {
                        let ending = if name.contains("directory") || name.contains("slash") {
                            "/"
                        } else {
                            ""
                        };
                        format!("{}{ending}", p.display())
                    })
                    .collect());
            }
            _ => return Err(Without::Unknown),
        }
        if out.len() > MAX_VALUES {
            return Err(Without::Unknown);
        }
        Ok(out.into_iter().map(|p| p.display().to_string()).collect())
    }
}

fn attribute<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name().eq_ignore_ascii_case(name))
        .map(|a| a.value())
        .filter(|v| !v.trim().is_empty())
}

fn text_of(file: &Path) -> Result<String, ProviderError> {
    read_small(file, MAX_FILE).ok_or_else(|| {
        refuse(format!(
            "{} decides how the project is built and cannot be read",
            file.display()
        ))
    })
}

/// `None`: the file is not XML at all (a tool, a text).
fn xml<'a>(file: &Path, text: &'a str) -> Result<Option<roxmltree::Document<'a>>, ProviderError> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with('<') {
        return Ok(None);
    }
    parse_xml(text).map(Some).map_err(|why| {
        refuse(format!(
            "{} decides how the project is built and cannot be read: {why}",
            file.display()
        ))
    })
}

fn add(definition: &mut BuildDefinition, path: PathBuf) -> Result<(), ProviderError> {
    if path.is_file() {
        definition.add(path)?;
    } else if !path.exists() && !in_output(&path) {
        definition.absent.insert(path);
    }
    Ok(())
}

/// Whether `path` names several files. The `?` of Windows' long form is no
/// pattern.
fn is_pattern(path: &str) -> bool {
    path.strip_prefix(r"\\?\")
        .unwrap_or(path)
        .contains(['*', '?'])
}

/// One file, or all that a pattern in the last part of the path names.
fn import(definition: &mut BuildDefinition, base: &Path, value: &str) -> Result<(), ProviderError> {
    let path = at(base, value);
    // Nothing: the property is empty.
    if value.trim().is_empty() || path == base {
        return Ok(());
    }
    if !is_pattern(value) {
        // What a build made is another part of it.
        if in_output(&path) && !path.to_string_lossy().to_lowercase().contains(".nuget.g.") {
            return Ok(());
        }
        return add(definition, path);
    }
    let unclear = || {
        refuse(format!(
            "the build imports `{value}`, which Sorite cannot work out"
        ))
    };
    let folder = path.parent().ok_or_else(unclear)?;
    if is_pattern(&folder.to_string_lossy()) {
        return Err(unclear());
    }
    let pattern = path.file_name().unwrap_or_default().to_string_lossy();
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name: Vec<char> = entry
            .file_name()
            .to_string_lossy()
            .to_lowercase()
            .chars()
            .collect();
        if matches(&pattern, &name) && entry.path().is_file() {
            definition.add(entry.path())?;
        }
    }
    Ok(())
}

fn matches(pattern: &[char], name: &[char]) -> bool {
    // The last `*`, and how much of the name it stands for.
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p, n));
            p += 1;
        } else if pattern.get(p).is_some_and(|c| *c == '?' || *c == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            p = at + 1;
            n = from + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// The place of the `)` that closes the `(` at `open`.
fn closing(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    let mut quote = None;
    for (at, c) in text[open..].char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            // `$(…)` counts inside a text too, and closes within it.
            (_, '(') => depth += 1,
            (_, ')') => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + at);
                }
            }
            (None, '\'' | '`') => quote = Some(c),
            _ => {}
        }
    }
    None
}

/// The arguments of a function.
fn split(text: &str) -> Vec<&str> {
    let (mut depth, mut start) = (0, 0);
    let mut out = Vec::new();
    for (at, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if !text[start..].trim().is_empty() {
        out.push(&text[start..]);
    }
    out
}

/// `%2A` and the like.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let code = rest
            .get(at + 1..at + 3)
            .and_then(|c| u8::from_str_radix(c, 16).ok())
            .filter(u8::is_ascii);
        match code {
            Some(code) => {
                out.push(char::from(code));
                rest = &rest[at + 3..];
            }
            None => {
                out.push('%');
                rest = &rest[at + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verbatim_path_is_worked_out_by_name() {
        for (path, is) in [
            (
                r"\\?\C:\w\obj/../../packages/a.props",
                r"\\?\C:\packages\a.props",
            ),
            (
                r"\\?\C:\w\App/..\..\Common\one.any",
                r"\\?\C:\Common\one.any",
            ),
            (r"\\?\C:\w\.\a//b", r"\\?\C:\w\a\b"),
            (r"\\?\C:\..\..", r"\\?\C:\"),
        ] {
            assert_eq!(verbatim(path).as_deref(), Some(is), "{path}");
        }
        assert_eq!(verbatim(r"C:\w\a"), None);
        assert!(!is_pattern(r"\\?\C:\w\a.props"));
        assert!(is_pattern(r"\\?\C:\w\*.props") && is_pattern("a?.props"));
    }

    struct Case {
        _dir: tempfile::TempDir,
        base: PathBuf,
    }

    impl Case {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().canonicalize().unwrap();
            for (rel, text) in files {
                let path = base.join(rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            Self { _dir: dir, base }
        }

        /// What a run of the project in `w` depends on.
        fn found(&self) -> Result<BTreeSet<String>, String> {
            let root = self.base.join("w");
            let mut definition = BuildDefinition::default();
            crate::testing::build_files(&root, &BuildVariables(&|_| None), &mut definition)
                .map_err(|e| e.to_string())?;
            Ok(definition
                .files
                .iter()
                .filter_map(|f| f.strip_prefix(&self.base).ok())
                .map(|f| f.to_string_lossy().replace('\\', "/"))
                .collect())
        }

        fn has(&self, files: &[&str]) {
            let found = self.found().unwrap();
            for file in files {
                assert!(found.contains(*file), "{file}: {found:?}");
            }
        }
    }

    #[test]
    fn build_files_in_folders_called_build_count_and_output_does_not() {
        let c = Case::new(&[
            ("w/App.csproj", "<Project/>"),
            ("w/build/common.targets", "<Project/>"),
            ("w/out/more.props", "<Project/>"),
            ("w/target/Lib/Lib.csproj", "<Project/>"),
            ("w/tools/bin/kept.props", "<Project/>"),
            ("w/obj/App.csproj.nuget.g.targets", "<Project/>"),
            ("w/obj/other.props", "<Project/>"),
            ("w/bin/Debug/copied.props", "<Project/>"),
        ]);
        c.has(&[
            "w/build/common.targets",
            "w/out/more.props",
            "w/target/Lib/Lib.csproj",
            "w/tools/bin/kept.props",
            "w/obj/App.csproj.nuget.g.targets",
        ]);
        let found = c.found().unwrap();
        assert!(!found.contains("w/obj/other.props"), "{found:?}");
        assert!(!found.contains("w/bin/Debug/copied.props"), "{found:?}");
    }

    #[test]
    fn projects_and_imports_elsewhere_are_followed() {
        let c = Case::new(&[
            (
                "w/App/App.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><Common>$(MSBuildThisFileDirectory)..\..\Common\</Common></PropertyGroup>
  <Import Project="$(Common)one.any" />
  <Import Project="..\..\eng\*.props" Condition="Exists('x')" />
  <Import Project="Sdk.props" Sdk="Microsoft.NET.Sdk" />
  <Import Project="$(MSBuildExtensionsPath)\Microsoft\x.targets" />
  <ItemGroup><ProjectReference Include="..\..\Shared\Shared.csproj" /></ItemGroup>
  <UsingTask TaskName="T" AssemblyFile="$(MSBuildProjectDirectory)/../../tasks/t.dll" />
  <Target Name="G"><Exec Command="sh &quot;$(MSBuildThisFileDirectory)gen.sh&quot; a" /></Target>
</Project>"#,
            ),
            ("w/App/gen.sh", "true"),
            (
                "Common/one.any",
                r#"<Project><Import Project="two.any"/></Project>"#,
            ),
            ("Common/two.any", "<Project/>"),
            ("eng/a.props", "<Project/>"),
            ("tasks/t.dll", "MZ"),
            (
                "Shared/Shared.csproj",
                r#"<Project><Import Project="$([MSBuild]::GetPathOfFileAbove('repo.targets', '$(MSBuildThisFileDirectory)../'))" /></Project>"#,
            ),
            ("Shared/Directory.Build.targets", "<Project/>"),
            ("Shared/obj/Shared.csproj.nuget.g.props", "<Project/>"),
            ("repo.targets", "<Project/>"),
        ]);
        c.has(&[
            "w/App/gen.sh",
            "Common/one.any",
            "Common/two.any",
            "eng/a.props",
            "tasks/t.dll",
            "Shared/Shared.csproj",
            "Shared/Directory.Build.targets",
            "Shared/obj/Shared.csproj.nuget.g.props",
            "repo.targets",
        ]);
    }

    #[test]
    fn files_msbuild_imports_by_itself_are_found() {
        let c = Case::new(&[
            ("Directory.Solution.targets", "<Project/>"),
            (
                "w/App.slnf",
                r#"{"solution": {"path": "..\\other\\All.sln"}}"#,
            ),
            ("other/All.sln", ""),
            ("w/App.csproj", "<Project/>"),
            (
                "w/App.csproj.user",
                r#"<Project><Import Project="../x.targets" /></Project>"#,
            ),
            ("x.targets", "<Project/>"),
            ("w/obj/App.csproj.more.targets", "<Project/>"),
        ]);
        c.has(&[
            "Directory.Solution.targets",
            "other/All.sln",
            "w/App.csproj.user",
            "x.targets",
            "w/obj/App.csproj.more.targets",
        ]);
    }

    #[test]
    fn an_import_that_is_unclear_is_known_by_its_whole_end() {
        let project = r#"<Project><Import Project="$(Weird)/eng/common.targets" /></Project>"#;
        let c = Case::new(&[
            ("w/App.csproj", project),
            ("w/eng/common.targets", "<Project/>"),
        ]);
        c.has(&["w/eng/common.targets"]);
        let c = Case::new(&[
            ("w/App.csproj", project),
            ("w/other/common.targets", "<Project/>"),
        ]);
        assert!(c.found().unwrap_err().contains("cannot work out"));
    }

    #[test]
    fn a_package_s_own_file_is_compared_and_not_followed() {
        let c = Case::new(&[
            ("w/App.csproj", "<Project/>"),
            (
                "w/obj/App.csproj.nuget.g.props",
                r#"<Project>
  <PropertyGroup><NuGetPackageRoot>$(MSBuildThisFileDirectory)../../packages/</NuGetPackageRoot></PropertyGroup>
  <Import Project="$(NuGetPackageRoot)lib/1.0/build/lib.props" />
</Project>"#,
            ),
            (
                "packages/lib/1.0/build/lib.props",
                r#"<Project><Import Project="$(_Lib_Chosen)" /></Project>"#,
            ),
        ]);
        c.has(&["packages/lib/1.0/build/lib.props"]);
        // Nor can a build file name a folder outside as one.
        let c = Case::new(&[
            (
                "w/App.csproj",
                r#"<Project>
  <PropertyGroup><NuGetPackageRoot>$(MSBuildThisFileDirectory)../eng/</NuGetPackageRoot></PropertyGroup>
  <Import Project="../eng/a.targets" />
</Project>"#,
            ),
            (
                "eng/a.targets",
                r#"<Project><Import Project="b.targets" /></Project>"#,
            ),
            ("eng/b.targets", "<Project/>"),
        ]);
        c.has(&["eng/a.targets", "eng/b.targets"]);
        // The project cannot call its own files a package.
        let c = Case::new(&[
            (
                "w/App.csproj",
                r#"<Project>
  <PropertyGroup><NuGetPackageRoot>$(MSBuildThisFileDirectory)eng/</NuGetPackageRoot></PropertyGroup>
  <Import Project="eng/own.props" />
</Project>"#,
            ),
            (
                "w/eng/own.props",
                r#"<Project><Import Project="$(Elsewhere)" /></Project>"#,
            ),
        ]);
        assert!(c.found().unwrap_err().contains("cannot work out"));
    }

    #[test]
    fn only_nugets_own_files_say_where_packages_are() {
        let lib = (
            "eng/lib/lib.props",
            r#"<Project><Import Project="$(_Lib_Chosen)" /></Project>"#,
        );
        // Another file of `obj`.
        let c = Case::new(&[
            (
                "w/App.csproj",
                r#"<Project><Import Project="../eng/lib/lib.props" /></Project>"#,
            ),
            (
                "w/obj/App.csproj.mine.props",
                "<Project><PropertyGroup><NuGetPackageRoot>$(MSBuildThisFileDirectory)../../eng/</NuGetPackageRoot></PropertyGroup></Project>",
            ),
            lib,
        ]);
        assert!(c.found().unwrap_err().contains("cannot work out"));
        // A build file that sets what NuGet's file refers to.
        let c = Case::new(&[
            (
                "w/App.csproj",
                r#"<Project>
  <PropertyGroup><UserProfile>$(MSBuildThisFileDirectory)..</UserProfile></PropertyGroup>
  <Import Project="../eng/lib/lib.props" />
</Project>"#,
            ),
            (
                "w/obj/App.csproj.nuget.g.props",
                "<Project><PropertyGroup><NuGetPackageRoot>$(UserProfile)/eng/</NuGetPackageRoot></PropertyGroup></Project>",
            ),
            lib,
        ]);
        assert!(c.found().unwrap_err().contains("cannot work out"));
    }

    #[test]
    fn a_folder_called_bin_is_output_only_beside_a_project() {
        let import = r#"<Project><Import Project="../eng/a.targets" /></Project>"#;
        for work in ["bin/w", "obj/w"] {
            let project = format!("{work}/App.csproj");
            let beside = format!("{}/eng/a.targets", &work[..3]);
            let c = Case::new(&[(&project, import), (&beside, "<Project/>")]);
            let mut definition = BuildDefinition::default();
            crate::testing::build_files(
                &c.base.join(work),
                &BuildVariables(&|_| None),
                &mut definition,
            )
            .unwrap();
            assert!(definition.files.contains(&c.base.join(&beside)), "{work}");
        }
        // One with files somebody wrote, and the output of a project.
        let c = Case::new(&[
            (
                "w/App.csproj",
                r#"<Project><Import Project="../eng/bin/a.targets" /><Import Project="../Lib/bin/b.targets" /></Project>"#,
            ),
            ("eng/bin/a.targets", "<Project/>"),
            ("Lib/Lib.csproj", "<Project/>"),
            ("Lib/bin/b.targets", "<Project/>"),
        ]);
        c.has(&["eng/bin/a.targets"]);
        assert!(!c.found().unwrap().contains("Lib/bin/b.targets"));
    }

    #[test]
    fn a_path_that_is_worked_out_by_a_function_is_found() {
        let c = Case::new(&[
            (
                "w/App.csproj",
                r#"<Project><Import Project="$([MSBuild]::NormalizePath('$(MSBuildThisFileDirectory)', '..', 'eng/a.targets'))" /></Project>"#,
            ),
            ("eng/a.targets", "<Project/>"),
        ]);
        c.has(&["eng/a.targets"]);
    }

    /// NuGet on Windows names its folder by `$(UserProfile)` (CI 51934386120).
    #[test]
    fn a_variable_is_found_in_any_case() {
        let c = Case::new(&[
            ("w/App.csproj", "<Project/>"),
            (
                "w/obj/App.csproj.nuget.g.props",
                r#"<Project>
  <PropertyGroup><NuGetPackageRoot Condition=" '$(NuGetPackageRoot)' == '' ">$(UserProfile)/packages/</NuGetPackageRoot></PropertyGroup>
  <Import Project="$(NuGetPackageRoot)lib/1.0/build/lib.props" />
</Project>"#,
            ),
            (
                "packages/lib/1.0/build/lib.props",
                r#"<Project><Import Project="$(_Lib_Chosen)" /></Project>"#,
            ),
        ]);
        assert!(c.found().unwrap_err().contains("cannot work out"));
        let home = c.base.display().to_string();
        let mut definition = BuildDefinition::default();
        crate::testing::build_files(
            &c.base.join("w"),
            &BuildVariables(&|name| (name == "USERPROFILE").then(|| home.clone())),
            &mut definition,
        )
        .unwrap();
        let props = c.base.join("packages/lib/1.0/build/lib.props");
        assert!(definition.files.contains(&props), "{definition:?}");
    }

    #[test]
    fn solutions_and_answer_files_lead_to_more() {
        let c = Case::new(&[
            (
                "w/All.sln",
                "Project(\"{FAE0}\") = \"Lib\", \"..\\Lib\\Lib.csproj\", \"{1}\"\nEndProject\n",
            ),
            (
                "w/All.slnx",
                r#"<Solution><Project Path="../Other/Other.csproj" /></Solution>"#,
            ),
            ("w/Directory.Build.rsp", "-m\n@../more.rsp\n"),
            ("Lib/Lib.csproj", "<Project/>"),
            ("Other/Other.csproj", "<Project/>"),
            ("more.rsp", "-v:q"),
        ]);
        c.has(&["Lib/Lib.csproj", "Other/Other.csproj", "more.rsp"]);
    }

    #[test]
    fn an_import_that_cannot_be_worked_out_refuses() {
        for import in [
            "$(SetSomewhere)/x.targets",
            "$([System.String]::Concat('a','b'))",
            "../**/x.targets",
        ] {
            let c = Case::new(&[(
                "w/App.csproj",
                &format!(r#"<Project><Import Project="{import}" /></Project>"#),
            )]);
            let why = c.found().unwrap_err();
            assert!(why.contains("cannot work out"), "{import}: {why}");
        }
        // It is the one that is compared.
        let c = Case::new(&[
            (
                "w/App.csproj",
                r#"<Project><Import Project="$(RepoRoot)eng/x.targets" /></Project>"#,
            ),
            ("w/eng/x.targets", "<Project/>"),
        ]);
        c.has(&["w/eng/x.targets"]);
        let c = Case::new(&[("w/App.csproj", "<Project><Import")]);
        assert!(c.found().unwrap_err().contains("cannot be read"));
    }

    #[test]
    fn a_file_that_would_be_imported_and_is_not_there_is_remembered() {
        let c = Case::new(&[(
            "w/App.csproj",
            r#"<Project><Import Project="../local.props" Condition="Exists('../local.props')" /></Project>"#,
        )]);
        let mut definition = BuildDefinition::default();
        crate::testing::build_files(
            &c.base.join("w"),
            &BuildVariables(&|_| None),
            &mut definition,
        )
        .unwrap();
        assert!(definition.absent.contains(&c.base.join("local.props")));
    }

    #[test]
    fn patterns() {
        let chars = |t: &str| t.chars().collect::<Vec<_>>();
        for (pattern, name, fits) in [
            ("*.props", "a.props", true),
            ("*.props", "a.targets", false),
            ("a?c*", "abcd", true),
            ("*a*b", "xayb", true),
            ("*a*b", "xay", false),
        ] {
            assert_eq!(
                matches(&chars(pattern), &chars(name)),
                fits,
                "{pattern} {name}"
            );
        }
    }
}
