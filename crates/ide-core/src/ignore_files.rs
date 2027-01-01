//! Gitignore Generator (`sorite.gitignore`, P4E-029): the host's side.
//! Which templates a folder's files ask for, what adding them would hide,
//! and the change for review. Whether a path is ignored is the version
//! control provider's answer, never this module's. Nothing is written,
//! staged, untracked or deleted here.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use ide_ignore_files::{Addition, FILE, Template};
use ide_vcs::{IgnoreExplanation, IgnoreRules, IgnoreStatus};

use super::{Ide, PendingJob};
use crate::background::{Job, Outcome};
use crate::commands::{CommandContext, CommandDescriptor, CommandSource};
use crate::transaction::{EditProposal, FileChange, ProposalSource, TextChange};

pub use ide_ignore_files as templates;

pub const EXTENSION: &str = "sorite.gitignore";
pub const GENERATE: &str = "sorite.gitignore.generate";
pub const TEST: &str = "sorite.gitignore.test";
const COMMAND_OWNER: &str = "sorite.gitignore";

/// Folders offered for a file of their own at most.
pub const MAX_PLACES: usize = 20;
/// Files named of each kind at most; all are counted.
pub const MAX_NAMED: usize = 100;
/// Paths tested at once.
pub const MAX_TESTED: usize = 100;

/// A folder whose `.gitignore` can be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub dir: PathBuf,
    /// The file as it is shown, within its workspace folder.
    pub label: String,
    /// The file is there.
    pub exists: bool,
}

/// What rules would do to the files that Sorite lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Effect {
    /// Shown now and hidden then.
    pub hidden: Vec<String>,
    pub hidden_count: usize,
    /// A rule would match them, but they are in the repository already:
    /// they stay there.
    pub tracked: Vec<String>,
    pub tracked_count: usize,
    /// Files looked at.
    pub files: usize,
}

/// What the version control provider says of one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// As typed.
    pub path: String,
    /// Nothing is there; the rules are asked all the same.
    pub missing: bool,
    /// `None` outside a repository.
    pub status: Option<IgnoreStatus>,
    pub why: Option<IgnoreExplanation>,
}

/// Look at every file, away from the window's thread.
#[derive(Debug)]
pub(crate) struct Work {
    before: Arc<dyn IgnoreRules>,
    after: Arc<dyn IgnoreRules>,
    dir: PathBuf,
    files: Arc<Vec<PathBuf>>,
}

impl Work {
    pub(crate) fn run(&self) -> Effect {
        let mut out = Effect::default();
        for path in self.files.iter().filter(|p| p.starts_with(&self.dir)) {
            out.files += 1;
            let Some(then) = self.after.status(path, false) else {
                continue;
            };
            if !then.ignored_by_rule
                || self
                    .before
                    .status(path, false)
                    .is_some_and(|now| now.ignored_by_rule)
            {
                continue;
            }
            let (names, count) = if then.tracked {
                (&mut out.tracked, &mut out.tracked_count)
            } else {
                (&mut out.hidden, &mut out.hidden_count)
            };
            *count += 1;
            if names.len() < MAX_NAMED {
                names.push(slash(path.strip_prefix(&self.dir).unwrap_or(path)));
            }
        }
        out
    }
}

/// Which file, and what it would say.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Question {
    file: PathBuf,
    before: String,
    after: String,
}

#[derive(Debug, Default)]
pub(crate) struct IgnoreFiles {
    on: bool,
    asked: Option<Question>,
    running: Option<Question>,
    effect: Option<Arc<Effect>>,
}

fn slash(path: &Path) -> String {
    let parts: Vec<_> = path.iter().map(|p| p.to_string_lossy()).collect();
    parts.join("/")
}

fn commands() -> [CommandDescriptor; 2] {
    [
        (GENERATE, "Generate .gitignore\u{2026}"),
        (TEST, "Test Ignore Rules\u{2026}"),
    ]
    .map(|(id, title)| {
        CommandDescriptor::frontend(
            COMMAND_OWNER,
            id,
            title,
            "Version Control",
            &[CommandContext::Workspace],
        )
    })
}

impl Ide {
    /// Register the commands while the extension is on, and forget
    /// everything when it goes.
    pub(crate) fn ignore_files_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.ignore_files.on {
            return;
        }
        if want {
            for err in self.register_commands(commands()) {
                debug_assert!(false, "Gitignore Generator command: {err}");
            }
        } else {
            for command in commands() {
                let owner = CommandSource::Frontend(COMMAND_OWNER.into());
                self.unregister_command(&command.id, &owner);
            }
        }
        self.ignore_files = IgnoreFiles {
            on: want,
            ..IgnoreFiles::default()
        };
    }

    /// The folders that can have rules of their own: the workspace's, then
    /// those below it that hold a project.
    pub fn ignore_places(&self) -> Vec<Place> {
        let many = self.roots().len() > 1;
        let mut dirs: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        let builds = |t: &&Template| t.group == templates::Group::Languages;
        let mut found: BTreeMap<(usize, PathBuf), ()> = BTreeMap::new();
        for file in self.listed_files() {
            let Some(dir) = file.parent().filter(|d| !dirs.iter().any(|r| r == d)) else {
                continue;
            };
            let project = templates::TEMPLATES
                .iter()
                .filter(builds)
                .any(|t| t.is_project(file));
            if project {
                found.insert((dir.components().count(), dir.to_path_buf()), ());
            }
        }
        dirs.extend(found.into_keys().map(|(_, dir)| dir).take(MAX_PLACES));
        dirs.into_iter()
            .filter_map(|dir| {
                let root = self.owner_root(&dir)?;
                let below = slash(&dir.strip_prefix(root.root()).ok()?.join(FILE));
                Some(Place {
                    label: if many {
                        format!("{}/{below}", root.label())
                    } else {
                        below
                    },
                    exists: dir.join(FILE).is_file(),
                    dir,
                })
            })
            .collect()
    }

    /// The templates that the files below `dir` ask for, each with the
    /// first file that does. Empty until the files are listed
    /// ([`Ide::request_file_list`]).
    pub fn ignore_suggestions(&self, dir: &Path) -> Vec<(&'static Template, String)> {
        let below = self
            .listed_files()
            .iter()
            .filter_map(|p| p.strip_prefix(dir).ok());
        templates::suggested(below)
            .into_iter()
            .map(|(template, path)| (template, slash(path)))
            .collect()
    }

    /// What adding the templates `ids` to the file of `dir` adds and leaves
    /// out. What it hides follows in [`Ide::ignore_effect`].
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    pub fn draft_ignore_file(&mut self, dir: &Path, ids: &[&str]) -> Result<Addition, String> {
        let file = dir.join(FILE);
        let (_, before) = self.end_of(&file)?;
        let addition = templates::add(&before, &chosen(ids));
        let after = format!("{before}{}", addition.text);
        let question = Question {
            file,
            before,
            after,
        };
        if self.ignore_files.asked.as_ref() != Some(&question) {
            self.ignore_files.asked = Some(question);
            self.ignore_files.effect = None;
            self.ignore_effect_next();
        }
        Ok(addition)
    }

    /// What the last draft would do, once that is known.
    pub fn ignore_effect(&self) -> Option<&Arc<Effect>> {
        self.ignore_files.effect.as_ref()
    }

    /// Whether what the last draft would do is being worked out. `false`
    /// with no [`Ide::ignore_effect`]: nobody can say, for want of a
    /// repository or of its rules.
    pub fn ignore_effect_coming(&self) -> bool {
        self.ignore_files.running.is_some()
    }

    fn ignore_effect_next(&mut self) {
        let state = &self.ignore_files;
        let (None, None, Some(question)) = (&state.running, &state.effect, &state.asked) else {
            return;
        };
        let question = question.clone();
        let (file, rules) = (&question.file, &self.exclusions);
        let (Some(before), Some(after), Some(dir)) = (
            rules.supposing(file, &question.before),
            rules.supposing(file, &question.after),
            file.parent(),
        ) else {
            return;
        };
        let work = Work {
            before,
            after,
            dir: dir.to_path_buf(),
            files: self.listed_files_shared(),
        };
        if let Ok(ticket) = self.background.submit(Job::IgnoreRules(Box::new(work))) {
            self.jobs.insert(ticket, PendingJob::IgnoreRules);
            self.ignore_files.running = Some(question);
        }
    }

    pub(super) fn finish_ignore_effect(&mut self, outcome: Outcome) {
        let ran = self.ignore_files.running.take();
        if let Outcome::IgnoreRules(effect) = outcome
            && ran.is_some()
            && ran == self.ignore_files.asked
        {
            self.ignore_files.effect = Some(Arc::new(*effect));
        } else if ran != self.ignore_files.asked {
            self.ignore_effect_next();
        }
    }

    /// Forget the draft.
    pub fn clear_ignore_draft(&mut self) {
        self.ignore_files.asked = None;
        self.ignore_files.effect = None;
    }

    /// The change that adds the templates `ids` to the file of `dir`, for
    /// review.
    ///
    /// # Errors
    ///
    /// When there is nothing to add, or the file cannot be read.
    pub fn propose_ignore_file(&self, dir: &Path, ids: &[&str]) -> Result<EditProposal, String> {
        let file = dir.join(FILE);
        if self.owner_root(&file).is_none() {
            return Err("The folder is outside the workspace.".into());
        }
        let (target, text) = self.end_of(&file)?;
        let chosen = chosen(ids);
        let addition = templates::add(&text, &chosen);
        if addition.text.is_empty() {
            return Err("The file has these rules already.".into());
        }
        let end = text.chars().count();
        let names: Vec<_> = chosen.iter().map(|t| t.name).collect();
        let many = if addition.added == 1 { "rule" } else { "rules" };
        Ok(EditProposal {
            kind: Default::default(),
            title: format!("Add Rules to {FILE}"),
            source: ProposalSource::User,
            explanation: format!("Add {} {many} for {}.", addition.added, names.join(", ")),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target,
                edits: vec![TextChange::chars(end..end, addition.text)],
            }],
        })
    }

    /// What the provider says of paths, one a line, within `root`. A `/` at
    /// the end names a folder. Unsaved rule files count as they are in the
    /// editor.
    ///
    /// # Errors
    ///
    /// The first path that is not one within the folder.
    pub fn test_ignore_rules(&self, root: &Path, paths: &str) -> Result<Vec<Verdict>, String> {
        let lines = paths.lines().map(str::trim).filter(|l| !l.is_empty());
        let mut out = Vec::new();
        for line in lines.take(MAX_TESTED) {
            let inside = Path::new(line)
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
            if !inside {
                return Err(format!("{line} is not a path within the folder."));
            }
            // Without `.` and doubled separators, as rules are matched.
            let parts = Path::new(line).components();
            let parts = parts.filter(|c| matches!(c, Component::Normal(_)));
            let path = root.join(parts.collect::<PathBuf>());
            let meta = std::fs::symlink_metadata(&path).ok();
            let is_dir = meta
                .as_ref()
                .map_or(line.ends_with('/'), std::fs::Metadata::is_dir);
            let rules = self.ignore_rules_as_edited(&path);
            out.push(Verdict {
                path: line.to_owned(),
                missing: meta.is_none(),
                status: rules.as_ref().and_then(|r| r.status(&path, is_dir)),
                why: rules.as_ref().and_then(|r| r.explain(&path, is_dir)),
            });
        }
        Ok(out)
    }

    /// The rules for `path`, with the rule files that are open as they are
    /// in the editor.
    fn ignore_rules_as_edited(&self, path: &Path) -> Option<Arc<dyn IgnoreRules>> {
        let mut rules = self.exclusions.deciding_rules(path)?;
        for doc in self.documents.values() {
            let named = doc.path.file_name().is_some_and(|n| n == FILE);
            let above = doc.path.parent().is_some_and(|dir| path.starts_with(dir));
            if named
                && above
                && doc.is_dirty()
                && let Some(edited) = rules.supposing(&doc.path, &doc.text.text())
            {
                rules = edited;
            }
        }
        Some(rules)
    }
}

/// In the catalogue's order, whatever the order of `ids`.
fn chosen(ids: &[&str]) -> Vec<&'static Template> {
    let all = templates::TEMPLATES.iter();
    all.filter(|t| ids.contains(&t.id)).collect()
}
