//! Local packages (P4-035): what is refused, what installing and removing
//! leave behind, and what a crash leaves.

use std::collections::BTreeSet;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use ide_extensions::package::{
    Folders, Kept, LISTING_FILE, MAX_FILES, Package, PackageError, build, folder_unchanged,
    install, read, read_folder, recover, remove,
};
use ide_extensions::{ExtensionRegistry, ExtensionSource, ExtensionState, install::digest};
use zip::write::SimpleFileOptions;

const MANIFEST: &str = r#"
manifest_version = 5
id = "acme.lines"
name = "Lines"
version = "1.0.0"
publisher = "acme"
host = { api = "^0.1" }
"#;

struct Fixture {
    dir: tempfile::TempDir,
    folders: Folders,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        Self {
            folders: Folders {
                extensions: at("extensions"),
                work: at("work"),
                removed: at("removed"),
            },
            dir,
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Build a package of the manifest with `version` and a data file.
    fn package(&self, version: &str) -> (PathBuf, Package) {
        let folder = self.at(&format!("source-{version}"));
        fs::create_dir_all(folder.join("data")).unwrap();
        fs::write(
            folder.join("extension.toml"),
            MANIFEST.replace("1.0.0", version),
        )
        .unwrap();
        fs::write(folder.join("data/words.txt"), format!("words {version}")).unwrap();
        build(&folder, self.dir.path()).unwrap()
    }

    fn install(&self, version: &str, replace: Option<&Path>) -> (PathBuf, Option<Kept>) {
        let (path, package) = self.package(version);
        let done = install(&path, &package.digest, replace, &self.folders).unwrap();
        (done.location, done.replaced)
    }

    fn leftovers(&self) -> Vec<String> {
        fs::read_dir(&self.folders.work)
            .map(|d| {
                d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .filter(|n| n != "lock")
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A hand-made archive with a listing that matches it.
    fn archive(&self, files: &[(&str, &[u8])]) -> PathBuf {
        let mut listing = "format = 1\nid = \"acme.lines\"\nversion = \"1.0.0\"\n".to_owned();
        for (name, content) in files {
            listing.push_str(&format!(
                "[[file]]\npath = '{name}'\nsize = {}\nsha256 = \"{}\"\n",
                content.len(),
                &digest(content)[7..]
            ));
        }
        self.raw(&[&[(LISTING_FILE, listing.as_bytes())], files].concat())
    }

    fn raw(&self, files: &[(&str, &[u8])]) -> PathBuf {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content).unwrap();
        }
        let path = self.at("made.sorite-extension");
        fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        path
    }
}

fn why(result: Result<Package, PackageError>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn a_built_package_reads_back_and_the_same_content_gives_the_same_bytes() {
    let f = Fixture::new();
    let (path, built) = f.package("1.0.0");
    assert_eq!(
        path.file_name().unwrap(),
        "acme.lines-1.0.0.sorite-extension"
    );
    assert_eq!(built.files, 2);
    assert_eq!(read(&path).unwrap(), built);
    let source = f.at("source-1.0.0");
    assert_eq!(read_folder(&source).unwrap(), built);
    let again = f.at("again");
    fs::create_dir(&again).unwrap();
    // Hidden files (a repository, an editor's folder) stay out.
    fs::write(source.join(".secret"), "token").unwrap();
    let (second, _) = build(&source, &again).unwrap();
    assert_eq!(fs::read(&path).unwrap(), fs::read(&second).unwrap());
    // An existing file is never replaced.
    assert!(build(&source, &again).is_err());
}

#[test]
fn names_that_escape_or_differ_between_platforms_are_refused() {
    let f = Fixture::new();
    let manifest = ("extension.toml", MANIFEST.as_bytes());
    for name in [
        "../evil.txt",
        "a/../../evil.txt",
        "/etc/evil",
        "C:/evil.txt",
        "a\\evil.txt",
        "data/con.txt",
        "LPT1",
        "trailing. ",
        "stream:ads",
        ".hidden",
        "a//b",
        "caf\u{e9}.txt",
        "a/b/c/d/e/f/g/h/i.txt",
    ] {
        let path = f.archive(&[manifest, (name, b"x")]);
        let result = read(&path);
        assert!(
            matches!(result, Err(PackageError::Refused(_))),
            "{name}: {result:?}"
        );
    }
    for pair in [["Words.txt", "words.txt"], ["data", "data/words.txt"]] {
        let path = f.archive(&[manifest, (pair[0], b"x"), (pair[1], b"x")]);
        assert!(read(&path).is_err(), "{pair:?}");
    }
}

#[test]
fn links_are_refused() {
    let f = Fixture::new();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.add_symlink("data", "/etc", SimpleFileOptions::default())
        .unwrap();
    let path = f.at("link.sorite-extension");
    fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
    assert!(why(read(&path)).contains("links"));
}

#[test]
fn oversized_packages_are_refused_by_what_comes_out() {
    let f = Fixture::new();
    let manifest = ("extension.toml", MANIFEST.as_bytes());
    // 5 MiB of zeros packs into a few KiB.
    let zeros = vec![0u8; 5 * 1024 * 1024];
    let bomb = f.archive(&[manifest, ("data.bin", &zeros)]);
    assert!(fs::metadata(&bomb).unwrap().len() < 5 * 1024 * 1024 + 4096);
    assert!(why(read(&bomb)).contains("larger than 4096 KiB"));
    let part = vec![0u8; 4 * 1024 * 1024];
    let names = ["a", "b", "c", "d"].map(|n| (n, part.as_slice()));
    let together = f.archive(&[&[manifest], &names[..]].concat());
    assert!(why(read(&together)).contains("16 MiB"));
    let names: Vec<String> = (0..=MAX_FILES).map(|n| format!("f{n}")).collect();
    let many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
    assert!(why(read(&f.archive(&[&[manifest], &many[..]].concat()))).contains("2560 files"));
    fs::write(f.at("big"), vec![0u8; 17 * 1024 * 1024]).unwrap();
    assert!(why(read(&f.at("big"))).contains("larger than 16 MiB"));
}

#[test]
fn content_that_is_not_what_the_listing_says_is_damaged() {
    let f = Fixture::new();
    let (path, _) = f.package("1.0.0");
    let mut zip = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
    let mut files: Vec<(String, Vec<u8>)> = (0..zip.len())
        .map(|i| {
            let mut e = zip.by_index(i).unwrap();
            let mut content = Vec::new();
            std::io::Read::read_to_end(&mut e, &mut content).unwrap();
            (e.name().unwrap().into_owned(), content)
        })
        .collect();
    let check = |files: &[(String, Vec<u8>)]| {
        let raw: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, c)| (n.as_str(), c.as_slice()))
            .collect();
        why(read(&f.raw(&raw)))
    };
    let words = files
        .iter()
        .position(|(n, _)| n == "data/words.txt")
        .unwrap();
    files[words].1 = b"other 1.0.0".to_vec();
    assert!(check(&files).contains("is not the file the package was made with"));
    let taken = files.remove(words);
    assert!(check(&files).contains("is missing"));
    files.push((taken.0, b"words 1.0.0".to_vec()));
    files.push(("extra.txt".into(), b"x".to_vec()));
    let message = check(&files);
    assert!(message.contains("extra.txt is not listed"), "{message}");
    assert!(why(read(&f.raw(&[("extension.toml", MANIFEST.as_bytes())]))).contains("package.toml"));
    fs::write(f.at("text"), "not a zip").unwrap();
    assert!(matches!(read(&f.at("text")), Err(PackageError::Damaged(_))));
}

#[test]
fn a_newer_package_or_manifest_format_is_named() {
    let f = Fixture::new();
    let listing = b"format = 2\nshape = \"new\"\n";
    let path = f.raw(&[
        (LISTING_FILE, listing),
        ("extension.toml", MANIFEST.as_bytes()),
    ]);
    assert!(why(read(&path)).contains("package format 2"));
    // Whatever shape a later format gives a key this build knows.
    let newer = MANIFEST
        .replace("manifest_version = 5", "manifest_version = 7")
        .replace("name = \"Lines\"", "name = { en = \"Lines\" }");
    let path = f.archive(&[("extension.toml", newer.as_bytes())]);
    let message = why(read(&path));
    assert!(message.contains("versions 1 to 6"), "{message}");
}

#[test]
fn installing_replaces_and_keeps_only_what_a_package_does_not_hold() {
    let f = Fixture::new();
    let (dest, kept) = f.install("1.0.0", None);
    assert_eq!(dest, f.folders.extensions.join("acme.lines"));
    assert_eq!(kept, None);
    assert!(folder_unchanged(&dest));
    // A replaced package can be had again: its files go.
    let (_, kept) = f.install("1.1.0", Some(&dest));
    assert_eq!(kept, Some(Kept::Deleted));
    assert_eq!(
        fs::read_to_string(dest.join("data/words.txt")).unwrap(),
        "words 1.1.0"
    );
    // An edited one is kept.
    fs::write(dest.join("data/words.txt"), "mine").unwrap();
    let (_, kept) = f.install("1.2.0", Some(&dest));
    let Some(Kept::At(at)) = kept else {
        panic!("{kept:?}")
    };
    assert!(at.starts_with(&f.folders.removed));
    assert_eq!(
        fs::read_to_string(at.join("data/words.txt")).unwrap(),
        "mine"
    );
    // So is one with something hidden added.
    fs::create_dir(dest.join(".git")).unwrap();
    assert!(matches!(
        remove(&dest, &f.folders).unwrap(),
        Kept::At(path) if path.join(".git").is_dir()
    ));
    assert!(!dest.exists());
    assert!(f.leftovers().is_empty(), "{:?}", f.leftovers());
}

#[test]
fn a_folder_that_belongs_to_something_else_is_not_touched() {
    let f = Fixture::new();
    let taken = f.folders.extensions.join("acme.lines");
    fs::create_dir_all(&taken).unwrap();
    fs::write(taken.join("mine.txt"), "mine").unwrap();
    let (path, package) = f.package("1.0.0");
    assert!(install(&path, &package.digest, None, &f.folders).is_err());
    assert_eq!(fs::read_to_string(taken.join("mine.txt")).unwrap(), "mine");
    // Only a folder directly in the extension folder can be removed.
    let outside = f.at("source-1.0.0");
    assert!(remove(&outside, &f.folders).is_err());
    assert!(remove(&taken.join("deeper"), &f.folders).is_err());
    assert!(outside.join("extension.toml").exists());
}

#[test]
fn a_package_that_changed_after_the_check_is_not_installed() {
    let f = Fixture::new();
    let (path, checked) = f.package("1.0.0");
    let (other, _) = f.package("9.0.0");
    fs::copy(&other, &path).unwrap();
    let err = install(&path, &checked.digest, None, &f.folders).unwrap_err();
    assert!(err.to_string().contains("changed after it was checked"));
    assert!(!f.folders.extensions.exists());
}

#[test]
fn a_crash_leaves_the_old_files_or_the_new_ones() {
    let f = Fixture::new();
    let (dest, _) = f.install("1.0.0", None);
    // Between taking the old files out and moving the new ones in.
    let work = f.folders.work.join("change-1");
    fs::create_dir_all(work.join("new")).unwrap();
    fs::write(work.join("belongs-at"), dest.to_str().unwrap()).unwrap();
    fs::rename(&dest, work.join("old")).unwrap();
    recover(&f.folders);
    assert!(folder_unchanged(&dest));
    assert!(f.leftovers().is_empty());
    // After the new files are in: the old ones go, or are kept if edited.
    let (old, _) = f.package("0.9.0");
    let old_package = read(&old).unwrap();
    let elsewhere = Folders {
        extensions: f.at("other"),
        ..f.folders.clone()
    };
    let previous = install(&old, &old_package.digest, None, &elsewhere)
        .unwrap()
        .location;
    fs::write(previous.join("data/words.txt"), "mine").unwrap();
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("belongs-at"), dest.to_str().unwrap()).unwrap();
    fs::rename(&previous, work.join("old")).unwrap();
    recover(&f.folders);
    assert_eq!(
        fs::read_to_string(dest.join("data/words.txt")).unwrap(),
        "words 1.0.0"
    );
    let kept = f.folders.removed.join("acme.lines-1/acme.lines");
    assert_eq!(
        fs::read_to_string(kept.join("data/words.txt")).unwrap(),
        "mine"
    );
    assert!(f.leftovers().is_empty());
}

#[test]
fn another_running_change_is_neither_disturbed_nor_joined() {
    let f = Fixture::new();
    let (dest, _) = f.install("1.0.0", None);
    let lock = fs::File::options()
        .write(true)
        .open(f.folders.work.join("lock"))
        .unwrap();
    lock.lock().unwrap();
    fs::create_dir_all(f.folders.work.join("change-7/new")).unwrap();
    recover(&f.folders);
    assert_eq!(f.leftovers(), ["change-7"]);
    let err = remove(&dest, &f.folders).unwrap_err();
    assert!(err.to_string().contains("another Sorite window"));
    assert!(folder_unchanged(&dest));
}

#[cfg(unix)]
#[test]
fn removing_a_linked_folder_leaves_what_it_points_to() {
    let f = Fixture::new();
    f.package("1.0.0");
    let source = f.at("source-1.0.0");
    fs::create_dir_all(&f.folders.extensions).unwrap();
    let link = f.folders.extensions.join("dev");
    std::os::unix::fs::symlink(&source, &link).unwrap();
    assert_eq!(remove(&link, &f.folders).unwrap(), Kept::Deleted);
    assert!(!link.is_symlink());
    assert!(source.join("extension.toml").exists());
}

#[test]
fn a_removed_installation_leaves_no_grants_for_the_next_one() {
    let f = Fixture::new();
    let folder = f.folders.extensions.join("acme.lines");
    fs::create_dir_all(&folder).unwrap();
    let manifest = MANIFEST.replace(
        "host =",
        "permissions = [{ name = \"vcs.read\", reason = \"Shows branch names\" }]\nhost =",
    );
    fs::write(folder.join("extension.toml"), &manifest).unwrap();
    let mut registry = ExtensionRegistry::new();
    let none = BTreeSet::new();
    assert!(registry.add_folder(folder.clone(), &none));
    let request = registry.consent_request("acme.lines").unwrap();
    registry.grant(&request.install).unwrap();
    assert!(registry.get("acme.lines").unwrap().is_enabled());
    assert!(registry.remove_folder(&folder, true));
    assert!(registry.get("acme.lines").is_none());
    assert!(
        registry
            .grants()
            .granted(request.install.key(), "")
            .is_none()
    );
    assert!(registry.add_folder(folder, &none));
    let again = registry.consent_request("acme.lines").unwrap();
    assert_ne!(again.install, request.install);
}

#[test]
fn packages_that_require_each_other_fail_without_affecting_others() {
    let mut registry = ExtensionRegistry::new();
    let none = BTreeSet::new();
    let requires = |id: &str, other: &str| {
        MANIFEST.replace("acme.lines", id).replace(
            "host =",
            &format!("requires = [{{ id = \"{other}\" }}]\nhost ="),
        )
    };
    for (id, other) in [("acme.a", "acme.b"), ("acme.b", "acme.a")] {
        registry.add(
            ExtensionSource::User(PathBuf::from(id)),
            &requires(id, other),
            &none,
        );
    }
    registry.add(ExtensionSource::User(PathBuf::from("ok")), MANIFEST, &none);
    for id in ["acme.a", "acme.b"] {
        let state = &registry.get(id).unwrap().state;
        assert!(
            !matches!(state, ExtensionState::Enabled | ExtensionState::Invalid(_)),
            "{id}: {state:?}"
        );
    }
    assert!(registry.get("acme.lines").unwrap().is_enabled());
}

/// Damaged and rearranged archives never panic, never read as valid with
/// other content, and never write outside the extension folder.
#[test]
fn damaged_archives_are_refused_without_a_trace() {
    let f = Fixture::new();
    let (path, package) = f.package("1.0.0");
    let good = fs::read(&path).unwrap();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let target = f.at("mutated.sorite-extension");
    for round in 0..3000 {
        let mut bytes = good.clone();
        for _ in 0..=next(4) {
            let at = next(bytes.len());
            match next(4) {
                0 => bytes[at] ^= 1 << next(8),
                1 => bytes.truncate(at.max(1)),
                2 => {
                    let from = next(bytes.len());
                    bytes[at] = bytes[from];
                }
                _ => bytes.insert(at, next(256) as u8),
            }
        }
        fs::write(&target, &bytes).unwrap();
        if let Ok(read) = read(&target) {
            assert_eq!(read.digest, package.digest, "round {round}");
        }
    }
    let names: BTreeSet<String> = fs::read_dir(f.dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 3, "{names:?}");
}
