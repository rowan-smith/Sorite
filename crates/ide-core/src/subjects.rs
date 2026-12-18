//! Subject contexts for commands (ADR 0080 decision 4, AW-003).
//!
//! A context action on something that is not a file (a symbol, a problem,
//! a test, a changed file, a stack frame, a reference) runs on a
//! *subject*. The frontend names what the person pointed at with what it
//! can see (a test's project and id, a problem's file, position and
//! message); the core checks the thing exists in its own state and hands
//! back an opaque [`SubjectId`]. A command then runs on that id through the
//! one dispatch path ([`Ide::execute_command_on`]), which looks the subject
//! up again and checks it still exists. Request data never names a subject
//! directly: an id the core did not hand out, one handed out for another
//! kind, or one whose thing has gone, is refused.
//!
//! Bounded: at most [`MAX_SUBJECTS`] live ids; handing out another drops
//! the oldest, whose menu then says the item is gone.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::Ide;
use crate::commands::MenuLocation;
use crate::documents::DocumentId;

/// Live subject ids kept; the oldest goes first.
pub const MAX_SUBJECTS: usize = 64;

/// What kind of thing a subject is; each has its own menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SubjectKind {
    Symbol,
    Diagnostic,
    Test,
    Change,
    StackFrame,
    Reference,
}

impl SubjectKind {
    pub const ALL: [SubjectKind; 6] = [
        Self::Symbol,
        Self::Diagnostic,
        Self::Test,
        Self::Change,
        Self::StackFrame,
        Self::Reference,
    ];

    /// The menu listing commands for this kind.
    pub fn menu(self) -> MenuLocation {
        match self {
            Self::Symbol => MenuLocation::SymbolContext,
            Self::Diagnostic => MenuLocation::DiagnosticContext,
            Self::Test => MenuLocation::TestContext,
            Self::Change => MenuLocation::ChangeContext,
            Self::StackFrame => MenuLocation::StackFrameContext,
            Self::Reference => MenuLocation::ReferenceContext,
        }
    }

    /// In words, for messages ("run it on a test").
    pub fn label(self) -> &'static str {
        match self {
            Self::Symbol => "a symbol",
            Self::Diagnostic => "a problem",
            Self::Test => "a test",
            Self::Change => "a changed file",
            Self::StackFrame => "a stack frame",
            Self::Reference => "a reference",
        }
    }
}

/// An opaque handle the core gave out for one subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubjectId(pub u64);

/// A subject as the core resolved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// A position in an open document, at the revision it was resolved
    /// for (an edit makes it stale).
    Symbol {
        document: DocumentId,
        revision: u64,
        offset: usize,
    },
    /// A problem the Problems view lists: file, zero-based line and UTF-16
    /// column, message.
    Diagnostic {
        path: PathBuf,
        line: u32,
        column: u32,
        message: String,
    },
    /// A test, suite or (with an empty id) a whole project of the test
    /// explorer.
    Test { project: String, test: String },
    /// A changed path of a repository.
    Change {
        provider: String,
        root: PathBuf,
        path: PathBuf,
    },
    /// A frame of a stopped debug session.
    StackFrame { session: u64, frame: i64 },
    /// A location inside an open folder (one-based line and column).
    Reference {
        path: PathBuf,
        line: u32,
        column: u32,
    },
}

impl Subject {
    pub fn kind(&self) -> SubjectKind {
        match self {
            Self::Symbol { .. } => SubjectKind::Symbol,
            Self::Diagnostic { .. } => SubjectKind::Diagnostic,
            Self::Test { .. } => SubjectKind::Test,
            Self::Change { .. } => SubjectKind::Change,
            Self::StackFrame { .. } => SubjectKind::StackFrame,
            Self::Reference { .. } => SubjectKind::Reference,
        }
    }
}

/// The live subject ids.
#[derive(Debug, Default)]
pub(crate) struct Subjects {
    next: u64,
    live: VecDeque<(SubjectId, Subject)>,
}

impl Subjects {
    fn add(&mut self, subject: Subject) -> SubjectId {
        // The same thing asked twice gets the same id.
        if let Some((id, _)) = self.live.iter().find(|(_, s)| *s == subject) {
            return *id;
        }
        self.next += 1;
        let id = SubjectId(self.next);
        if self.live.len() >= MAX_SUBJECTS {
            self.live.pop_front();
        }
        self.live.push_back((id, subject));
        id
    }

    fn get(&self, id: SubjectId) -> Option<&Subject> {
        self.live.iter().find(|(i, _)| *i == id).map(|(_, s)| s)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.live.len()
    }
}

/// The reason given for an id that is not (or no longer) live.
const GONE: &str = "that item is gone; open its menu again";

impl Ide {
    /// The symbol at char `offset` of open document `document`.
    pub fn subject_symbol(
        &mut self,
        document: DocumentId,
        offset: usize,
    ) -> Result<SubjectId, String> {
        let doc = self.document(document).ok_or("the document is not open")?;
        if offset > doc.text.len_chars() {
            return Err("the position is outside the document".into());
        }
        let revision = doc.revision().0;
        Ok(self.subjects.add(Subject::Symbol {
            document,
            revision,
            offset,
        }))
    }

    /// The problem of `path` at zero-based `line` and UTF-16 `column`
    /// with `message`, as [`Ide::problems`] lists it.
    pub fn subject_diagnostic(
        &mut self,
        path: &Path,
        line: u32,
        column: u32,
        message: &str,
    ) -> Result<SubjectId, String> {
        let subject = Subject::Diagnostic {
            path: path.to_path_buf(),
            line,
            column,
            message: message.to_owned(),
        };
        self.subject_exists(&subject)?;
        Ok(self.subjects.add(subject))
    }

    /// Test `test` of `project` (a suite, a test, or with an empty `test`
    /// the whole project).
    pub fn subject_test(&mut self, project: &str, test: &str) -> Result<SubjectId, String> {
        let subject = Subject::Test {
            project: project.to_owned(),
            test: test.to_owned(),
        };
        self.subject_exists(&subject)?;
        Ok(self.subjects.add(subject))
    }

    /// Changed `path` of the repository at `root`.
    pub fn subject_change(&mut self, root: &Path, path: &Path) -> Result<SubjectId, String> {
        let provider = self
            .vcs_repositories()
            .into_iter()
            .find(|r| r.root == root)
            .map(|r| r.provider)
            .ok_or("no repository is open there")?;
        let subject = Subject::Change {
            provider,
            root: root.to_path_buf(),
            path: path.to_path_buf(),
        };
        self.subject_exists(&subject)?;
        Ok(self.subjects.add(subject))
    }

    /// Frame `frame` of debug session `session`, as it shows.
    pub fn subject_stack_frame(&mut self, session: u64, frame: i64) -> Result<SubjectId, String> {
        let subject = Subject::StackFrame { session, frame };
        self.subject_exists(&subject)?;
        Ok(self.subjects.add(subject))
    }

    /// A location (one-based line and column) inside an open folder.
    pub fn subject_reference(
        &mut self,
        path: &Path,
        line: u32,
        column: u32,
    ) -> Result<SubjectId, String> {
        let subject = Subject::Reference {
            path: path.to_path_buf(),
            line,
            column,
        };
        self.subject_exists(&subject)?;
        Ok(self.subjects.add(subject))
    }

    /// A live subject by id.
    pub fn subject(&self, id: SubjectId) -> Option<&Subject> {
        self.subjects.get(id)
    }

    /// The menu of subject `id`: the commands listed for its kind, judged
    /// as [`Ide::execute_command_on`] judges them. Empty for an id that is
    /// not live.
    pub fn subject_menu(&self, id: SubjectId) -> Vec<crate::commands::MenuItem> {
        let Some(subject) = self.subjects.get(id) else {
            return Vec::new();
        };
        let kind = subject.kind();
        self.context_menu(kind.menu(), None, crate::commands::CommandState::default())
            .into_iter()
            .filter(|item| {
                self.commands()
                    .get(&item.id)
                    .is_some_and(|c| c.meta.subject == Some(kind))
            })
            .collect()
    }

    /// Run command `id` for the person on subject `subject`. Refused when
    /// the id is not live, the command takes another kind of subject (or
    /// none), or the thing has gone since the id was handed out.
    pub fn execute_command_on(
        &mut self,
        id: &str,
        subject: SubjectId,
    ) -> Result<crate::CommandOutcome, String> {
        let found = self.subjects.get(subject).cloned().ok_or(GONE)?;
        let takes = self
            .commands()
            .get(id)
            .ok_or_else(|| format!("unknown command `{id}`"))?
            .meta
            .subject;
        if takes != Some(found.kind()) {
            return Err(match takes {
                Some(kind) => format!("`{id}` runs on {}", kind.label()),
                None => format!("`{id}` does not run on {}", found.kind().label()),
            });
        }
        self.subject_exists(&found)?;
        self.dispatch_on(&crate::access::user(), id, &found)
    }

    /// Whether `subject` is still there, in the core's own state.
    pub(crate) fn subject_exists(&self, subject: &Subject) -> Result<(), String> {
        let ok = match subject {
            Subject::Symbol {
                document,
                revision,
                offset,
            } => {
                let doc = self.document(*document).ok_or("the document was closed")?;
                if doc.revision().0 != *revision {
                    return Err("the document changed; open the menu again".into());
                }
                *offset <= doc.text.len_chars()
            }
            Subject::Diagnostic {
                path,
                line,
                column,
                message,
            } => self.problems().iter().any(|f| {
                &f.path == path
                    && f.problems.iter().any(|p| {
                        p.position.line == *line
                            && p.position.character == *column
                            && &p.message == message
                    })
            }),
            Subject::Test { project, test } => {
                self.test_projects().iter().any(|p| &p.id == project)
                    && (test.is_empty() || self.test_node(project, test).is_some())
            }
            Subject::Change {
                provider,
                root,
                path,
            } => self
                .vcs_changes(provider, root)
                .iter()
                .any(|(p, _)| p == path),
            Subject::StackFrame { session, frame } => self
                .debug_session_by_id(*session)
                .is_some_and(|s| s.frames().iter().any(|f| f.id == *frame)),
            Subject::Reference { path, line, column } => {
                *line > 0 && *column > 0 && self.owner_root(path).is_some() && path.is_file()
            }
        };
        if ok {
            Ok(())
        } else {
            Err(format!("{} is not there any more", subject.kind().label()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_bounded_and_the_oldest_goes_first() {
        let mut s = Subjects::default();
        let first = s.add(Subject::StackFrame {
            session: 1,
            frame: 0,
        });
        assert_eq!(
            s.add(Subject::StackFrame {
                session: 1,
                frame: 0
            }),
            first,
            "the same thing gets the same id"
        );
        for frame in 1..=MAX_SUBJECTS as i64 {
            s.add(Subject::StackFrame { session: 1, frame });
        }
        assert_eq!(s.len(), MAX_SUBJECTS);
        assert!(s.get(first).is_none());
        assert!(s.get(SubjectId(u64::MAX)).is_none());
    }
}
