//! Open documents and their relationship to files on disk.
//!
//! Safety rules (implemented in [`crate::fsio`]):
//! - A save never overwrites a file whose content changed on disk since it
//!   was loaded or last saved, unless the user acknowledged that exact
//!   external version.
//! - Saves are atomic and go to the resolved path pinned at open time; a
//!   target or folder that later became a symbolic link is refused.
//! - External changes to a clean document reload it; external changes to a
//!   dirty document are reported and never applied silently.

use std::path::{Path, PathBuf};

use ide_languages::lsp::ServiceKey;
use ide_languages::lsp::lsp_types::{DiagnosticSeverity, Uri};
use ide_languages::{LanguageId, SyntaxTree};
use ide_text::{Document, DocumentError, Revision, Selection};

pub use crate::fsio::{ExternalVersion, Fingerprint};
use crate::fsio::{ReadError, read_bounded};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskState {
    InSync,
    /// Content changed on disk while the buffer has unsaved edits (or the
    /// change could not be loaded).
    ModifiedOnDisk,
    DeletedOnDisk,
    /// The path now names a symbolic link, folder or special file.
    ReplacedOnDisk,
    /// The file exists but cannot be read (permissions, broken folder).
    Inaccessible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Information,
    Hint,
}

impl Severity {
    pub(crate) fn from_lsp(severity: Option<DiagnosticSeverity>) -> Self {
        match severity {
            Some(DiagnosticSeverity::WARNING) => Severity::Warning,
            Some(DiagnosticSeverity::INFORMATION) => Severity::Information,
            Some(DiagnosticSeverity::HINT) => Severity::Hint,
            _ => Severity::Error,
        }
    }
}

/// A diagnostic converted to char offsets of the current text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentDiagnostic {
    pub range: std::ops::Range<usize>,
    pub severity: Severity,
    pub message: String,
    pub source: Option<String>,
}

#[derive(Debug)]
pub struct OpenDocument {
    pub id: DocumentId,
    pub path: PathBuf,
    pub language: LanguageId,
    pub text: Document,
    pub selection: Selection,
    pub preferred_column: Option<usize>,
    pub syntax: Option<SyntaxTree>,
    pub diagnostics: Vec<DocumentDiagnostic>,
    pub(crate) uri: Option<Uri>,
    /// Language service this document is registered with, if any.
    pub(crate) service: Option<ServiceKey>,
    /// The version last loaded or saved; `None` before the first save.
    pub(crate) fingerprint: Option<Fingerprint>,
    pub disk_state: DiskState,
    /// The differing version last seen on disk, if it could be read.
    pub(crate) external: Option<ExternalVersion>,
    /// An external version the user chose to overwrite.
    pub(crate) acknowledged: Option<ExternalVersion>,
}

impl OpenDocument {
    pub fn is_dirty(&self) -> bool {
        self.text.is_dirty()
    }

    pub fn revision(&self) -> Revision {
        self.text.revision()
    }

    pub fn file_name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    /// The LSP version for the current text.
    pub(crate) fn lsp_version(&self) -> i32 {
        i32::try_from(self.text.revision().0).unwrap_or(i32::MAX)
    }

    /// Keep diagnostics attached to the right text while edits arrive and the
    /// server has not yet republished: shift ranges after the edit, clamp
    /// ranges that overlap it.
    pub(crate) fn shift_diagnostics(&mut self, change: &ide_text::AppliedChange) {
        let removed = change.old_end_char - change.start_char;
        let inserted = change.new_end_char - change.start_char;
        let map = |offset: usize| {
            if offset <= change.start_char {
                offset
            } else if offset >= change.old_end_char {
                offset - removed + inserted
            } else {
                change.start_char
            }
        };
        for diagnostic in &mut self.diagnostics {
            diagnostic.range = map(diagnostic.range.start)..map(diagnostic.range.end);
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("{path}: {message}")]
    Io { path: PathBuf, message: String },
    #[error("{path}: {source}")]
    Unsupported {
        path: PathBuf,
        #[source]
        source: DocumentError,
    },
    #[error("{path} is a directory")]
    IsDirectory { path: PathBuf },
    #[error("{path} is a {kind}, not a regular file")]
    NotRegular { path: PathBuf, kind: &'static str },
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// The file changed on disk. `external` is the version found, when it
    /// could be read; pass it to `Ide::overwrite` to replace exactly it.
    #[error("{path} changed on disk since it was opened; reload, compare or overwrite explicitly")]
    Conflict {
        path: PathBuf,
        external: Option<ExternalVersion>,
    },
    #[error("refusing to save {path}: {reason}")]
    Unsafe { path: PathBuf, reason: String },
    #[error("could not save {path}: {message}")]
    Io { path: PathBuf, message: String },
}

/// Read and decode a document through the single bounded reader.
pub(crate) fn read_document(
    path: &Path,
    limit: usize,
) -> Result<(Document, Fingerprint), OpenError> {
    let (bytes, fingerprint) = read_bounded(path, limit).map_err(|err| open_error(path, err))?;
    let document = Document::from_bytes(&bytes).map_err(|source| OpenError::Unsupported {
        path: path.to_path_buf(),
        source,
    })?;
    Ok((document, fingerprint))
}

pub(crate) fn open_error(path: &Path, err: ReadError) -> OpenError {
    let path = path.to_path_buf();
    match err {
        ReadError::NotRegular("directory") => OpenError::IsDirectory { path },
        ReadError::NotRegular(kind) => OpenError::NotRegular { path, kind },
        ReadError::TooLarge { size, limit } => OpenError::Unsupported {
            path,
            source: DocumentError::TooLarge {
                size: usize::try_from(size).unwrap_or(usize::MAX),
                limit,
            },
        },
        other => OpenError::Io {
            path,
            message: other.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn read_document_rejects_directories_binary_and_oversize() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            read_document(dir.path(), 1024),
            Err(OpenError::IsDirectory { .. })
        ));
        let bin = dir.path().join("x.bin");
        fs::write(&bin, [0u8, 1, 2]).unwrap();
        let err = read_document(&bin, 1024).unwrap_err();
        assert!(err.to_string().contains("binary"), "{err}");
        assert!(matches!(
            read_document(&dir.path().join("nope"), 1024),
            Err(OpenError::Io { .. })
        ));
        let big = dir.path().join("big.txt");
        fs::write(&big, "0123456789").unwrap();
        assert!(matches!(
            read_document(&big, 4),
            Err(OpenError::Unsupported {
                source: DocumentError::TooLarge { .. },
                ..
            })
        ));
    }

    #[test]
    fn read_document_preserves_crlf_and_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w.txt");
        fs::write(&path, b"\xEF\xBB\xBFa\r\nb\r\n").unwrap();
        let (doc, fingerprint) = read_document(&path, 1024).unwrap();
        assert_eq!(doc.text(), "a\nb\n");
        assert_eq!(doc.to_bytes(), b"\xEF\xBB\xBFa\r\nb\r\n");
        assert_eq!(fingerprint.len, 9);
    }
}
