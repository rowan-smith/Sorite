//! Shared reading of project requirement files: bounded reads, upward
//! search for version files within the workspace folder, and small
//! parsing helpers. The ecosystem crates hold the readers of their own
//! files; this module knows no ecosystem.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use super::{Constraint, Op, Requirement, RequirementSource, Role};
use crate::Arch;
use crate::model::compare_versions;

/// Largest file read.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;
/// Folders searched upwards from a project for version files.
const MAX_ANCESTORS: usize = 16;

/// What a project's files say it needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectRequirements {
    pub requirements: Vec<Requirement>,
    /// Malformed or refused files, with the reason.
    pub problems: Vec<(PathBuf, String)>,
}

/// The lower end of a single range.
fn minimum(constraint: &Constraint) -> Option<&str> {
    let Constraint::Range(alternatives) = constraint else {
        return None;
    };
    let [all] = alternatives.as_slice() else {
        return None;
    };
    all.iter()
        .find(|c| matches!(c.op, Op::Ge | Op::Gt))
        .map(|c| c.version.as_str())
}

/// What a reader of one file returns: requirements, or why the file is
/// a problem.
pub type Parsed = Result<Vec<Requirement>, String>;

/// Reads one project's requirement files in priority order: callers ask
/// for the dedicated version files first, then shared ones, then
/// manifests ([`Self::finish`] keeps that order).
#[derive(Debug)]
pub struct ProjectReader<'a> {
    project: &'a Path,
    boundary: &'a Path,
    out: ProjectRequirements,
}

impl<'a> ProjectReader<'a> {
    /// `project` is the project folder; version files are looked for up
    /// to `boundary` (its workspace folder).
    pub fn new(project: &'a Path, boundary: &'a Path) -> Self {
        Self {
            project,
            boundary,
            out: ProjectRequirements::default(),
        }
    }

    /// Read further files from `member`, a package or module of the same
    /// project; what was read already is not listed again.
    pub fn member(&mut self, member: &'a Path, read: impl Fn(&mut Self)) {
        let own = std::mem::replace(&mut self.project, member);
        let known = self.out.requirements.len();
        read(self);
        self.project = own;
        let mut i = known;
        while i < self.out.requirements.len() {
            let r = &self.out.requirements[i];
            let same = |o: &Requirement| {
                (&o.tool, &o.constraint, o.architecture, &o.components)
                    == (&r.tool, &r.constraint, r.architecture, &r.components)
            };
            if self.out.requirements[..i].iter().any(same) {
                self.out.requirements.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// Of several minimum versions of one tool, let the highest decide:
    /// it fits the others too. Anything else stays in the order read.
    pub fn highest_minimum_first(&mut self) {
        let list = &mut self.out.requirements;
        for i in 0..list.len() {
            let Some(mut low) = minimum(&list[i].constraint).map(str::to_owned) else {
                continue;
            };
            if list[..i].iter().any(|r| r.tool == list[i].tool) {
                continue;
            }
            for k in i + 1..list.len() {
                if list[k].tool == list[i].tool
                    && let Some(other) = minimum(&list[k].constraint)
                    && compare_versions(Some(other), Some(&low)) == Ordering::Greater
                {
                    low = other.to_owned();
                    list.swap(i, k);
                }
            }
        }
    }

    /// The project folder.
    pub fn project(&self) -> &Path {
        self.project
    }

    /// What was read, at most `max` requirements.
    pub fn finish(mut self, max: usize) -> ProjectRequirements {
        self.out.requirements.truncate(max);
        self.out
    }

    /// The nearest of `names` in the project folder or above it, up to the
    /// boundary.
    pub fn nearest(&mut self, names: &[&str], parse: impl Fn(&Path, &str) -> Parsed) {
        for dir in self.project.ancestors().take(MAX_ANCESTORS) {
            for name in names {
                let file = dir.join(name);
                if file.is_file() {
                    self.read(&file, &parse);
                    return;
                }
            }
            if dir == self.boundary || !dir.starts_with(self.boundary) {
                return;
            }
        }
    }

    pub fn here(&mut self, name: &str, parse: impl Fn(&Path, &str) -> Parsed) {
        let file = self.project.join(name);
        if file.is_file() {
            self.read(&file, &parse);
        }
    }

    pub fn read(&mut self, file: &Path, parse: &dyn Fn(&Path, &str) -> Parsed) {
        match read_bounded(file).and_then(|text| parse(file, &text)) {
            Ok(list) => self.out.requirements.extend(list),
            Err(e) => self.out.problems.push((file.to_path_buf(), e)),
        }
    }
}

pub fn read_bounded(file: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(file).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "larger than {} KiB; not read",
            MAX_FILE_BYTES / 1024
        ));
    }
    std::fs::read_to_string(file).map_err(|e| e.to_string())
}

/// A [`Role::Project`] requirement read from `file`, located at the first
/// occurrence of `needle`.
pub fn project(
    tool: &str,
    constraint: Constraint,
    file: &Path,
    text: &str,
    needle: &str,
) -> Requirement {
    Requirement {
        tool: tool.into(),
        role: Role::Project,
        constraint,
        source: RequirementSource::file(file, line_of(text, needle), needle.trim()),
        architecture: None,
        components: Vec::new(),
    }
}

/// `x64`, `arm64`, `linux-x64`, `win-arm64`, `osx-x64`… as an
/// architecture (`AnyCPU` and unknown names are none).
pub fn architecture(name: &str) -> Option<Arch> {
    match name.rsplit('-').next()?.to_ascii_lowercase().as_str() {
        "x64" | "amd64" | "x86_64" => Some(Arch::X86_64),
        "arm64" | "aarch64" => Some(Arch::Aarch64),
        "x86" | "win32" => Some(Arch::X86),
        "arm" => Some(Arch::Arm),
        _ => None,
    }
}

/// 1-based line of the first occurrence of `needle`.
pub fn line_of(text: &str, needle: &str) -> Option<u32> {
    let at = text.find(needle.trim())?;
    Some(text[..at].matches('\n').count() as u32 + 1)
}

/// The first line that is not empty or a comment.
pub fn first_line(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
}

/// `1.83.0` → exact; `1.83`, `20`, `v20` → prefix.
pub fn version_or_prefix(raw: &str) -> Option<Constraint> {
    let v = raw.trim().trim_start_matches(['v', 'V']);
    let parts: Vec<&str> = v.split('.').collect();
    if v.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let numeric = |p: &&str| p.chars().all(|c| c.is_ascii_digit());
    if parts.iter().all(numeric) {
        return Some(if parts.len() >= 3 {
            Constraint::Exact(v.into())
        } else {
            Constraint::Prefix(v.into())
        });
    }
    // `1.2.3-rc.1`, `3.13.0a1`: an exact pre-release.
    if numeric(&parts[0]) && v.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Some(Constraint::Exact(v.into()));
    }
    None
}
