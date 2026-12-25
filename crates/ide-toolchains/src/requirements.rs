//! Requirements and resolution (Phase 3 task 013B).
//!
//! A [`Requirement`] says which tool a project, or an IDE-side service,
//! needs and which versions fit. Ecosystems read them from their own
//! files (`global.json`, `.nvmrc`, `rust-toolchain.toml`…) and express
//! them with the generic [`Constraint`] operators here; this crate knows
//! no file format. [`resolve`] is a pure function of the requirement,
//! the installed [`Snapshot`] and the user's selection: it runs nothing,
//! reads nothing, and always explains its answer.
//!
//! Roles keep services apart from projects: a language server that needs
//! a newer runtime gets it in its own process environment
//! ([`service_environment`]), and the project keeps the SDK its files
//! ask for.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Arch, Installation, Origin, Snapshot, compare_versions};

/// Longest requirement text kept as written.
pub const MAX_SOURCE_TEXT: usize = 200;
/// Candidates listed when nothing fits.
pub const MAX_NEAREST: usize = 3;

/// Who needs the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// Builds, runs, tests and debugs the user's code.
    Project,
    /// Runs an IDE-side tool (a language server, a debug adapter).
    Service,
}

/// One comparison against a version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// Every component given matches (`3.12` matches `3.12.4`).
    Prefix,
    /// Not [`Op::Prefix`].
    NotPrefix,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparator {
    pub op: Op,
    pub version: String,
}

impl Comparator {
    pub fn new(op: Op, version: impl Into<String>) -> Self {
        Self {
            op,
            version: version.into(),
        }
    }

    fn matches(&self, version: &str) -> bool {
        let ord = compare_versions(Some(version), Some(&self.version));
        match self.op {
            Op::Eq => ord == Ordering::Equal,
            Op::Ne => ord != Ordering::Equal,
            Op::Lt => ord == Ordering::Less,
            Op::Le => ord != Ordering::Greater,
            Op::Gt => ord == Ordering::Greater,
            Op::Ge => ord != Ordering::Less,
            Op::Prefix => has_prefix(version, &self.version),
            Op::NotPrefix => !has_prefix(version, &self.version),
        }
    }

    fn describe(&self) -> String {
        let op = match self.op {
            Op::Eq => "=",
            Op::Ne => "≠",
            Op::Lt => "<",
            Op::Le => "≤",
            Op::Gt => ">",
            Op::Ge => "≥",
            Op::Prefix => return format!("{}.x", self.version),
            Op::NotPrefix => return format!("not {}.x", self.version),
        };
        format!("{op} {}", self.version)
    }
}

/// .NET-style roll-forward from a minimum version (the policy names are
/// the documented `rollForward` values).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RollForward {
    Disable,
    Patch,
    LatestPatch,
    Feature,
    LatestFeature,
    Minor,
    LatestMinor,
    Major,
    LatestMajor,
}

impl RollForward {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "disable" => Self::Disable,
            "patch" => Self::Patch,
            "latestPatch" => Self::LatestPatch,
            "feature" => Self::Feature,
            "latestFeature" => Self::LatestFeature,
            "minor" => Self::Minor,
            "latestMinor" => Self::LatestMinor,
            "major" => Self::Major,
            "latestMajor" => Self::LatestMajor,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Disable => "disable",
            Self::Patch => "patch",
            Self::LatestPatch => "latestPatch",
            Self::Feature => "feature",
            Self::LatestFeature => "latestFeature",
            Self::Minor => "minor",
            Self::LatestMinor => "latestMinor",
            Self::Major => "major",
            Self::LatestMajor => "latestMajor",
        }
    }
}

/// Which versions fit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Constraint {
    /// Any version (the file names the tool, not a version).
    Any,
    /// Exactly this version.
    Exact(String),
    /// Every component given matches (`3.12`, `20`).
    Prefix(String),
    /// Any of the alternatives; each alternative needs all its
    /// comparators.
    Range(Vec<Vec<Comparator>>),
    /// A named release line (`stable`, `nightly`), matched against the
    /// installation's folder name.
    Channel(String),
    /// At least `version`, rolled forward by `policy`. `band` divides the
    /// third component into feature bands (100 for .NET SDKs, else 1).
    RollForward {
        version: String,
        policy: RollForward,
        allow_prerelease: bool,
        band: u64,
    },
    /// Declared, but not decidable without evaluating something (a
    /// conditional MSBuild property, an alias that needs release data).
    Unresolved(String),
}

impl Constraint {
    /// The constraint in words.
    pub fn describe(&self) -> String {
        match self {
            Self::Any => "any version".into(),
            Self::Exact(v) => format!("exactly {v}"),
            Self::Prefix(v) => format!("{v}.x"),
            Self::Range(alternatives) => alternatives
                .iter()
                .map(|all| {
                    all.iter()
                        .map(Comparator::describe)
                        .collect::<Vec<_>>()
                        .join(" and ")
                })
                .collect::<Vec<_>>()
                .join(", or "),
            Self::Channel(c) => format!("the {c} channel"),
            Self::RollForward {
                version,
                policy,
                allow_prerelease,
                ..
            } => format!(
                "{version} or later by rollForward {}{}",
                policy.name(),
                if *allow_prerelease {
                    ""
                } else {
                    ", releases only"
                }
            ),
            Self::Unresolved(why) => format!("not decidable here ({why})"),
        }
    }

    /// Whether `version` fits, ignoring roll-forward's choice among the
    /// fitting ones.
    pub fn admits(&self, version: Option<&str>) -> bool {
        match (self, version) {
            (Self::Any, _) => true,
            (Self::Unresolved(_) | Self::Channel(_), _) | (_, None) => false,
            (Self::Exact(want), Some(v)) => {
                compare_versions(Some(v), Some(want)) == Ordering::Equal
            }
            (Self::Prefix(want), Some(v)) => has_prefix(v, want),
            (Self::Range(alternatives), Some(v)) => alternatives
                .iter()
                .any(|all| all.iter().all(|c| c.matches(v))),
            (
                Self::RollForward {
                    version: want,
                    policy,
                    allow_prerelease,
                    band,
                },
                Some(v),
            ) => {
                if !allow_prerelease && is_prerelease(v) {
                    return false;
                }
                let (have, want) = (numbers(v), numbers(want));
                if compare_numbers(&have, &want) == Ordering::Less {
                    return false;
                }
                let line = |n: &[u64]| line_of(n, *band);
                match policy {
                    RollForward::Disable => have == want,
                    RollForward::Patch | RollForward::LatestPatch => line(&have) == line(&want),
                    RollForward::Feature | RollForward::LatestFeature => {
                        have.get(..2) == want.get(..2)
                    }
                    RollForward::Minor | RollForward::LatestMinor => have.first() == want.first(),
                    RollForward::Major | RollForward::LatestMajor => true,
                }
            }
        }
    }
}

/// Where a requirement was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementSource {
    /// `None`: stated by a service (a provider's own need).
    pub file: Option<PathBuf>,
    pub line: Option<u32>,
    /// As written (at most [`MAX_SOURCE_TEXT`] characters).
    pub text: String,
}

impl RequirementSource {
    pub fn file(file: impl Into<PathBuf>, line: Option<u32>, text: &str) -> Self {
        Self {
            file: Some(file.into()),
            line,
            text: text.chars().take(MAX_SOURCE_TEXT).collect(),
        }
    }

    pub fn service(text: &str) -> Self {
        Self {
            file: None,
            line: None,
            text: text.chars().take(MAX_SOURCE_TEXT).collect(),
        }
    }

    fn describe(&self) -> String {
        match (&self.file, self.line) {
            (Some(f), Some(l)) => format!("{}:{l}", f.display()),
            (Some(f), None) => f.display().to_string(),
            (None, _) => "the service".into(),
        }
    }
}

/// A tool someone needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirement {
    /// Tool id from the probes (`dotnet-sdk`, `node`, `python`…).
    pub tool: String,
    pub role: Role,
    pub constraint: Constraint,
    pub source: RequirementSource,
    /// The architecture the project targets, when its files say so
    /// (`<PlatformTarget>arm64`, a `linux-x64` runtime identifier).
    #[serde(default)]
    pub architecture: Option<Arch>,
    /// Components the project asks for ([`crate::components`]), by id.
    #[serde(default)]
    pub components: Vec<String>,
}

/// What [`resolve`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Chosen(Box<Installation>),
    /// Two or more fit equally well: nothing is picked silently.
    Ambiguous(Vec<Installation>),
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub requirement: Requirement,
    pub outcome: Outcome,
    /// Why, in one or two sentences.
    pub explanation: String,
    /// The closest installations when nothing fits.
    pub nearest: Vec<Installation>,
    /// Compatibility problems (an override or selection that does not
    /// fit, a vanished selection), shown as diagnostics.
    pub problems: Vec<String>,
}

impl Resolution {
    pub fn chosen(&self) -> Option<&Installation> {
        match &self.outcome {
            Outcome::Chosen(i) => Some(i),
            _ => None,
        }
    }
}

/// Pick an installation for `requirement` from `snapshot`. `selection` is
/// the executable the user chose for this tool and project, if any.
/// Order: an override, then the user's selection, then the best fitting
/// installation. Runs nothing.
pub fn resolve(
    requirement: &Requirement,
    snapshot: &Snapshot,
    selection: Option<&Path>,
) -> Resolution {
    let mut r = resolve_version(requirement, snapshot, selection);
    // An installation built only for another architecture than the
    // project targets: reported, not overruled.
    if let (Some(target), Some(chosen)) = (requirement.architecture, r.chosen())
        && !chosen.archs.is_empty()
        && !chosen.archs.contains(&target)
    {
        let built: Vec<&str> = chosen.archs.iter().map(|a| a.label()).collect();
        let problem = format!(
            "{} is built for {}, but the project targets {}",
            chosen.executable.display(),
            built.join(", "),
            target.label()
        );
        r.problems.push(problem);
    }
    r
}

fn resolve_version(
    requirement: &Requirement,
    snapshot: &Snapshot,
    selection: Option<&Path>,
) -> Resolution {
    let tool = requirement.tool.as_str();
    let wanted = requirement.constraint.describe();
    let from = requirement.source.describe();
    let all = snapshot.of(tool);
    let usable: Vec<&Installation> = all.iter().filter(|i| i.health.usable()).collect();
    let mut problems = Vec::new();
    let done = |outcome, explanation: String, nearest, problems| Resolution {
        requirement: requirement.clone(),
        outcome,
        explanation,
        nearest,
        problems,
    };

    // An explicit override wins; a mismatch is reported, not overruled.
    if let Some(o) = usable
        .iter()
        .find(|i| matches!(i.origin, Origin::Override(_)))
    {
        if !fits(&requirement.constraint, o) {
            problems.push(format!(
                "the override {} ({}) does not satisfy {wanted} from {from}",
                o.executable.display(),
                version_text(o)
            ));
        }
        let explanation = format!(
            "{} {} from {}, because it is an override; {from} asks for {wanted}.",
            tool,
            version_text(o),
            o.origin.describe()
        );
        return done(
            Outcome::Chosen(Box::new((*o).clone())),
            explanation,
            Vec::new(),
            problems,
        );
    }

    if let Some(selected) = selection {
        match usable.iter().find(|i| i.executable == selected) {
            Some(s) => {
                if !fits(&requirement.constraint, s) {
                    problems.push(format!(
                        "the selected {} ({}) does not satisfy {wanted} from {from}",
                        s.executable.display(),
                        version_text(s)
                    ));
                }
                let explanation = format!(
                    "{tool} {} at {}, because you selected it; {from} asks for {wanted}.",
                    version_text(s),
                    s.executable.display()
                );
                return done(
                    Outcome::Chosen(Box::new((*s).clone())),
                    explanation,
                    Vec::new(),
                    problems,
                );
            }
            None => problems.push(format!(
                "the selected {} is no longer installed or usable",
                selected.display()
            )),
        }
    }

    // An SDK or runtime folder is only used by its own host: the host
    // that would run decides which of them count (the `dotnet` first on
    // `PATH`, not a newer SDK under another `dotnet` it never reads).
    let (usable, host_note) = owned_by_running_host(requirement, snapshot, usable, &mut problems);

    if let Constraint::Unresolved(why) = &requirement.constraint {
        let explanation = format!(
            "{from} asks for {tool} in a way Sorite cannot decide without evaluating it ({why}); select one explicitly."
        );
        return done(Outcome::None, explanation, nearest(&usable, None), problems);
    }

    // Real installations first; launchers (rustup proxies, pyenv shims)
    // only when nothing else is there.
    let real: Vec<&Installation> = usable.iter().copied().filter(|i| !i.shim).collect();
    let pool = if real.is_empty() { &usable } else { &real };
    let fitting: Vec<&Installation> = pool
        .iter()
        .copied()
        .filter(|i| fits(&requirement.constraint, i))
        .collect();
    if fitting.is_empty() {
        let explanation = if all.is_empty() {
            format!("{from} asks for {tool} {wanted}, and no {tool} is installed.")
        } else if usable.is_empty() {
            format!(
                "{from} asks for {tool} {wanted}; every {tool} found is unusable (see the toolchain diagnostics)."
            )
        } else {
            format!("{from} asks for {tool} {wanted}, and no installed {tool} fits{host_note}.")
        };
        let target = match &requirement.constraint {
            Constraint::Exact(v) | Constraint::Prefix(v) => Some(v.as_str()),
            Constraint::RollForward { version, .. } => Some(version.as_str()),
            _ => None,
        };
        return done(
            Outcome::None,
            explanation,
            nearest(&usable, target),
            problems,
        );
    }

    let best = pick(&requirement.constraint, &fitting);
    let mut tied: Vec<&Installation> = fitting
        .iter()
        .copied()
        .filter(|i| {
            compare_versions(i.version.as_deref(), best.version.as_deref()) == Ordering::Equal
                && i.tier() == best.tier()
                && i.executable != best.executable
        })
        .collect();
    // An exact version with one installation named for it (rustup's
    // `toolchains/1.97.0-…` beside `stable-…` at the same version, pyenv's
    // `versions/3.12.1`, nvm's `v22.0.0`): that one is what the version
    // file names, so the tie is not a real choice.
    let mut best = best;
    if !tied.is_empty()
        && let Constraint::Exact(version) = &requirement.constraint
    {
        let named: Vec<&Installation> = std::iter::once(best)
            .chain(tied.iter().copied())
            .filter(|i| named_for(i, version))
            .collect();
        if let [only] = named.as_slice() {
            best = only;
            tied.clear();
        }
    }
    if !tied.is_empty() && !same_install(&tied, best) {
        tied.insert(0, best);
        let explanation = format!(
            "{from} asks for {tool} {wanted}; {} installations fit equally well ({}), so none is picked: select one.",
            tied.len(),
            tied.iter()
                .map(|i| i.executable.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        return done(
            Outcome::Ambiguous(tied.into_iter().cloned().collect()),
            explanation,
            Vec::new(),
            problems,
        );
    }
    let why = match &requirement.constraint {
        Constraint::Any => "the first by precedence".to_owned(),
        Constraint::Exact(_) => "the exact version".to_owned(),
        Constraint::Channel(c) => format!("the {c} channel, first by precedence"),
        Constraint::RollForward { policy, .. } => format!("rollForward {} picks it", policy.name()),
        _ => "the newest that fits".to_owned(),
    };
    let explanation = format!(
        "{tool} {} from {} ({why}{host_note}); {from} asks for {wanted}.",
        version_text(best),
        best.origin.describe()
    );
    done(
        Outcome::Chosen(Box::new(best.clone())),
        explanation,
        Vec::new(),
        problems,
    )
}

/// The environment an IDE-side service runs with when `installation`
/// serves it: its folder first on `PATH`, plus the variables its probe
/// names (for example `DOTNET_ROOT`). The project's own environment and
/// tasks never get these.
pub fn service_environment(
    installation: &Installation,
    variables: &[(String, String)],
) -> Vec<(String, String)> {
    let bin = installation
        .executable
        .parent()
        .unwrap_or(&installation.root)
        .to_string_lossy()
        .into_owned();
    let root = installation.root.to_string_lossy().into_owned();
    let mut out = vec![("PATH".to_owned(), bin.clone())];
    for (name, value) in variables {
        out.push((
            name.clone(),
            value.replace("{root}", &root).replace("{bin}", &bin),
        ));
    }
    out
}

fn fits(constraint: &Constraint, i: &Installation) -> bool {
    match constraint {
        Constraint::Channel(channel) => channel_of(i).is_some_and(|c| c == *channel),
        other => other.admits(i.version.as_deref()),
    }
}

/// The release channel an installation folder is named after
/// (`stable-x86_64-unknown-linux-gnu` → `stable`).
fn channel_of(i: &Installation) -> Option<String> {
    let name = i.root.file_name()?.to_str()?;
    let first = name.split('-').next()?;
    (!first.is_empty() && !first.starts_with(|c: char| c.is_ascii_digit()))
        .then(|| first.to_ascii_lowercase())
}

/// The installations of `usable` that the host which would run them owns.
/// Tools without a host keep every installation. Returns a note for the
/// explanation, and records a problem for each fitting installation left
/// out because another host owns it.
fn owned_by_running_host<'a>(
    requirement: &Requirement,
    snapshot: &Snapshot,
    usable: Vec<&'a Installation>,
    problems: &mut Vec<String>,
) -> (Vec<&'a Installation>, String) {
    let Some(host_tool) = usable.iter().find_map(|i| i.host.clone()) else {
        return (usable, String::new());
    };
    let host_requirement = Requirement {
        tool: host_tool.clone(),
        role: requirement.role,
        constraint: Constraint::Any,
        source: requirement.source.clone(),
        architecture: requirement.architecture,
        components: Vec::new(),
    };
    let host = resolve_version(&host_requirement, snapshot, None);
    let Some(host) = host.chosen() else {
        return (usable, String::new());
    };
    let running = canonical(&host.executable);
    let (owned, others): (Vec<&Installation>, Vec<&Installation>) = usable
        .into_iter()
        .partition(|i| canonical(&i.executable) == running);
    for other in others
        .iter()
        .filter(|i| fits(&requirement.constraint, i))
        .take(4)
    {
        problems.push(format!(
            "{} {} at {} is not used: it belongs to {}, and the {host_tool} that runs is {}",
            other.tool,
            version_text(other),
            other.root.display(),
            other.executable.display(),
            host.executable.display()
        ));
    }
    let note = format!(
        ", of the {host_tool} that runs: {}",
        host.executable.display()
    );
    (owned, note)
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn pick<'a>(constraint: &Constraint, fitting: &[&'a Installation]) -> &'a Installation {
    let newest = |list: &[&'a Installation]| {
        // Stable: the first by precedence among the newest.
        let mut best = list[0];
        for i in &list[1..] {
            if compare_versions(i.version.as_deref(), best.version.as_deref()) == Ordering::Greater
            {
                best = i;
            }
        }
        best
    };
    match constraint {
        Constraint::Any | Constraint::Channel(_) => fitting[0],
        Constraint::RollForward {
            policy:
                RollForward::Patch | RollForward::Feature | RollForward::Minor | RollForward::Major,
            version,
            band,
            ..
        } => {
            // The exact version for `patch`, else the highest patch of the
            // lowest line that fits (the documented policies).
            let want = numbers(version);
            if let Some(exact) = fitting
                .iter()
                .find(|i| numbers(i.version.as_deref().unwrap_or("")) == want)
            {
                return exact;
            }
            let lowest = fitting
                .iter()
                .map(|i| line_of(&numbers(i.version.as_deref().unwrap_or("")), *band))
                .min()
                .unwrap_or_default();
            let line: Vec<&'a Installation> = fitting
                .iter()
                .copied()
                .filter(|i| line_of(&numbers(i.version.as_deref().unwrap_or("")), *band) == lowest)
                .collect();
            newest(&line)
        }
        Constraint::RollForward {
            policy: RollForward::Disable,
            ..
        }
        | Constraint::Exact(_) => fitting[0],
        _ => newest(fitting),
    }
}

/// The same installation reached twice (a link and its target).
/// Whether a folder of `installation`'s path is named for `version`
/// (`1.97.0`, `1.97.0-x86_64-…`, `v1.97.0`), not just numbered like it.
fn named_for(installation: &Installation, version: &str) -> bool {
    installation.executable.components().any(|c| {
        let name = c.as_os_str().to_string_lossy();
        let name = name.strip_prefix('v').unwrap_or(&name);
        name.strip_prefix(version)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    })
}

fn same_install(tied: &[&Installation], best: &Installation) -> bool {
    tied.iter().all(|i| i.root == best.root)
}

fn nearest(usable: &[&Installation], target: Option<&str>) -> Vec<Installation> {
    let mut list: Vec<&Installation> = usable
        .iter()
        .copied()
        .filter(|i| i.version.is_some())
        .collect();
    if let Some(target) = target {
        let want = numbers(target);
        list.sort_by_key(|i| distance(&numbers(i.version.as_deref().unwrap_or("")), &want));
    }
    list.into_iter().take(MAX_NEAREST).cloned().collect()
}

/// How far apart two versions are, most significant component first.
fn distance(a: &[u64], b: &[u64]) -> Vec<u64> {
    (0..a.len().max(b.len()).min(4))
        .map(|k| {
            a.get(k)
                .copied()
                .unwrap_or(0)
                .abs_diff(b.get(k).copied().unwrap_or(0))
        })
        .collect()
}

fn version_text(i: &Installation) -> String {
    i.version
        .clone()
        .unwrap_or_else(|| "(version unknown)".into())
}

/// Leading numeric components (`v20.11.0` → `[20, 11, 0]`; stops at the
/// first word).
pub fn numbers(version: &str) -> Vec<u64> {
    version
        .trim_start_matches(['v', 'V'])
        .split(['.', '-', '+', '_'])
        .map_while(|p| p.parse().ok())
        .collect()
}

fn compare_numbers(a: &[u64], b: &[u64]) -> Ordering {
    for k in 0..a.len().max(b.len()) {
        let o = a
            .get(k)
            .copied()
            .unwrap_or(0)
            .cmp(&b.get(k).copied().unwrap_or(0));
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

/// `(major, minor, band)` of a version.
fn line_of(n: &[u64], band: u64) -> (u64, u64, u64) {
    let get = |k: usize| n.get(k).copied().unwrap_or(0);
    (get(0), get(1), get(2) / band.max(1))
}

fn is_prerelease(version: &str) -> bool {
    let core = version.trim_start_matches(['v', 'V']);
    core.split(['.', '-', '+'])
        .any(|p| !p.is_empty() && p.parse::<u64>().is_err())
}

/// `3.12.4` has the prefix `3.12`; `3.120` does not.
fn has_prefix(version: &str, prefix: &str) -> bool {
    let (v, p) = (numbers(version), numbers(prefix));
    !p.is_empty() && v.len() >= p.len() && v[..p.len()] == p[..]
}

#[cfg(test)]
mod tests;

pub mod read;
