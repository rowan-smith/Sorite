//! Extension profiles (P4-035, ADR 0114): named sets of extensions for a
//! kind of project, and the facts that say a project is of that kind.
//!
//! A profile is data. It never installs, enables or starts anything, and
//! it is not a dependency: a person reviews it and turns extensions on
//! themselves. Detection reads facts the host already has
//! ([`ProjectFacts`]), with bounded any/all conditions and no expressions.
//! Something the host could not read is *unknown*, never "absent".
//!
//! Text from outside Sorite (a person's own profile files, a repository's
//! advice file) is parsed by the same strict, bounded reader: unknown keys
//! are refused, and a file can only name extensions, not describe them as
//! trusted or change what they may do.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use ide_contracts::ExtensionId;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use crate::activation::name_matches;

/// The profile file format this build reads.
pub const PROFILES_FORMAT: u32 = 1;
/// Largest profile or advice file read.
pub const MAX_PROFILES_BYTES: usize = 256 * 1024;
/// Profiles in one file, and in a catalogue.
pub const MAX_PROFILES: usize = 256;
/// Extensions one profile names, over its three lists.
pub const MAX_PROFILE_EXTENSIONS: usize = 64;
/// Conditions in one `any` or `all`.
pub const MAX_CONDITIONS: usize = 32;
/// Profiles one profile includes directly.
pub const MAX_INCLUDES: usize = 16;
/// How deep includes may nest.
pub const MAX_INCLUDE_DEPTH: usize = 8;
/// Longest name, purpose, reason or condition value.
pub const MAX_PROFILE_TEXT: usize = 512;

/// The catalogue that ships with Sorite.
const BUNDLED: &str = include_str!("../../../extensions/profiles.toml");

/// What a profile is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProfileKind {
    Language,
    BuildSystem,
    Framework,
    Dependency,
    Ecosystem,
    Infrastructure,
    Workflow,
    /// A person's own set.
    User,
}

impl ProfileKind {
    pub const ALL: [ProfileKind; 8] = [
        Self::Language,
        Self::BuildSystem,
        Self::Framework,
        Self::Dependency,
        Self::Ecosystem,
        Self::Infrastructure,
        Self::Workflow,
        Self::User,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Language => "Language",
            Self::BuildSystem => "Build system",
            Self::Framework => "Framework",
            Self::Dependency => "Dependency",
            Self::Ecosystem => "Ecosystem",
            Self::Infrastructure => "Infrastructure",
            Self::Workflow => "Workflow",
            Self::User => "Your profile",
        }
    }
}

/// How much a profile wants an extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// A companion some people like. Listed, never suggested.
    Optional,
    /// Worth turning on for this kind of project.
    Recommended,
    /// What makes Sorite understand the project at all.
    Baseline,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Self::Optional => "Optional",
            Self::Recommended => "Recommended",
            Self::Baseline => "Needed for support",
        }
    }
}

/// An extension a profile names, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// One fact a condition asks for. Exactly one of `language`, `framework`,
/// `dependency` and `file` is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Condition {
    /// The project's language id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// A framework module's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub framework: Option<String>,
    /// A package the project uses directly, by its ecosystem's name; a
    /// trailing `*` matches any ending.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dependency: Option<String>,
    /// A file or folder at the workspace folder or the project's root (`*`
    /// matches any run of characters in the last name). Names alone are
    /// weak evidence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Only for `dependency`: the project language whose packages count.
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    pub language_of: Option<String>,
    /// Only for `framework` and `dependency`: the versions it applies to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl Condition {
    /// As documentation and the review show it.
    pub fn describe(&self) -> String {
        let version = self
            .version
            .as_ref()
            .map(|v| format!(" {v}"))
            .unwrap_or_default();
        match (
            &self.language,
            &self.framework,
            &self.dependency,
            &self.file,
        ) {
            (Some(l), ..) => format!("a {l} project"),
            (_, Some(f), ..) => format!("the framework {f}{version}"),
            (_, _, Some(d), _) => format!("the package {d}{version}"),
            (_, _, _, Some(f)) => format!("a file named {f}"),
            _ => String::new(),
        }
    }
}

/// When a profile fits a project: every `all` and, if there are any, one
/// `any`. Without conditions it is only ever chosen by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct When {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<Condition>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<Condition>,
}

impl When {
    pub fn is_empty(&self) -> bool {
        self.any.is_empty() && self.all.is_empty()
    }

    pub fn conditions(&self) -> impl Iterator<Item = &Condition> {
        self.all.iter().chain(&self.any)
    }
}

/// A profile as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionProfile {
    pub id: String,
    pub name: String,
    pub kind: ProfileKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub purpose: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<String>,
    #[serde(default, skip_serializing_if = "When::is_empty")]
    pub when: When,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub baseline: Vec<Choice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recommended: Vec<Choice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional: Vec<Choice>,
}

impl ExtensionProfile {
    /// Every extension it names itself, with its level.
    pub fn choices(&self) -> impl Iterator<Item = (Level, &Choice)> {
        self.baseline
            .iter()
            .map(|c| (Level::Baseline, c))
            .chain(self.recommended.iter().map(|c| (Level::Recommended, c)))
            .chain(self.optional.iter().map(|c| (Level::Optional, c)))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileFile {
    format: u32,
    #[serde(default, rename = "profile")]
    profiles: Vec<ExtensionProfile>,
}

/// Why a profile or advice file was not used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileProblem {
    /// The profile it is about, when it is one profile's.
    pub profile: Option<String>,
    pub message: String,
}

impl fmt::Display for ProfileProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.profile {
            Some(id) => write!(f, "profile `{id}`: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

fn problem(message: impl Into<String>) -> ProfileProblem {
    ProfileProblem {
        profile: None,
        message: message.into(),
    }
}

/// The format before anything else, so a newer file is named as such.
fn check_format(text: &str) -> Result<(), ProfileProblem> {
    #[derive(Deserialize)]
    struct Head {
        format: Option<u32>,
    }
    if text.len() > MAX_PROFILES_BYTES {
        return Err(problem(format!(
            "larger than {} KiB",
            MAX_PROFILES_BYTES / 1024
        )));
    }
    let head: Head = toml::from_str(text).map_err(|e| problem(e.message()))?;
    match head.format {
        Some(PROFILES_FORMAT) => Ok(()),
        Some(other) => Err(problem(format!(
            "format {other} is not one this build reads ({PROFILES_FORMAT})"
        ))),
        None => Err(problem("`format` is missing")),
    }
}

/// Read a profile file. Every problem is one refusal for the whole file:
/// a file is used as written or not at all.
pub fn parse_profiles(text: &str) -> Result<Vec<ExtensionProfile>, ProfileProblem> {
    check_format(text)?;
    let file: ProfileFile = toml::from_str(text).map_err(|e| problem(e.message()))?;
    if file.profiles.len() > MAX_PROFILES {
        return Err(problem(format!("more than {MAX_PROFILES} profiles")));
    }
    let mut seen = BTreeSet::new();
    for profile in &file.profiles {
        check_profile(profile).map_err(|message| ProfileProblem {
            profile: Some(profile.id.chars().take(80).collect()),
            message,
        })?;
        if !seen.insert(profile.id.as_str()) {
            return Err(ProfileProblem {
                profile: Some(profile.id.clone()),
                message: "listed twice".into(),
            });
        }
    }
    Ok(file.profiles)
}

/// A profile file with `profiles`, as [`parse_profiles`] reads it.
pub fn write_profiles(profiles: &[ExtensionProfile]) -> Result<String, String> {
    let text = toml::to_string_pretty(&ProfileFile {
        format: PROFILES_FORMAT,
        profiles: profiles.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    parse_profiles(&text).map_err(|e| e.to_string())?;
    Ok(text)
}

fn check_text(what: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_PROFILE_TEXT {
        return Err(format!("{what} is longer than {MAX_PROFILE_TEXT} bytes"));
    }
    if text.chars().any(char::is_control) {
        return Err(format!("{what} has control characters"));
    }
    Ok(())
}

fn check_id(what: &str, id: &str) -> Result<(), String> {
    ExtensionId::parse(id)
        .map(|_| ())
        .map_err(|e| format!("{what} `{}`: {e}", id.chars().take(80).collect::<String>()))
}

fn check_profile(profile: &ExtensionProfile) -> Result<(), String> {
    check_id("the id", &profile.id)?;
    check_text("the name", &profile.name)?;
    check_text("the purpose", &profile.purpose)?;
    if profile.name.trim().is_empty() {
        return Err("the name is empty".into());
    }
    if profile.includes.len() > MAX_INCLUDES {
        return Err(format!("includes more than {MAX_INCLUDES} profiles"));
    }
    for id in &profile.includes {
        check_id("the included profile", id)?;
    }
    if profile.choices().count() > MAX_PROFILE_EXTENSIONS {
        return Err(format!(
            "names more than {MAX_PROFILE_EXTENSIONS} extensions"
        ));
    }
    let mut seen = BTreeSet::new();
    for (_, choice) in profile.choices() {
        check_id("the extension", &choice.id)?;
        check_text("a reason", &choice.reason)?;
        if !seen.insert(choice.id.as_str()) {
            return Err(format!("names `{}` twice", choice.id));
        }
    }
    for list in [&profile.when.any, &profile.when.all] {
        if list.len() > MAX_CONDITIONS {
            return Err(format!("has more than {MAX_CONDITIONS} conditions"));
        }
        for condition in list {
            check_condition(condition)?;
        }
    }
    Ok(())
}

fn check_condition(c: &Condition) -> Result<(), String> {
    let facts = [&c.language, &c.framework, &c.dependency, &c.file];
    let set: Vec<&String> = facts.into_iter().flatten().collect();
    let [value] = set[..] else {
        return Err(
            "a condition needs exactly one of language, framework, dependency and file".into(),
        );
    };
    check_text("a condition", value)?;
    if value.trim().is_empty() || value.as_str() == "*" {
        return Err("a condition is empty".into());
    }
    if let Some(dependency) = &c.dependency
        && dependency.trim_end_matches('*').contains('*')
    {
        return Err("`*` is only allowed at the end of a package name".into());
    }
    if c.language_of.is_some() && c.dependency.is_none() {
        return Err("`in` belongs to a dependency condition".into());
    }
    if let Some(version) = &c.version {
        if c.dependency.is_none() && c.framework.is_none() {
            return Err("`version` belongs to a dependency or framework condition".into());
        }
        VersionReq::parse(version).map_err(|e| format!("the version `{version}`: {e}"))?;
    }
    if let Some(file) = &c.file {
        let plain = !file.starts_with('/')
            && !file.contains(['\\', ':'])
            && file
                .split('/')
                .all(|s| !s.is_empty() && s != "." && s != "..");
        let folders = file.rsplit_once('/').map_or("", |(parent, _)| parent);
        if !plain || folders.contains('*') || file.matches('/').count() > 3 {
            return Err(format!("the file `{file}` is not a name below the folder"));
        }
    }
    Ok(())
}

/// A repository's advice (`.sorite/extensions.toml`): names only. It is
/// shown as the repository's, and decides nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryAdvice {
    pub format: u32,
    /// Profiles that fit this repository.
    #[serde(default)]
    pub profiles: Vec<String>,
    /// Extensions its authors recommend.
    #[serde(default)]
    pub recommend: Vec<String>,
    /// Extensions not to suggest here.
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// Read a repository's advice file.
pub fn parse_advice(text: &str) -> Result<RepositoryAdvice, ProfileProblem> {
    check_format(text)?;
    let advice: RepositoryAdvice = toml::from_str(text).map_err(|e| problem(e.message()))?;
    for (what, list) in [
        ("the profile", &advice.profiles),
        ("the extension", &advice.recommend),
        ("the extension", &advice.exclude),
    ] {
        if list.len() > MAX_PROFILE_EXTENSIONS {
            return Err(problem(format!(
                "a list has more than {MAX_PROFILE_EXTENSIONS} entries"
            )));
        }
        for id in list {
            check_id(what, id).map_err(problem)?;
        }
    }
    Ok(advice)
}

/// Where a profile came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileOrigin {
    Bundled,
    /// A file the person made or imported.
    User(String),
}

/// An extension of a composed profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub extension: String,
    pub level: Level,
    /// `(profile name, reason)` for each profile that names it.
    pub reasons: Vec<(String, String)>,
}

/// Every usable profile, by id.
#[derive(Debug, Clone, Default)]
pub struct Catalogue {
    profiles: Vec<(ExtensionProfile, ProfileOrigin)>,
    index: BTreeMap<String, usize>,
}

impl Catalogue {
    /// The catalogue that ships with Sorite.
    pub fn bundled() -> Self {
        let mut out = Self::default();
        let profiles = parse_profiles(BUNDLED).expect("the bundled profiles are valid");
        let problems = out.add(profiles, &ProfileOrigin::Bundled);
        assert!(problems.is_empty(), "bundled profiles: {problems:?}");
        out
    }

    /// Add the profiles of one file. A profile whose id is taken, whose
    /// includes are not known, or that includes itself is left out with a
    /// problem; the others stay.
    pub fn add(
        &mut self,
        profiles: Vec<ExtensionProfile>,
        origin: &ProfileOrigin,
    ) -> Vec<ProfileProblem> {
        let mut problems = Vec::new();
        let mut added = Vec::new();
        for profile in profiles {
            let refuse = |message: String| ProfileProblem {
                profile: Some(profile.id.clone()),
                message,
            };
            if self.index.contains_key(&profile.id) {
                problems.push(refuse("the id is already used".into()));
            } else if *origin != ProfileOrigin::Bundled && profile.id.starts_with("sorite.") {
                problems.push(refuse("`sorite.` ids belong to Sorite".into()));
            } else if self.profiles.len() >= MAX_PROFILES {
                problems.push(refuse(format!("more than {MAX_PROFILES} profiles")));
            } else {
                self.index.insert(profile.id.clone(), self.profiles.len());
                added.push(profile.id.clone());
                self.profiles.push((profile, origin.clone()));
            }
        }
        // Includes may point forward in the same file, so they are checked
        // once all are in. Leaving one out can break another that includes
        // it: repeat until nothing changes.
        loop {
            let broken: Vec<ProfileProblem> = added
                .iter()
                .filter(|id| self.index.contains_key(*id))
                .filter_map(|id| {
                    self.walk(id).err().map(|message| ProfileProblem {
                        profile: Some(id.clone()),
                        message,
                    })
                })
                .collect();
            if broken.is_empty() {
                return problems;
            }
            for b in &broken {
                let id = b.profile.as_deref().unwrap_or_default();
                self.profiles.retain(|(p, _)| p.id != id);
            }
            self.index = self
                .profiles
                .iter()
                .enumerate()
                .map(|(i, (p, _))| (p.id.clone(), i))
                .collect();
            problems.extend(broken);
        }
    }

    pub fn get(&self, id: &str) -> Option<&ExtensionProfile> {
        self.index.get(id).map(|i| &self.profiles[*i].0)
    }

    pub fn origin(&self, id: &str) -> Option<&ProfileOrigin> {
        self.index.get(id).map(|i| &self.profiles[*i].1)
    }

    /// Every profile in the order it was added.
    pub fn profiles(&self) -> impl Iterator<Item = &ExtensionProfile> {
        self.profiles.iter().map(|(p, _)| p)
    }

    /// `id` and everything it includes, itself first, each once, in the
    /// order written.
    fn walk(&self, id: &str) -> Result<Vec<&ExtensionProfile>, String> {
        fn visit<'a>(
            catalogue: &'a Catalogue,
            id: &str,
            path: &mut Vec<String>,
            out: &mut Vec<&'a ExtensionProfile>,
        ) -> Result<(), String> {
            if path.iter().any(|p| p == id) {
                return Err(format!("includes itself ({} > {id})", path.join(" > ")));
            }
            if path.len() > MAX_INCLUDE_DEPTH {
                return Err(format!("includes nest deeper than {MAX_INCLUDE_DEPTH}"));
            }
            let profile = catalogue
                .get(id)
                .ok_or_else(|| format!("includes `{id}`, which is not a known profile"))?;
            if out.iter().any(|p| p.id == profile.id) {
                return Ok(());
            }
            out.push(profile);
            path.push(id.to_owned());
            for include in &profile.includes {
                visit(catalogue, include, path, out)?;
            }
            path.pop();
            Ok(())
        }
        let mut out = Vec::new();
        visit(self, id, &mut Vec::new(), &mut out)?;
        Ok(out)
    }

    /// The extensions of the named profiles and what they include: each
    /// once, at the highest level any gives it, with every reason. The
    /// order is by level, then as first named, so the same input always
    /// gives the same list.
    pub fn compose<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Vec<Entry> {
        let mut entries: Vec<Entry> = Vec::new();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for id in ids {
            // Every kept profile walks (see `add`); an unknown id is none.
            for profile in self.walk(id).unwrap_or_default() {
                if !seen.insert(profile.id.as_str()) {
                    continue;
                }
                for (level, choice) in profile.choices() {
                    let reason = (profile.name.clone(), choice.reason.clone());
                    match entries.iter_mut().find(|e| e.extension == choice.id) {
                        Some(entry) => {
                            entry.level = entry.level.max(level);
                            entry.reasons.push(reason);
                        }
                        None => entries.push(Entry {
                            extension: choice.id.clone(),
                            level,
                            reasons: vec![reason],
                        }),
                    }
                }
            }
        }
        entries.sort_by_key(|e| std::cmp::Reverse(e.level));
        entries
    }

    /// Every file name a condition asks about: what the host looks for.
    pub fn file_names(&self) -> BTreeSet<String> {
        self.conditions().filter_map(|c| c.file.clone()).collect()
    }

    /// The project languages whose packages a condition asks about; `None`
    /// in the set means any.
    pub fn dependency_languages(&self) -> BTreeSet<Option<String>> {
        self.conditions()
            .filter(|c| c.dependency.is_some())
            .map(|c| c.language_of.clone())
            .collect()
    }

    fn conditions(&self) -> impl Iterator<Item = &Condition> {
        self.profiles.iter().flat_map(|(p, _)| p.when.conditions())
    }
}

/// How well a set of facts is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known<T> {
    /// Nothing is known, with why.
    Unknown(String),
    /// What was found, and why there may be more.
    Partial(T, String),
    All(T),
}

/// A framework or package a project uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedFact {
    /// The framework module's id, or the package's name.
    pub id: String,
    pub name: String,
    /// As the project says it; `None` when it does not say.
    pub version: Option<String>,
    /// What showed it, for the person.
    pub evidence: String,
}

/// What the host knows about one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFacts {
    /// Empty for a workspace folder itself.
    pub language: String,
    pub frameworks: Known<Vec<UsedFact>>,
    /// Frameworks the project may use, with what it would take to know.
    pub possible: BTreeMap<String, String>,
    pub packages: Known<Vec<UsedFact>>,
    /// The catalogue's file names that are there.
    pub files: BTreeSet<String>,
}

/// Whether a profile fits a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    Fits {
        evidence: Vec<String>,
        /// Only file names say so.
        weak: bool,
    },
    No,
    /// Something it asks about could not be read.
    Unknown(String),
}

/// The version `text` stands for: the leading numbers of what ecosystems
/// write (`v1.2`, `1.20.4-R0.1-SNAPSHOT`, `8.0.0-rc.1`). A pre-release
/// counts as its release.
pub fn loose_version(text: &str) -> Option<Version> {
    let text = text.trim().trim_start_matches(['v', 'V', '=']);
    let numbers: Vec<u64> = text
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .next()?
        .split('.')
        .take(3)
        .map_while(|n| n.parse().ok())
        .collect();
    let at = |i: usize| numbers.get(i).copied();
    Some(Version::new(at(0)?, at(1).unwrap_or(0), at(2).unwrap_or(0)))
}

enum Answer {
    Yes { evidence: String, weak: bool },
    No,
    Unknown(String),
}

fn used(facts: &Known<Vec<UsedFact>>, pattern: &str, version: Option<&str>) -> Answer {
    let (list, more) = match facts {
        Known::Unknown(why) => return Answer::Unknown(why.clone()),
        Known::Partial(list, why) => (list, Some(why)),
        Known::All(list) => (list, None),
    };
    let wanted = version.and_then(|v| VersionReq::parse(v).ok());
    let mut undecided = None;
    for fact in list.iter().filter(|f| {
        f.id.eq_ignore_ascii_case(pattern)
            || (pattern.ends_with('*')
                && name_matches(&pattern.to_lowercase(), &f.id.to_lowercase()))
    }) {
        let fits = match &wanted {
            None => Some(true),
            Some(wanted) => fact
                .version
                .as_deref()
                .and_then(loose_version)
                .map(|v| wanted.matches(&v)),
        };
        match fits {
            Some(true) => {
                return Answer::Yes {
                    evidence: fact.evidence.clone(),
                    weak: false,
                };
            }
            Some(false) => {}
            None => undecided = Some(format!("the version of {} is not known", fact.name)),
        }
    }
    match (undecided, more) {
        (Some(why), _) => Answer::Unknown(why),
        (None, Some(why)) => Answer::Unknown(why.clone()),
        (None, None) => Answer::No,
    }
}

fn check(condition: &Condition, facts: &ProjectFacts) -> Answer {
    let yes = |evidence: String, weak| Answer::Yes { evidence, weak };
    if let Some(language) = &condition.language {
        return if *language == facts.language {
            yes("its project files".into(), false)
        } else {
            Answer::No
        };
    }
    if let Some(file) = &condition.file {
        return if facts.files.contains(file) {
            yes(format!("a file named {file}"), true)
        } else {
            Answer::No
        };
    }
    let version = condition.version.as_deref();
    if let Some(framework) = &condition.framework {
        return match (
            used(&facts.frameworks, framework, version),
            facts.possible.get(framework),
        ) {
            (Answer::No, Some(why)) => Answer::Unknown(why.clone()),
            (answer, _) => answer,
        };
    }
    match &condition.dependency {
        Some(_)
            if condition
                .language_of
                .as_ref()
                .is_some_and(|l| *l != facts.language) =>
        {
            Answer::No
        }
        Some(dependency) => used(&facts.packages, dependency, version),
        None => Answer::No,
    }
}

/// Whether `profile` fits a project with `facts`. A profile without
/// conditions fits nothing by itself.
pub fn fit(profile: &ExtensionProfile, facts: &ProjectFacts) -> Fit {
    if profile.when.is_empty() {
        return Fit::No;
    }
    let mut evidence: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut unknown = None;
    for condition in &profile.when.all {
        match check(condition, facts) {
            Answer::Yes { evidence: e, weak } => {
                if weak { &mut names } else { &mut evidence }.push(e);
            }
            Answer::No => return Fit::No,
            Answer::Unknown(why) => unknown = Some(why),
        }
    }
    if let Some(why) = unknown {
        return Fit::Unknown(why);
    }
    if !profile.when.any.is_empty() {
        let mut found = false;
        for condition in &profile.when.any {
            match check(condition, facts) {
                Answer::Yes { evidence: e, weak } => {
                    found = true;
                    let list = if weak { &mut names } else { &mut evidence };
                    if !list.contains(&e) {
                        list.push(e);
                    }
                }
                Answer::No => {}
                Answer::Unknown(why) => unknown = Some(why),
            }
        }
        if !found {
            return unknown.map_or(Fit::No, Fit::Unknown);
        }
    }
    // File names add nothing to a fact that already says so.
    let weak = evidence.is_empty();
    Fit::Fits {
        evidence: if weak { names } else { evidence },
        weak,
    }
}
