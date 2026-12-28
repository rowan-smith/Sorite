//! What Cargo leaves in an output folder, for a build an agent may start
//! (ADR 0118, "results that a build takes over").
//!
//! Every unit Cargo builds has a hash, which is in the paths of what it
//! makes. Older versions sort by what a file is: `deps/libhelper-HASH.rlib`,
//! `build/app-HASH/out/…`, `.fingerprint/app-HASH/bin-app`. Newer ones have
//! one folder for each unit: `build/app/HASH/out/…`,
//! `build/app/HASH/fingerprint/bin-app`. The programs, and libraries a
//! system names itself, have none; their fingerprint tells which unit they
//! are.
//!
//! These names are Cargo's own business and can change. Whatever does not
//! fit is not explained: then the host says nothing about the program and
//! builds everything again, which is slower and never wrong.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use ide_language_api::build_definition::BuildResults;

/// Files of the folder as a whole, which every build may write.
const OF_THE_FOLDER: [&str; 6] = [
    ".cargo-lock",
    ".cargo-build-lock",
    ".cargo-artifact-lock",
    ".rustc_info.json",
    ".future-incompat-report.json",
    "CACHEDIR.TAG",
];

#[derive(Debug)]
pub(crate) struct CargoResults {
    /// Names of the project's own packages.
    pub(crate) packages: BTreeSet<String>,
    /// Folders of vendored packages: Cargo never looks at those again once
    /// they are built.
    pub(crate) vendored: BTreeSet<PathBuf>,
}

/// The unit a file or folder name carries: 16 hexadecimal digits, alone or
/// after a dash.
fn unit(name: &str) -> Option<&str> {
    let stem = name.split('.').next()?;
    let hash = stem.rsplit('-').next()?;
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    (hash.len() == 16 && hash.bytes().all(hex)).then_some(hash)
}

fn unit_of<'p>(output: &Path, path: &'p Path) -> Option<&'p str> {
    path.strip_prefix(output)
        .ok()?
        .iter()
        .filter_map(OsStr::to_str)
        .find_map(unit)
}

/// `libmy_app.so`, `my-app` and `my_app.pdb` are of the target `my_app`.
fn plain_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let stem = name.split('.').next()?;
    Some(stem.replace('-', "_"))
}

fn same_target(a: &str, b: &str) -> bool {
    a == b || a.strip_prefix("lib") == Some(b) || b.strip_prefix("lib") == Some(a)
}

fn name_of(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()
}

/// The package of the unit that `folder` has the fingerprint of; `None` for
/// other folders.
fn fingerprint_of(folder: &Path) -> Option<&str> {
    let (name, above) = (name_of(folder)?, folder.parent()?);
    if name == "fingerprint" {
        let hash = name_of(above)?;
        return (unit(hash) == Some(hash)).then(|| name_of(above.parent()?))?;
    }
    (name_of(above)? == ".fingerprint").then_some(())?;
    Some(name.rsplit_once('-')?.0)
}

/// Every such folder below `output`.
fn fingerprints(output: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut waiting = vec![(output.to_path_buf(), 0)];
    while let Some((folder, depth)) = waiting.pop() {
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            // The longest is `TARGET/debug/build/app/HASH/fingerprint`.
            if !entry.file_type()?.is_dir() || depth > 5 {
                continue;
            }
            let path = entry.path();
            if fingerprint_of(&path).is_some() {
                found.push(path);
            } else {
                waiting.push((path, depth + 1));
            }
        }
    }
    Ok(found)
}

/// Whether `path` is written when a build script is run, and then only.
fn ran(path: &Path) -> bool {
    path.ends_with("invoked.timestamp")
        && path.parent().is_some_and(|folder| {
            folder.ends_with("run")
                || folder
                    .parent()
                    .is_some_and(|above| above.ends_with("build"))
        })
}

/// What Cargo compares, `KIND-NAME`, among the files of a unit's folder.
fn compared(path: &Path) -> bool {
    path.file_name().and_then(OsStr::to_str).is_some_and(|n| {
        !n.contains('.') && !["dep-", "output-"].iter().any(|other| n.starts_with(other))
    })
}

/// Cargo empties what it compares before it builds a unit and writes it
/// when that is done: without it, the unit is built again.
fn unfinished(unit: &Path) -> bool {
    let Ok(read) = std::fs::read_dir(unit) else {
        return false;
    };
    read.flatten()
        .filter(|e| compared(&e.path()))
        .all(|e| e.metadata().is_ok_and(|m| m.len() == 0))
}

/// `app` of `bin-app`, for the files Cargo compares.
fn target_of(path: &Path) -> Option<String> {
    let name = name_of(path).filter(|_| compared(path))?;
    Some(name.split_once('-')?.1.replace('-', "_"))
}

impl BuildResults for CargoResults {
    fn unexplained(
        &self,
        output: &Path,
        changed: &[PathBuf],
        made: &[PathBuf],
        finished: bool,
    ) -> Option<PathBuf> {
        let mut units: BTreeSet<String> = BTreeSet::new();
        // Of targets whose files carry no hash.
        let mut names: BTreeSet<String> = BTreeSet::new();
        for file in made {
            match unit_of(output, file) {
                Some(hash) => {
                    units.insert(hash.to_owned());
                }
                None => names.extend(plain_name(file)),
            }
        }
        for path in changed {
            let Some(hash) = unit_of(output, path) else {
                continue;
            };
            // Cargo names a build script whether or not it ran.
            let program = path.parent().and_then(fingerprint_of).is_some()
                && target_of(path)
                    .is_some_and(|name| names.iter().any(|made| same_target(made, &name)));
            if program || ran(path) {
                units.insert(hash.to_owned());
            }
        }
        if !finished {
            for folder in fingerprints(output).unwrap_or_default() {
                if !unfinished(&folder) {
                    continue;
                }
                units.extend(unit_of(output, &folder).map(str::to_owned));
                names.extend(fingerprint_of(&folder).map(|n| n.replace('-', "_")));
                let files = std::fs::read_dir(&folder).into_iter().flatten().flatten();
                names.extend(files.filter_map(|e| target_of(&e.path())));
            }
        }
        changed
            .iter()
            .find(|path| {
                if made.contains(path) {
                    return false;
                }
                if let Some(hash) = unit_of(output, path) {
                    return !units.contains(hash);
                }
                let Some(name) = path.file_name().and_then(OsStr::to_str) else {
                    return true;
                };
                if OF_THE_FOLDER.contains(&name) {
                    return false;
                }
                // `debug/app.d` is written by every build, for other tools.
                // What the program is made of is compared by itself.
                if name.ends_with(".d")
                    && !path.parent().is_some_and(|folder| folder.ends_with("deps"))
                {
                    return false;
                }
                // Beside or behind a program, such as its symbols.
                !plain_name(path)
                    .is_some_and(|name| names.iter().any(|made| same_target(made, &name)))
            })
            .cloned()
    }

    fn forget_project(&self, output: &Path, changed: &[PathBuf]) -> Result<bool, String> {
        if changed
            .iter()
            .any(|p| self.vendored.iter().any(|v| p.starts_with(v)))
        {
            return Ok(false);
        }
        let failed = |e: std::io::Error| format!("the earlier results cannot be removed: {e}");
        for folder in fingerprints(output).map_err(failed)? {
            if fingerprint_of(&folder).is_some_and(|name| self.packages.contains(name)) {
                std::fs::remove_dir_all(&folder).map_err(failed)?;
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const APP: &str = "0123456789abcdef";
    const LIB: &str = "fedcba9876543210";
    const RUN: &str = "aaaaaaaaaaaaaaaa";

    struct Tree(tempfile::TempDir);

    impl Tree {
        /// A program, a library and a build script that ran.
        fn new() -> Self {
            let tree = Self(tempfile::tempdir().unwrap());
            for (file, text) in [
                (format!("debug/.fingerprint/app-{APP}/bin-app"), "x"),
                (format!("debug/.fingerprint/app-{APP}/dep-bin-app"), ""),
                (format!("debug/.fingerprint/helper-{LIB}/lib-helper"), "x"),
                (format!("debug/.fingerprint/far-{RUN}/lib-far"), "x"),
                (format!("debug/build/app-{RUN}/out/made.txt"), "x"),
                (format!("debug/deps/app-{APP}"), "x"),
                (format!("debug/deps/libhelper-{LIB}.rlib"), "x"),
                ("debug/app".into(), "x"),
            ] {
                let path = tree.at(&file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            tree
        }

        fn at(&self, file: &str) -> PathBuf {
            self.0.path().join(file)
        }

        fn unexplained(&self, changed: &[&str], made: &[&str], finished: bool) -> Option<PathBuf> {
            let all = |names: &[&str]| names.iter().map(|n| self.at(n)).collect::<Vec<_>>();
            let results = CargoResults {
                packages: BTreeSet::from(["app".into(), "helper".into()]),
                vendored: BTreeSet::from([self.at("vendor")]),
            };
            results
                .unexplained(self.0.path(), &all(changed), &all(made), finished)
                .map(|p| p.strip_prefix(self.0.path()).unwrap().to_path_buf())
        }
    }

    #[test]
    fn a_unit_is_sixteen_digits_at_the_end_of_the_first_part() {
        assert_eq!(unit(&format!("libhelper-{LIB}.rlib")), Some(LIB));
        assert_eq!(unit(&format!("app-{APP}.a.0.rcgu.o")), Some(APP));
        assert_eq!(unit(LIB), Some(LIB));
        for name in [
            "app",
            "app-0123",
            "app-0123456789ABCDEF",
            "x.0123456789abcdef",
        ] {
            assert_eq!(unit(name), None, "{name}");
        }
    }

    #[test]
    fn what_a_built_unit_makes_is_explained_and_nothing_else() {
        let tree = Tree::new();
        let own = [
            &*format!("debug/deps/app-{APP}"),
            &format!("debug/.fingerprint/app-{APP}/bin-app"),
            "debug/app",
            "debug/app.d",
            "debug/deps/app.pdb",
            ".rustc_info.json",
        ];
        assert_eq!(tree.unexplained(&own, &["debug/app"], true), None);
        // The library was not built, whatever else was.
        for other in [
            format!("debug/deps/libhelper-{LIB}.rlib"),
            format!("debug/.fingerprint/helper-{LIB}/lib-helper"),
            format!("debug/build/app-{RUN}/out/made.txt"),
            "debug/deps/other.d".into(),
            "debug/other.so".into(),
        ] {
            let mut changed = own.to_vec();
            changed.push(&other);
            assert_eq!(
                tree.unexplained(&changed, &["debug/app"], true),
                Some(PathBuf::from(&other))
            );
        }
        // The program itself, when Cargo had nothing to do.
        assert!(tree.unexplained(&["debug/app"], &[], true).is_some());
    }

    #[test]
    fn a_script_that_ran_explains_what_it_wrote() {
        let tree = Tree::new();
        let wrote = format!("debug/build/app-{RUN}/out/made.txt");
        let ran = format!("debug/build/app-{RUN}/invoked.timestamp");
        assert_eq!(tree.unexplained(&[&wrote, &ran], &[], true), None);
        assert!(tree.unexplained(&[&wrote], &[], true).is_some());
    }

    #[test]
    fn folders_of_single_units_say_the_same() {
        let tree = Tree(tempfile::tempdir().unwrap());
        let of =
            |package: &str, hash: &str, file: &str| format!("debug/build/{package}/{hash}/{file}");
        let app = of("app", APP, "fingerprint/bin-app");
        let library = of("helper", LIB, "fingerprint/lib-helper");
        let (wrote, script) = (
            of("app", RUN, "out/made.txt"),
            of("app", RUN, "run/invoked.timestamp"),
        );
        for file in [&app, &library, &wrote, &script] {
            fs::create_dir_all(tree.at(file).parent().unwrap()).unwrap();
            fs::write(tree.at(file), "x").unwrap();
        }
        let built = [&*app, &of("app", APP, "out/app"), "debug/app"];
        assert_eq!(tree.unexplained(&built, &["debug/app"], true), None);
        assert_eq!(tree.unexplained(&[&wrote, &script], &[], true), None);
        for other in [&library, &wrote] {
            assert!(
                tree.unexplained(&[&built[..], &[other]].concat(), &["debug/app"], true)
                    .is_some()
            );
        }
        fs::write(tree.at(&app), "").unwrap();
        assert_eq!(tree.unexplained(&built[..2], &[], false), None);
        let results = CargoResults {
            packages: BTreeSet::from(["app".into()]),
            vendored: BTreeSet::new(),
        };
        assert_eq!(results.forget_project(tree.0.path(), &[]), Ok(true));
        assert!(!tree.at(&app).exists() && tree.at(&library).exists());
    }

    #[test]
    fn a_unit_that_failed_is_explained_only_when_the_build_did() {
        let tree = Tree::new();
        fs::write(
            tree.at(&format!("debug/.fingerprint/app-{APP}/bin-app")),
            "",
        )
        .unwrap();
        let changed = [&*format!("debug/deps/app-{APP}"), "debug/deps/app.pdb"];
        assert_eq!(tree.unexplained(&changed, &[], false), None);
        assert!(tree.unexplained(&changed, &[], true).is_some());
        let library = format!("debug/deps/libhelper-{LIB}.rlib");
        assert!(tree.unexplained(&[&library], &[], false).is_some());
    }

    #[test]
    fn only_the_projects_packages_are_forgotten() {
        let tree = Tree::new();
        let results = CargoResults {
            packages: BTreeSet::from(["app".into(), "helper".into()]),
            vendored: BTreeSet::from([tree.at("vendor")]),
        };
        let left = || {
            let mut names: Vec<_> = fs::read_dir(tree.at("debug/.fingerprint"))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        let vendored = tree.at("vendor/far/src/lib.rs");
        assert_eq!(
            results.forget_project(tree.0.path(), &[vendored]),
            Ok(false)
        );
        assert_eq!(left().len(), 3);
        assert_eq!(results.forget_project(tree.0.path(), &[]), Ok(true));
        assert_eq!(left(), [format!("far-{RUN}")]);
    }
}
