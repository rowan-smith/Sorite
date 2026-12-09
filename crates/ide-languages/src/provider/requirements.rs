//! Project requirements read statically from ecosystem files (Phase 3
//! task 013B): what each project needs from the toolchain service.
//!
//! Every reader is a pure function of a file's text. Nothing is
//! evaluated: no MSBuild, Gradle, CMake or script. Files are untrusted:
//! at most [`MAX_FILE_BYTES`], and JSON and XML nesting is bounded by
//! their parsers. A file can state a version, never a path to run: a
//! path it names becomes at most the tool's name. Readers return
//! requirements in priority order: a dedicated version file
//! (`.nvmrc`) decides before a shared one (`.tool-versions`), which
//! decides before a manifest range (`engines`). 013D moves each reader
//! into its ecosystem's crate.

use std::path::{Path, PathBuf};

use ide_toolchains::requirements::{
    Comparator, Constraint, Op, Requirement, RequirementSource, Role, RollForward,
};

/// Largest file read.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;
/// Folders searched upwards from a project for version files.
const MAX_ANCESTORS: usize = 16;
/// Requirements kept per project.
pub const MAX_REQUIREMENTS: usize = 64;

/// Names whose change means the requirements must be read again.
pub const REQUIREMENT_FILES: &[&str] = &[
    "rust-toolchain",
    "rust-toolchain.toml",
    "global.json",
    ".python-version",
    "pyproject.toml",
    "pyvenv.cfg",
    "environment.yml",
    ".nvmrc",
    ".node-version",
    "package.json",
    ".java-version",
    ".sdkmanrc",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    ".tool-versions",
    "mise.toml",
    ".mise.toml",
    "CMakePresets.json",
];

/// What a project's files say it needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectRequirements {
    pub requirements: Vec<Requirement>,
    /// Malformed or refused files, with the reason.
    pub problems: Vec<(PathBuf, String)>,
}

/// Read the requirements of a project of `ecosystems` (probe ecosystem
/// names: `rust`, `dotnet`, `python`, `javascript`, `java`, `cpp`) whose
/// folder is `project`, looking for version files up to `boundary` (its
/// workspace folder).
pub fn read_project(project: &Path, boundary: &Path, ecosystems: &[&str]) -> ProjectRequirements {
    let mut out = ProjectRequirements::default();
    let has = |e: &str| ecosystems.contains(&e);
    let mut reader = Reader {
        project,
        boundary,
        out: &mut out,
    };
    if has("rust") {
        reader.nearest(&["rust-toolchain.toml", "rust-toolchain"], rust_toolchain);
    }
    if has("dotnet") {
        reader.nearest(&["global.json"], global_json);
        reader.dotnet_projects();
    }
    if has("python") {
        reader.nearest(&[".python-version"], python_version);
    }
    if has("javascript") {
        reader.nearest(&[".nvmrc", ".node-version"], node_version);
    }
    if has("java") {
        reader.nearest(&[".java-version"], java_version);
        reader.nearest(&[".sdkmanrc"], sdkmanrc);
    }
    let tools: Vec<&str> = TOOL_VERSIONS
        .iter()
        .filter(|(_, _, e)| has(e))
        .map(|(_, tool, _)| *tool)
        .collect();
    if !tools.is_empty() {
        reader.nearest(&[".tool-versions"], |f, t| tool_versions(f, t, &tools));
        reader.nearest(&["mise.toml", ".mise.toml"], |f, t| mise(f, t, &tools));
    }
    if has("python") {
        reader.here("pyproject.toml", pyproject);
        reader.here(".venv/pyvenv.cfg", pyvenv);
        reader.here("environment.yml", conda_environment);
    }
    if has("javascript") {
        reader.here("package.json", package_json);
    }
    if has("java") {
        reader.here("pom.xml", pom);
        reader.here("build.gradle", gradle);
        reader.here("build.gradle.kts", gradle);
    }
    if has("cpp") {
        reader.here("CMakePresets.json", cmake_presets);
    }
    out.requirements.truncate(MAX_REQUIREMENTS);
    out
}

type Parsed = Result<Vec<Requirement>, String>;

struct Reader<'a> {
    project: &'a Path,
    boundary: &'a Path,
    out: &'a mut ProjectRequirements,
}

impl Reader<'_> {
    /// The nearest of `names` in the project folder or above it, up to the
    /// boundary.
    fn nearest(&mut self, names: &[&str], parse: impl Fn(&Path, &str) -> Parsed) {
        for dir in self.project.ancestors().take(MAX_ANCESTORS) {
            for name in names {
                let file = dir.join(name);
                if file.is_file() {
                    self.read(&file, &parse);
                    return;
                }
            }
            if dir == self.boundary || !dir.starts_with(self.boundary) {
                return;
            }
        }
    }

    fn here(&mut self, name: &str, parse: impl Fn(&Path, &str) -> Parsed) {
        let file = self.project.join(name);
        if file.is_file() {
            self.read(&file, &parse);
        }
    }

    fn read(&mut self, file: &Path, parse: &dyn Fn(&Path, &str) -> Parsed) {
        match read_bounded(file).and_then(|text| parse(file, &text)) {
            Ok(list) => self.out.requirements.extend(list),
            Err(e) => self.out.problems.push((file.to_path_buf(), e)),
        }
    }

    /// `TargetFramework(s)` of the project files in the project folder.
    fn dotnet_projects(&mut self) {
        let Ok(entries) = std::fs::read_dir(self.project) else {
            return;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("csproj" | "fsproj" | "vbproj")
                )
            })
            .take(16)
            .collect();
        files.sort();
        for f in files {
            self.read(&f, &msbuild_project);
        }
    }
}

fn read_bounded(file: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(file).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "larger than {} KiB; not read",
            MAX_FILE_BYTES / 1024
        ));
    }
    std::fs::read_to_string(file).map_err(|e| e.to_string())
}

fn project(
    tool: &str,
    constraint: Constraint,
    file: &Path,
    text: &str,
    needle: &str,
) -> Requirement {
    Requirement {
        tool: tool.into(),
        role: Role::Project,
        constraint,
        source: RequirementSource::file(file, line_of(text, needle), needle.trim()),
        architecture: None,
    }
}

/// `x64`, `arm64`, `linux-x64`, `win-arm64`, `osx-x64`… as an
/// architecture (`AnyCPU` and unknown names are none).
fn architecture(name: &str) -> Option<ide_toolchains::Arch> {
    use ide_toolchains::Arch;
    match name.rsplit('-').next()?.to_ascii_lowercase().as_str() {
        "x64" | "amd64" | "x86_64" => Some(Arch::X86_64),
        "arm64" | "aarch64" => Some(Arch::Aarch64),
        "x86" | "win32" => Some(Arch::X86),
        "arm" => Some(Arch::Arm),
        _ => None,
    }
}

/// 1-based line of the first occurrence of `needle`.
fn line_of(text: &str, needle: &str) -> Option<u32> {
    let at = text.find(needle.trim())?;
    Some(text[..at].matches('\n').count() as u32 + 1)
}

/// The first line that is not empty or a comment.
fn first_line(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
}

/// `1.83.0` → exact; `1.83`, `20`, `v20` → prefix.
fn version_or_prefix(raw: &str) -> Option<Constraint> {
    let v = raw.trim().trim_start_matches(['v', 'V']);
    let parts: Vec<&str> = v.split('.').collect();
    if v.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let numeric = |p: &&str| p.chars().all(|c| c.is_ascii_digit());
    if parts.iter().all(numeric) {
        return Some(if parts.len() >= 3 {
            Constraint::Exact(v.into())
        } else {
            Constraint::Prefix(v.into())
        });
    }
    // `1.2.3-rc.1`, `3.13.0a1`: an exact pre-release.
    if numeric(&parts[0]) && v.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Some(Constraint::Exact(v.into()));
    }
    None
}

// --- Rust -----------------------------------------------------------------

/// `rust-toolchain.toml` (`[toolchain] channel`) or the legacy one-line
/// `rust-toolchain`.
fn rust_toolchain(file: &Path, text: &str) -> Parsed {
    let channel = if file.extension().is_some_and(|e| e == "toml") {
        let doc: toml::Table = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let table = doc
            .get("toolchain")
            .and_then(|t| t.as_table())
            .ok_or("no [toolchain] table")?;
        if table.contains_key("path") {
            return Err(
                "`path` is not followed: a project file cannot name the tools to run".into(),
            );
        }
        match table.get("channel") {
            Some(c) => c.as_str().ok_or("`channel` is not a string")?.to_owned(),
            None => return Ok(Vec::new()),
        }
    } else {
        first_line(text).ok_or("empty")?.to_owned()
    };
    let constraint =
        rust_channel(&channel).ok_or_else(|| format!("`{channel}` is not a toolchain"))?;
    Ok(vec![project("rustc", constraint, file, text, &channel)])
}

fn rust_channel(channel: &str) -> Option<Constraint> {
    let name = channel.split('-').next()?;
    match name {
        "stable" | "beta" | "nightly" => Some(Constraint::Channel(name.into())),
        // `1.83.0-x86_64-unknown-linux-gnu`: the version part.
        _ => version_or_prefix(name),
    }
}

// --- .NET -----------------------------------------------------------------

/// `global.json` `sdk`: `version`, `rollForward`, `allowPrerelease`;
/// `paths` is refused.
fn global_json(file: &Path, text: &str) -> Parsed {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let Some(sdk) = json.get("sdk") else {
        return Ok(Vec::new());
    };
    if sdk.get("paths").is_some() {
        return Err(
            "`sdk.paths` is not followed: a project file cannot name where SDKs are".into(),
        );
    }
    let version = sdk.get("version").and_then(|v| v.as_str());
    let policy_name =
        sdk.get("rollForward")
            .and_then(|v| v.as_str())
            .unwrap_or(if version.is_some() {
                "latestPatch"
            } else {
                "latestMajor"
            });
    let policy = RollForward::parse(policy_name)
        .ok_or_else(|| format!("unknown rollForward `{policy_name}`"))?;
    let allow_prerelease = sdk
        .get("allowPrerelease")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let constraint = match version {
        Some(v) => {
            if ide_toolchains::requirements::numbers(v).len() < 3 {
                return Err(format!("`{v}` is not an SDK version"));
            }
            Constraint::RollForward {
                version: v.into(),
                policy,
                allow_prerelease,
                band: 100,
            }
        }
        None => Constraint::Any,
    };
    let needle = version.map_or("\"sdk\"".to_owned(), |v| format!("\"{v}\""));
    Ok(vec![project("dotnet-sdk", constraint, file, text, &needle)])
}

/// `TargetFramework`/`TargetFrameworks` as declared: each `netX.Y` needs
/// that runtime, and the SDK must be at least the highest one. Conditional
/// or computed values are unresolved, never guessed.
fn msbuild_project(file: &Path, text: &str) -> Parsed {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut highest: Option<(u64, String)> = None;
    // The declared target architecture (unconditional only).
    let target = doc
        .descendants()
        .filter(|n| {
            n.is_element()
                && matches!(n.tag_name().name(), "PlatformTarget" | "RuntimeIdentifier")
                && !n.ancestors().any(|a| a.attribute("Condition").is_some())
        })
        .find_map(|n| architecture(n.text().unwrap_or("").trim()));
    for node in doc.descendants().filter(|n| {
        n.is_element() && matches!(n.tag_name().name(), "TargetFramework" | "TargetFrameworks")
    }) {
        let value = node.text().unwrap_or("").trim();
        let conditional = node.ancestors().any(|a| a.attribute("Condition").is_some());
        if conditional || value.contains("$(") {
            out.push(project(
                "dotnet-runtime",
                Constraint::Unresolved("the target framework is conditional or computed".into()),
                file,
                text,
                value,
            ));
            continue;
        }
        for tfm in value.split(';').map(str::trim).filter(|t| !t.is_empty()) {
            // `net8.0`, `net8.0-windows`; `net48` is .NET Framework.
            let Some(rest) = tfm.strip_prefix("net") else {
                continue;
            };
            let version = rest.split('-').next().unwrap_or("");
            let parts = ide_toolchains::requirements::numbers(version);
            if !version.contains('.') || parts.first().is_none_or(|m| *m < 5) {
                continue;
            }
            out.push(project(
                "dotnet-runtime",
                Constraint::Prefix(format!("{}.{}", parts[0], parts.get(1).unwrap_or(&0))),
                file,
                text,
                tfm,
            ));
            if highest.as_ref().is_none_or(|(m, _)| parts[0] > *m) {
                highest = Some((parts[0], tfm.to_owned()));
            }
        }
    }
    for r in &mut out {
        r.architecture = target;
    }
    if let Some((major, tfm)) = highest {
        out.push(project(
            "dotnet-sdk",
            Constraint::Range(vec![vec![Comparator::new(
                Op::Ge,
                format!("{major}.0.100"),
            )]]),
            file,
            text,
            &tfm,
        ));
        if let Some(last) = out.last_mut() {
            last.architecture = target;
        }
    }
    Ok(out)
}

// --- Python ---------------------------------------------------------------

/// pyenv's `.python-version`: the first version listed. Names that are
/// not versions (`pypy3.10`, a virtualenv name) are unresolved.
fn python_version(file: &Path, text: &str) -> Parsed {
    let line = first_line(text).ok_or("empty")?;
    let first = line.split_whitespace().next().unwrap_or(line);
    let constraint = version_or_prefix(first).unwrap_or_else(|| {
        Constraint::Unresolved(format!("`{first}` is a pyenv name, not a version"))
    });
    Ok(vec![project("python", constraint, file, text, first)])
}

/// `requires-python` of `[project]` (PEP 621).
fn pyproject(file: &Path, text: &str) -> Parsed {
    let doc: toml::Table = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let Some(spec) = doc
        .get("project")
        .and_then(|p| p.get("requires-python"))
        .and_then(|v| v.as_str())
    else {
        return Ok(Vec::new());
    };
    let constraint = pep440(spec).ok_or_else(|| format!("`{spec}` is not a version specifier"))?;
    Ok(vec![project("python", constraint, file, text, spec)])
}

/// A `.venv` made by `python -m venv`: the version it was made with.
fn pyvenv(file: &Path, text: &str) -> Parsed {
    let version = text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        matches!(k.trim(), "version" | "version_info").then(|| v.trim().to_owned())
    });
    let Some(version) = version else {
        return Ok(Vec::new());
    };
    let constraint =
        version_or_prefix(&version).ok_or_else(|| format!("`{version}` is not a version"))?;
    Ok(vec![project("python", constraint, file, text, &version)])
}

/// A conda `environment.yml` dependency `python=3.11` (or `python>=3.10`).
fn conda_environment(file: &Path, text: &str) -> Parsed {
    let Some(entry) = text.lines().map(str::trim).find_map(|l| {
        let item = l.strip_prefix('-')?.trim().trim_matches(['"', '\'']);
        let rest = item.strip_prefix("python")?;
        rest.starts_with(['=', '<', '>', '!', '~']).then_some(item)
    }) else {
        return Ok(Vec::new());
    };
    let spec = &entry["python".len()..];
    // conda's `=3.11` is a prefix match; `==3.11.4` exact.
    let constraint = if let Some(v) = spec.strip_prefix("==") {
        version_or_prefix(v)
    } else if let Some(v) = spec.strip_prefix('=') {
        Some(Constraint::Prefix(v.trim_end_matches(".*").into()))
    } else {
        pep440(spec)
    }
    .ok_or_else(|| format!("`{entry}` is not a version"))?;
    Ok(vec![project("python", constraint, file, text, entry)])
}

/// PEP 440 specifiers: `>=3.9,<3.13`, `~=3.10`, `==3.12.*`, `!=3.11.0`.
pub fn pep440(spec: &str) -> Option<Constraint> {
    let mut all = Vec::new();
    for clause in spec.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let (op, version) = ["===", "~=", "==", "!=", ">=", "<=", ">", "<"]
            .iter()
            .find_map(|op| clause.strip_prefix(op).map(|v| (*op, v.trim())))?;
        if version.is_empty() {
            return None;
        }
        match (op, version.strip_suffix(".*")) {
            ("==", Some(prefix)) => all.push(Comparator::new(Op::Prefix, prefix)),
            ("!=", Some(prefix)) => all.push(Comparator::new(Op::NotPrefix, prefix)),
            (_, Some(_)) => return None,
            ("~=", None) => {
                // `~=3.10` is `>=3.10, ==3.*`; `~=3.10.2` is `>=3.10.2, ==3.10.*`.
                let parts: Vec<&str> = version.split('.').collect();
                if parts.len() < 2 {
                    return None;
                }
                all.push(Comparator::new(Op::Ge, version));
                all.push(Comparator::new(
                    Op::Prefix,
                    parts[..parts.len() - 1].join("."),
                ));
            }
            ("==" | "===", None) => all.push(Comparator::new(Op::Eq, version)),
            ("!=", None) => all.push(Comparator::new(Op::Ne, version)),
            (">=", None) => all.push(Comparator::new(Op::Ge, version)),
            ("<=", None) => all.push(Comparator::new(Op::Le, version)),
            (">", None) => all.push(Comparator::new(Op::Gt, version)),
            ("<", None) => all.push(Comparator::new(Op::Lt, version)),
            _ => return None,
        }
    }
    (!all.is_empty()).then(|| Constraint::Range(vec![all]))
}

// --- JavaScript -----------------------------------------------------------

/// `.nvmrc` or `.node-version`: a version, a prefix, `node` (the newest)
/// or an alias such as `lts/*`, which needs release data.
fn node_version(file: &Path, text: &str) -> Parsed {
    let line = first_line(text).ok_or("empty")?;
    let constraint = match line {
        "node" | "stable" | "latest" | "current" => Constraint::Any,
        l if l.starts_with("lts") => Constraint::Unresolved(format!(
            "`{l}` needs Node release data to know which line is LTS"
        )),
        l => version_or_prefix(l.trim_end_matches(".x"))
            .or_else(|| semver_range(l))
            .ok_or_else(|| format!("`{l}` is not a Node version"))?,
    };
    Ok(vec![project("node", constraint, file, text, line)])
}

/// `engines.node`, `engines.npm`, and `packageManager` (`pnpm@8.15.0`).
fn package_json(file: &Path, text: &str) -> Parsed {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(engines) = json.get("engines").and_then(|e| e.as_object()) {
        for (name, tool) in [
            ("node", "node"),
            ("npm", "npm"),
            ("pnpm", "pnpm"),
            ("yarn", "yarn"),
        ] {
            if let Some(range) = engines.get(name).and_then(|v| v.as_str()) {
                let constraint = semver_range(range)
                    .ok_or_else(|| format!("engines.{name} `{range}` is not a version range"))?;
                out.push(project(tool, constraint, file, text, range));
            }
        }
    }
    if let Some(pm) = json.get("packageManager").and_then(|v| v.as_str()) {
        let (name, version) = pm
            .split_once('@')
            .ok_or("packageManager needs name@version")?;
        // `pnpm@8.15.0+sha512.…`: the hash is for Corepack.
        let version = version.split('+').next().unwrap_or(version);
        if !matches!(name, "npm" | "pnpm" | "yarn") {
            return Err(format!("packageManager `{name}` is not known"));
        }
        let constraint =
            version_or_prefix(version).ok_or_else(|| format!("`{version}` is not a version"))?;
        out.push(project(name, constraint, file, text, pm));
    }
    Ok(out)
}

/// npm semver ranges: `^18.0.0`, `~1.2`, `>=18 <21`, `18.x`, `1.2 - 1.4`,
/// `a || b`.
pub fn semver_range(range: &str) -> Option<Constraint> {
    let mut alternatives = Vec::new();
    for alt in range.split("||").map(str::trim) {
        let mut all = Vec::new();
        let tokens: Vec<&str> = alt.split_whitespace().collect();
        let mut k = 0;
        while k < tokens.len() {
            if tokens.get(k + 1) == Some(&"-") && k + 2 < tokens.len() {
                all.push(Comparator::new(Op::Ge, partial(tokens[k])?.0));
                let (upper, given) = partial(tokens[k + 2])?;
                all.push(if given < 3 {
                    Comparator::new(Op::Lt, bump(&upper, given)?)
                } else {
                    Comparator::new(Op::Le, upper)
                });
                k += 3;
                continue;
            }
            all.extend(semver_token(tokens[k])?);
            k += 1;
        }
        if all.is_empty() {
            return Some(Constraint::Any);
        }
        alternatives.push(all);
    }
    (!alternatives.is_empty()).then_some(Constraint::Range(alternatives))
}

fn semver_token(token: &str) -> Option<Vec<Comparator>> {
    let (op, rest) = [">=", "<=", ">", "<", "=", "^", "~"]
        .iter()
        .find_map(|op| token.strip_prefix(op).map(|r| (*op, r)))
        .unwrap_or(("", token));
    if matches!(rest, "" | "*" | "x" | "X") {
        return Some(Vec::new());
    }
    let (v, given) = partial(rest)?;
    let full = given == 3;
    // The components actually written (`18` of `18.x`).
    let short = v.split('.').take(given).collect::<Vec<_>>().join(".");
    Some(match op {
        ">=" => vec![Comparator::new(Op::Ge, v)],
        ">" if full => vec![Comparator::new(Op::Gt, v)],
        ">" => vec![Comparator::new(Op::Ge, bump(&v, given)?)],
        "<=" if full => vec![Comparator::new(Op::Le, v)],
        "<=" => vec![Comparator::new(Op::Lt, bump(&v, given)?)],
        "<" => vec![Comparator::new(Op::Lt, v)],
        "^" => {
            let n = ide_toolchains::requirements::numbers(&v);
            // The first non-zero component given stays fixed.
            let fixed = n
                .iter()
                .take(given)
                .position(|x| *x != 0)
                .unwrap_or(given.saturating_sub(1));
            vec![
                Comparator::new(Op::Ge, v.clone()),
                Comparator::new(Op::Lt, bump(&v, fixed + 1)?),
            ]
        }
        "~" if given >= 2 => vec![
            Comparator::new(Op::Ge, v.clone()),
            Comparator::new(Op::Lt, bump(&v, 2)?),
        ],
        "~" => vec![Comparator::new(Op::Prefix, short)],
        _ if full => vec![Comparator::new(Op::Eq, v)],
        _ => vec![Comparator::new(Op::Prefix, short)],
    })
}

/// A version with missing or wildcard parts: (zero-filled, parts given).
fn partial(text: &str) -> Option<(String, usize)> {
    let text = text.trim_start_matches(['v', 'V', '=']);
    let mut parts = Vec::new();
    for p in text.split('.') {
        if matches!(p, "x" | "X" | "*") {
            break;
        }
        // `1.2.3-beta.1`: keep the pre-release on the last part.
        let num: String = p.chars().take_while(char::is_ascii_digit).collect();
        if num.is_empty() {
            return None;
        }
        parts.push(p.to_owned());
        if parts.len() == 3 {
            break;
        }
    }
    if parts.is_empty() {
        return None;
    }
    let given = parts.len();
    while parts.len() < 3 {
        parts.push("0".into());
    }
    Some((parts.join("."), given))
}

/// `v` with component `at` (1-based) increased and the rest zeroed.
fn bump(v: &str, at: usize) -> Option<String> {
    let mut n = ide_toolchains::requirements::numbers(v);
    n.resize(3, 0);
    let i = at.checked_sub(1)?;
    *n.get_mut(i)? += 1;
    for x in n.iter_mut().skip(i + 1) {
        *x = 0;
    }
    Some(n.iter().map(u64::to_string).collect::<Vec<_>>().join("."))
}

// --- Java -----------------------------------------------------------------

/// jenv's `.java-version` (`17`, `21.0.2`, `temurin64-21.0.2`).
fn java_version(file: &Path, text: &str) -> Parsed {
    let line = first_line(text).ok_or("empty")?;
    let version = line.rsplit('-').next().unwrap_or(line);
    let constraint =
        version_or_prefix(version).ok_or_else(|| format!("`{line}` is not a Java version"))?;
    Ok(vec![project("java", constraint, file, text, line)])
}

/// SDKMAN's `.sdkmanrc`: `java=21.0.2-tem`, `maven=3.9.6`, `gradle=8.5`.
fn sdkmanrc(file: &Path, text: &str) -> Parsed {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let tool = match name.trim() {
            "java" => "java",
            "maven" => "maven",
            "gradle" => "gradle",
            _ => continue,
        };
        let version = value.trim().split('-').next().unwrap_or("");
        let constraint =
            version_or_prefix(version).ok_or_else(|| format!("`{line}` is not a version"))?;
        out.push(project(tool, constraint, file, text, line));
    }
    Ok(out)
}

/// Maven: `maven.compiler.release` (or `source`), and the toolchains
/// plugin's `<jdk><version>` range, as declared.
fn pom(file: &Path, text: &str) -> Parsed {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for name in [
        "maven.compiler.release",
        "maven.compiler.source",
        "maven.compiler.target",
    ] {
        if let Some(node) = doc.descendants().find(|n| n.has_tag_name(name)) {
            let value = node.text().unwrap_or("").trim();
            let constraint = if value.contains("${") {
                Constraint::Unresolved("the release is a property".into())
            } else {
                // Release 17 compiles with any JDK from 17 on.
                let v = value.trim_start_matches("1.");
                version_or_prefix(v)
                    .map(|_| Constraint::Range(vec![vec![Comparator::new(Op::Ge, v)]]))
                    .ok_or_else(|| format!("`{value}` is not a Java release"))?
            };
            out.push(project("java", constraint, file, text, value));
            break;
        }
    }
    if let Some(jdk) = doc.descendants().find(|n| n.has_tag_name("jdk"))
        && let Some(version) = jdk.children().find(|n| n.has_tag_name("version"))
    {
        let value = version.text().unwrap_or("").trim();
        let constraint =
            maven_range(value).ok_or_else(|| format!("`{value}` is not a version range"))?;
        out.push(project("java", constraint, file, text, value));
    }
    Ok(out)
}

/// Maven ranges: `17`, `[17,)`, `[11,18)`, `(,21]`.
fn maven_range(text: &str) -> Option<Constraint> {
    let t = text.trim();
    if !t.starts_with(['[', '(']) {
        return version_or_prefix(t).map(|_| Constraint::Prefix(t.into()));
    }
    let inclusive_low = t.starts_with('[');
    let inclusive_high = t.ends_with(']');
    let inner = &t[1..t.len().checked_sub(1)?];
    let (low, high) = inner.split_once(',').unwrap_or((inner, inner));
    let mut all = Vec::new();
    if !low.trim().is_empty() {
        all.push(Comparator::new(
            if inclusive_low { Op::Ge } else { Op::Gt },
            low.trim(),
        ));
    }
    if !high.trim().is_empty() {
        all.push(Comparator::new(
            if inclusive_high { Op::Le } else { Op::Lt },
            high.trim(),
        ));
    }
    (!all.is_empty()).then_some(Constraint::Range(vec![all]))
}

/// Gradle's toolchain declaration `JavaLanguageVersion.of(17)`, as
/// written (the build is never run).
fn gradle(file: &Path, text: &str) -> Parsed {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r#"JavaLanguageVersion\.of\(\s*"?([^)"\s]+)"?\s*\)"#).expect("valid")
    });
    let Some(c) = re.captures(text) else {
        return Ok(Vec::new());
    };
    let value = &c[1];
    let constraint = match version_or_prefix(value) {
        Some(_) => Constraint::Prefix(value.into()),
        None => Constraint::Unresolved("the language version is computed by the build".into()),
    };
    Ok(vec![project("java", constraint, file, text, &c[0])])
}

// --- Shared version files ---------------------------------------------------

/// asdf and mise tool names → (tool id, ecosystem).
const TOOL_VERSIONS: &[(&str, &str, &str)] = &[
    ("nodejs", "node", "javascript"),
    ("node", "node", "javascript"),
    ("python", "python", "python"),
    ("java", "java", "java"),
    ("rust", "rustc", "rust"),
    ("dotnet", "dotnet-sdk", "dotnet"),
    ("dotnet-core", "dotnet-sdk", "dotnet"),
    ("maven", "maven", "java"),
    ("gradle", "gradle", "java"),
    ("pnpm", "pnpm", "javascript"),
    ("yarn", "yarn", "javascript"),
    ("cmake", "cmake", "cpp"),
];

fn shared_tool(name: &str, wanted: &[&str]) -> Option<&'static str> {
    TOOL_VERSIONS
        .iter()
        .find(|(n, tool, _)| *n == name && wanted.contains(tool))
        .map(|(_, tool, _)| *tool)
}

/// A version as asdf and mise write it: `temurin-21.0.2` → `21.0.2`;
/// `system` and `latest` are any.
fn shared_version(value: &str) -> Option<Constraint> {
    match value {
        "system" | "latest" => return Some(Constraint::Any),
        v if v.starts_with("lts") => {
            return Some(Constraint::Unresolved(format!("`{v}` needs release data")));
        }
        _ => {}
    }
    let version = value
        .rsplit_once('-')
        .filter(|(_, v)| v.starts_with(|c: char| c.is_ascii_digit()))
        .map_or(value, |(_, v)| v);
    version_or_prefix(version)
}

/// `.tool-versions`: `nodejs 20.11.0`, one tool per line; the first
/// version listed is the one used.
fn tool_versions(file: &Path, text: &str, wanted: &[&str]) -> Parsed {
    let mut out = Vec::new();
    for line in text
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
    {
        let mut words = line.split_whitespace();
        let (Some(name), Some(value)) = (words.next(), words.next()) else {
            continue;
        };
        let Some(tool) = shared_tool(name, wanted) else {
            continue;
        };
        let constraint =
            shared_version(value).ok_or_else(|| format!("`{line}` is not a version"))?;
        out.push(project(tool, constraint, file, text, line));
    }
    Ok(out)
}

/// `mise.toml` `[tools]`: `node = "20"`, `python = ["3.12", "3.11"]`.
fn mise(file: &Path, text: &str, wanted: &[&str]) -> Parsed {
    let doc: toml::Table = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let Some(tools) = doc.get("tools").and_then(|t| t.as_table()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (name, value) in tools {
        let Some(tool) = shared_tool(name, wanted) else {
            continue;
        };
        let version = match value {
            toml::Value::String(s) => s.clone(),
            toml::Value::Array(a) => a.first().and_then(|v| v.as_str()).unwrap_or("").to_owned(),
            toml::Value::Table(t) => t
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned(),
            _ => String::new(),
        };
        let constraint = shared_version(&version)
            .ok_or_else(|| format!("`{name} = {version}` is not a version"))?;
        out.push(project(tool, constraint, file, text, &version));
    }
    Ok(out)
}

// --- C and C++ --------------------------------------------------------------

/// `CMakePresets.json` compiler hints: `CMAKE_C_COMPILER` and
/// `CMAKE_CXX_COMPILER` name a compiler (only its name is kept: a project
/// file never chooses what runs); a toolchain file needs CMake to
/// evaluate.
fn cmake_presets(file: &Path, text: &str) -> Parsed {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let presets = json
        .get("configurePresets")
        .and_then(|p| p.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();
    for preset in presets.iter().take(64) {
        if let Some(toolchain) = preset.get("toolchainFile").and_then(|v| v.as_str()) {
            out.push(project(
                "cmake",
                Constraint::Unresolved("a CMake toolchain file is evaluated by CMake".into()),
                file,
                text,
                toolchain,
            ));
        }
        let vars = preset.get("cacheVariables");
        for key in ["CMAKE_CXX_COMPILER", "CMAKE_C_COMPILER"] {
            let value = vars.and_then(|v| v.get(key)).and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("value").and_then(|x| x.as_str()))
            });
            let Some(value) = value else {
                continue;
            };
            let name = Path::new(value)
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or(value);
            let tool = match name {
                n if n.starts_with("clang") => "clang",
                n if n.starts_with("gcc") || n.starts_with("g++") => "gcc",
                "cl" => "cl",
                _ => continue,
            };
            // `clang-18` asks for that major.
            let constraint = name
                .rsplit_once('-')
                .and_then(|(_, v)| version_or_prefix(v))
                .unwrap_or(Constraint::Any);
            if !out.iter().any(|r: &Requirement| r.tool == tool) {
                out.push(project(tool, constraint, file, text, value));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "requirements_tests.rs"]
mod tests;
