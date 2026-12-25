//! Reading, checking and building one package file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::MANIFEST_FILE;
use crate::install::digest;
use crate::manifest::{MAX_MANIFEST_BYTES, Manifest, check};

/// The listing inside a package (and in the folder it was installed to).
pub const LISTING_FILE: &str = "package.toml";
/// File name extension of a package.
pub const PACKAGE_EXTENSION: &str = "sorite-extension";
/// Listing format this build reads and writes.
pub const PACKAGE_FORMAT: u32 = 1;

/// Files in one package, the manifest included and the listing not.
pub const MAX_FILES: usize = 2560;
/// Bytes of one file.
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Bytes of all files together, and of the package file itself.
pub const MAX_PACKAGE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LISTING_BYTES: u64 = 1024 * 1024;
const MAX_PATH: usize = 200;
const MAX_DEPTH: usize = 8;
/// Folders and files looked at when building from a folder.
const MAX_VISITED: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PackageError {
    /// It breaks a rule (a name, a size, a link, a file not listed).
    #[error("{0}")]
    Refused(String),
    /// It is not a readable package, or its content is not what its
    /// listing says.
    #[error("the package is damaged: {0}")]
    Damaged(String),
    /// Its `extension.toml` has errors.
    #[error("extension.toml: {}", .0.join("; "))]
    Manifest(Vec<String>),
    #[error("{0}")]
    Io(String),
}

impl PackageError {
    pub(crate) fn io(what: &str, err: &io::Error) -> Self {
        Self::Io(format!("{what}: {err}"))
    }
}

fn refused(why: impl Into<String>) -> PackageError {
    PackageError::Refused(why.into())
}

/// A checked package: everything in it is what its listing says, and its
/// manifest is valid.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub manifest: Manifest,
    /// Problems accepted in the manifest (old ids, ignored categories).
    pub notes: Vec<String>,
    /// Digest of the listing, which covers every file.
    pub digest: String,
    /// Digest of `extension.toml` alone (what an installation records).
    pub manifest_digest: String,
    /// Files in it, the listing not counted.
    pub files: usize,
    pub bytes: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listing {
    format: u32,
    id: String,
    version: String,
    #[serde(default, rename = "file")]
    files: Vec<ListedFile>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListedFile {
    path: String,
    size: u64,
    sha256: String,
}

/// Only the format, read first so a newer listing is named as such.
#[derive(Deserialize)]
struct ListingFormat {
    format: u32,
}

/// Every file by its path in the package.
pub type Contents = BTreeMap<String, Vec<u8>>;

/// Check the package at `path` without writing anything.
pub fn read(path: &Path) -> Result<Package, PackageError> {
    load(path).map(|(package, _)| package)
}

/// Read and check a package. The bytes returned are the ones checked, so
/// what is installed cannot differ from what was checked.
pub fn load(path: &Path) -> Result<(Package, Contents), PackageError> {
    let file = File::open(path).map_err(|e| PackageError::io("could not open the package", &e))?;
    let meta = file
        .metadata()
        .map_err(|e| PackageError::io("could not read the package", &e))?;
    if !meta.is_file() {
        return Err(refused("that is not a file"));
    }
    if meta.len() > MAX_PACKAGE_BYTES {
        return Err(refused(format!(
            "the package is larger than {} MiB",
            MAX_PACKAGE_BYTES >> 20
        )));
    }
    let mut bytes = Vec::new();
    file.take(MAX_PACKAGE_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|e| PackageError::io("could not read the package", &e))?;
    let mut contents = entries(&bytes)?;
    let listing = contents
        .remove(LISTING_FILE)
        .ok_or_else(|| refused(format!("it has no {LISTING_FILE}, so it is not a package")))?;
    let package = verify(&listing, &contents)?;
    contents.insert(LISTING_FILE.to_owned(), listing);
    Ok((package, contents))
}

fn entries(bytes: &[u8]) -> Result<Contents, PackageError> {
    let mut zip = zip::ZipArchive::new(io::Cursor::new(bytes))
        .map_err(|e| PackageError::Damaged(e.to_string()))?;
    // Folder entries are allowed, one per file at most.
    if zip.len() > 2 * MAX_FILES + 1 {
        return Err(refused(format!("it has more than {MAX_FILES} files")));
    }
    let mut contents = Contents::new();
    let mut names = Names::default();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let entry = zip
            .by_index(i)
            .map_err(|e| PackageError::Damaged(e.to_string()))?;
        let name = entry
            .name()
            .map_err(|e| PackageError::Damaged(e.to_string()))?
            .into_owned();
        let kind = entry.unix_mode().unwrap_or(0) & 0o170_000;
        if entry.is_dir() {
            check_name(name.trim_end_matches('/'))?;
            continue;
        }
        if kind != 0 && kind != 0o100_000 {
            return Err(refused(format!("{name}: links and special files")));
        }
        names.add(&name)?;
        if contents.len() > MAX_FILES {
            return Err(refused(format!("it has more than {MAX_FILES} files")));
        }
        let limit = if name == LISTING_FILE {
            MAX_LISTING_BYTES
        } else {
            MAX_FILE_BYTES
        };
        // The size in the header is not trusted: count what comes out.
        let mut content = Vec::new();
        entry
            .take(limit + 1)
            .read_to_end(&mut content)
            .map_err(|e| PackageError::Damaged(format!("{name}: {e}")))?;
        if content.len() as u64 > limit {
            return Err(refused(format!("{name}: larger than {} KiB", limit >> 10)));
        }
        total += content.len() as u64;
        if total > MAX_PACKAGE_BYTES {
            return Err(refused(format!(
                "its files are larger than {} MiB together",
                MAX_PACKAGE_BYTES >> 20
            )));
        }
        contents.insert(name, content);
    }
    Ok(contents)
}

/// The listing names exactly these files, each with its size and hash,
/// and the manifest is valid and agrees with it.
fn verify(listing: &[u8], contents: &Contents) -> Result<Package, PackageError> {
    let text = std::str::from_utf8(listing)
        .map_err(|_| PackageError::Damaged(format!("{LISTING_FILE} is not UTF-8")))?;
    let bad = |e: toml::de::Error| {
        PackageError::Damaged(format!("{LISTING_FILE}: {}", e.message().trim()))
    };
    let ListingFormat { format } = toml::from_str(text).map_err(bad)?;
    if format != PACKAGE_FORMAT {
        return Err(refused(format!(
            "it uses package format {format}; this version of Sorite reads format {PACKAGE_FORMAT}"
        )));
    }
    let listed: Listing = toml::from_str(text).map_err(bad)?;
    let mut seen = BTreeSet::new();
    let mut bytes = 0u64;
    for file in &listed.files {
        if !seen.insert(file.path.as_str()) {
            return Err(PackageError::Damaged(format!(
                "{} is listed twice",
                file.path
            )));
        }
        let Some(content) = contents.get(&file.path) else {
            return Err(PackageError::Damaged(format!("{} is missing", file.path)));
        };
        if content.len() as u64 != file.size || digest(content) != format!("sha256:{}", file.sha256)
        {
            return Err(PackageError::Damaged(format!(
                "{} is not the file the package was made with",
                file.path
            )));
        }
        bytes += file.size;
    }
    if let Some(extra) = contents.keys().find(|k| !seen.contains(k.as_str())) {
        return Err(PackageError::Damaged(format!("{extra} is not listed")));
    }
    let (manifest, notes, manifest_digest) = manifest_of(contents)?;
    if manifest.id != listed.id || manifest.version != listed.version {
        return Err(PackageError::Damaged(format!(
            "{LISTING_FILE} names {} {}, {MANIFEST_FILE} names {} {}",
            listed.id, listed.version, manifest.id, manifest.version
        )));
    }
    Ok(Package {
        manifest,
        notes,
        digest: digest(listing),
        manifest_digest,
        files: contents.len(),
        bytes,
    })
}

fn manifest_of(contents: &Contents) -> Result<(Manifest, Vec<String>, String), PackageError> {
    let source = contents
        .get(MANIFEST_FILE)
        .ok_or_else(|| refused(format!("it has no {MANIFEST_FILE}")))?;
    if source.len() > MAX_MANIFEST_BYTES {
        return Err(refused(format!("{MANIFEST_FILE} is too large")));
    }
    let text = std::str::from_utf8(source)
        .map_err(|_| PackageError::Manifest(vec!["it is not UTF-8".into()]))?;
    let (manifest, problems) = check(text);
    let line = |p: &crate::Problem| {
        if p.path.is_empty() {
            p.error.to_string()
        } else {
            format!("{}: {}", p.path, p.error)
        }
    };
    match manifest {
        Some(manifest) => Ok((
            manifest,
            problems.iter().map(line).collect(),
            digest(source),
        )),
        None => Err(PackageError::Manifest(
            problems.iter().filter(|p| !p.warning).map(line).collect(),
        )),
    }
}

/// Names already taken, compared as case-insensitive file systems do.
#[derive(Default)]
struct Names {
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
}

impl Names {
    fn add(&mut self, name: &str) -> Result<(), PackageError> {
        check_name(name)?;
        let lower = name.to_ascii_lowercase();
        for (at, _) in lower.match_indices('/') {
            let folder = &lower[..at];
            if self.files.contains(folder) {
                return Err(refused(format!("{name}: a file and a folder share a name")));
            }
            self.folders.insert(folder.to_owned());
        }
        if self.folders.contains(&lower) || !self.files.insert(lower) {
            return Err(refused(format!("{name}: the name appears twice")));
        }
        Ok(())
    }
}

/// A relative path every supported platform stores as written.
fn check_name(name: &str) -> Result<(), PackageError> {
    if name.len() > MAX_PATH {
        return Err(refused("a file name is too long"));
    }
    if name.split('/').count() > MAX_DEPTH {
        return Err(refused(format!("{name}: too many folders")));
    }
    for part in name.split('/') {
        if !portable(part) {
            // Shown escaped: the name comes from the package.
            return Err(refused(format!(
                "{}: file names use letters, digits, spaces and `-_+@.`, and do not start with a dot",
                name.escape_debug()
            )));
        }
    }
    Ok(())
}

/// Whether `path` can name a file inside a package: relative, below the
/// extension's folder, and stored as written on every platform.
pub fn is_package_path(path: &str) -> bool {
    check_name(path).is_ok()
}

/// One path component without anything a platform reads differently:
/// parent folders, hidden files, drive and stream names, device names.
pub(super) fn portable(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default();
    let device = ["con", "prn", "aux", "nul"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || (stem.len() == 4
            && ["com", "lpt"]
                .iter()
                .any(|d| stem.get(..3).is_some_and(|s| s.eq_ignore_ascii_case(d)))
            && stem.as_bytes()[3].is_ascii_digit());
    !part.is_empty()
        && !device
        && !part.starts_with(['.', ' '])
        && !part.ends_with(['.', ' '])
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" -_+@.".contains(&b))
}

/// Read an extension's folder as a package would hold it: every file but
/// hidden ones and an old listing. Links are refused.
fn folder_contents(folder: &Path) -> Result<Contents, PackageError> {
    let mut contents = Contents::new();
    let mut names = Names::default();
    let mut total = 0u64;
    let mut visited = 0usize;
    let mut waiting: Vec<(PathBuf, String)> = vec![(folder.to_owned(), String::new())];
    while let Some((dir, prefix)) = waiting.pop() {
        let listed = fs::read_dir(&dir)
            .map_err(|e| PackageError::io(&format!("could not read {}", dir.display()), &e))?;
        for entry in listed {
            let entry = entry.map_err(|e| PackageError::io("could not read the folder", &e))?;
            visited += 1;
            if visited > MAX_VISITED {
                return Err(refused("the folder has too many files"));
            }
            let raw = entry.file_name();
            let Some(part) = raw.to_str() else {
                return Err(refused(format!("{}: not a portable name", raw.display())));
            };
            let name = format!("{prefix}{part}");
            if part.starts_with('.') || name == LISTING_FILE {
                continue;
            }
            let kind = entry.file_type().map_err(|e| PackageError::io(&name, &e))?;
            if kind.is_dir() {
                check_name(&name)?;
                waiting.push((entry.path(), format!("{name}/")));
                continue;
            }
            if !kind.is_file() {
                return Err(refused(format!("{name}: links and special files")));
            }
            names.add(&name)?;
            let mut content = Vec::new();
            File::open(entry.path())
                .and_then(|f| f.take(MAX_FILE_BYTES + 1).read_to_end(&mut content))
                .map_err(|e| PackageError::io(&name, &e))?;
            if content.len() as u64 > MAX_FILE_BYTES {
                return Err(refused(format!(
                    "{name}: larger than {} KiB",
                    MAX_FILE_BYTES >> 10
                )));
            }
            total += content.len() as u64;
            if total > MAX_PACKAGE_BYTES || contents.len() >= MAX_FILES {
                return Err(refused(format!(
                    "a package holds at most {MAX_FILES} files and {} MiB",
                    MAX_PACKAGE_BYTES >> 20
                )));
            }
            contents.insert(name, content);
        }
    }
    Ok(contents)
}

fn listing_of(manifest: &Manifest, contents: &Contents) -> Result<Vec<u8>, PackageError> {
    let listing = Listing {
        format: PACKAGE_FORMAT,
        id: manifest.id.clone(),
        version: manifest.version.clone(),
        files: contents
            .iter()
            .map(|(path, content)| ListedFile {
                path: path.clone(),
                size: content.len() as u64,
                sha256: digest(content)["sha256:".len()..].to_owned(),
            })
            .collect(),
    };
    toml::to_string(&listing)
        .map(String::into_bytes)
        .map_err(|e| PackageError::Io(e.to_string()))
}

/// Check an extension's folder as if it were packed, without writing.
pub fn read_folder(folder: &Path) -> Result<Package, PackageError> {
    load_folder(folder).map(|(package, _)| package)
}

/// As [`read_folder`], with the files that were checked.
pub fn load_folder(folder: &Path) -> Result<(Package, Contents), PackageError> {
    let contents = folder_contents(folder)?;
    let (manifest, _, _) = manifest_of(&contents)?;
    let package = verify(&listing_of(&manifest, &contents)?, &contents)?;
    Ok((package, contents))
}

/// Pack `folder` into `into`, named after the extension's id and version.
/// The same content always gives the same bytes. An existing file is never
/// replaced.
pub fn build(folder: &Path, into: &Path) -> Result<(PathBuf, Package), PackageError> {
    let contents = folder_contents(folder)?;
    let (manifest, _, _) = manifest_of(&contents)?;
    let listing = listing_of(&manifest, &contents)?;
    let package = verify(&listing, &contents)?;
    let failed = |e: zip::result::ZipError| PackageError::Io(e.to_string());
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    // A fixed time and mode: only the content decides the bytes.
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    for (name, content) in std::iter::once((LISTING_FILE, &listing))
        .chain(contents.iter().map(|(n, c)| (n.as_str(), c)))
    {
        zip.start_file(name, options).map_err(failed)?;
        zip.write_all(content)
            .map_err(|e| PackageError::io(name, &e))?;
    }
    let bytes = zip.finish().map_err(failed)?.into_inner();
    if bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(refused("the packed file would be too large"));
    }
    let out = into.join(format!(
        "{}-{}.{PACKAGE_EXTENSION}",
        manifest.id, manifest.version
    ));
    let mut file = File::create_new(&out)
        .map_err(|e| PackageError::io(&format!("could not write {}", out.display()), &e))?;
    if let Err(err) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&out);
        return Err(PackageError::io("could not write the package", &err));
    }
    Ok((out, package))
}

/// The SHA-256 (in hexadecimal) of every file the package installed at
/// `folder` listed, by path. `None` when it did not come from a package.
/// Says what the files should be, not what they are.
pub fn listed_digests(folder: &Path) -> Option<BTreeMap<String, String>> {
    let mut bytes = Vec::new();
    File::open(folder.join(LISTING_FILE))
        .ok()?
        .take(MAX_LISTING_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_LISTING_BYTES {
        return None;
    }
    let listing: Listing = toml::from_str(std::str::from_utf8(&bytes).ok()?).ok()?;
    (listing.format == PACKAGE_FORMAT).then(|| {
        listing
            .files
            .into_iter()
            .map(|f| (f.path, f.sha256))
            .collect()
    })
}

/// `folder` still holds exactly what its package listed: nothing changed,
/// added (hidden files count too) or removed.
pub fn folder_unchanged(folder: &Path) -> bool {
    let Ok(listing) = File::open(folder.join(LISTING_FILE)).and_then(|f| {
        let mut bytes = Vec::new();
        f.take(MAX_LISTING_BYTES + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    }) else {
        return false;
    };
    listing.len() as u64 <= MAX_LISTING_BYTES
        && !has_hidden(folder)
        && folder_contents(folder).is_ok_and(|contents| verify(&listing, &contents).is_ok())
}

/// Anything hidden below `folder` (bounded; past the bound counts as yes).
fn has_hidden(folder: &Path) -> bool {
    let mut waiting = vec![folder.to_owned()];
    let mut visited = 0usize;
    while let Some(dir) = waiting.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            return true;
        };
        for entry in entries {
            visited += 1;
            let Ok(entry) = entry else { return true };
            if visited > MAX_VISITED || entry.file_name().to_string_lossy().starts_with('.') {
                return true;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                waiting.push(entry.path());
            }
        }
    }
    false
}
