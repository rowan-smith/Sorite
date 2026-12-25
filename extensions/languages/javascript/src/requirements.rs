//! What a JavaScript or TypeScript project needs from the toolchain
//! service, read statically: `.nvmrc`, `.node-version`, and the
//! `engines` and `packageManager` fields of `package.json`. Nothing runs.
//! `.tool-versions` and mise files are shared and read by the registry.

use std::path::Path;

use ide_language_api::prelude::RootMarker;
use ide_toolchains::requirements::read::{
    Parsed, ProjectReader, first_line, project, version_or_prefix,
};
use ide_toolchains::requirements::{Comparator, Constraint, Op};

/// Files whose change means the requirements must be read again.
pub const REQUIREMENT_FILES: &[RootMarker] = &[
    RootMarker::File(".nvmrc"),
    RootMarker::File(".node-version"),
    RootMarker::File("package.json"),
];

/// `.nvmrc` and `.node-version` (nearest first).
pub fn read_version_files(reader: &mut ProjectReader) {
    reader.nearest(&[".nvmrc", ".node-version"], node_version);
}

/// The project folder's `package.json`.
pub fn read_manifests(reader: &mut ProjectReader) {
    reader.here("package.json", package_json);
}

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
        // `>= 18` is `>=18`.
        let mut tokens: Vec<String> = Vec::new();
        for token in alt.split_whitespace() {
            match tokens.last_mut() {
                Some(last) if last.ends_with(['<', '>', '=', '^', '~']) => last.push_str(token),
                _ => tokens.push(token.to_owned()),
            }
        }
        let mut k = 0;
        while k < tokens.len() {
            if tokens.get(k + 1).is_some_and(|t| t == "-") && k + 2 < tokens.len() {
                all.push(Comparator::new(Op::Ge, partial(&tokens[k])?.0));
                let (upper, given) = partial(&tokens[k + 2])?;
                all.push(if given < 3 {
                    Comparator::new(Op::Lt, bump(&upper, given)?)
                } else {
                    Comparator::new(Op::Le, upper)
                });
                k += 3;
                continue;
            }
            all.extend(semver_token(&tokens[k])?);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_parse_like_npm() {
        let admits = |c: &Constraint, v: &str| c.admits(Some(v));
        // Express writes the operator apart.
        let c = semver_range(">= 18 < 25").unwrap();
        assert!(admits(&c, "18.0.0") && admits(&c, "22.1.0"));
        assert!(!admits(&c, "17.9.0") && !admits(&c, "25.0.0"));
        let caret0 = semver_range("^0.2.3").unwrap();
        assert!(admits(&caret0, "0.2.9") && !admits(&caret0, "0.3.0"));
        let tilde = semver_range("~1.2").unwrap();
        assert!(admits(&tilde, "1.2.9") && !admits(&tilde, "1.3.0"));
        let hyphen = semver_range("1.2 - 1.4").unwrap();
        assert!(admits(&hyphen, "1.4.7") && !admits(&hyphen, "1.5.0"));
        let x = semver_range("18.x").unwrap();
        assert!(admits(&x, "18.1.0") && !admits(&x, "19.0.0"));
        assert_eq!(semver_range("*"), Some(Constraint::Any));
        let either = semver_range(">=18 <19 || ^22").unwrap();
        assert!(
            admits(&either, "18.4.0") && admits(&either, "22.9.0") && !admits(&either, "20.0.0")
        );
    }
}
