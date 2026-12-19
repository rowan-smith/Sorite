//! What `package.json`, `pnpm-workspace.yaml`, `tsconfig.json` and
//! `jsconfig.json` say, read as text. No package manager or compiler
//! runs; nothing is resolved through the network. Facts that need
//! evaluation (a `tsconfig` that extends a package, conditional exports)
//! are reported as unresolved, never guessed.

use std::collections::BTreeMap;

use serde_json::Value;

/// Scripts kept per package.
pub(crate) const MAX_SCRIPTS: usize = 128;
/// Dependencies kept per package.
const MAX_DEPENDENCIES: usize = 2048;
/// Workspace patterns kept.
const MAX_PATTERNS: usize = 256;

/// One `package.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Package {
    pub name: Option<String>,
    pub version: Option<String>,
    /// Script name → command, as written.
    pub scripts: BTreeMap<String, String>,
    /// `workspaces` (npm, Yarn): patterns of member folders, `!` excludes.
    pub workspaces: Vec<String>,
    /// Every declared dependency (runtime, dev, peer, optional) → range.
    pub dependencies: BTreeMap<String, String>,
    /// `packageManager` (`pnpm@9.1.0+sha…`), as written.
    pub package_manager: Option<String>,
    pub main: Option<String>,
    /// `bin`: command name → script, as written.
    pub bin: BTreeMap<String, String>,
    /// `"type": "module"`.
    pub module: bool,
    /// Subpaths of `exports` (`.`, `./utils`), as written (P4-009).
    pub exports: Vec<String>,
    pub unresolved: Vec<String>,
}

impl Package {
    pub(crate) fn depends_on(&self, name: &str) -> bool {
        self.dependencies.contains_key(name)
    }
}

pub(crate) fn parse_package(text: &str) -> Result<Package, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("package.json: {e}"))?;
    let object = json.as_object().ok_or("package.json is not an object")?;
    let string = |key: &str| object.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut package = Package {
        name: string("name"),
        version: string("version"),
        package_manager: string("packageManager"),
        main: string("main"),
        module: object.get("type").and_then(Value::as_str) == Some("module"),
        ..Package::default()
    };
    match object.get("exports") {
        Some(Value::String(_)) => package.exports.push(".".into()),
        Some(Value::Object(map)) => {
            let subpaths: Vec<String> = map
                .keys()
                .filter(|k| k.starts_with('.'))
                .take(MAX_SCRIPTS)
                .cloned()
                .collect();
            // Conditions only (`{"import": …, "require": …}`): the root.
            package.exports = if subpaths.is_empty() {
                vec![".".into()]
            } else {
                subpaths
            };
        }
        _ => {}
    }
    match object.get("bin") {
        Some(Value::String(path)) => {
            let name = package.name.as_deref().unwrap_or("bin");
            let name = name.rsplit('/').next().unwrap_or(name).to_owned();
            package.bin.insert(name, path.clone());
        }
        Some(Value::Object(map)) => {
            for (name, path) in map.iter().take(MAX_SCRIPTS) {
                if let Some(path) = path.as_str() {
                    package.bin.insert(name.clone(), path.to_owned());
                }
            }
        }
        _ => {}
    }
    if let Some(scripts) = object.get("scripts").and_then(Value::as_object) {
        for (name, command) in scripts.iter().take(MAX_SCRIPTS) {
            if let Some(command) = command.as_str() {
                package.scripts.insert(name.clone(), command.to_owned());
            }
        }
        if scripts.len() > MAX_SCRIPTS {
            package
                .unresolved
                .push(format!("only the first {MAX_SCRIPTS} scripts are listed"));
        }
    }
    // npm and Yarn 1: an array; Yarn's older form: `{ "packages": [...] }`.
    let workspaces = match object.get("workspaces") {
        Some(Value::Array(list)) => Some(list),
        Some(Value::Object(o)) => o.get("packages").and_then(Value::as_array),
        _ => None,
    };
    if let Some(list) = workspaces {
        package.workspaces = list
            .iter()
            .filter_map(Value::as_str)
            .take(MAX_PATTERNS)
            .map(str::to_owned)
            .collect();
    }
    for key in [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        if let Some(deps) = object.get(key).and_then(Value::as_object) {
            for (name, range) in deps {
                if package.dependencies.len() >= MAX_DEPENDENCIES {
                    break;
                }
                package
                    .dependencies
                    .entry(name.clone())
                    .or_insert_with(|| range.as_str().unwrap_or("").to_owned());
            }
        }
    }
    Ok(package)
}

/// The `packages:` list of `pnpm-workspace.yaml` (a small YAML subset:
/// one pattern per `- ` line, quoted or not). Anything else in the file
/// (catalogs, overrides) is ignored.
pub(crate) fn parse_pnpm_workspace(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with([' ', '\t', '-']) {
            inside = trimmed.trim_end_matches(':').trim() == "packages"
                || trimmed.starts_with("packages:");
            // `packages: [a, b]` on one line.
            if let Some(rest) = trimmed.strip_prefix("packages:")
                && let Some(list) = rest.trim().strip_prefix('[')
            {
                out.extend(
                    list.trim_end_matches(']')
                        .split(',')
                        .map(unquote)
                        .filter(|p| !p.is_empty()),
                );
                inside = false;
            }
            continue;
        }
        if inside && let Some(item) = trimmed.strip_prefix('-') {
            let item = item.split(" #").next().unwrap_or(item);
            let item = unquote(item);
            if !item.is_empty() && out.len() < MAX_PATTERNS {
                out.push(item);
            }
        }
    }
    out
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches(['"', '\'']).trim().to_owned()
}

/// Whether workspace `patterns` (relative to the workspace folder)
/// include the folder `dir` (relative to the same folder). `*` matches
/// one folder name, `**` any number; a later `!pattern` excludes.
pub(crate) fn workspace_includes(patterns: &[String], dir: &str) -> bool {
    let mut included = false;
    for pattern in patterns {
        let (negated, pattern) = match pattern.strip_prefix('!') {
            Some(p) => (true, p),
            None => (false, pattern.as_str()),
        };
        let pattern = pattern
            .trim_start_matches("./")
            .trim_end_matches('/')
            .trim_end_matches("/package.json");
        if glob_matches(pattern, dir) {
            included = !negated;
        }
    }
    included
}

fn glob_matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
    let path: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    segments_match(&pattern, &path)
}

fn segments_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| segments_match(rest, &path[skip..])),
        Some((first, rest)) => match path.split_first() {
            Some((name, path_rest)) => name_matches(first, name) && segments_match(rest, path_rest),
            None => false,
        },
    }
}

/// One folder name against a pattern with `*` wildcards.
fn name_matches(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let mut rest = name;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            let Some(r) = rest.strip_prefix(part) else {
                return false;
            };
            rest = r;
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            let Some(at) = rest.find(part) else {
                return false;
            };
            rest = &rest[at + part.len()..];
        }
    }
    true
}

/// One `tsconfig.json` or `jsconfig.json`, as written (its `extends`
/// chain is not followed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TsConfig {
    /// `references[].path`, as written.
    pub references: Vec<String>,
    pub extends: Vec<String>,
    pub out_dir: Option<String>,
    pub root_dir: Option<String>,
    pub source_map: Option<bool>,
    pub composite: bool,
    pub no_emit: bool,
    pub jsx: Option<String>,
}

pub(crate) fn parse_tsconfig(text: &str) -> Result<TsConfig, String> {
    let json: Value =
        serde_json::from_str(&strip_jsonc(text)).map_err(|e| format!("tsconfig: {e}"))?;
    let object = json.as_object().ok_or("tsconfig is not an object")?;
    let options = object.get("compilerOptions").and_then(Value::as_object);
    let option = |key: &str| options.and_then(|o| o.get(key));
    let mut config = TsConfig {
        out_dir: option("outDir").and_then(Value::as_str).map(str::to_owned),
        root_dir: option("rootDir").and_then(Value::as_str).map(str::to_owned),
        source_map: option("sourceMap").and_then(Value::as_bool),
        composite: option("composite").and_then(Value::as_bool) == Some(true),
        no_emit: option("noEmit").and_then(Value::as_bool) == Some(true),
        jsx: option("jsx").and_then(Value::as_str).map(str::to_owned),
        ..TsConfig::default()
    };
    if let Some(list) = object.get("references").and_then(Value::as_array) {
        config.references = list
            .iter()
            .filter_map(|r| r.get("path").and_then(Value::as_str))
            .take(MAX_PATTERNS)
            .map(str::to_owned)
            .collect();
    }
    config.extends = match object.get("extends") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    Ok(config)
}

/// JSON with comments and trailing commas (as TypeScript reads it) made
/// plain JSON: comments become spaces, a comma before `}` or `]` goes.
pub(crate) fn strip_jsonc(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            if c == b'\\' && i + 1 < bytes.len() {
                out.push_str(&text[i..i + 2]);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_string = false;
            }
            let len = utf8_len(c);
            out.push_str(&text[i..i + len]);
            i += len;
            continue;
        }
        match c {
            b'"' => {
                in_string = true;
                out.push('"');
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i < bytes.len() && !(bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/')) {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
                i += 2;
                out.push(' ');
            }
            b',' => {
                let next = bytes[i + 1..]
                    .iter()
                    .copied()
                    .find(|b| !b.is_ascii_whitespace());
                if !matches!(next, Some(b'}' | b']')) {
                    out.push(',');
                }
                i += 1;
            }
            _ => {
                let len = utf8_len(c);
                out.push_str(&text[i..(i + len).min(text.len())]);
                i += len;
            }
        }
    }
    out
}

fn utf8_len(first: u8) -> usize {
    match first {
        0xF0..=0xFF => 4,
        0xE0..=0xEF => 3,
        0xC0..=0xDF => 2,
        _ => 1,
    }
}

/// The package manager a workspace uses: `packageManager` first, then
/// its lock file, else npm. The second value says how it was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Manager {
    Npm,
    Pnpm,
    Yarn,
}

impl Manager {
    pub(crate) fn program(self) -> &'static str {
        match self {
            Manager::Npm => "npm",
            Manager::Pnpm => "pnpm",
            Manager::Yarn => "yarn",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "npm" => Some(Manager::Npm),
            "pnpm" => Some(Manager::Pnpm),
            "yarn" => Some(Manager::Yarn),
            _ => None,
        }
    }

    /// Decide from the `packageManager` field and the lock files present.
    pub(crate) fn decide(field: Option<&str>, has: impl Fn(&str) -> bool) -> (Self, String) {
        if let Some(field) = field {
            let name = field.split('@').next().unwrap_or(field);
            if let Some(m) = Self::from_name(name) {
                return (m, format!("packageManager `{field}`"));
            }
        }
        for (lock, manager) in [
            ("pnpm-lock.yaml", Manager::Pnpm),
            ("yarn.lock", Manager::Yarn),
            ("package-lock.json", Manager::Npm),
            ("npm-shrinkwrap.json", Manager::Npm),
        ] {
            if has(lock) {
                return (manager, lock.to_owned());
            }
        }
        (Manager::Npm, "no lock file: npm".to_owned())
    }
}

/// Frameworks and tools recognised from declared dependencies (never
/// from running anything): (dependency, name shown).
pub(crate) const FRAMEWORKS: &[(&str, &str)] = &[
    ("next", "next"),
    ("react", "react"),
    ("@angular/core", "angular"),
    ("nuxt", "nuxt"),
    ("vue", "vue"),
    ("svelte", "svelte"),
    ("vite", "vite"),
    ("express", "express"),
];

/// Test runners with structured output support: (dependency, name).
pub(crate) const TEST_RUNNERS: &[(&str, &str)] = &[("vitest", "vitest"), ("jest", "jest")];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_json_fields_are_read_as_written() {
        let p = parse_package(
            r#"{"name":"@shop/web","version":"1.0.0","type":"module",
                "packageManager":"pnpm@9.12.0+sha512.abc",
                "scripts":{"dev":"vite","test":"vitest run"},
                "workspaces":{"packages":["packages/*"]},
                "dependencies":{"react":"^19.0.0"},"bin":"./cli.js",
                "devDependencies":{"typescript":"~5.9.0","react":"^18"}}"#,
        )
        .unwrap();
        assert_eq!(p.name.as_deref(), Some("@shop/web"));
        assert!(p.module);
        assert_eq!(p.bin["web"], "./cli.js");
        assert_eq!(p.scripts["dev"], "vite");
        assert_eq!(p.workspaces, ["packages/*"]);
        // The runtime declaration wins over the dev one.
        assert_eq!(p.dependencies["react"], "^19.0.0");
        assert!(p.depends_on("typescript"));
        assert!(parse_package("[]").is_err());
        assert!(parse_package("{").is_err());
    }

    #[test]
    fn pnpm_workspaces_and_globs() {
        let patterns = parse_pnpm_workspace(
            "# comment\npackages:\n  - 'apps/*'\n  - \"packages/**\" # all\n  - '!packages/legacy'\ncatalog:\n  react: ^19\n",
        );
        assert_eq!(patterns, ["apps/*", "packages/**", "!packages/legacy"]);
        assert!(workspace_includes(&patterns, "apps/web"));
        assert!(!workspace_includes(&patterns, "apps/web/nested"));
        assert!(workspace_includes(&patterns, "packages/ui/button"));
        assert!(!workspace_includes(&patterns, "packages/legacy"));
        assert!(!workspace_includes(&patterns, "tools/x"));
        assert_eq!(parse_pnpm_workspace("packages: [a, 'b/*']\n"), ["a", "b/*"]);
        assert!(workspace_includes(&["./libs/*-ui/".into()], "libs/core-ui"));
        assert!(!workspace_includes(&["libs/*-ui".into()], "libs/core"));
    }

    #[test]
    fn tsconfig_with_comments_and_trailing_commas() {
        let config = parse_tsconfig(
            r#"{
              // the base
              "extends": "./tsconfig.base.json",
              "compilerOptions": { "outDir": "dist", /* maps */ "sourceMap": true, "composite": true, },
              "references": [{ "path": "../core" }, { "path": "../ui", },],
              "include": ["src/**/*", "a // not a comment"],
            }"#,
        )
        .unwrap();
        assert_eq!(config.out_dir.as_deref(), Some("dist"));
        assert_eq!(config.source_map, Some(true));
        assert!(config.composite);
        assert_eq!(config.references, ["../core", "../ui"]);
        assert_eq!(config.extends, ["./tsconfig.base.json"]);
        assert!(strip_jsonc(r#"{"a":"x/*y*/ é"}"#).contains("x/*y*/ é"));
    }

    #[test]
    fn package_manager_field_then_lock_files() {
        let none = |_: &str| false;
        assert_eq!(Manager::decide(Some("yarn@4.5.0"), none).0, Manager::Yarn);
        assert_eq!(
            Manager::decide(None, |f| f == "pnpm-lock.yaml").0,
            Manager::Pnpm
        );
        assert_eq!(
            Manager::decide(Some("bun@1"), |f| f == "yarn.lock").0,
            Manager::Yarn
        );
        assert_eq!(
            Manager::decide(None, none),
            (Manager::Npm, "no lock file: npm".into())
        );
    }
}
