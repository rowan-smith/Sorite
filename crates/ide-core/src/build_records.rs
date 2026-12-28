//! What Sorite knows about programs it built (ADR 0118): from what, and
//! whether that is still so.
//!
//! Kept in memory, and only while an agent session is live. A record says
//! no more than was seen: without one, or when the build tool did not name
//! what it read, a program is *unverifiable*, never current.
//!
//! Values and file reads only; never used on the owner thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use ide_languages::provider::LanguageProvider;
use ide_process::Holder;
use serde::Serialize;

use crate::applied_changes::AppliedChange;
use crate::build_fingerprint::{FileMark, Stamp};
use crate::build_outputs::{Listed, ProjectFiles, exchanged, is_cache};

/// Records kept; the oldest go first.
pub(crate) const MAX_RECORDS: usize = 32;
/// Largest program whose content is compared.
const MAX_PROGRAM_BYTES: u64 = 1024 * 1024 * 1024;
/// Inputs of one program, and what is read of them in all.
const MAX_INPUTS: usize = 20_000;
const MAX_INPUT_BYTES: u64 = 256 * 1024 * 1024;

/// Whether a program is what its sources say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProgramState {
    /// Sorite saw it built, and neither it nor what it was built from
    /// changed since that build started.
    Current,
    Outdated,
    /// Nobody can say.
    Unverifiable,
}

impl ProgramState {
    pub fn label(self) -> &'static str {
        match self {
            ProgramState::Current => "up to date",
            ProgramState::Outdated => "out of date",
            ProgramState::Unverifiable => "not known to be up to date",
        }
    }
}

/// What a look at a program found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgramCheck {
    pub state: ProgramState,
    /// Why, in words.
    pub reason: String,
    /// The task run that built it, when Sorite did.
    pub built_by: Option<u64>,
    /// The digest of the approved build, when an agent's build made it.
    pub plan: Option<String>,
    /// Proposals already applied when that build started, all of whose
    /// files it read.
    #[serde(skip)]
    pub(crate) applied: Vec<u64>,
    /// The others, with the files that it did not name as read. They can be
    /// in the program all the same: nobody said so.
    #[serde(skip)]
    pub(crate) not_named: Vec<(u64, Vec<PathBuf>)>,
    /// An agent's build made it, and something else wrote it since.
    #[serde(skip)]
    pub(crate) replaced: bool,
    /// Everything the build could use was compared: an agent's build.
    #[serde(skip)]
    pub(crate) compared: bool,
    /// The file as it was when it was looked at.
    #[serde(skip)]
    pub(crate) stamp: Option<Stamp>,
}

impl ProgramCheck {
    /// As an agent may be told: the person's own builds take over what lies
    /// in their folder, and nobody compared that.
    pub(crate) fn for_an_agent(mut self) -> Self {
        if self.state == ProgramState::Current && !self.compared {
            self.state = ProgramState::Unverifiable;
            self.reason = "the person's build made it, and Sorite did not compare the earlier results which that build used".into();
        }
        self
    }

    pub(crate) fn unknown(why: &str) -> Self {
        Self {
            state: ProgramState::Unverifiable,
            reason: why.to_owned(),
            built_by: None,
            plan: None,
            applied: Vec::new(),
            not_named: Vec::new(),
            replaced: false,
            compared: false,
            stamp: None,
        }
    }
}

/// A look at a program on another thread.
#[derive(Debug, Default)]
pub(crate) struct Looking(std::sync::Mutex<Option<ProgramCheck>>);

impl Looking {
    pub(crate) fn fill(&self, found: ProgramCheck) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(found);
    }

    pub(crate) fn now(&self) -> Option<ProgramCheck> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// One program of one build.
#[derive(Debug, Clone)]
pub(crate) struct BuildRecord {
    pub(crate) run: u64,
    pub(crate) project: String,
    pub(crate) holder: Holder,
    pub(crate) program: PathBuf,
    file: FileMark,
    /// The content of the program as the last build made it that Sorite saw
    /// to its end and that had nothing doubtful about it. A build with
    /// nothing to do makes no program, so it says nothing about who did.
    seen: Option<[u8; 32]>,
    /// `None`: the tool did not name them.
    inputs: Option<Vec<(PathBuf, FileMark)>>,
    /// Folders it named, with all that was in them.
    folders: Option<Listed>,
    /// What decides how it is built; a file that did not exist has no
    /// stamp.
    definition: Vec<(PathBuf, FileMark)>,
    /// What changed while it was built.
    changed: Option<String>,
    /// Why nothing can be said, whatever the files look like.
    pub(crate) doubt: Option<String>,
    pub(crate) plan: Option<String>,
    applied: Vec<u64>,
    not_named: Vec<(u64, Vec<PathBuf>)>,
    /// Every file of the project, for a build whose tool does not say all
    /// it read.
    files: Option<Arc<ProjectFiles>>,
}

/// What is known of a build when it ends.
pub(crate) struct Ended<'a> {
    pub(crate) run: u64,
    pub(crate) project: &'a str,
    pub(crate) holder: Holder,
    pub(crate) started: SystemTime,
    pub(crate) plan: Option<String>,
    /// Proposals that were in the files from its start to its end.
    pub(crate) applied: &'a [&'a AppliedChange],
    /// Why nothing can be said about what it made.
    pub(crate) doubt: Option<String>,
    /// What the project was while it was built.
    pub(crate) files: Option<Arc<ProjectFiles>>,
    /// What decided how it was built, as the approval of an agent's build
    /// names it: more than the build tool's own list, such as the files a
    /// build script is made of.
    pub(crate) definition: Vec<PathBuf>,
    /// Those of them that every build of the project reads.
    pub(crate) settings: Vec<PathBuf>,
    /// Those of the packages that it said it built.
    pub(crate) manifests: Vec<PathBuf>,
    /// Files with changes the person had not saved, by their real paths.
    pub(crate) unsaved: &'a [PathBuf],
}

fn same(was: &FileMark, path: &Path) -> bool {
    let Some(stamp) = was.stamp else {
        return false;
    };
    let now = Stamp::of(path);
    // On Unix the time of the last change is the system's own.
    if cfg!(unix) && now == Some(stamp) {
        return true;
    }
    match (was.content, now) {
        (_, None) => false,
        (Some(content), Some(now)) => {
            now.len() == stamp.len() && FileMark::read(path, stamp.len()).content == Some(content)
        }
        (None, Some(now)) => now == stamp,
    }
}

impl BuildRecord {
    /// Of `program`, which the build `ended` just reported. `fresh`: the
    /// tool said that there was nothing to do. `seen`: what the record
    /// before it knew of the program ([`seen`]).
    pub(crate) fn make(
        ended: &Ended<'_>,
        program: &Path,
        fresh: bool,
        seen: Option<[u8; 32]>,
        provider: &dyn LanguageProvider,
    ) -> Self {
        let file = FileMark::read(program, MAX_PROGRAM_BYTES);
        // What a build script writes into the output folder changes during
        // the build, as it should.
        let own = ended.files.as_deref();
        let mut doubt = ended.doubt.clone().or_else(|| {
            file.stamp
                .is_none()
                .then(|| "the program changed while Sorite looked at it".to_owned())
        });
        // The build tool compares times. It takes a program that something
        // else wrote for its own.
        if fresh && doubt.is_none() && (seen.is_none() || seen != file.content) {
            doubt = Some(
                "the build tool had nothing to do, and Sorite did not see it make the program that is there; the person has to clean the project, so that the program is built again"
                    .into(),
            );
        }
        let left = ended.files.as_ref();
        if doubt.is_none() && left.is_some_and(|f| !f.left(program, file.stamp)) {
            doubt = Some("the program is not the one the build left".into());
        }
        // What is reached through a link can be exchanged without a trace in
        // the folder the person approved.
        if doubt.is_none()
            && crate::workspace::canonicalize(program).ok().as_deref() != Some(program)
        {
            doubt = Some("the program is reached through a link".into());
        }
        // Its files were compared, and not that they are the same ones.
        if doubt.is_none()
            && let Some((link, place)) = own.and_then(|own| own.led_elsewhere(Some(ended.started)))
        {
            doubt = Some(format!(
                "{} changed while the program was built, and the project's link {} leads there",
                name_of(&place),
                name_of(link)
            ));
        }
        let mut changed = None;
        // Changed after this, a file was not surely read as it is now.
        let limit = if fresh {
            file.stamp.and_then(|s| s.modified())
        } else {
            Some(ended.started)
        };
        let mut left = MAX_INPUT_BYTES;
        let (inputs, definition) = match provider.build_inputs(program) {
            Some(found) => (Some(found.files), found.definition),
            None => (None, Vec::new()),
        };
        // The whole output folder has the mark of a cache; the project can
        // lie in another one that has it too.
        let holds_project = |f: &Path| definition.iter().any(|d| d.starts_with(f) && d.exists());
        let output = program.ancestors().skip(1).find(|folder| is_cache(folder));
        let output = output.filter(|f| !holds_project(f)).or(program.parent());
        let result = |path: &Path| match own {
            Some(own) => own.wrote_to(path),
            None => output.is_some_and(|o| path.starts_with(o)),
        };
        // A script can name a folder, for all that is in it.
        let (folders, inputs) = match inputs {
            Some(paths) => {
                let (folders, files): (Vec<_>, Vec<_>) =
                    paths.into_iter().partition(|path| path.is_dir());
                (folders, Some(files))
            }
            None => (Vec::new(), None),
        };
        // What the build wrote itself is compared as its result.
        let folders: Vec<_> = folders.into_iter().filter(|f| !result(f)).collect();
        // Why nothing is said about them although nothing went wrong.
        let mut unread = None;
        if let Some(own) = own
            && let Some(place) = folders.iter().find_map(|f| own.exchanged(f, limit))
        {
            changed = Some(name_of(&place));
        }
        let folders = if let Some(folder) = folders.first() {
            let listed = match own {
                Some(project) => Listed::of(folders.clone(), project),
                // The person's builds do not wait for that.
                None => {
                    let why = format!(
                        "a script of the build names the folder {}, and Sorite does not compare folders for the person's builds",
                        name_of(folder)
                    );
                    unread = Some(why.clone());
                    Err(why)
                }
            };
            match listed {
                Ok(listed) => {
                    let newer = || listed.newer_than(limit).cloned();
                    let led = || listed.links().find_map(|l| own?.exchanged(l, limit));
                    if changed.is_none() {
                        changed = newer().or_else(led).map(|p| name_of(&p));
                    }
                    Some(listed)
                }
                Err(why) => {
                    doubt.get_or_insert(why);
                    None
                }
            }
        } else {
            None
        };
        let listed = || folders.iter().flat_map(Listed::files);
        // A change that lies in the project and not in what was read is not
        // in the program: a text about it, a file no module names.
        // A folder that a script names says when to run it again, not what
        // it read there. Of the settings only those count that were in
        // force: a tool looks in more places than it reads from.
        let read = inputs
            .iter()
            .flatten()
            .chain(&ended.manifests)
            .chain(&ended.settings);
        let read = read
            .filter_map(|path| crate::workspace::canonicalize(path).ok())
            .collect();
        let (not_named, applied): (Vec<_>, Vec<_>) = ended
            .applied
            .iter()
            .map(|change| (change.id, change.not_read(&read)))
            .partition(|(_, files)| !files.is_empty());
        let mut touched = None;
        let definition: std::collections::BTreeSet<PathBuf> = definition
            .iter()
            .cloned()
            .chain(ended.definition.iter().cloned())
            .collect();
        let definition = definition
            .into_iter()
            .take(MAX_INPUTS)
            .map(|path| {
                let mark = FileMark::read(&path, left);
                left -= mark.stamp.map_or(0, |s| s.len()).min(left);
                // The build tool looks at these in every build, also when
                // there is nothing to do.
                if mark.stamp.and_then(|s| s.changed()) > Some(ended.started) {
                    touched.get_or_insert_with(|| name_of(&path));
                }
                (path, mark)
            })
            .collect();
        // The person reads what is in the editor, and the program is built
        // from what is on disk.
        if doubt.is_none() && !ended.unsaved.is_empty() {
            let real =
                |p: &PathBuf| crate::workspace::canonicalize(p).unwrap_or_else(|_| p.clone());
            doubt = inputs
                .iter()
                .flatten()
                .chain(listed())
                .take(MAX_INPUTS)
                .find(|p| ended.unsaved.contains(&real(p)))
                .map(|p| format!("the person has unsaved changes in {}", name_of(p)));
        }
        // By folder: many files are in the same one.
        let mut asked = std::collections::BTreeMap::new();
        let mut elsewhere = |path: &Path| {
            let look = || match own {
                Some(own) => own.exchanged(path, limit),
                None => exchanged(path, limit),
            };
            let link = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
            if link || !path.exists() {
                return look();
            }
            let folder = path.parent().map(Path::to_path_buf);
            asked.entry(folder).or_insert_with(look).clone()
        };
        let inputs = inputs.map(|paths| {
            if paths.len() > MAX_INPUTS {
                doubt.get_or_insert_with(|| {
                    format!("it is built from more than {MAX_INPUTS} files")
                });
            }
            paths
                .into_iter()
                .take(MAX_INPUTS)
                .map(|path| {
                    let mark = FileMark::read(&path, left);
                    left -= mark.stamp.map_or(0, |s| s.len()).min(left);
                    let written = mark.stamp.and_then(|s| s.changed());
                    // It can name a file that need not be there.
                    let gone = mark.stamp.is_none() && !path.exists();
                    if result(&path) {
                        // Compared as a result.
                    } else if !gone && (mark.stamp.is_none() || written > limit) {
                        changed.get_or_insert_with(|| name_of(&path));
                    } else if (gone || own.is_some())
                        && let Some(place) = elsewhere(&path)
                    {
                        doubt.get_or_insert_with(|| {
                            format!(
                                "{} changed while the program was built, and Sorite cannot tell whether the build read {} as it is now",
                                name_of(&place),
                                name_of(&path)
                            )
                        });
                    }
                    (path, mark)
                })
                .collect()
        });
        let seen = if fresh {
            seen
        } else {
            file.content.filter(|_| {
                (doubt.is_none() || doubt == unread) && changed.is_none() && touched.is_none()
            })
        };
        Self {
            seen,
            run: ended.run,
            project: ended.project.to_owned(),
            holder: ended.holder,
            program: program.to_path_buf(),
            file,
            inputs,
            folders,
            definition,
            changed: changed
                .map(|name| (name, fresh))
                .or_else(|| touched.map(|name| (name, false)))
                .map(|(name, missed)| {
                if missed {
                    format!("{name} changed after the program was built, and the build tool did not build it again")
                } else {
                    format!("{name} changed while the program was built")
                }
            }),
            doubt,
            plan: ended.plan.clone(),
            applied: applied.into_iter().map(|(id, _)| id).collect(),
            not_named,
            files: ended.files.clone(),
        }
    }

    fn state(&self) -> (ProgramState, String) {
        if Stamp::of(&self.program).is_none() {
            let why = match self.holder {
                // Sorite removes what an agent built itself, when another
                // build needs the place or that build is tried again.
                Holder::AgentSession(_) => {
                    "the program is no longer there; the agent can build it again"
                }
                _ => "the program is no longer there",
            };
            return (ProgramState::Outdated, why.into());
        }
        if !same(&self.file, &self.program) {
            return (
                ProgramState::Outdated,
                "something else wrote the program after Sorite's last build of it".into(),
            );
        }
        if let Some(why) = &self.doubt {
            return (ProgramState::Unverifiable, why.clone());
        }
        if let Some(why) = &self.changed {
            return (ProgramState::Outdated, why.clone());
        }
        let Some(inputs) = &self.inputs else {
            return (
                ProgramState::Unverifiable,
                "the build tool did not say what it built the program from".into(),
            );
        };
        let moved = |(path, mark): &&(PathBuf, FileMark)| {
            if mark.stamp.is_none() && mark.content.is_none() {
                path.exists()
            } else {
                !same(mark, path)
            }
        };
        match inputs
            .iter()
            .find(moved)
            .or_else(|| self.definition.iter().find(moved))
            .map(|(path, _)| path.clone())
            .or_else(|| self.folders.as_ref().and_then(Listed::changed))
        {
            Some(path) => (
                ProgramState::Outdated,
                format!("{} changed since the program was built", name_of(&path)),
            ),
            None => match self.files.as_ref().and_then(|f| f.moved()) {
                Some(why) => (ProgramState::Unverifiable, why),
                None => (
                    ProgramState::Current,
                    "nothing it was built from changed since".into(),
                ),
            },
        }
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Look at `program`, with Sorite's `record` of it if there is one.
pub(crate) fn check(
    record: Option<&BuildRecord>,
    provider: Option<&dyn LanguageProvider>,
    program: &Path,
) -> ProgramCheck {
    // Taken first: a change during the look shows as another stamp when the
    // program is started.
    let stamp = Stamp::of(program);
    let Some(record) = record else {
        // Times cannot make a program current, but they can show that it is
        // not.
        let built = stamp.and_then(|s| s.modified());
        let newer = provider
            .and_then(|p| p.build_inputs(program))
            .into_iter()
            .flat_map(|found| found.files)
            .take(MAX_INPUTS)
            .find(|path| Stamp::of(path).is_none_or(|s| s.modified() > built));
        let (state, reason) = match newer {
            Some(path) => (
                ProgramState::Outdated,
                format!("{} is newer than the program", name_of(&path)),
            ),
            None => (
                ProgramState::Unverifiable,
                "Sorite did not see it being built".into(),
            ),
        };
        return ProgramCheck {
            state,
            reason,
            built_by: None,
            plan: None,
            applied: Vec::new(),
            not_named: Vec::new(),
            replaced: false,
            compared: false,
            stamp,
        };
    };
    let (state, reason) = record.state();
    ProgramCheck {
        state,
        reason,
        built_by: Some(record.run),
        plan: record.plan.clone(),
        applied: record.applied.clone(),
        not_named: record.not_named.clone(),
        replaced: matches!(record.holder, Holder::AgentSession(_))
            && stamp.is_some()
            && !same(&record.file, program),
        compared: record.files.is_some(),
        stamp,
    }
}

/// Add what a build made, in place of what was known of those programs.
pub(crate) fn keep(records: &mut Vec<BuildRecord>, made: Vec<BuildRecord>) {
    records.retain(|r| !made.iter().any(|m| m.program == r.program));
    records.extend(made);
    let extra = records.len().saturating_sub(MAX_RECORDS);
    records.drain(..extra);
}

/// What the record of `program` knows of its content.
pub(crate) fn seen(records: &[BuildRecord], program: &Path) -> Option<[u8; 32]> {
    records.iter().find(|r| r.program == program)?.seen
}

/// A build of `project` was stopped: what it left behind is anyone's guess.
pub(crate) fn stopped(records: &mut [BuildRecord], project: &str) {
    for record in records.iter_mut().filter(|r| r.project == project) {
        record.doubt = Some("a later build of the project was stopped before it ended".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_languages::provider::{
        BuildInputs, ProjectDescriptor, ProviderError, ProviderId, ProviderRole, TaskDescriptor,
        TaskPlan,
    };
    use std::fs;
    use std::time::Duration;

    /// Names `main.src` as the input and `build.conf` as the definition.
    #[derive(Debug)]
    struct Tool {
        id: ProviderId,
        names: bool,
    }

    impl LanguageProvider for Tool {
        fn id(&self) -> &ProviderId {
            &self.id
        }
        fn roles(&self) -> &[ProviderRole] {
            &[]
        }
        fn tasks(&self, _: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
            Ok(Vec::new())
        }
        fn resolve_task(
            &self,
            _: &ProjectDescriptor,
            _: &TaskDescriptor,
        ) -> Result<TaskPlan, ProviderError> {
            Err(ProviderError::Invalid("none".into()))
        }
        fn build_inputs(&self, program: &Path) -> Option<BuildInputs> {
            let folder = program.parent()?.parent()?;
            self.names.then(|| BuildInputs {
                files: vec![folder.join("main.src")],
                definition: vec![folder.join("build.conf")],
            })
        }
    }

    struct Case {
        dir: tempfile::TempDir,
        tool: Tool,
        program: PathBuf,
    }

    impl Case {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = crate::workspace::canonicalize(dir.path()).unwrap();
            fs::create_dir(root.join("out")).unwrap();
            fs::write(root.join("main.src"), "one").unwrap();
            let program = root.join("out").join("app");
            fs::write(&program, "program one").unwrap();
            Self {
                dir,
                tool: Tool {
                    id: ProviderId::parse("test.tool/p").unwrap(),
                    names: true,
                },
                program,
            }
        }

        fn made(&self, started: SystemTime, fresh: bool) -> BuildRecord {
            BuildRecord::make(
                &Ended {
                    files: None,
                    run: 3,
                    project: "p",
                    holder: Holder::AgentSession(1),
                    started,
                    plan: None,
                    applied: &[],
                    doubt: None,
                    definition: Vec::new(),
                    settings: Vec::new(),
                    manifests: Vec::new(),
                    unsaved: &[],
                },
                &self.program,
                fresh,
                fresh
                    .then(|| FileMark::read(&self.program, 1024).content)
                    .flatten(),
                &self.tool,
            )
        }

        fn check(&self, record: Option<&BuildRecord>) -> ProgramCheck {
            check(record, Some(&self.tool), &self.program)
        }
    }

    fn later() -> SystemTime {
        SystemTime::now() + Duration::from_secs(60)
    }

    #[test]
    fn a_program_is_current_until_something_it_was_built_from_changes() {
        let c = Case::new();
        let record = c.made(later(), false);
        assert_eq!(c.check(Some(&record)).state, ProgramState::Current);
        fs::write(c.dir.path().join("main.src"), "two").unwrap();
        let found = c.check(Some(&record));
        assert_eq!(found.state, ProgramState::Outdated);
        assert!(found.reason.contains("main.src") && !found.replaced);
    }

    #[test]
    fn a_setting_that_appears_makes_it_outdated() {
        let c = Case::new();
        let record = c.made(later(), false);
        fs::write(c.dir.path().join("build.conf"), "x").unwrap();
        let found = c.check(Some(&record));
        assert_eq!(found.state, ProgramState::Outdated);
        assert!(found.reason.contains("build.conf"), "{found:?}");
    }

    #[test]
    fn a_source_changed_during_the_build_makes_it_outdated() {
        let c = Case::new();
        let record = c.made(SystemTime::UNIX_EPOCH, false);
        let found = c.check(Some(&record));
        assert_eq!(found.state, ProgramState::Outdated);
        assert!(found.reason.contains("while"), "{found:?}");
    }

    /// A project can lie in a folder that calls itself a cache.
    #[test]
    fn sources_in_a_cache_are_no_results() {
        let c = Case::new();
        let mark = "Signature: 8a477f597d28d172789f06886806bc55";
        fs::write(c.dir.path().join("CACHEDIR.TAG"), mark).unwrap();
        fs::write(c.dir.path().join("build.conf"), "x").unwrap();
        let record = c.made(SystemTime::UNIX_EPOCH, false);
        let found = c.check(Some(&record));
        assert_eq!(found.state, ProgramState::Outdated, "{found:?}");
        assert!(found.reason.contains("main.src"), "{found:?}");
    }

    /// Cleaning the project would not help, so nobody is told to.
    #[test]
    fn a_folder_that_a_script_names_stays_the_reason() {
        let c = Case::new();
        let folder = c.dir.path().join("main.src");
        fs::remove_file(&folder).unwrap();
        fs::create_dir(&folder).unwrap();
        for fresh in [false, true] {
            let record = c.made(later(), false);
            let record = if fresh {
                nothing_to_do(&c, Some(&record))
            } else {
                record
            };
            let found = c.check(Some(&record));
            assert_eq!(found.state, ProgramState::Unverifiable);
            assert!(found.reason.contains("names the folder"), "{found:?}");
        }
    }

    #[test]
    fn a_program_something_else_wrote_is_told_apart() {
        let c = Case::new();
        let record = c.made(later(), false);
        fs::write(&c.program, "program two").unwrap();
        let found = c.check(Some(&record));
        assert_eq!(found.state, ProgramState::Outdated);
        assert!(found.replaced);
        // Nothing wrote one that is gone.
        fs::remove_file(&c.program).unwrap();
        let found = c.check(Some(&record));
        assert_eq!(found.state, ProgramState::Outdated);
        assert!(!found.replaced);
        assert!(found.reason.contains("no longer there"), "{found:?}");
    }

    /// A build that had nothing to do, after what `before` knew.
    fn nothing_to_do(c: &Case, before: Option<&BuildRecord>) -> BuildRecord {
        let ended = Ended {
            run: 4,
            project: "p",
            holder: Holder::AgentSession(1),
            started: later(),
            plan: None,
            applied: &[],
            doubt: None,
            definition: Vec::new(),
            settings: Vec::new(),
            manifests: Vec::new(),
            unsaved: &[],
            files: None,
        };
        let seen = before.and_then(|b| seen(std::slice::from_ref(b), &c.program));
        BuildRecord::make(&ended, &c.program, true, seen, &c.tool)
    }

    #[test]
    fn a_build_with_nothing_to_do_vouches_only_for_a_program_seen_before() {
        let c = Case::new();
        let state = |r: &BuildRecord| c.check(Some(r)).state;
        // Nobody saw it made.
        let unknown = nothing_to_do(&c, None);
        assert_eq!(state(&unknown), ProgramState::Unverifiable);
        assert!(c.check(Some(&unknown)).reason.contains("clean"));
        assert_eq!(
            state(&nothing_to_do(&c, Some(&unknown))),
            ProgramState::Unverifiable,
            "asking twice does not help"
        );
        let built = c.made(later(), false);
        let again = nothing_to_do(&c, Some(&built));
        assert_eq!(state(&again), ProgramState::Current);
        // Something else writes the program: never again, however often the
        // build tool finds nothing to do.
        fs::write(&c.program, "tampered").unwrap();
        let once = nothing_to_do(&c, Some(&again));
        let twice = nothing_to_do(&c, Some(&once));
        for record in [&once, &twice] {
            assert_eq!(state(record), ProgramState::Unverifiable);
        }
        // Back as it was made.
        fs::write(&c.program, "program one").unwrap();
        assert_eq!(
            state(&nothing_to_do(&c, Some(&twice))),
            ProgramState::Current
        );
    }

    #[test]
    fn what_the_approval_named_counts_later_too() {
        let c = Case::new();
        let helper = c.program.with_file_name("script_helper");
        fs::write(&helper, "one").unwrap();
        let ended = Ended {
            run: 3,
            project: "p",
            holder: Holder::AgentSession(1),
            started: later(),
            plan: None,
            applied: &[],
            doubt: None,
            definition: vec![helper.clone()],
            settings: Vec::new(),
            manifests: Vec::new(),
            unsaved: &[],
            files: None,
        };
        let record = BuildRecord::make(&ended, &c.program, false, None, &c.tool);
        assert_eq!(c.check(Some(&record)).state, ProgramState::Current);
        fs::write(&helper, "two").unwrap();
        let check = c.check(Some(&record));
        assert_eq!(check.state, ProgramState::Outdated);
        assert!(check.reason.contains("script_helper"), "{check:?}");
    }

    #[test]
    fn a_program_made_under_doubt_is_not_vouched_for_later() {
        let c = Case::new();
        // A source changed while it was built.
        let doubtful = c.made(SystemTime::UNIX_EPOCH, false);
        assert!(seen(std::slice::from_ref(&doubtful), &c.program).is_none());
        let next = nothing_to_do(&c, Some(&doubtful));
        assert_eq!(c.check(Some(&next)).state, ProgramState::Unverifiable);
    }

    #[test]
    fn without_a_record_or_named_inputs_nobody_can_say() {
        let mut c = Case::new();
        // A newer file time alone does not make a program current.
        let found = c.check(None);
        assert_eq!(found.state, ProgramState::Unverifiable);
        // It can show that one is not.
        let file = fs::File::options()
            .write(true)
            .open(c.dir.path().join("main.src"))
            .unwrap();
        file.set_modified(later()).unwrap();
        assert_eq!(c.check(None).state, ProgramState::Outdated);
        c.tool.names = false;
        let record = c.made(later(), false);
        assert_eq!(c.check(Some(&record)).state, ProgramState::Unverifiable);
    }

    #[test]
    #[cfg(unix)]
    fn a_program_behind_a_link_is_never_called_current() {
        let mut c = Case::new();
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("app"), "elsewhere").unwrap();
        fs::remove_file(&c.program).unwrap();
        std::os::unix::fs::symlink(elsewhere.path().join("app"), &c.program).unwrap();
        let record = c.made(later(), false);
        assert_eq!(c.check(Some(&record)).state, ProgramState::Unverifiable);
        // The same for a link in the way to it.
        let linked = c.program.with_file_name("other");
        std::os::unix::fs::symlink(elsewhere.path(), &linked).unwrap();
        c.program = linked.join("app");
        let record = c.made(later(), false);
        assert_eq!(c.check(Some(&record)).state, ProgramState::Unverifiable);
    }

    #[test]
    fn a_stopped_build_leaves_the_projects_programs_in_doubt() {
        let c = Case::new();
        let mut records = vec![c.made(later(), false)];
        stopped(&mut records, "another");
        assert_eq!(c.check(records.first()).state, ProgramState::Current);
        stopped(&mut records, "p");
        assert_eq!(c.check(records.first()).state, ProgramState::Unverifiable);
    }
}
