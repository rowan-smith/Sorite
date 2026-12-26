//! What Sorite is saving right now (P4-040), so that a crash in the middle
//! of a save leaves nothing behind that nobody can explain.
//!
//! A save writes a temporary file beside its target and swaps the two
//! (`fsio`). Killed in between, Sorite left a hidden file in the project,
//! and before the swap that file is the only copy of a text the person had
//! asked to save. Each save therefore notes its temporary file in
//! `<recovery>/<session>.saves` while it runs. The next start of the folder
//! reads the notes of sessions that are gone ([`settle`]): a complete text
//! that never reached its file is offered as a recovered copy, what is
//! known to be ours or an old version is deleted, and anything else stays
//! where it is and is named.
//!
//! The notes are not flushed to the disk: they are for a process that
//! ends, not for a power failure, where the recovery copies count.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::fsio;

/// Extension of a session's notes in the recovery store.
pub(crate) const EXTENSION: &str = "saves";
/// How a save's temporary file ends, after `.<target>.<random>`.
pub(crate) const TEMP_SUFFIX: &str = ".sorite-save";
/// Most bytes read of one session's notes: thousands of saves at once.
const MAX_BYTES: usize = 4 * 1024 * 1024;

/// A version of a file: its length and content hash.
pub(crate) type Version = (u64, u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Note {
    id: u64,
    pub(crate) temp: PathBuf,
    pub(crate) target: PathBuf,
    /// The version the save replaces; `None` creates the file.
    pub(crate) old: Option<Version>,
    pub(crate) new: Version,
    /// Seconds since 1970 when the save began.
    pub(crate) at: u64,
    /// The change journal holds the text as well (a save of several
    /// files), and offers to finish it.
    journalled: bool,
}

#[derive(Debug, Serialize, Deserialize)]
enum Line {
    Began(Note),
    Ended(u64),
}

#[derive(Debug)]
struct Inner {
    path: PathBuf,
    /// Opened by the first save.
    file: Option<fs::File>,
    running: BTreeSet<u64>,
    next: u64,
}

/// The notes of this instance. Clones share them; the default keeps none.
#[derive(Debug, Clone, Default)]
pub(crate) struct SaveNotes {
    shared: Option<Arc<Mutex<Inner>>>,
    journalled: bool,
}

/// A save that is noted until this is dropped.
#[derive(Debug)]
pub(crate) struct Noted(Option<(Arc<Mutex<Inner>>, u64)>);

impl SaveNotes {
    pub(crate) fn new(recovery: &Path, session: &str) -> Self {
        Self {
            shared: Some(Arc::new(Mutex::new(Inner {
                path: recovery.join(format!("{session}.{EXTENSION}")),
                file: None,
                running: BTreeSet::new(),
                next: 1,
            }))),
            journalled: false,
        }
    }

    /// For saves the change journal can finish.
    pub(crate) fn journalled(&self) -> Self {
        Self {
            journalled: true,
            ..self.clone()
        }
    }

    /// Note a save before its temporary file is created. Failing to note it
    /// never fails the save.
    pub(crate) fn begin(
        &self,
        temp: &Path,
        target: &Path,
        old: Option<Version>,
        new: Version,
    ) -> Noted {
        let Some(shared) = &self.shared else {
            return Noted(None);
        };
        let mut inner = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let id = inner.next;
        inner.next += 1;
        inner.running.insert(id);
        inner.write(&Line::Began(Note {
            id,
            temp: temp.to_path_buf(),
            target: target.to_path_buf(),
            old,
            new,
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            journalled: self.journalled,
        }));
        Noted(Some((Arc::clone(shared), id)))
    }
}

impl Drop for Noted {
    fn drop(&mut self) {
        if let Some((shared, id)) = self.0.take() {
            let mut inner = shared.lock().unwrap_or_else(PoisonError::into_inner);
            inner.running.remove(&id);
            if inner.running.is_empty() {
                inner.clear();
            } else {
                inner.write(&Line::Ended(id));
            }
        }
    }
}

impl Inner {
    fn write(&mut self, line: &Line) {
        let result = (|| -> std::io::Result<()> {
            if self.file.is_none() {
                self.file = Some(
                    fs::OpenOptions::new()
                        .create_new(true)
                        .write(true)
                        .open(&self.path)?,
                );
            }
            let mut text = serde_json::to_vec(line)?;
            text.push(b'\n');
            let file = self.file.as_mut().expect("opened above");
            file.seek(SeekFrom::End(0))?;
            file.write_all(&text)
        })();
        if let Err(err) = result {
            log::debug!("noting a save in {}: {err}", self.path.display());
        }
    }

    fn clear(&mut self) {
        if let Some(file) = &self.file
            && let Err(err) = file.set_len(0)
        {
            log::debug!("clearing {}: {err}", self.path.display());
        }
    }
}

/// The saves that were running when the session of `path` ended.
pub(crate) fn read(path: &Path) -> Vec<Note> {
    let Ok((bytes, _)) = fsio::read_bounded(path, MAX_BYTES) else {
        return Vec::new();
    };
    let mut notes: Vec<Note> = Vec::new();
    for line in bytes.split(|b| *b == b'\n') {
        // The last line may be cut.
        match serde_json::from_slice(line) {
            Ok(Line::Began(note)) => notes.push(note),
            Ok(Line::Ended(id)) => notes.retain(|n| n.id != id),
            Err(_) => {}
        }
    }
    notes
}

/// Put `notes` back for a later start: their folders are not open.
pub(crate) fn keep(path: &Path, notes: &[Note]) {
    let mut text = Vec::new();
    for note in notes {
        if serde_json::to_writer(&mut text, &Line::Began(note.clone())).is_ok() {
            text.push(b'\n');
        }
    }
    if let Err(err) = fsio::replace_owned_file(path, &text) {
        log::warn!("keeping {}: {err}", path.display());
    }
}

/// What became of one interrupted save.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    /// Nothing is left, or it was ours and is deleted.
    Clean,
    /// A whole text that never reached its file. Offer it, then call
    /// [`forget`].
    Unsaved(Vec<u8>),
    /// Not known to be ours: it stays, and the person is told.
    Kept(String),
}

/// Look at what the interrupted save `note` left. `limit` bounds a read.
pub(crate) fn settle(note: &Note, limit: usize) -> Settled {
    // Only a name a save gives, beside its target: a damaged or planted
    // note never leads anywhere else.
    let named = (note.target.file_name())
        .zip(note.temp.file_name())
        .is_some_and(|(target, temp)| {
            let (target, temp) = (target.to_string_lossy(), temp.to_string_lossy());
            temp.starts_with(&format!(".{target}.")) && temp.ends_with(TEMP_SUFFIX)
        });
    if !named || note.temp.parent() != note.target.parent() {
        return Settled::Clean;
    }
    let limit = limit.max(usize::try_from(note.new.0).unwrap_or(limit));
    let bytes = match fsio::read_bounded(&note.temp, limit) {
        Ok((bytes, _)) => bytes,
        Err(fsio::ReadError::NotFound) => return Settled::Clean,
        Err(err) => {
            return Settled::Kept(format!(
                "a save of {} was interrupted; {} could not be read ({err}) and was left",
                note.target.display(),
                note.temp.display()
            ));
        }
    };
    let version = |bytes: &[u8]| (bytes.len() as u64, fsio::content_hash(bytes));
    let left = version(&bytes);
    let there = fsio::read_bounded(&note.target, limit)
        .ok()
        .map(|(bytes, _)| version(&bytes));
    if left == note.new && there != Some(note.new) && !note.journalled {
        return Settled::Unsaved(bytes);
    }
    // Ours, the version the save replaced, or nothing written yet.
    if bytes.is_empty() || left == note.new || Some(left) == note.old {
        forget(note);
        return Settled::Clean;
    }
    Settled::Kept(if there == Some(note.new) {
        format!(
            "another program changed {} while it was being saved; its version was kept at {}",
            note.target.display(),
            note.temp.display()
        )
    } else {
        format!(
            "a save of {} was interrupted; the part that was written is at {}",
            note.target.display(),
            note.temp.display()
        )
    })
}

/// Delete the temporary file of `note`.
pub(crate) fn forget(note: &Note) {
    if let Err(err) = fs::remove_file(&note.temp) {
        log::warn!("left {}: {err}", note.temp.display());
    }
}

/// How old a temporary file of Sorite's own folders is before it counts as
/// left by a crash: another window may be writing a young one.
const STALE: Duration = Duration::from_secs(60 * 60);

/// Whether nothing touched `path` for that long.
pub(crate) fn is_stale(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age >= STALE))
}

/// Delete what interrupted writes left in `dir`, one of Sorite's own
/// folders (`fsio::replace_owned_file`). The file they were to replace is
/// whole, because only a rename replaces it.
pub(crate) fn sweep(dir: &Path) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.take(4096).flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(fsio::OWNED_TEMP_PREFIX)
            && name.ends_with(fsio::OWNED_TEMP_SUFFIX)
            && entry.file_type().is_ok_and(|t| t.is_file())
            && is_stale(&entry.path())
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        (text.len() as u64, fsio::content_hash(text.as_bytes()))
    }

    fn note(dir: &Path, old: Option<&str>, new: &str) -> Note {
        Note {
            id: 1,
            temp: dir.join(".a.txt.0123456789abcdef.sorite-save"),
            target: dir.join("a.txt"),
            old: old.map(version),
            new: version(new),
            at: 0,
            journalled: false,
        }
    }

    #[test]
    fn notes_are_there_while_a_save_runs_and_gone_after() {
        let dir = tempfile::tempdir().unwrap();
        let notes = SaveNotes::new(dir.path(), "s");
        let file = dir.path().join("s.saves");
        assert!(!file.exists(), "made by the first save");
        let begin = |name: &str| {
            notes.begin(
                &dir.path().join(format!(".{name}.1.sorite-save")),
                &dir.path().join(name),
                None,
                (1, 2),
            )
        };
        let a = begin("a");
        let b = begin("b");
        assert_eq!(read(&file).len(), 2);
        drop(a);
        let left = read(&file);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].target, dir.path().join("b"));
        // A line cut by the end of the process is not a note.
        let text = fs::read(&file).unwrap();
        let cut = dir.path().join("cut.saves");
        fs::write(&cut, &text[..text.len() / 2]).unwrap();
        assert!(read(&cut).len() <= 1);
        drop(b);
        assert_eq!(fs::read(&file).unwrap(), b"");
    }

    #[test]
    fn what_an_interrupted_save_left_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let n = note(dir.path(), Some("old"), "new text");
        let put = |target: &str, temp: &str| {
            fs::write(&n.target, target).unwrap();
            fs::write(&n.temp, temp).unwrap();
        };
        // Before the swap, all of it written: the only copy.
        put("old", "new text");
        assert_eq!(settle(&n, 100), Settled::Unsaved(b"new text".to_vec()));
        assert!(n.temp.exists(), "kept until it is offered");
        // After the swap: the old version.
        put("new text", "old");
        assert_eq!(settle(&n, 100), Settled::Clean);
        assert!(!n.temp.exists());
        // Nothing written yet.
        put("old", "");
        assert_eq!(settle(&n, 100), Settled::Clean);
        assert!(!n.temp.exists());
        // Part of it, and somebody else's version: never deleted.
        for (target, temp, says) in [
            ("old", "new t", "the part that was written"),
            ("new text", "theirs", "another program changed"),
        ] {
            put(target, temp);
            let Settled::Kept(why) = settle(&n, 100) else {
                panic!("{temp}");
            };
            assert!(why.contains(says), "{why}");
            assert_eq!(fs::read_to_string(&n.temp).unwrap(), temp);
        }
        // A note that names anything but a save's own file does nothing.
        let theirs = dir.path().join("precious.txt");
        fs::write(&theirs, "new text").unwrap();
        let planted = Note {
            temp: theirs.clone(),
            ..n.clone()
        };
        assert_eq!(settle(&planted, 100), Settled::Clean);
        assert!(theirs.exists());
    }

    #[test]
    fn only_old_temporary_files_of_ours_are_swept() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, age: Duration| {
            let path = dir.path().join(name);
            let file = fs::File::create(&path).unwrap();
            file.set_modified(SystemTime::now() - age).unwrap();
            path
        };
        let old = make(".sorite-abc.tmp", STALE * 2);
        let young = make(".sorite-def.tmp", Duration::ZERO);
        let other = make("settings.toml", STALE * 2);
        sweep(dir.path());
        assert!(!old.exists() && young.exists() && other.exists());
    }
}
