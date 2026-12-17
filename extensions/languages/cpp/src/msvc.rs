//! The MSVC build environment, found from the files Visual Studio and the
//! Windows SDK install, as a Developer Command Prompt would set it: the
//! compiler (`cl`), its `INCLUDE` and `LIB` folders, the SDK's resource
//! compiler and manifest tool, and the Ninja that Visual Studio ships.
//!
//! Nothing runs: no `vcvarsall.bat`, no `vswhere`, no registry. Visual
//! Studio is looked for in its standard folders
//! (`Program Files\Microsoft Visual Studio\<year>\<edition>`, both
//! Program Files folders), the SDK in `Windows Kits\10`. A selected `cl`
//! is used where it is. An installation elsewhere is used through a
//! selected compiler or a Developer Command Prompt.

use std::path::{Path, PathBuf};

/// Folders listed per level (hostile or odd layouts stay bounded).
const MAX_ENTRIES: usize = 64;

/// One MSVC toolset and the Windows SDK it builds against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Msvc {
    pub cl: PathBuf,
    pub include: Vec<PathBuf>,
    pub lib: Vec<PathBuf>,
    /// Folders a build needs on `PATH` besides `cl`'s: the SDK's tools.
    pub path: Vec<PathBuf>,
    pub rc: Option<PathBuf>,
    pub mt: Option<PathBuf>,
    /// The Ninja that Visual Studio installs with its CMake support.
    pub ninja: Option<PathBuf>,
}

impl Msvc {
    /// The environment variables a task gets: `INCLUDE`, `LIB` and `CL`.
    /// `CL` (the options `cl` reads before its command line) gains
    /// `/diagnostics:column`, so errors carry their column as GCC's and
    /// Clang's do; `cl`'s own default prints only the line. `user_cl` is
    /// the launch environment's `CL`, kept; one that already chooses a
    /// diagnostics format is left as it is, and a project's own
    /// `/diagnostics:` flag wins over it on the command line.
    pub(crate) fn variables(&self, user_cl: Option<&str>) -> Vec<(String, String)> {
        let join = |dirs: &[PathBuf]| {
            std::env::join_paths(dirs)
                .ok()
                .and_then(|v| v.into_string().ok())
        };
        let mut out = Vec::new();
        if let Some(v) = join(&self.include) {
            out.push(("INCLUDE".to_owned(), v));
        }
        if let Some(v) = join(&self.lib) {
            out.push(("LIB".to_owned(), v));
        }
        out.push(("CL".to_owned(), cl_options(user_cl)));
        out
    }
}

/// `CL` with `/diagnostics:column` added unless it already names a
/// diagnostics format (`/diagnostics:` or `-diagnostics:`, any case).
fn cl_options(user: Option<&str>) -> String {
    match user.map(str::trim).filter(|u| !u.is_empty()) {
        None => "/diagnostics:column".to_owned(),
        Some(u) if u.to_ascii_lowercase().contains("diagnostics:") => u.to_owned(),
        Some(u) => format!("{u} /diagnostics:column"),
    }
}

/// `PATH` for running a program built with `m`: `cl`'s folder first (the
/// AddressSanitizer runtime DLL lives beside `cl`, and a sanitized program
/// does not start without it), then the SDK tools, then the launch `PATH`.
pub(crate) fn run_path(m: &Msvc) -> Option<String> {
    let launch = std::env::var_os("PATH").unwrap_or_default();
    let dirs =
        m.cl.parent()
            .map(Path::to_path_buf)
            .into_iter()
            .chain(m.path.iter().cloned())
            .chain(std::env::split_paths(&launch));
    std::env::join_paths(dirs).ok()?.into_string().ok()
}

/// The installations to search: `selected` when it is a `cl`, else the
/// newest toolset in the standard Visual Studio folders under
/// `program_files` (both Program Files folders). `kits` is the Windows
/// SDK root (`Windows Kits\10`).
pub(crate) fn find(
    selected: Option<&Path>,
    program_files: &[PathBuf],
    kits: &Path,
) -> Option<Msvc> {
    let cl = match selected {
        Some(c) if is_cl(c) => c.to_path_buf(),
        Some(_) => return None,
        None => newest_cl(program_files)?,
    };
    // `<toolset>\bin\Host<host>\<target>\cl.exe`
    let target_dir = cl.parent()?;
    let target = target_dir.file_name()?.to_str()?.to_ascii_lowercase();
    let host_dir = target_dir.parent()?.file_name()?.to_str()?;
    if !host_dir.get(..4)?.eq_ignore_ascii_case("host") {
        return None;
    }
    let host = host_dir[4..].to_ascii_lowercase();
    let toolset = target_dir.parent()?.parent()?.parent()?;
    let mut include = vec![toolset.join("include")];
    let mut lib = vec![toolset.join("lib").join(&target)];
    if !include[0].is_dir() || !lib[0].is_dir() {
        return None;
    }
    let atl = toolset.join("ATLMFC");
    if atl.join("include").is_dir() {
        include.push(atl.join("include"));
        lib.push(atl.join("lib").join(&target));
    }
    let mut path = Vec::new();
    let (mut rc, mut mt) = (None, None);
    if let Some(version) = newest_sdk(kits, &target) {
        for part in ["ucrt", "shared", "um", "winrt", "cppwinrt"] {
            let dir = kits.join("Include").join(&version).join(part);
            if dir.is_dir() {
                include.push(dir);
            }
        }
        for part in ["ucrt", "um"] {
            lib.push(kits.join("Lib").join(&version).join(part).join(&target));
        }
        let bin = kits.join("bin").join(&version).join(&host);
        if bin.is_dir() {
            rc = Some(bin.join("rc.exe")).filter(|p| p.is_file());
            mt = Some(bin.join("mt.exe")).filter(|p| p.is_file());
            path.push(bin);
        }
    }
    // `<install>\VC\Tools\MSVC\<toolset>`
    let ninja = toolset
        .ancestors()
        .nth(4)
        .map(|install| install.join("Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja/ninja.exe"))
        .filter(|p| p.is_file());
    Some(Msvc {
        cl,
        include,
        lib,
        path,
        rc,
        mt,
        ninja,
    })
}

/// `cl` or `cl.exe`, any case.
pub(crate) fn is_cl(path: &Path) -> bool {
    path.file_stem()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("cl"))
}

/// The newest `VC\Tools\MSVC\<version>\bin\Hostx64\x64\cl.exe` (on an
/// x64 host) under the Visual Studio folders.
fn newest_cl(program_files: &[PathBuf]) -> Option<PathBuf> {
    let (host, target) = host_and_target();
    let mut found: Vec<(Vec<u64>, PathBuf)> = Vec::new();
    for base in program_files {
        let vs = base.join("Microsoft Visual Studio");
        for year in dirs(&vs) {
            for edition in dirs(&year) {
                let msvc = edition.join("VC").join("Tools").join("MSVC");
                for toolset in dirs(&msvc) {
                    let cl = toolset
                        .join("bin")
                        .join(format!("Host{host}"))
                        .join(target)
                        .join("cl.exe");
                    if cl.is_file()
                        && let Some(v) = toolset.file_name().and_then(|n| n.to_str())
                    {
                        found.push((version(v), cl));
                    }
                }
            }
        }
    }
    found
        .into_iter()
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, p)| p)
}

/// The newest SDK version with the C runtime headers and the libraries
/// for `target`.
fn newest_sdk(kits: &Path, target: &str) -> Option<String> {
    dirs(&kits.join("Include"))
        .into_iter()
        .filter_map(|d| d.file_name()?.to_str().map(str::to_owned))
        .filter(|v| {
            kits.join("Include").join(v).join("ucrt/stdio.h").is_file()
                && kits.join("Lib").join(v).join("um").join(target).is_dir()
        })
        .max_by(|a, b| version(a).cmp(&version(b)))
}

fn host_and_target() -> (&'static str, &'static str) {
    if cfg!(target_arch = "aarch64") {
        ("arm64", "arm64")
    } else {
        ("x64", "x64")
    }
}

/// `14.44.35207` as numbers, for ordering.
fn version(text: &str) -> Vec<u64> {
    text.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// Sub-folders of `dir`, at most [`MAX_ENTRIES`].
fn dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .take(MAX_ENTRIES)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// The Program Files folders and the Windows SDK root of this system.
pub(crate) fn system_folders() -> (Vec<PathBuf>, PathBuf) {
    let program_files: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect();
    let x86 = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));
    (program_files, x86.join("Windows Kits").join("10"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    /// A Visual Studio and Windows SDK layout, as installed.
    fn layout(root: &Path) -> (Vec<PathBuf>, PathBuf) {
        let pf = root.join("pf");
        let pf86 = root.join("pf86");
        let (host, target) = host_and_target();
        for (year, edition, toolset) in [
            ("2022", "Enterprise", "14.44.35207"),
            ("2022", "Enterprise", "14.9.1"),
            ("2019", "BuildTools", "14.29.30133"),
        ] {
            let base = if year == "2019" { &pf86 } else { &pf };
            let t = base
                .join("Microsoft Visual Studio")
                .join(year)
                .join(edition)
                .join("VC/Tools/MSVC")
                .join(toolset);
            touch(&t.join(format!("bin/Host{host}/{target}/cl.exe")));
            touch(&t.join("include/stdio_msvc.h"));
            std::fs::create_dir_all(t.join("lib").join(target)).unwrap();
        }
        touch(&pf.join(
            "Microsoft Visual Studio/2022/Enterprise/Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja/ninja.exe",
        ));
        let kits = pf86.join("Windows Kits/10");
        for v in ["10.0.22621.0", "10.0.26100.0", "10.0.99999.0"] {
            if v != "10.0.99999.0" {
                touch(&kits.join("Include").join(v).join("ucrt/stdio.h"));
                std::fs::create_dir_all(kits.join("Lib").join(v).join("um").join(target)).unwrap();
            } else {
                // Headers without libraries: not a usable SDK.
                touch(&kits.join("Include").join(v).join("ucrt/stdio.h"));
            }
            for part in ["um", "shared"] {
                std::fs::create_dir_all(kits.join("Include").join(v).join(part)).unwrap();
            }
            touch(&kits.join("bin").join(v).join(host).join("rc.exe"));
            touch(&kits.join("bin").join(v).join(host).join("mt.exe"));
        }
        (vec![pf, pf86], kits)
    }

    #[test]
    fn the_newest_toolset_and_sdk_make_the_environment() {
        let dir = tempfile::tempdir().unwrap();
        let (pf, kits) = layout(dir.path());
        let (host, target) = host_and_target();
        let m = find(None, &pf, &kits).unwrap();
        // 14.44 is newer than 14.9 (numbers, not text) and than 2019's.
        assert!(m.cl.to_string_lossy().contains("14.44.35207"), "{m:?}");
        assert!(m.include[0].ends_with("14.44.35207/include"), "{m:?}");
        // The newest SDK with libraries, not the newest folder.
        let sdk = kits.join("Include/10.0.26100.0");
        assert!(m.include.contains(&sdk.join("ucrt")), "{m:?}");
        assert!(m.include.contains(&sdk.join("um")), "{m:?}");
        assert!(
            m.lib
                .contains(&kits.join("Lib/10.0.26100.0/um").join(target)),
            "{m:?}"
        );
        let bin = kits.join("bin/10.0.26100.0").join(host);
        assert_eq!(m.rc, Some(bin.join("rc.exe")));
        assert_eq!(m.mt, Some(bin.join("mt.exe")));
        assert_eq!(m.path, [bin]);
        assert!(m.ninja.as_ref().is_some_and(|n| n.is_file()), "{m:?}");
        let vars = m.variables(None);
        assert_eq!(vars[0].0, "INCLUDE");
        assert_eq!(vars[1].0, "LIB");
        assert_eq!(vars[2], ("CL".into(), "/diagnostics:column".into()));
        // The ASan runtime folder (cl's) comes first on a run's PATH.
        let path = run_path(&m).unwrap();
        let first = std::env::split_paths(&path).next().unwrap();
        assert_eq!(first, m.cl.parent().unwrap());
    }

    #[test]
    fn cl_options_keep_the_users_and_their_diagnostics_choice() {
        assert_eq!(cl_options(None), "/diagnostics:column");
        assert_eq!(cl_options(Some("  ")), "/diagnostics:column");
        assert_eq!(cl_options(Some("/MP")), "/MP /diagnostics:column");
        assert_eq!(
            cl_options(Some("/MP -Diagnostics:Caret")),
            "/MP -Diagnostics:Caret"
        );
    }

    #[test]
    fn a_selected_cl_is_used_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let (pf, kits) = layout(dir.path());
        let (host, target) = host_and_target();
        let old = pf[1].join(format!(
            "Microsoft Visual Studio/2019/BuildTools/VC/Tools/MSVC/14.29.30133/bin/Host{host}/{target}/cl.exe"
        ));
        let m = find(Some(&old), &pf, &kits).unwrap();
        assert_eq!(m.cl, old);
        assert!(m.include[0].ends_with("14.29.30133/include"));
        // No Ninja beside this installation.
        assert_eq!(m.ninja, None);
        // A selected compiler that is not cl: no MSVC environment.
        assert_eq!(find(Some(Path::new("/usr/bin/gcc")), &pf, &kits), None);
    }

    #[test]
    fn nothing_installed_means_no_environment() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            find(None, &[dir.path().to_path_buf()], &dir.path().join("kits")),
            None
        );
        // A toolset without its headers is not used.
        let (host, target) = host_and_target();
        let cl = dir.path().join(format!(
            "Microsoft Visual Studio/2022/Community/VC/Tools/MSVC/14.1/bin/Host{host}/{target}/cl.exe"
        ));
        touch(&cl);
        assert_eq!(find(Some(&cl), &[], &dir.path().join("kits")), None);
    }
}
