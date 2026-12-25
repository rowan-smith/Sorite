//! Development container definitions (`devcontainer.json`, P4-038): found
//! in a folder and read into what building and starting one would do.
//!
//! Only the definition is read. No engine is asked, nothing is built,
//! started or downloaded, and variables of this machine are named, never
//! looked up. The properties are those of the Development Container
//! Specification (containers.dev, metadata reference).

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::structured::{self, Analysis, Format, Kind, Limits};

/// Largest definition read.
pub const MAX_BYTES: u64 = 256 * 1024;
/// Definitions listed in one folder.
pub const MAX_DEFINITIONS: usize = 16;
/// Lines listed under one heading, and characters of a line.
const MAX_LINES: usize = 32;
const MAX_LINE: usize = 300;
/// The folder of definitions.
const FOLDER: &str = ".devcontainer";

/// A definition, in words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DevContainer {
    pub path: PathBuf,
    /// Its `name`, or that of its folder.
    pub name: String,
    /// `the image node:22`, `web/Dockerfile`, `the service app of
    /// compose.yaml`; empty when it names none.
    pub made_from: String,
    /// What it does, by heading.
    pub facts: Vec<(&'static str, Vec<String>)>,
    /// What reaches outside the container.
    pub cautions: Vec<String>,
    /// Why it could not be read, or what it lacks.
    pub problem: Option<String>,
}

/// Whether a file of this name can be a definition.
pub fn is_definition(name: &str) -> bool {
    matches!(name, "devcontainer.json" | ".devcontainer.json")
}

/// Whether a change of `path` can change what [`find`] returns: a
/// definition, or a folder that can hold one.
pub fn concerns(path: &Path) -> bool {
    let is = |p: Option<&Path>| p.and_then(Path::file_name).is_some_and(|n| n == FOLDER);
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_definition)
        || is(Some(path))
        || is(path.parent())
}

/// The folders to follow for changes of `folder`'s definitions, besides
/// `folder` itself; `found` is what [`find`] returned for it.
pub fn watched(folder: &Path, found: &[DevContainer]) -> Vec<PathBuf> {
    let own = folder.join(FOLDER);
    if !own.is_dir() {
        return Vec::new();
    }
    let below = found.iter().filter_map(|d| d.path.parent());
    let mut out: Vec<PathBuf> = (below.filter(|p| p.starts_with(&own)))
        .map(Path::to_path_buf)
        .collect();
    out.push(own);
    out.sort();
    out.dedup();
    out
}

/// The definitions of `folder`, in the specification's order:
/// `.devcontainer/devcontainer.json`, `.devcontainer.json`, then one in
/// each folder below `.devcontainer`, by name. A file that a link takes
/// out of `folder` is not read.
pub fn find(folder: &Path) -> Vec<DevContainer> {
    let own = folder.join(FOLDER);
    let mut paths = vec![
        own.join("devcontainer.json"),
        folder.join(".devcontainer.json"),
    ];
    let mut below: Vec<PathBuf> = std::fs::read_dir(&own)
        .into_iter()
        .flatten()
        .flatten()
        .take(1_000)
        .map(|e| e.path().join("devcontainer.json"))
        .collect();
    below.sort();
    paths.append(&mut below);
    let Ok(inside) = std::fs::canonicalize(folder) else {
        return Vec::new();
    };
    paths
        .into_iter()
        .filter(|p| {
            std::fs::canonicalize(p).is_ok_and(|real| real.starts_with(&inside) && real.is_file())
        })
        .take(MAX_DEFINITIONS)
        .map(|p| match text(&p) {
            Ok(text) => read(&p, &text),
            Err(why) => DevContainer {
                name: named_by(&p),
                path: p,
                problem: Some(why),
                ..DevContainer::default()
            },
        })
        .collect()
}

fn text(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("It could not be read: {e}."))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("It is larger than {} KiB.", MAX_BYTES / 1024));
    }
    String::from_utf8(bytes).map_err(|_| "It is not UTF-8 text.".into())
}

/// The folder a definition without a name is called after.
fn named_by(path: &Path) -> String {
    let folder = path.parent();
    let folder = match folder.and_then(Path::file_name) {
        Some(n) if n == ".devcontainer" => folder.and_then(Path::parent),
        _ => folder,
    };
    let name = folder.and_then(Path::file_name);
    name.map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Read a definition's text.
pub fn read(path: &Path, text: &str) -> DevContainer {
    let mut out = DevContainer {
        path: path.to_path_buf(),
        name: named_by(path),
        ..DevContainer::default()
    };
    let parsed = structured::analyze(Format::Jsonc, text, Limits::default());
    let root = match parsed.nodes.first() {
        Some(n) if n.kind == Kind::Object => value(&parsed, 0),
        _ => {
            out.problem = Some("It is not a JSON object.".into());
            return out;
        }
    };
    if let Some(name) = string(&root["name"]) {
        out.name = name;
    }
    let error = parsed
        .problems
        .iter()
        .find(|p| p.severity == structured::Severity::Error);
    out.problem = error.map(|p| format!("It has a mistake: {}.", p.message.trim_end_matches('.')));
    out.made_from = made_from(&root);
    if out.made_from.is_empty() && out.problem.is_none() {
        out.problem = Some("It names no image, no build file and no services.".into());
    }
    out.facts = facts(&root);
    out.cautions = cautions(&root, text);
    out
}

fn value(parsed: &Analysis, at: usize) -> Value {
    let node = &parsed.nodes[at];
    let text = || node.value.clone().unwrap_or_default();
    match node.kind {
        Kind::Object => Value::Object(
            node.children
                .iter()
                .filter_map(|&c| {
                    let key = parsed.nodes[c].key.as_ref()?;
                    Some((key.name.clone(), value(parsed, c)))
                })
                .collect(),
        ),
        Kind::Array => node.children.iter().map(|&c| value(parsed, c)).collect(),
        Kind::Bool => Value::Bool(text() == "true"),
        Kind::Integer | Kind::Float => text()
            .parse::<serde_json::Number>()
            .map_or(Value::Null, Value::Number),
        Kind::Null | Kind::Alias => Value::Null,
        Kind::String | Kind::DateTime => Value::String(text()),
    }
}

/// On one line, without control characters, at most [`MAX_LINE`] long.
fn line(text: &str) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.replace(char::is_control, "");
    match clean.char_indices().nth(MAX_LINE) {
        Some((cut, _)) => format!("{}…", &clean[..cut]),
        None => clean,
    }
}

fn string(value: &Value) -> Option<String> {
    let text = line(value.as_str()?);
    (!text.is_empty()).then_some(text)
}

/// A string, or an array's strings and numbers.
fn strings(value: &Value) -> Vec<String> {
    let one = |v: &Value| match v {
        Value::Number(n) => Some(n.to_string()),
        other => string(other),
    };
    match value {
        Value::Array(items) => items.iter().filter_map(one).collect(),
        other => one(other).into_iter().collect(),
    }
}

fn keys(value: &Value) -> Vec<String> {
    let map = value.as_object();
    map.map_or_else(Vec::new, |m| m.keys().map(|k| line(k)).collect())
}

fn made_from(root: &Value) -> String {
    let services = strings(&root["dockerComposeFile"]);
    if !services.is_empty() {
        let files = services.join(" and ");
        return match string(&root["service"]) {
            Some(service) => format!("the service {service} of {files}"),
            None => files,
        };
    }
    // `dockerFile` is the older place.
    let build = &root["build"];
    if let Some(file) = string(&build["dockerfile"]).or_else(|| string(&root["dockerFile"])) {
        return match string(&build["target"]) {
            Some(target) => format!("{file} (up to {target})"),
            None => file,
        };
    }
    string(&root["image"]).map_or_else(String::new, |image| format!("the image {image}"))
}

/// A command as a string (for a shell), a list (one program with its
/// arguments) or several of either by name, run side by side.
fn commands(value: &Value) -> Vec<String> {
    match value {
        Value::Object(several) => several
            .iter()
            .flat_map(|(name, c)| {
                let name = line(name);
                commands(c).into_iter().map(move |c| format!("{name}: {c}"))
            })
            .collect(),
        Value::Array(_) => {
            let words = strings(value);
            (!words.is_empty())
                .then(|| line(&words.join(" ")))
                .into_iter()
                .collect()
        }
        other => string(other).into_iter().collect(),
    }
}

const INSIDE: &[(&str, &str)] = &[
    ("onCreateCommand", "once it is created"),
    ("updateContentCommand", "when the sources change"),
    ("postCreateCommand", "after it was created"),
    ("postStartCommand", "at each start"),
    ("postAttachCommand", "at each connection"),
];

fn facts(root: &Value) -> Vec<(&'static str, Vec<String>)> {
    let inside = INSIDE
        .iter()
        .flat_map(|(key, when)| {
            commands(&root[*key])
                .into_iter()
                .map(move |c| format!("{c} ({when})"))
        })
        .collect();
    let mut variables = keys(&root["containerEnv"]);
    variables.extend(keys(&root["remoteEnv"]));
    variables.dedup();
    let mut ports = strings(&root["forwardPorts"]);
    ports.extend(strings(&root["appPort"]));
    let user = string(&root["remoteUser"]).or_else(|| string(&root["containerUser"]));
    [
        (
            "Runs on this machine first",
            commands(&root["initializeCommand"]),
        ),
        ("Runs in the container", inside),
        ("Adds", keys(&root["features"])),
        ("Ports", ports),
        ("Sets variables", variables),
        ("Works as the user", user.into_iter().collect()),
    ]
    .into_iter()
    .filter(|(_, lines): &(_, Vec<String>)| !lines.is_empty())
    .map(|(title, mut lines)| {
        let more = lines.len().saturating_sub(MAX_LINES);
        lines.truncate(MAX_LINES);
        if more > 0 {
            lines.push(format!("and {more} more"));
        }
        (title, lines)
    })
    .collect()
}

/// Mounts as `source=…,target=…` or an object; the source when it is a
/// place on this machine and not a volume of the engine.
fn mounted(mount: &Value) -> Option<String> {
    let (kind, source) = match mount {
        Value::Object(_) => (string(&mount["type"]), string(&mount["source"])),
        _ => {
            let text = string(mount)?;
            let field = |names: &[&str]| {
                text.split(',').find_map(|part| {
                    let (key, value) = part.split_once('=')?;
                    names.contains(&key.trim()).then(|| value.trim().to_owned())
                })
            };
            (field(&["type"]), field(&["source", "src"]))
        }
    };
    let source = source?;
    let path = source.starts_with(['/', '.', '~', '$', '\\']) || source.contains(":\\");
    (kind.as_deref() == Some("bind") || (kind.is_none() && path)).then_some(source)
}

/// `--name=value` and `--name value` of the arguments given to the engine.
fn arguments(root: &Value) -> Vec<(String, String)> {
    let words = strings(&root["runArgs"]);
    let mut out = Vec::new();
    let mut words = words.iter().peekable();
    while let Some(word) = words.next() {
        if !word.starts_with('-') {
            continue;
        }
        let (name, value) = match word.split_once('=') {
            Some((name, value)) => (name.to_owned(), value.to_owned()),
            None => {
                let next = words.next_if(|n| !n.starts_with('-'));
                (word.clone(), next.cloned().unwrap_or_default())
            }
        };
        out.push((name, value));
    }
    out
}

fn cautions(root: &Value, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !commands(&root["initializeCommand"]).is_empty() {
        out.push("Starting it runs a command on this machine, outside the container.".into());
    }
    let args = arguments(root);
    let has = |names: &[&str]| args.iter().any(|(n, _)| names.contains(&n.as_str()));
    let of = |names: &[&str]| -> Vec<String> {
        args.iter()
            .filter(|(n, v)| names.contains(&n.as_str()) && !v.is_empty())
            .map(|(_, v)| v.clone())
            .collect()
    };
    if root["privileged"] == Value::Bool(true) || has(&["--privileged"]) {
        out.push(
            "It runs privileged: a program in it can reach all of this machine's devices.".into(),
        );
    }
    let mut rights = strings(&root["capAdd"]);
    rights.extend(of(&["--cap-add"]));
    rights.extend(strings(&root["securityOpt"]));
    rights.extend(of(&["--security-opt", "--device"]));
    if !rights.is_empty() {
        out.push(format!(
            "It asks for more rights than usual: {}.",
            line(&rights.join(", "))
        ));
    }
    let shared: Vec<String> = args
        .iter()
        .filter(|(n, v)| {
            v == "host" && ["--network", "--net", "--pid", "--ipc"].contains(&n.as_str())
        })
        .map(|(n, _)| match n.trim_start_matches('-') {
            "pid" => "processes".to_owned(),
            "ipc" => "shared memory".to_owned(),
            _ => "network".to_owned(),
        })
        .collect();
    if !shared.is_empty() {
        out.push(format!(
            "It shares this machine's {}.",
            shared.join(" and ")
        ));
    }
    let mut places: Vec<String> = match &root["mounts"] {
        Value::Array(mounts) => mounts.iter().filter_map(mounted).collect(),
        one => mounted(one).into_iter().collect(),
    };
    places.extend(
        of(&["--mount"])
            .into_iter()
            .filter_map(|m| mounted(&Value::String(m))),
    );
    places.extend(of(&["-v", "--volume"]).into_iter().filter_map(|v| {
        let source = v.split(':').next().unwrap_or_default();
        mounted(&Value::String(format!("source={source}")))
    }));
    if !places.is_empty() {
        out.push(format!(
            "It can use these places of this machine: {}.",
            line(&places.join(", "))
        ));
    }
    if places.iter().any(|p| p.ends_with("docker.sock")) {
        out.push("It can control this machine's container engine, and so the machine.".into());
    }
    let mut passed: Vec<String> = text
        .split("${localEnv:")
        .skip(1)
        .filter_map(|rest| {
            let name = rest.split(['}', ':']).next()?;
            let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            (plain && !name.is_empty() && name.len() <= 100).then(|| name.to_owned())
        })
        .collect();
    passed.sort();
    passed.dedup();
    if !passed.is_empty() {
        out.push(format!(
            "It uses these variables of this machine: {}.",
            line(&passed.join(", "))
        ));
    }
    if !strings(&root["dockerComposeFile"]).is_empty() {
        out.push("What its services may use is in their own file, which is not read here.".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> DevContainer {
        read(Path::new("/w/shop/.devcontainer/devcontainer.json"), text)
    }

    #[test]
    fn a_definition_is_read_into_what_it_would_do() {
        let d = of(r#"{
            // comments are allowed
            "name": "Shop",
            "build": { "dockerfile": "Dockerfile", "target": "dev" },
            "features": { "ghcr.io/devcontainers/features/node:1": { "version": "22" } },
            "forwardPorts": [3000, "db:5432"],
            "containerEnv": { "TOKEN": "secret-value" },
            "postCreateCommand": { "web": "npm ci", "api": ["cargo", "fetch"] },
            "postStartCommand": "npm start",
            "remoteUser": "node",
        }"#);
        assert_eq!((d.name.as_str(), d.problem), ("Shop", None));
        assert_eq!(d.made_from, "Dockerfile (up to dev)");
        let lines = |title: &str| {
            let fact = d.facts.iter().find(|f| f.0 == title);
            fact.map(|f| f.1.clone()).unwrap_or_default()
        };
        assert_eq!(
            lines("Runs in the container"),
            [
                "api: cargo fetch (after it was created)",
                "web: npm ci (after it was created)",
                "npm start (at each start)"
            ]
        );
        assert_eq!(lines("Ports"), ["3000", "db:5432"]);
        // Its name only: a value can be a secret.
        assert_eq!(lines("Sets variables"), ["TOKEN"]);
        assert!(!format!("{:?}", d.facts).contains("secret-value"));
        assert!(d.cautions.is_empty(), "{:?}", d.cautions);
    }

    #[test]
    fn what_reaches_outside_the_container_is_said() {
        let d = of(r#"{
            "image": "x",
            "initializeCommand": "./prepare.sh",
            "privileged": true,
            "capAdd": ["SYS_PTRACE"],
            "runArgs": ["--network=host", "--security-opt", "seccomp=unconfined", "-v", "/etc:/etc:ro"],
            "mounts": [
                "source=/var/run/docker.sock,target=/var/run/docker.sock,type=bind",
                { "source": "cache", "target": "/cache", "type": "volume" },
                { "source": "${localEnv:HOME}/.ssh", "target": "/ssh", "type": "bind" }
            ]
        }"#);
        let all = d.cautions.join("\n");
        for part in [
            "runs a command on this machine",
            "privileged",
            "SYS_PTRACE, seccomp=unconfined",
            "this machine's network",
            "/var/run/docker.sock, ${localEnv:HOME}/.ssh, /etc",
            "control this machine's container engine",
            "variables of this machine: HOME",
        ] {
            assert!(all.contains(part), "{part}: {all}");
        }
        assert!(!all.contains("cache"), "a volume is the engine's: {all}");
    }

    #[test]
    fn a_broken_or_empty_definition_says_so() {
        assert_eq!(
            of("[]").problem.as_deref(),
            Some("It is not a JSON object.")
        );
        let d = of(r#"{ "name": "x" }"#);
        assert!(d.problem.unwrap().contains("no image"));
        let d = of(r#"{ "image": "node:22" "name": "x" }"#);
        assert!(d.problem.unwrap().contains("mistake"));
        let services =
            of(r#"{ "dockerComposeFile": ["compose.yaml", "dev.yaml"], "service": "app" }"#);
        assert_eq!(
            services.made_from,
            "the service app of compose.yaml and dev.yaml"
        );
        assert_eq!(services.name, "shop");
        let long = "x".repeat(5_000);
        let d = of(&format!(r#"{{ "image": "{long}" }}"#));
        assert!(d.made_from.chars().count() < 400);
    }

    #[test]
    fn definitions_are_found_where_the_specification_puts_them() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("shop");
        for (path, name) in [
            (".devcontainer/devcontainer.json", "main"),
            (".devcontainer.json", "single"),
            (".devcontainer/python/devcontainer.json", "python"),
            (".devcontainer/deeper/still/devcontainer.json", "too deep"),
        ] {
            let path = folder.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!(r#"{{ "name": "{name}", "image": "x" }}"#)).unwrap();
        }
        let names: Vec<String> = find(&folder).into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["main", "single", "python"]);
        let big = folder.join(".devcontainer.json");
        std::fs::write(&big, " ".repeat(MAX_BYTES as usize + 1)).unwrap();
        let all = find(&folder);
        assert!(all[1].problem.as_ref().unwrap().contains("larger than"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        let outside = dir.path().join("outside.json");
        std::fs::write(&outside, r#"{ "image": "x" }"#).unwrap();
        std::os::unix::fs::symlink(&outside, folder.join(".devcontainer.json")).unwrap();
        assert!(find(&folder).is_empty());
    }
}
