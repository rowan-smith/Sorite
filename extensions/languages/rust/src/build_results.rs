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
//! fit is not explained: then the host says nothing about the program, which
//! is never wrong.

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
    /// The folder of the profile, which has a name the project chose.
    pub(crate) profile: String,
    /// The setting that puts a program around or in the place of the
    /// compiler, if there is one.
    pub(crate) wrapper: Option<String>,
}

/// The unit a file or folder name carries: 16 hexadecimal digits, alone or
/// after a dash.
fn unit(name: &str) -> Option<&str> {
    let stem = name.split('.').next()?;
    let hash = stem.rsplit('-').next()?;
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    (hash.len() == 16 && hash.bytes().all(hex)).then_some(hash)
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

/// `app` of `bin-app`, for the files Cargo compares.
fn target_of(path: &Path) -> Option<String> {
    let name = name_of(path).filter(|_| compared(path))?;
    Some(name.split_once('-')?.1.replace('-', "_"))
}

impl CargoResults {
    /// The unit whose hash is in `path`, past the profile's own folder.
    fn unit_of<'p>(&self, output: &Path, path: &'p Path) -> Option<&'p str> {
        path.strip_prefix(output)
            .ok()?
            .iter()
            .filter_map(OsStr::to_str)
            .filter(|part| *part != self.profile)
            .find_map(unit)
    }
}

impl BuildResults for CargoResults {
    /// Such a program can keep what it made before and answer with that,
    /// as `sccache` does. It goes by what the compiler names, and a macro
    /// can read a file without the compiler knowing.
    fn doubt(&self) -> Option<String> {
        self.wrapper.as_ref().map(|role| {
            format!(
                "`{role}` puts another program between Cargo and the compiler, which can answer with an earlier result"
            )
        })
    }

    fn unexplained(&self, output: &Path, files: &[PathBuf], made: &[PathBuf]) -> Option<PathBuf> {
        let mut units: BTreeSet<String> = BTreeSet::new();
        // Of targets whose files carry no hash.
        let mut names: BTreeSet<String> = BTreeSet::new();
        for file in made {
            match self.unit_of(output, file) {
                Some(hash) => {
                    units.insert(hash.to_owned());
                }
                None => names.extend(plain_name(file)),
            }
        }
        for path in files {
            let Some(hash) = self.unit_of(output, path) else {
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
        files
            .iter()
            .find(|path| {
                if made.contains(path) {
                    return false;
                }
                if let Some(hash) = self.unit_of(output, path) {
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

        fn unexplained(&self, changed: &[&str], made: &[&str]) -> Option<PathBuf> {
            let all = |names: &[&str]| names.iter().map(|n| self.at(n)).collect::<Vec<_>>();
            let results = CargoResults {
                profile: "debug".into(),
                wrapper: None,
            };
            results
                .unexplained(self.0.path(), &all(changed), &all(made))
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
        assert_eq!(tree.unexplained(&own, &["debug/app"]), None);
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
                tree.unexplained(&changed, &["debug/app"]),
                Some(PathBuf::from(&other))
            );
        }
        // The program itself, when Cargo had nothing to do.
        assert!(tree.unexplained(&["debug/app"], &[]).is_some());
    }

    #[test]
    fn a_script_that_ran_explains_what_it_wrote() {
        let tree = Tree::new();
        let wrote = format!("debug/build/app-{RUN}/out/made.txt");
        let ran = format!("debug/build/app-{RUN}/invoked.timestamp");
        assert_eq!(tree.unexplained(&[&wrote, &ran], &[]), None);
        assert!(tree.unexplained(&[&wrote], &[]).is_some());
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
        assert_eq!(tree.unexplained(&built, &["debug/app"]), None);
        assert_eq!(tree.unexplained(&[&wrote, &script], &[]), None);
        for other in [&library, &wrote] {
            assert!(
                tree.unexplained(&[&built[..], &[other]].concat(), &["debug/app"])
                    .is_some()
            );
        }
    }

    /// `[profile.p-0123456789abcdef]` is allowed.
    #[test]
    fn a_profile_that_is_named_like_a_unit_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let profile = format!("p-{RUN}");
        let results = CargoResults {
            profile: profile.clone(),
            wrapper: None,
        };
        let at = |file: String| dir.path().join(&profile).join(file);
        let (program, library) = (at("app".into()), at(format!("deps/libhelper-{LIB}.rlib")));
        let fingerprint = at(format!(".fingerprint/app-{APP}/bin-app"));
        let files = [program.clone(), fingerprint, library.clone()];
        let made = [program];
        assert_eq!(results.unexplained(dir.path(), &files[..2], &made), None);
        assert_eq!(
            results.unexplained(dir.path(), &files, &made),
            Some(library)
        );
    }
}
