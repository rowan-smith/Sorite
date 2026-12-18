//! Lockfiles, read by their actual format: the packages they pin, with
//! version and source, and the lockfile format version. TOML (Cargo, uv,
//! Poetry), JSON (npm, Pipenv, NuGet, Conan) and YAML (pnpm) lockfiles are
//! read from the structured analysis; Yarn and Gradle lockfiles from their
//! line analysis. Nothing here ever writes or regenerates a lockfile.

use std::ops::Range;

use super::lines::EntryKind;
use super::{Analysis, Kind};

/// One pinned package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedPackage {
    pub name: String,
    pub version: Option<String>,
    /// Registry URL, resolved archive, git source or Gradle configurations.
    pub source: Option<String>,
    /// Chars of its entry in the lockfile.
    pub range: Range<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockSummary {
    pub format_version: Option<String>,
    pub packages: Vec<LockedPackage>,
    /// More than [`MAX_PACKAGES`] packages: the rest are not listed.
    pub truncated: bool,
}

/// Most packages listed.
pub const MAX_PACKAGES: usize = 100_000;

impl LockSummary {
    /// The package whose entry contains `offset` (the dependency
    /// navigation hook).
    pub fn package_at(&self, offset: usize) -> Option<&LockedPackage> {
        self.packages
            .iter()
            .filter(|p| p.range.start <= offset && offset <= p.range.end)
            .min_by_key(|p| p.range.len())
    }

    fn push(&mut self, package: LockedPackage) {
        if self.packages.len() >= MAX_PACKAGES {
            self.truncated = true;
        } else {
            self.packages.push(package);
        }
    }
}

/// Read the lockfile named `file_name` from its analysis. `None` for names
/// that are not lockfiles, or when the structure is not a lockfile's.
pub fn summarize(file_name: &str, analysis: &Analysis) -> Option<LockSummary> {
    let mut out = LockSummary::default();
    if let Some(lines) = &analysis.lines {
        out.format_version = lines.format_version.clone();
        for e in &lines.entries {
            if e.kind == EntryKind::Package {
                out.push(LockedPackage {
                    name: e.name.clone(),
                    version: e.value.clone(),
                    source: e.source.clone(),
                    range: e.range.start..e.block_end.max(e.range.end),
                });
            }
        }
        return Some(out);
    }
    let root = *analysis.documents.first()?;
    let scalar = |node: Option<usize>| -> Option<String> {
        let n = &analysis.nodes[node?];
        (!n.kind.is_container()).then(|| n.value.clone()).flatten()
    };
    let field = |node: usize, key: &str| scalar(analysis.member(node, key));
    let children = |node: Option<usize>| -> Vec<usize> {
        node.map(|n| analysis.nodes[n].children.clone())
            .unwrap_or_default()
    };
    match file_name {
        "Cargo.lock" | "uv.lock" | "poetry.lock" => {
            out.format_version = field(root, "version").or_else(|| {
                analysis
                    .member(root, "metadata")
                    .and_then(|m| field(m, "lock-version"))
            });
            for p in children(analysis.member(root, "package")) {
                let Some(name) = field(p, "name") else {
                    continue;
                };
                let source = field(p, "source").or_else(|| {
                    analysis.member(p, "source").and_then(|s| {
                        field(s, "registry")
                            .or_else(|| field(s, "url"))
                            .or_else(|| field(s, "git"))
                            .or_else(|| field(s, "path"))
                            .or_else(|| field(s, "editable"))
                    })
                });
                out.push(LockedPackage {
                    name,
                    version: field(p, "version"),
                    source,
                    range: analysis.nodes[p].range.clone(),
                });
            }
        }
        "package-lock.json" | "npm-shrinkwrap.json" => {
            out.format_version = field(root, "lockfileVersion");
            if let Some(packages) = analysis.member(root, "packages") {
                for p in children(Some(packages)) {
                    let key = analysis.nodes[p].key.as_ref()?.name.clone();
                    if key.is_empty() {
                        continue; // the project itself
                    }
                    let name = field(p, "name").unwrap_or_else(|| {
                        key.rsplit_once("node_modules/")
                            .map_or(key.clone(), |(_, n)| n.to_owned())
                    });
                    out.push(LockedPackage {
                        name,
                        version: field(p, "version"),
                        source: field(p, "resolved"),
                        range: analysis.nodes[p].range.clone(),
                    });
                }
            } else {
                for p in children(analysis.member(root, "dependencies")) {
                    let name = analysis.nodes[p].key.as_ref()?.name.clone();
                    out.push(LockedPackage {
                        name,
                        version: field(p, "version"),
                        source: field(p, "resolved"),
                        range: analysis.nodes[p].range.clone(),
                    });
                }
            }
        }
        "Pipfile.lock" => {
            out.format_version = analysis
                .member(root, "_meta")
                .and_then(|m| field(m, "pipfile-spec"));
            for section in ["default", "develop"] {
                for p in children(analysis.member(root, section)) {
                    let name = analysis.nodes[p].key.as_ref()?.name.clone();
                    let version =
                        field(p, "version").map(|v| v.trim_start_matches("==").to_owned());
                    out.push(LockedPackage {
                        name,
                        version,
                        source: field(p, "index"),
                        range: analysis.nodes[p].range.clone(),
                    });
                }
            }
        }
        "packages.lock.json" => {
            out.format_version = field(root, "version");
            for framework in children(analysis.member(root, "dependencies")) {
                for p in children(Some(framework)) {
                    let name = analysis.nodes[p].key.as_ref()?.name.clone();
                    out.push(LockedPackage {
                        name,
                        version: field(p, "resolved"),
                        source: field(p, "type"),
                        range: analysis.nodes[p].range.clone(),
                    });
                }
            }
        }
        "conan.lock" => {
            out.format_version = field(root, "version");
            for section in [
                "requires",
                "build_requires",
                "python_requires",
                "config_requires",
            ] {
                for p in children(analysis.member(root, section)) {
                    let Some(reference) = scalar(Some(p)) else {
                        continue;
                    };
                    // `name/version[@user/channel]#revision%timestamp`
                    let plain = reference.split(['#', '@']).next().unwrap_or(&reference);
                    let (name, version) = plain.split_once('/').unwrap_or((plain, ""));
                    out.push(LockedPackage {
                        name: name.to_owned(),
                        version: (!version.is_empty()).then(|| version.to_owned()),
                        source: Some(section.to_owned()),
                        range: analysis.nodes[p].range.clone(),
                    });
                }
            }
        }
        "pnpm-lock.yaml" => {
            out.format_version = field(root, "lockfileVersion");
            for p in children(analysis.member(root, "packages")) {
                let key = analysis.nodes[p].key.as_ref()?.name.clone();
                let key = key.trim_start_matches('/');
                // `name@1.0.0`, `@scope/name@1.0.0(peer@2)` or the old
                // `name/1.0.0`.
                let key = key.split('(').next().unwrap_or(key);
                let (name, version) = match key[1.min(key.len())..].rfind('@') {
                    Some(at) => (&key[..at + 1], &key[at + 2..]),
                    None => key.rsplit_once('/').unwrap_or((key, "")),
                };
                let source = analysis
                    .member(p, "resolution")
                    .and_then(|r| field(r, "tarball").or_else(|| field(r, "integrity")));
                out.push(LockedPackage {
                    name: name.to_owned(),
                    version: (!version.is_empty()).then(|| version.to_owned()),
                    source,
                    range: analysis.nodes[p].range.start.min(
                        analysis.nodes[p]
                            .key
                            .as_ref()
                            .map_or(usize::MAX, |k| k.range.start),
                    )..analysis.nodes[p].range.end,
                });
            }
        }
        _ => return None,
    }
    if analysis.nodes[root].kind != Kind::Object && out.packages.is_empty() {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::super::{Format, Limits, analyze, lines::LineFormat};
    use super::*;

    fn summary(name: &str, format: Format, text: &str) -> LockSummary {
        summarize(name, &analyze(format, text, Limits::default())).expect(name)
    }

    fn names(s: &LockSummary) -> Vec<(String, Option<String>)> {
        s.packages
            .iter()
            .map(|p| (p.name.clone(), p.version.clone()))
            .collect()
    }

    fn v(name: &str, version: &str) -> (String, Option<String>) {
        (name.into(), Some(version.into()))
    }

    #[test]
    fn toml_lockfiles() {
        let cargo = "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
        let s = summary("Cargo.lock", Format::Toml, cargo);
        assert_eq!(s.format_version.as_deref(), Some("4"));
        assert_eq!(names(&s), [v("a", "0.1.0"), v("serde", "1.0.0")]);
        assert!(
            s.packages[1]
                .source
                .as_deref()
                .unwrap()
                .starts_with("registry+")
        );
        let at = cargo.find("serde").unwrap();
        assert_eq!(s.package_at(at).unwrap().name, "serde");
        let uv = "version = 1\n[[package]]\nname = \"idna\"\nversion = \"3.7\"\nsource = { registry = \"https://pypi.org/simple\" }\n";
        let s = summary("uv.lock", Format::Toml, uv);
        assert_eq!(
            s.packages[0].source.as_deref(),
            Some("https://pypi.org/simple")
        );
        let poetry = "[[package]]\nname = \"click\"\nversion = \"8.1.7\"\n\n[metadata]\nlock-version = \"2.0\"\n";
        let s = summary("poetry.lock", Format::Toml, poetry);
        assert_eq!(s.format_version.as_deref(), Some("2.0"));
        assert_eq!(names(&s), [v("click", "8.1.7")]);
    }

    #[test]
    fn json_lockfiles() {
        let npm = r#"{"lockfileVersion": 3, "packages": {"": {"name": "app"}, "node_modules/left-pad": {"version": "1.3.0", "resolved": "https://r/left-pad.tgz"}, "node_modules/a/node_modules/@s/b": {"version": "2.0.0"}}}"#;
        let s = summary("package-lock.json", Format::Json, npm);
        assert_eq!(s.format_version.as_deref(), Some("3"));
        assert_eq!(names(&s), [v("left-pad", "1.3.0"), v("@s/b", "2.0.0")]);
        let npm1 = r#"{"lockfileVersion": 1, "dependencies": {"x": {"version": "1.0.0"}}}"#;
        assert_eq!(
            names(&summary("npm-shrinkwrap.json", Format::Json, npm1)),
            [v("x", "1.0.0")]
        );
        let pipenv = r#"{"_meta": {"pipfile-spec": 6}, "default": {"requests": {"version": "==2.31.0"}}, "develop": {"pytest": {"version": "==8.0.0"}}}"#;
        let s = summary("Pipfile.lock", Format::Json, pipenv);
        assert_eq!(names(&s), [v("requests", "2.31.0"), v("pytest", "8.0.0")]);
        let nuget = r#"{"version": 1, "dependencies": {"net8.0": {"Newtonsoft.Json": {"type": "Direct", "resolved": "13.0.3"}}}}"#;
        assert_eq!(
            names(&summary("packages.lock.json", Format::Json, nuget)),
            [v("Newtonsoft.Json", "13.0.3")]
        );
        let conan = r#"{"version": "0.5", "requires": ["zlib/1.3.1#abc%123", "fmt/10.2.1@user/stable"], "build_requires": ["cmake/3.29.0"]}"#;
        let s = summary("conan.lock", Format::Json, conan);
        assert_eq!(
            names(&s),
            [v("zlib", "1.3.1"), v("fmt", "10.2.1"), v("cmake", "3.29.0")]
        );
    }

    #[test]
    fn yaml_and_line_lockfiles() {
        let pnpm = "lockfileVersion: '9.0'\npackages:\n  '@babel/core@7.24.0':\n    resolution: {integrity: sha512-x}\n  left-pad@1.3.0(peer@2.0.0):\n    resolution: {tarball: https://r/x.tgz}\n  /old/1.0.0:\n    resolution: {integrity: y}\n";
        let s = summary("pnpm-lock.yaml", Format::Yaml, pnpm);
        assert_eq!(s.format_version.as_deref(), Some("9.0"));
        assert_eq!(
            names(&s),
            [
                v("@babel/core", "7.24.0"),
                v("left-pad", "1.3.0"),
                v("old", "1.0.0")
            ]
        );
        assert_eq!(s.packages[1].source.as_deref(), Some("https://r/x.tgz"));
        let yarn = "# yarn lockfile v1\n\nlodash@^4:\n  version \"4.17.21\"\n";
        let s = summary("yarn.lock", Format::Lines(LineFormat::YarnLock), yarn);
        assert_eq!(names(&s), [v("lodash", "4.17.21")]);
        assert_eq!(s.format_version.as_deref(), Some("v1"));
        let gradle = "a:b:1.0=runtimeClasspath\n";
        let s = summary(
            "gradle.lockfile",
            Format::Lines(LineFormat::GradleLock),
            gradle,
        );
        assert_eq!(names(&s), [v("a:b", "1.0")]);
        assert!(
            summarize(
                "other.json",
                &analyze(Format::Json, "{}", Limits::default())
            )
            .is_none()
        );
    }
}
