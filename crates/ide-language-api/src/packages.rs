//! Package operations (Phase 3 029, contract 3.6): search, versions,
//! outdated packages, audits, and adding, updating, removing and restoring
//! packages with the ecosystem's own package manager.
//!
//! A provider only *plans*: it says which commands to run and which file
//! edits to make, whether they reach the network, and what project or
//! package code they may run (lifecycle scripts, build scripts, recipes).
//! The host decides: it asks for consent, runs the commands under
//! supervision, previews changes to the project in a copy, and applies
//! them only as a change the person reviews. Reading a command's output is
//! pure.
//!
//! An audit that could not run is an error, never an empty report: "no
//! advisories" and "not checked" stay distinct.

use crate::dependencies::{DependencyKind, DependencySource};
use crate::provider::Invocation;

/// Most results a search, version list, outdated list or audit keeps.
pub const MAX_RESULTS: usize = 1_000;
/// Most commands a plan runs.
pub const MAX_STEPS: usize = 4;
/// Most files a plan edits itself.
pub const MAX_EDITS: usize = 8;
/// Lines of standard error kept when a plan reads its answer there.
pub const MAX_ERROR_LINES: usize = 20_000;
/// Longest text a plan writes into one file.
pub const MAX_EDIT: usize = 4 * 1024 * 1024;

/// What the person asked for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PackageRequest {
    /// Packages in the registry matching `query`.
    Search { query: String },
    /// The versions of `name` the registry offers.
    Versions { name: String },
    /// The project's packages with newer versions.
    Outdated,
    /// Known vulnerabilities in the project's packages, from the
    /// ecosystem's established advisory source.
    Audit,
    /// Add `name` (at `version`, else the newest the tool picks) as a
    /// dependency of `kind`, to `member` (a member's manifest, relative to
    /// the project root) or the project's main manifest.
    Add {
        name: String,
        version: Option<String>,
        kind: DependencyKind,
        member: Option<String>,
    },
    /// Move `name` to `version`, else to the newest its requirement allows.
    Update {
        name: String,
        version: Option<String>,
    },
    Remove {
        name: String,
        member: Option<String>,
    },
    /// Install or fetch what the lockfile (or manifest) says.
    Restore,
}

impl PackageRequest {
    /// Adds, updates and removes change the project's files.
    pub fn changes_project(&self) -> bool {
        matches!(
            self,
            PackageRequest::Add { .. }
                | PackageRequest::Update { .. }
                | PackageRequest::Remove { .. }
        )
    }

    /// One word, for labels and refusals.
    pub fn verb(&self) -> &'static str {
        match self {
            PackageRequest::Search { .. } => "search",
            PackageRequest::Versions { .. } => "list versions",
            PackageRequest::Outdated => "list outdated packages",
            PackageRequest::Audit => "audit",
            PackageRequest::Add { .. } => "add",
            PackageRequest::Update { .. } => "update",
            PackageRequest::Remove { .. } => "remove",
            PackageRequest::Restore => "restore",
        }
    }
}

/// A file the provider rewrites itself (relative to the project root).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    pub path: String,
    pub text: String,
}

/// Whether the host can show the change before it is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    /// The edits and commands only change files, so the host runs them on
    /// a copy of the project and shows the difference.
    Files,
    /// No preview, with the reason (for example a restore changes
    /// installed packages, not files).
    None(String),
}

/// What a provider would do for a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackagePlan {
    /// Shown to the person ("Add serde 1.0 with cargo add").
    pub label: String,
    /// The provider's own edits, made before the commands.
    pub edits: Vec<FileEdit>,
    /// Commands, in order; `cwd` relative to the project root (empty: the
    /// root). Each must succeed for the next to run.
    pub steps: Vec<Invocation>,
    /// The commands reach a registry or index.
    pub network: bool,
    /// What project or package code the commands may run (lifecycle
    /// scripts, build scripts, recipes), in a sentence; `None` when they
    /// run none.
    pub hooks: Option<String>,
    pub preview: Preview,
    /// A file in the host's folder the last command writes its answer to,
    /// instead of standard output.
    pub output_file: Option<String>,
    /// The last command prints its answer on standard error (`cargo update
    /// --dry-run`); up to [`MAX_ERROR_LINES`] lines are read.
    pub answer_on_stderr: bool,
    /// What running it needs, for refusals ("cargo-audit (cargo install
    /// cargo-audit)").
    pub requires: String,
    /// What the person should know (the lockfile updates at the next
    /// restore; a version comes from a property).
    pub notes: Vec<String>,
}

impl PackagePlan {
    /// A query: one command whose output is read; changes nothing.
    pub fn query(label: impl Into<String>, step: Invocation, requires: impl Into<String>) -> Self {
        PackagePlan {
            label: label.into(),
            edits: Vec::new(),
            steps: vec![step],
            network: true,
            hooks: None,
            preview: Preview::None("a query changes nothing".into()),
            output_file: None,
            answer_on_stderr: false,
            requires: requires.into(),
            notes: Vec::new(),
        }
    }

    /// A change to the project's files: previewed in a copy.
    pub fn change(
        label: impl Into<String>,
        steps: Vec<Invocation>,
        requires: impl Into<String>,
    ) -> Self {
        PackagePlan {
            label: label.into(),
            edits: Vec::new(),
            steps,
            network: true,
            hooks: None,
            preview: Preview::Files,
            output_file: None,
            answer_on_stderr: false,
            requires: requires.into(),
            notes: Vec::new(),
        }
    }

    /// A restore: runs in the project, changes installed packages.
    pub fn restore(
        label: impl Into<String>,
        step: Invocation,
        hooks: Option<String>,
        requires: impl Into<String>,
    ) -> Self {
        PackagePlan {
            label: label.into(),
            edits: Vec::new(),
            steps: vec![step],
            network: true,
            hooks,
            preview: Preview::None(
                "a restore installs or fetches packages; it does not change the project's files"
                    .into(),
            ),
            output_file: None,
            answer_on_stderr: false,
            requires: requires.into(),
            notes: Vec::new(),
        }
    }

    /// Bounds and shape: a plan that breaks them is refused.
    pub fn check(&self) -> Result<(), String> {
        if self.steps.len() > MAX_STEPS {
            return Err(format!("the plan runs more than {MAX_STEPS} commands"));
        }
        if self.edits.len() > MAX_EDITS {
            return Err(format!("the plan edits more than {MAX_EDITS} files"));
        }
        if self.steps.is_empty() && self.edits.is_empty() {
            return Err("the plan does nothing".into());
        }
        for e in &self.edits {
            if e.text.len() > MAX_EDIT {
                return Err(format!("the edit of {} is too large", e.path));
            }
            let ok = !e.path.is_empty()
                && !e.path.starts_with('/')
                && !e.path.contains('\\')
                && e.path
                    .split('/')
                    .all(|s| !s.is_empty() && s != "." && s != "..");
            if !ok {
                return Err(format!(
                    "the edit path {:?} is not inside the project",
                    e.path
                ));
            }
        }
        if !self.edits.is_empty() && self.preview != Preview::Files {
            return Err("a plan that edits files must be previewed".into());
        }
        Ok(())
    }
}

/// A command's output and the project's dependency files, for
/// [`crate::provider::LanguageProvider::read_package_output`].
#[derive(Debug, Clone, Copy)]
pub struct PackageOutput<'a> {
    /// Standard output, or the plan's output file.
    pub text: &'a str,
    /// Whether the command exited successfully (some tools exit non-zero
    /// when they find something: `npm outdated`, `npm audit`).
    pub success: bool,
    pub files: &'a [DependencySource<'a>],
}

/// A package a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundPackage {
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
}

/// A package with a newer version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutdatedPackage {
    pub name: String,
    pub current: Option<String>,
    /// The newest version the requirement allows.
    pub wanted: Option<String>,
    /// The newest version.
    pub latest: Option<String>,
    /// The member that depends on it, when the tool says.
    pub dependent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Unknown,
    Low,
    Moderate,
    High,
    Critical,
}

impl Severity {
    /// The usual words (`moderate`, `medium`, `CRITICAL`...).
    pub fn parse(text: &str) -> Severity {
        match text.trim().to_ascii_lowercase().as_str() {
            "low" => Severity::Low,
            "moderate" | "medium" => Severity::Moderate,
            "high" => Severity::High,
            "critical" => Severity::Critical,
            _ => Severity::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Severity::Unknown => "unknown",
            Severity::Low => "low",
            Severity::Moderate => "moderate",
            Severity::High => "high",
            Severity::Critical => "critical",
        }
    }
}

/// One advisory that affects one installed or locked package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advisory {
    pub package: String,
    pub version: Option<String>,
    /// The advisory's own id (`GHSA-...`, `RUSTSEC-...`, `CVE-...`).
    pub id: String,
    pub severity: Severity,
    pub title: String,
    /// The affected versions, as the source states them.
    pub affected: Option<String>,
    /// A version that fixes it, when the source says.
    pub fixed: Option<String>,
    pub url: Option<String>,
}

/// An audit that ran. `findings` empty means the source knows of no
/// advisory for these packages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditReport {
    /// Where the advisories come from ("npm audit (GitHub Advisory
    /// Database)").
    pub source: String,
    pub findings: Vec<Advisory>,
}

/// What a query command answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageAnswer {
    Found(Vec<FoundPackage>),
    /// Oldest first, as far as the tool orders them.
    Versions(Vec<String>),
    Outdated(Vec<OutdatedPackage>),
    Audit(AuditReport),
    /// A restore or a change: nothing to read.
    Done,
}

impl PackageAnswer {
    /// Bounds the lists to [`MAX_RESULTS`].
    pub fn bounded(mut self) -> Self {
        match &mut self {
            PackageAnswer::Found(v) => v.truncate(MAX_RESULTS),
            PackageAnswer::Versions(v) => v.truncate(MAX_RESULTS),
            PackageAnswer::Outdated(v) => v.truncate(MAX_RESULTS),
            PackageAnswer::Audit(r) => r.findings.truncate(MAX_RESULTS),
            PackageAnswer::Done => {}
        }
        self
    }
}

/// A refusal for a request the ecosystem has no tool for, with why.
pub fn not_offered(ecosystem: &str, request: &PackageRequest, why: &str) -> String {
    format!("{ecosystem} cannot {}: {why}", request.verb())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> PackagePlan {
        PackagePlan {
            label: "x".into(),
            edits: vec![FileEdit {
                path: "Cargo.toml".into(),
                text: String::new(),
            }],
            steps: Vec::new(),
            network: false,
            hooks: None,
            preview: Preview::Files,
            output_file: None,
            answer_on_stderr: false,
            requires: String::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn plans_keep_their_bounds_and_stay_inside_the_project() {
        assert_eq!(plan().check(), Ok(()));
        for bad in ["../x", "/etc/x", "a//b", "a\\b", "./a", ""] {
            let mut p = plan();
            p.edits[0].path = bad.into();
            assert!(p.check().is_err(), "{bad}");
        }
        let mut p = plan();
        p.preview = Preview::None("no".into());
        assert!(p.check().is_err(), "edits are previewed");
        let mut p = plan();
        p.edits.clear();
        assert!(p.check().is_err(), "a plan does something");
    }

    #[test]
    fn severities_read_the_usual_words() {
        assert_eq!(Severity::parse("MEDIUM"), Severity::Moderate);
        assert_eq!(Severity::parse("critical"), Severity::Critical);
        assert_eq!(Severity::parse("9.8"), Severity::Unknown);
        assert!(Severity::Critical > Severity::Low);
    }
}
