//! Open documents and their relationship to files on disk.
//!
//! Safety rules:
//! - A save never overwrites a file that changed on disk since it was
//!   loaded or last saved, unless the caller explicitly forces it.
//! - Saves are atomic: write a temporary file in the same directory, flush,
//!   then rename over the target. Symlinks are resolved so the link itself
//!   is preserved.
//! - External changes to a clean document reload it; external changes to a
//!   dirty document are reported as a conflict and never applied silently.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ide_languages::lsp::ServiceKey;
use ide_languages::lsp::lsp_types::{DiagnosticSeverity, Uri};
use ide_languages::{LanguageId, SyntaxTree};
use ide_text::{Document, DocumentError, Revision, Selection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(pub(crate) u64);

/// What we last knew about the file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

impl Fingerprint {
    fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::metadata(path)?;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskState {
    InSync,
    /// Changed on disk while the buffer has unsaved edits.
    ModifiedOnDisk,
    DeletedOnDisk,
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
    pub(crate) fingerprint: Option<Fingerprint>,
    pub disk_state: DiskState,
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
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("{path} changed on disk since it was opened; reload or overwrite explicitly")]
    Conflict { path: PathBuf },
    #[error("could not save {path}: {message}")]
    Io { path: PathBuf, message: String },
}

pub(crate) fn read_document(path: &Path) -> Result<(Document, Fingerprint), OpenError> {
    let io_err = |err: io::Error| OpenError::Io {
        path: path.to_path_buf(),
        message: match err.kind() {
            io::ErrorKind::PermissionDenied => "permission denied".into(),
            io::ErrorKind::NotFound => "file not found".into(),
            _ => err.to_string(),
        },
    };
    let meta = fs::metadata(path).map_err(io_err)?;
    if meta.is_dir() {
        return Err(OpenError::IsDirectory {
            path: path.to_path_buf(),
        });
    }
    if meta.len() as usize > ide_text::MAX_DOCUMENT_BYTES {
        return Err(OpenError::Unsupported {
            path: path.to_path_buf(),
            source: DocumentError::TooLarge {
                size: meta.len() as usize,
                limit: ide_text::MAX_DOCUMENT_BYTES,
            },
        });
    }
    let bytes = fs::read(path).map_err(io_err)?;
    let fingerprint = Fingerprint::of(path).map_err(io_err)?;
    let document = Document::from_bytes(&bytes).map_err(|source| OpenError::Unsupported {
        path: path.to_path_buf(),
        source,
    })?;
    Ok((document, fingerprint))
}

/// Compare the file on disk with what we last saw.
pub(crate) fn disk_changed(path: &Path, known: Option<Fingerprint>) -> Option<DiskState> {
    match (Fingerprint::of(path), known) {
        (Err(err), _) if err.kind() == io::ErrorKind::NotFound => Some(DiskState::DeletedOnDisk),
        (Err(_), _) => None, // transient errors are not treated as changes
        (Ok(current), Some(known)) if current == known => None,
        (Ok(_), _) => Some(DiskState::ModifiedOnDisk),
    }
}

/// Write `bytes` to `path` atomically, preserving permissions and symlinks.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<Fingerprint, SaveError> {
    let io_err = |err: io::Error| SaveError::Io {
        path: path.to_path_buf(),
        message: err.to_string(),
    };
    // Write through symlinks: replace the target, not the link.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().ok_or_else(|| SaveError::Io {
        path: path.to_path_buf(),
        message: "path has no parent directory".into(),
    })?;
    let file_name = target
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let tmp = dir.join(format!(".{file_name}.axiom-save-{}", std::process::id()));
    let permissions = fs::metadata(&target).ok().map(|m| m.permissions());

    let result = (|| -> io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if let Some(permissions) = permissions {
            fs::set_permissions(&tmp, permissions)?;
        }
        fs::rename(&tmp, &target)
    })();
    if let Err(err) = result {
        let _ = fs::remove_file(&tmp);
        return Err(io_err(err));
    }
    Fingerprint::of(&target).map_err(io_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "old").unwrap();
        atomic_write(&path, b"new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_preserves_symlinks_and_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.sh");
        fs::write(&real, "echo old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o750)).unwrap();
        let link = dir.path().join("link.sh");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        atomic_write(&link, b"echo new").unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "echo new");
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o750
        );
    }

    #[test]
    fn detects_disk_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one").unwrap();
        let known = Fingerprint::of(&path).ok();
        assert_eq!(disk_changed(&path, known), None);
        fs::write(&path, "three").unwrap();
        assert_eq!(disk_changed(&path, known), Some(DiskState::ModifiedOnDisk));
        fs::remove_file(&path).unwrap();
        assert_eq!(disk_changed(&path, known), Some(DiskState::DeletedOnDisk));
    }

    #[test]
    fn read_document_rejects_directories_and_binary() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            read_document(dir.path()),
            Err(OpenError::IsDirectory { .. })
        ));
        let bin = dir.path().join("x.bin");
        fs::write(&bin, [0u8, 1, 2]).unwrap();
        let err = read_document(&bin).unwrap_err();
        assert!(err.to_string().contains("binary"), "{err}");
        assert!(matches!(
            read_document(&dir.path().join("nope")),
            Err(OpenError::Io { .. })
        ));
    }
}
