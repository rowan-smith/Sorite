//! What an installation has beyond its executable (P4-037): a Rust
//! target, a .NET workload, a JDK's compiler, the packages a debug adapter
//! needs. Probes describe each one as data and it is found by looking at
//! the files, so checking runs nothing. The advice for a missing one is
//! text for the person; Sorite does not carry it out.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::discover::{expand_vars, normalize, wildcard};
use crate::host::Host;
use crate::model::{Installation, Os};
use crate::requirements::Resolution;

/// Components one tool may describe.
pub const MAX_PROBES: usize = 32;
/// Paths one component may list.
pub const MAX_PATHS: usize = 8;
/// Members of one family (`target:*`) reported per installation.
pub const MAX_FAMILY: usize = 256;
/// Entries read of one folder.
const MAX_ENTRIES: usize = 4096;
/// Longest component name a project may ask for.
const MAX_NAME: usize = 64;

/// One component of a tool, in a probe file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentProbe {
    /// `clippy`, or a family with any number of members: `target:*`.
    pub id: String,
    /// As shown to the person; a family's has `{name}` for the member.
    pub name: String,
    /// What it is for, after "for" ("formatting Rust code").
    pub purpose: String,
    /// Present when any of these exists: relative to the installation
    /// folder, or starting with a variable. `*` matches within one path
    /// component; `{name}` is the family's member; `{band}` is the version
    /// with its last number rounded down to a hundred, `{minor}` its first
    /// two numbers.
    pub paths: Vec<String>,
    /// Only on these systems (empty: all). Elsewhere nothing is claimed.
    #[serde(default)]
    pub os: Vec<Os>,
    /// Every project that uses the tool needs it.
    #[serde(default)]
    pub needed: bool,
    /// How to get it, as a sentence. `{name}` is the family's member and
    /// `{folder}` the installation folder's name.
    #[serde(default)]
    pub repair: Option<String>,
    /// The advice applies only to installations of this version manager or
    /// package manager.
    #[serde(default)]
    pub repair_manager: Option<String>,
}

impl ComponentProbe {
    fn family(&self) -> Option<&str> {
        self.id.strip_suffix('*')
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let id = self.id.as_str();
        if id.is_empty() || (id.contains('*') && !id.ends_with(":*")) {
            return Err(format!("component `{id}`: a plain id or `family:*`"));
        }
        if self.name.is_empty() || self.purpose.is_empty() {
            return Err(format!("component `{id}` needs a name and a purpose"));
        }
        if self.paths.is_empty() || self.paths.len() > MAX_PATHS {
            return Err(format!("component `{id}` needs 1 to {MAX_PATHS} paths"));
        }
        let member = self.paths.iter().all(|p| p.matches("{name}").count() == 1);
        if self.family().is_some() && (!member || self.needed) {
            return Err(format!(
                "component `{id}`: a family has {{name}} once in each path and is never needed as a whole"
            ));
        }
        Ok(())
    }

    /// The component `name` of this probe (`name` is the family's member).
    fn state(&self, name: &str, present: bool, of: &Installation) -> Component {
        let manager = of.origin.manager();
        let repair = self
            .repair
            .as_ref()
            .filter(|_| {
                self.repair_manager
                    .as_deref()
                    .is_none_or(|m| manager == Some(m))
            })
            .map(|text| {
                let folder = of.root.file_name().unwrap_or_default().to_string_lossy();
                text.replace("{name}", name).replace("{folder}", &folder)
            });
        Component {
            id: match self.family() {
                Some(family) => format!("{family}{name}"),
                None => self.id.clone(),
            },
            name: self.name.replace("{name}", name),
            purpose: self.purpose.clone(),
            present,
            needed: self.needed,
            repair: (!present).then_some(repair).flatten(),
        }
    }
}

/// A component of one installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Component {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub present: bool,
    /// Every project that uses the tool needs it.
    pub needed: bool,
    /// How to get a missing one, when Sorite knows for this installation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<String>,
}

/// The components of `of`: every single one, present or not, and the
/// members of each family that are there.
pub(crate) fn check(probes: &[ComponentProbe], of: &Installation, host: &Host) -> Vec<Component> {
    let mut out = Vec::new();
    for probe in probes {
        if !probe.os.is_empty() && !probe.os.contains(&host.os) {
            continue;
        }
        if probe.family().is_some() {
            let mut names: Vec<String> = probe
                .paths
                .iter()
                .filter_map(|p| pattern(p, of, host))
                .flat_map(|p| members(&p))
                .collect();
            names.sort();
            names.dedup();
            names.truncate(MAX_FAMILY);
            out.extend(names.iter().map(|n| probe.state(n, true, of)));
        } else {
            let paths: Vec<Option<PathBuf>> =
                probe.paths.iter().map(|p| pattern(p, of, host)).collect();
            let present = paths.iter().flatten().any(|p| !matches(p).is_empty());
            // A path that cannot be told (the version is not known, a
            // variable is not set) says nothing about what is missing.
            if present || paths.iter().all(Option::is_some) {
                out.push(probe.state("", present, of));
            }
        }
    }
    out
}

/// Add to a project's `resolution` what its chosen installation lacks: the
/// components every project needs and those this one asks for.
pub fn judge(resolution: &mut Resolution, probes: &[ComponentProbe], os: Os) {
    let Some(chosen) = resolution.chosen().cloned() else {
        return;
    };
    let wanted = &resolution.requirement.components;
    if chosen.shim || !chosen.health.usable() {
        if !wanted.is_empty() {
            resolution.explanation.push_str(&format!(
                " Not checked for {}: it is a launcher.",
                wanted.join(", ")
            ));
        }
        return;
    }
    let (mut missing, unknown) = lacking(probes, &chosen, wanted, os);
    for c in chosen.components.iter().filter(|c| c.needed && !c.present) {
        if !missing.contains(c) {
            missing.push(c.clone());
        }
    }
    if !unknown.is_empty() {
        resolution.explanation.push_str(&format!(
            " Sorite cannot check {}, which the project also asks for.",
            unknown.join(", ")
        ));
    }
    let of = format!(
        "{} {}",
        chosen.tool,
        chosen.version.as_deref().unwrap_or("(version unknown)")
    );
    resolution
        .problems
        .extend(missing.iter().map(|c| format!("{of}: {}", missing_text(c))));
}

/// What `of` lacks of `wanted` (component ids), as components with advice;
/// and those Sorite has no way to check.
pub(crate) fn lacking(
    probes: &[ComponentProbe],
    of: &Installation,
    wanted: &[String],
    os: Os,
) -> (Vec<Component>, Vec<String>) {
    let (mut missing, mut unknown) = (Vec::new(), Vec::new());
    for id in wanted {
        if let Some(found) = of.components.iter().find(|c| c.id == *id) {
            if !found.present {
                missing.push(found.clone());
            }
            continue;
        }
        let family = probes
            .iter()
            .filter(|p| p.os.is_empty() || p.os.contains(&os))
            .find_map(|p| Some((p, id.strip_prefix(p.family()?)?)));
        match family {
            Some((probe, name)) if plain(name) => missing.push(probe.state(name, false, of)),
            _ => unknown.push(id.clone()),
        }
    }
    (missing, unknown)
}

/// A member's name as a project file may write it: it goes into advice.
pub fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The version with its last number rounded down to a hundred
/// (`10.0.405` is `10.0.400`), as .NET names feature bands.
fn band(version: &str) -> Option<String> {
    let release = version.split('-').next()?;
    let (head, last) = release.rsplit_once('.')?;
    let last: u32 = last.parse().ok()?;
    Some(format!("{head}.{}", last / 100 * 100)) // hundreds
}

/// The first two numbers of the version (`3.12.4` is `3.12`).
fn minor(version: &str) -> Option<String> {
    let mut numbers = version.split('.');
    Some(format!("{}.{}", numbers.next()?, numbers.next()?))
}

fn pattern(path: &str, of: &Installation, host: &Host) -> Option<PathBuf> {
    let mut path = path.to_owned();
    for (part, value) in [
        ("{band}", band as fn(&str) -> Option<String>),
        ("{minor}", minor),
    ] {
        if path.contains(part) {
            path = path.replace(part, &value(of.version.as_deref()?)?);
        }
    }
    if path.starts_with(['$', '~']) {
        return expand_vars(host, &path).map(PathBuf::from);
    }
    Some(normalize(&of.root.join(path)))
}

/// The files and folders `pattern` names.
fn matches(pattern: &Path) -> Vec<PathBuf> {
    let mut found = vec![PathBuf::new()];
    for part in pattern.components() {
        let part = part.as_os_str();
        match part.to_str().filter(|p| p.contains('*')) {
            None => found.iter_mut().for_each(|p| p.push(part)),
            Some(wild) => {
                found = found.iter().flat_map(|dir| entries(dir, wild)).collect();
                found.truncate(MAX_FAMILY);
            }
        }
    }
    found.retain(|p| p.exists());
    found
}

/// The names that fit `{name}` in `pattern`.
fn members(pattern: &Path) -> Vec<String> {
    let parts: Vec<_> = pattern.components().collect();
    let at = parts
        .iter()
        .position(|p| p.as_os_str().to_string_lossy().contains("{name}"));
    let Some(at) = at else {
        return Vec::new();
    };
    let before: PathBuf = parts[..at].iter().collect();
    let after: PathBuf = parts[at + 1..].iter().collect();
    let part = parts[at].as_os_str().to_string_lossy().into_owned();
    let Some((prefix, suffix)) = part.split_once("{name}") else {
        return Vec::new();
    };
    matches(&before)
        .iter()
        .flat_map(|dir| entries(dir, &format!("{prefix}*{suffix}")))
        .filter(|path| after.as_os_str().is_empty() || !matches(&path.join(&after)).is_empty())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?;
            let name = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
            plain(name).then(|| name.to_owned())
        })
        .collect()
}

fn entries(dir: &Path, wild: &str) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .take(MAX_ENTRIES)
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| wildcard(wild, n))
        .collect();
    names.sort();
    names.into_iter().map(|n| dir.join(n)).collect()
}

/// A missing component in words, for a problem or a listing.
pub fn missing_text(c: &Component) -> String {
    let mut text = format!("Not installed: {} (for {}).", c.name, c.purpose);
    if let Some(repair) = &c.repair {
        text.push(' ');
        text.push_str(repair);
    }
    text
}
