//! Compose projects (DS-011). Docker Compose is the only one that
//! understands its files: it resolves them, says what a change would do
//! (`--dry-run`) and carries it out. It runs by itself and not as a plugin,
//! so the Docker program never looks for one.
//!
//! A project is resolved once for a question. What the person agrees to is
//! that text and what it would do, and exactly that text is given to
//! Compose afterwards, through its input. It holds the values of variables,
//! so it is never kept, shown or written anywhere; a list keeps only names
//! ([`Summary`]).
//!
//! What stops, starts again or takes down a project needs no file: it is
//! about the containers that are there, found by the labels Compose gives
//! them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ide_contracts::services::{
    ConnectionContext, ExecBody, ExecEnd, ExecOutput, ExecRequest, LineSink, OperationSink,
    RunBegun, ServiceFile,
};
use ide_contracts::{
    ActionNeeds, CallContext, Cell, ContractError, DetailField, DetailSection, OperationEnd,
    ProgramCall, RunPlan, RunRequest, ServiceClass,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::build::Uses;
use crate::hash::{Hash, hex};
use crate::inspect::said;
use crate::reach;
use crate::registry;
use crate::runs::{MARK_LABEL, in_folder};
use crate::tree::{self, Container};

/// The kind of file, as the manifest calls it.
const FILE: &str = "compose";
/// Summaries kept, the least used dropped first.
const MAX_KEPT: usize = 64;
/// A file longer than this is not compared, and so not kept.
const MAX_READ: u64 = 1024 * 1024;
/// Images asked about for one question.
const MAX_IMAGES: usize = 64;
/// Words in a file that make it depend on more than the files that are
/// compared.
const LEADS_ON: [&str; 6] = [
    "include",
    "extends",
    "env_file",
    "label_file",
    "file:",
    "develop",
];

fn unavailable(reason: impl Into<String>) -> ContractError {
    ContractError::Unavailable {
        reason: reason.into(),
    }
}

/// What the person chose for one file.
struct Source {
    folder: PathBuf,
    /// The file and those that change it, in order.
    files: Vec<PathBuf>,
    env: Vec<PathBuf>,
    profiles: Vec<String>,
    name: Option<String>,
}

fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// `--name=path`, one argument whatever is in the path.
fn with_path(name: &str, path: &Path) -> Result<String, ContractError> {
    let path = path
        .to_str()
        .ok_or_else(|| unavailable("its folder has a name Sorite cannot hand on"))?;
    Ok(format!("--{name}={path}"))
}

impl Source {
    fn of(to: &ConnectionContext, file: &str) -> Result<Self, ContractError> {
        let mut opened = to.files.open(file)?;
        let folder = opened.path.parent().unwrap_or(&opened.path).to_path_buf();
        // Compose is told not to look for this one by itself, so that it
        // counts here and never again when the resolved project is run:
        // it can hold settings of Compose, such as to delete containers.
        let env = opened.files.remove("env").unwrap_or_else(|| {
            let usual = folder.join(".env");
            usual.is_file().then_some(usual).into_iter().collect()
        });
        let words = opened.settings.get("profiles").map_or("", String::as_str);
        let profiles: Vec<String> = words
            .split([',', ' ', '\n'])
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect();
        if let Some(wrong) = profiles.iter().find(|p| !is_word(p)) {
            return Err(unavailable(format!("`{wrong}` is not a name of a profile")));
        }
        let name = opened.settings.remove("name").map(|n| n.trim().to_owned());
        let mut files = vec![opened.path];
        files.append(&mut opened.with);
        Ok(Self {
            folder,
            files,
            env,
            profiles,
            name: name.filter(|n| !n.is_empty()),
        })
    }

    fn env_options(&self) -> Result<Vec<String>, ContractError> {
        self.env.iter().map(|p| with_path("env-file", p)).collect()
    }

    fn options(&self) -> Result<Vec<String>, ContractError> {
        let mut out = vec![with_path("project-directory", &self.folder)?];
        for file in &self.files {
            out.push(with_path("file", file)?);
        }
        out.extend(self.env_options()?);
        out.extend(self.profiles.iter().map(|p| format!("--profile={p}")));
        out.extend(self.name.iter().map(|n| format!("--project-name={n}")));
        Ok(out)
    }

    /// The same whenever Compose would read the same. `None`: a file leads
    /// to others, so nobody can tell without asking Compose.
    fn key(&self, to: &ConnectionContext) -> Option<[u8; 32]> {
        let mut hash = Hash::default();
        hash.add(to.endpoint.as_bytes());
        for option in self.options().ok()? {
            hash.add(option.as_bytes());
        }
        for path in self.files.iter().chain(&self.env) {
            if std::fs::metadata(path).ok()?.len() > MAX_READ {
                return None;
            }
            let bytes = std::fs::read(path).ok()?;
            let text = String::from_utf8_lossy(&bytes);
            if self.files.contains(path) && LEADS_ON.iter().any(|w| text.contains(w)) {
                return None;
            }
            hash.add(&bytes);
        }
        Some(hash.end())
    }
}

/// A project as Compose resolved it. It holds values of variables: no
/// `Debug`, and nothing keeps it.
struct Resolved {
    text: Vec<u8>,
    model: Model,
    /// What Compose warned about, such as a variable that is not set.
    warnings: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Model {
    pub name: String,
    pub services: BTreeMap<String, Value>,
    pub volumes: BTreeMap<String, Value>,
    pub networks: BTreeMap<String, Value>,
    pub secrets: BTreeMap<String, Value>,
    pub configs: BTreeMap<String, Value>,
}

pub(crate) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

impl Model {
    fn image(&self, service: &str) -> String {
        let named = self.services.get(service).map_or("", |s| text(s, "image"));
        if named.is_empty() {
            format!("{}-{service}", self.name)
        } else {
            named.to_owned()
        }
    }

    fn builds(&self, service: &str) -> bool {
        self.services
            .get(service)
            .is_some_and(|s| s.get("build").is_some_and(|b| !b.is_null()))
    }

    /// These services and all they depend on.
    fn with_what_they_need<'a>(&'a self, services: &[&'a str]) -> BTreeSet<&'a str> {
        let mut found = BTreeSet::new();
        let mut next: Vec<&str> = services.to_vec();
        while let Some(service) = next.pop() {
            let Some((name, value)) = self.services.get_key_value(service) else {
                continue;
            };
            if found.insert(name.as_str())
                && let Some(needed) = value.get("depends_on").and_then(Value::as_object)
            {
                next.extend(needed.keys().map(String::as_str));
            }
        }
        found
    }

    /// Whether a secret or a config takes its text from a variable, which
    /// Compose reads when it runs.
    fn reads_variables(&self) -> bool {
        self.secrets
            .values()
            .chain(self.configs.values())
            .any(|v| !text(v, "environment").is_empty())
    }

    /// What Sorite does not start, because Compose would run a program of
    /// this computer or fetch a model for it.
    fn refused(&self, services: &BTreeSet<&str>) -> Option<String> {
        services.iter().find_map(|name| {
            let service = self.services.get(*name)?;
            ["provider", "models"].into_iter().find_map(|key| {
                service.get(key).filter(|v| !v.is_null())?;
                Some(format!(
                    "{name} uses `{key}`, for which Compose runs other programs on this computer. \
                     Sorite does not start it"
                ))
            })
        })
    }
}

/// One line Compose writes with `--progress json`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Said {
    id: String,
    status: String,
    text: String,
    error: bool,
    message: String,
    level: String,
    msg: String,
    /// A build.
    vertexes: Vec<Step>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Step {
    name: String,
}

impl Said {
    /// A question of Compose stands before the next line, without an end.
    fn read(line: &str) -> (&str, Option<Self>) {
        let line = line.trim();
        let Some(at) = line.find('{') else {
            return (line, None);
        };
        match serde_json::from_str::<Self>(&line[at..]) {
            Ok(mut said) => {
                // Compose 2 has its words where Compose 5 has a state.
                let is_state = matches!(&*said.status, "Working" | "Done" | "Error" | "Warning");
                if said.text.is_empty() && !is_state {
                    said.text = std::mem::take(&mut said.status);
                }
                // `Volume "shop_data"` there, `Volume shop_data` here.
                said.id.retain(|c| c != '"');
                (line[..at].trim(), Some(said))
            }
            Err(_) => (line, None),
        }
    }

    fn progress(&self) -> Option<String> {
        if let Some(step) = self.vertexes.last() {
            return (!step.name.is_empty()).then(|| format!("Building: {}", step.name));
        }
        (!self.id.is_empty() && !self.text.is_empty())
            .then(|| format!("{}: {}", self.id, self.text))
    }
}

/// Compose's reason, in one line.
fn reason(errors: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in errors {
        match Said::read(line) {
            (_, Some(said)) if said.error => out.push(short(&said.message)),
            (_, Some(_)) => {}
            (words, None) => out.push(words.to_owned()),
        }
    }
    out.retain(|l| !l.is_empty());
    out.join(" ")
}

/// Longest reason told whole, in characters.
const MAX_REASON: usize = 200;

/// A build tells its whole file; what went wrong is the last of it.
fn short(message: &str) -> String {
    let message = message
        .rsplit_once("failed to solve: ")
        .map_or(message, |(_, why)| why);
    let line = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= MAX_REASON {
        return line;
    }
    // It begins with what failed and ends with why, such as a refusal.
    let text = |part: &[char]| part.iter().collect::<String>();
    let begins = MAX_REASON / 3;
    let ends = chars.len() - (MAX_REASON - begins);
    format!("{} … {}", text(&chars[..begins]), text(&chars[ends..]))
}

fn warnings(errors: &[String]) -> Vec<String> {
    errors
        .iter()
        .filter_map(|l| Said::read(l).1)
        .filter(|s| s.level == "warning" && !s.msg.is_empty())
        .map(|s| s.msg)
        .collect()
}

fn resolve(to: &ConnectionContext, source: &Source) -> Result<Resolved, ContractError> {
    let end = to.program.run(ExecRequest::new(
        ProgramCall::new("compose-config", ["--format=json"]).with_options(source.options()?),
    ))?;
    if end.code != Some(0) {
        return Err(unavailable(format!(
            "Docker Compose cannot read it: {}",
            reason(&end.errors)
        )));
    }
    // Written to be read by Compose once more, which is what happens to it:
    // each `$` is doubled there.
    let once = String::from_utf8_lossy(&end.output).replace("$$", "$");
    let model: Model = serde_json::from_str(&once)
        .ok()
        .filter(|m: &Model| is_word(&m.name))
        .ok_or_else(|| {
            unavailable("the installed Docker Compose described it in a way Sorite cannot read")
        })?;
    Ok(Resolved {
        text: end.output,
        model,
        warnings: warnings(&end.errors),
    })
}

/// What a list needs of a resolved project: names, and no value of a
/// variable but where it is part of one.
#[derive(Debug, PartialEq, Eq)]
pub struct Summary {
    pub name: String,
    pub folder: PathBuf,
    /// Each service and its image.
    pub services: BTreeMap<String, String>,
}

/// A file of the workspace and the project in it, or why there is none.
#[derive(Debug, Clone)]
pub struct Described {
    pub file: ServiceFile,
    pub project: Result<Arc<Summary>, String>,
}

/// Summaries of files that have not changed since.
#[derive(Debug, Default)]
pub struct Known(Mutex<VecDeque<([u8; 32], Arc<Summary>)>>);

impl Known {
    fn find(&self, key: [u8; 32]) -> Option<Arc<Summary>> {
        let mut all = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let at = all.iter().position(|(k, _)| *k == key)?;
        let found = all.remove(at)?;
        let summary = Arc::clone(&found.1);
        all.push_back(found);
        Some(summary)
    }

    fn keep(&self, key: [u8; 32], summary: &Arc<Summary>) {
        let mut all = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if all.len() == MAX_KEPT {
            all.pop_front();
        }
        all.push_back((key, Arc::clone(summary)));
    }

    fn summary(&self, to: &ConnectionContext, file: &str) -> Result<Arc<Summary>, ContractError> {
        let source = Source::of(to, file)?;
        let key = source.key(to);
        if let Some(known) = key.and_then(|k| self.find(k)) {
            return Ok(known);
        }
        let model = resolve(to, &source)?.model;
        let services = model.services.keys();
        let summary = Arc::new(Summary {
            services: services.map(|s| (s.clone(), model.image(s))).collect(),
            folder: source.folder.clone(),
            name: model.name,
        });
        // Changed while Compose read it: nobody knows what it read.
        if let Some(key) = key.filter(|k| source.key(to) == Some(*k)) {
            self.keep(key, &summary);
        }
        Ok(summary)
    }

    /// Every Compose file of the workspace. A name is one project for
    /// Compose, so of two files with one name only the first has it.
    pub fn described(&self, to: &ConnectionContext) -> Result<Vec<Described>, ContractError> {
        let mut names = BTreeMap::new();
        let mut out = Vec::new();
        for file in to.files.list().iter().filter(|f| f.kind == FILE) {
            let project = match self.summary(to, &file.id) {
                Ok(s) => match names.insert(s.name.clone(), file.label.clone()) {
                    None => Ok(s),
                    Some(first) => {
                        let why = format!(
                            "{first} is the project {} too. Give one of them another name",
                            s.name
                        );
                        names.insert(s.name.clone(), first);
                        Err(why)
                    }
                },
                Err(ContractError::Cancelled) => return Err(ContractError::Cancelled),
                Err(other) => Err(match other {
                    ContractError::Unavailable { reason } => reason,
                    other => other.to_string(),
                }),
            };
            out.push(Described {
                file: file.clone(),
                project,
            });
        }
        Ok(out)
    }

    /// The file whose project has this name.
    fn file_of(&self, to: &ConnectionContext, project: &str) -> Result<String, ContractError> {
        let all = self.described(to)?;
        let named = |d: &&Described| d.project.as_ref().is_ok_and(|s| s.name == project);
        if let Some(found) = all.iter().find(named) {
            return Ok(found.file.id.clone());
        }
        // It was there a moment ago: a file that cannot be read any more
        // is why, and the person can do something about that.
        let broken = all.iter().find_map(|d| {
            let why = d.project.as_ref().err()?;
            Some(unavailable(format!("{}: {why}", d.file.label)))
        });
        Err(broken.unwrap_or(ContractError::Stale))
    }
}

/// What a person asked for with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wish {
    Up,
    /// For a run configuration: what is there stays as it is, and what is
    /// created goes with the run.
    Run,
    Rebuild,
    Scale(u32),
}

impl Wish {
    fn of(action: &str, to: &ConnectionContext) -> Result<Option<Self>, ContractError> {
        Ok(Some(match action {
            "compose-up" => Self::Up,
            "compose-rebuild" => Self::Rebuild,
            "compose-scale" => Self::Scale(
                to.input
                    .get("count")
                    .and_then(|n| n.trim().parse().ok())
                    .ok_or_else(|| ContractError::invalid("count", "a number"))?,
            ),
            _ => return Ok(None),
        }))
    }
}

/// How Compose is run once the person agreed.
struct Order {
    /// Before the word of the command.
    options: Vec<String>,
    args: Vec<String>,
    text: Vec<u8>,
    /// The services it is about.
    services: Vec<String>,
    /// The same for the same order.
    key: String,
}

/// An order with a file, its resolved project and what Compose warned
/// about.
struct Prepared {
    order: Order,
    resolved: Model,
    warnings: Vec<String>,
}

fn prepare(
    to: &ConnectionContext,
    known: &Known,
    wish: Wish,
    project: &str,
    service: Option<&str>,
) -> Result<Prepared, ContractError> {
    let source = Source::of(to, &known.file_of(to, project)?)?;
    let Resolved {
        text,
        model,
        warnings,
    } = resolve(to, &source)?;
    if model.name != project {
        return Err(ContractError::Stale);
    }
    let asked: Vec<&str> = match service {
        Some(s) if model.services.contains_key(s) => vec![s],
        Some(_) => return Err(ContractError::Stale),
        None => model.services.keys().map(String::as_str).collect(),
    };
    let asked: Vec<String> = asked.into_iter().map(str::to_owned).collect();
    arrange(&source, wish, &asked, text, model, warnings)
}

/// The order for these services of a resolved project.
fn arrange(
    source: &Source,
    wish: Wish,
    asked: &[String],
    text: Vec<u8>,
    model: Model,
    warnings: Vec<String>,
) -> Result<Prepared, ContractError> {
    let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
    if asked.is_empty() {
        return Err(unavailable(
            "it has no service to start. Its services may all belong to profiles you did not choose",
        ));
    }
    let services = if matches!(wish, Wish::Scale(_)) {
        asked.iter().copied().collect()
    } else {
        model.with_what_they_need(&asked)
    };
    if let Some(why) = model.refused(&services) {
        return Err(unavailable(why));
    }
    let mut options = vec![
        format!("--project-name={}", model.name),
        with_path("project-directory", &source.folder)?,
        "--file=-".to_owned(),
    ];
    let mut hash = Hash::default();
    if model.reads_variables() {
        options.extend(source.env_options()?);
        for path in &source.env {
            hash.add(&std::fs::read(path).map_err(|_| ContractError::Stale)?);
        }
    }
    let mut args: Vec<String> = match (wish, asked.as_slice()) {
        (Wish::Up | Wish::Run, _) => Vec::new(),
        (Wish::Rebuild, _) => vec!["--build".into()],
        (Wish::Scale(n), [one]) => vec!["--no-deps".into(), format!("--scale={one}={n}")],
        (Wish::Scale(_), _) => return Err(ContractError::Unsupported),
    };
    args.push("--".into());
    args.extend(asked.iter().map(|s| (*s).to_owned()));
    for part in options.iter().chain(&args) {
        hash.add(part.as_bytes());
    }
    hash.add(&text);
    let order = Order {
        options,
        args,
        services: services.iter().map(|s| (*s).to_owned()).collect(),
        text,
        key: hex(&hash.end()),
    };
    Ok(Prepared {
        order,
        resolved: model,
        warnings,
    })
}

/// The id of an image, when the engine has it.
fn image(to: &ConnectionContext, name: &str) -> Result<Option<String>, ContractError> {
    let end = to.program.run(ExecRequest::new(ProgramCall::new(
        "image",
        ["--format={{.Id}}", "--", name],
    )))?;
    if end.code == Some(0) {
        return Ok(Some(String::from_utf8_lossy(&end.output).trim().to_owned()));
    }
    let missing = end
        .errors
        .iter()
        .any(|e| e.to_lowercase().contains("no such image"));
    if missing {
        Ok(None)
    } else {
        Err(said("Docker could not describe an image", &end.errors))
    }
}

/// What Compose says of something it leaves alone.
const STAYS: [&str; 6] = [
    "Running", "Waiting", "Healthy", "Exited", "Skipped", "Exists",
];

/// What a dry run said would happen.
#[derive(Debug, Default, PartialEq, Eq)]
struct Effects {
    lines: Vec<String>,
    destroys: bool,
}

impl Effects {
    /// Each resource once, with all that happens to it.
    fn read<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut order = Vec::new();
        let mut of: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut out = Self::default();
        for line in lines {
            let (before, said) = Said::read(line);
            // `Volume "x" exists but doesn't match configuration in
            // compose file. Recreate (data will be lost)?`, answered with no.
            if let Some(volume) = before
                .strip_prefix("Volume \"")
                .and_then(|r| r.split_once("\" exists but doesn't match"))
            {
                out.lines.push(format!(
                    "Volume {}: stays as it is, though the file describes it differently",
                    volume.0
                ));
            }
            let Some(said) = said else { continue };
            let kind = said.id.split(' ').next().unwrap_or_default();
            if !matches!(kind, "Container" | "Network" | "Volume") {
                continue;
            }
            if !of.contains_key(&said.id) {
                order.push(said.id.clone());
            }
            of.entry(said.id).or_default().push(said.text);
        }
        for id in order {
            let has = |word: &str| of[&id].iter().any(|t| t == word);
            let container = id.starts_with("Container ");
            let what = if has("Recreated") || has("Recreate") {
                out.destroys = true;
                "replaced. What was written inside the old one is lost"
            } else if has("Removed") || has("Removing") {
                out.destroys = true;
                "removed"
            } else if has("Created") || has("Creating") {
                if container {
                    "created and started"
                } else {
                    "created"
                }
            } else if has("Started") || has("Starting") || has("Restarted") {
                "started"
            } else if has("Stopped") || has("Stopping") {
                "stopped"
            } else if of[&id].iter().all(|t| STAYS.contains(&&**t)) {
                "stays as it is"
            } else {
                // Never told as harmless.
                out.destroys = true;
                out.lines.push(format!(
                    "{id}: Docker Compose calls it “{}”, which Sorite does not know. It may be \
                     replaced",
                    of[&id].join(", ")
                ));
                continue;
            };
            out.lines.push(format!("{id}: {what}"));
        }
        out.lines.sort();
        out
    }
}

/// The order with no service that waits for the end of another. Compose
/// before 5 also waits for that when it only says what it would do, and
/// what never starts never ends. The conditions change nothing of what is
/// created or replaced.
fn without_ends(text: &[u8]) -> Result<Vec<u8>, ContractError> {
    let mut all: Value = serde_json::from_slice(text).map_err(|_| ContractError::Stale)?;
    let services = all.get_mut("services").and_then(Value::as_object_mut);
    for service in services.into_iter().flat_map(|all| all.values_mut()) {
        let needs = service.get_mut("depends_on").and_then(Value::as_object_mut);
        for need in needs.into_iter().flat_map(|all| all.values_mut()) {
            if need["condition"] == "service_completed_successfully" {
                need["condition"] = "service_started".into();
            }
        }
    }
    serde_json::to_vec(&all).map_err(|_| ContractError::Unsupported)
}

/// Ask Compose what it would do. Nothing happens, no registry is asked and
/// no image is built: the manifest says so in the command itself.
fn try_out(
    to: &ConnectionContext,
    command: &str,
    order: &Order,
    args: Vec<String>,
) -> Result<Effects, ContractError> {
    let end = to.program.run(ExecRequest {
        body: Some(ExecBody::new(without_ends(&order.text)?)),
        ..ExecRequest::new(
            ProgramCall::new(command, args).with_options(order.options.iter().cloned()),
        )
    })?;
    if end.code != Some(0) {
        return Err(unavailable(format!(
            "Docker Compose cannot do that: {}",
            reason(&end.errors)
        )));
    }
    let output = String::from_utf8_lossy(&end.output);
    Ok(Effects::read(
        output.lines().chain(end.errors.iter().map(String::as_str)),
    ))
}

/// The text the person agrees to: the order and what it does.
fn agreed(order: &Order, effects: &Effects, more: &[String]) -> String {
    let mut hash = Hash::default();
    for line in effects.lines.iter().chain(more) {
        hash.add(line.as_bytes());
    }
    format!(
        "{}{}{}",
        if effects.destroys { REPLACES } else { ADDS },
        order.key,
        &hex(&hash.end())[..32]
    )
}

/// The first letter of a plan: whether containers may be replaced.
const REPLACES: char = 'r';
const ADDS: char = 'a';

/// What has to happen to an image before its service can start.
enum First {
    Nothing,
    Built,
    Downloaded,
}

/// What the build of a service fetches, as its Dockerfile says.
struct Recipe {
    uses: Uses,
    /// Another one when the Dockerfile changes.
    key: String,
}

/// The Dockerfile Compose would give to the build of a service: written in
/// the project, or a file of this computer. `None` when it comes from
/// elsewhere or cannot be read.
fn recipe(service: &Value) -> Option<Recipe> {
    let build = service.get("build")?;
    let written = text(build, "dockerfile_inline");
    let read = if written.is_empty() {
        // Compose resolved the folder; an address is no folder.
        let context = Path::new(text(build, "context"));
        let named = Some(text(build, "dockerfile")).filter(|d| !d.is_empty());
        let file = context.join(named.unwrap_or("Dockerfile"));
        let sound = file.is_absolute()
            && std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= MAX_READ);
        sound
            .then(|| std::fs::read_to_string(&file).ok())
            .flatten()?
    } else {
        written.to_owned()
    };
    let args = build.get("args").and_then(Value::as_object);
    let args = args
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect();
    let mut hash = Hash::default();
    hash.add(read.as_bytes());
    Some(Recipe {
        uses: Uses::read(&read, &args),
        key: hex(&hash.end()),
    })
}

/// The image of a service that is there, and what comes first.
fn image_first(
    to: &ConnectionContext,
    model: &Model,
    wish: Wish,
    name: &str,
) -> Result<(Option<String>, First), ContractError> {
    let has = image(to, &model.image(name))?;
    let policy = text(&model.services[name], "pull_policy");
    let first =
        if model.builds(name) && (has.is_none() || wish == Wish::Rebuild || policy == "build") {
            First::Built
        } else if has.is_none() || !matches!(policy, "" | "missing" | "if_not_present" | "never") {
            First::Downloaded
        } else {
            First::Nothing
        };
    Ok((has, first))
}

/// Sign in to where the images that are not there come from, and those a
/// build begins with.
fn sign_in(
    to: &ConnectionContext,
    model: &Model,
    wish: Wish,
    services: &[String],
) -> Result<(), ContractError> {
    if to.sign_ins.is_empty() {
        return Ok(());
    }
    let mut hosts = BTreeSet::new();
    for name in services {
        match image_first(to, model, wish, name)?.1 {
            First::Downloaded => {
                hosts.insert(registry::of_image(&model.image(name)));
            }
            First::Built => {
                let recipe = recipe(&model.services[name]);
                hosts.extend(recipe.into_iter().flat_map(|r| r.uses.places()));
            }
            First::Nothing => {}
        }
    }
    for sign_in in hosts.iter().filter_map(|h| registry::sign_in(to, h)) {
        sign_in.enter(to)?;
    }
    Ok(())
}

fn needs_with_file(
    to: &ConnectionContext,
    known: &Known,
    wish: Wish,
    project: &str,
    service: Option<&str>,
) -> Result<ActionNeeds, ContractError> {
    let prepared = prepare(to, known, wish, project, service)?;
    let Told {
        effects, able, ids, ..
    } = told(to, wish, &prepared)?;
    let mut more = ids;
    more.extend(able.iter().map(|(name, what)| format!("{name} {what}")));
    let plan = agreed(&prepared.order, &effects, &more);
    Ok(ActionNeeds {
        classes: effects
            .destroys
            .then_some(ServiceClass::Destroy)
            .into_iter()
            .collect(),
        elevated: reach::told(&able),
        changes: effects.lines,
        plan: Some(plan),
    })
}

/// What an order does, in words.
struct Told {
    effects: Effects,
    /// What each service can do outside itself.
    able: Vec<(String, String)>,
    /// The images it is about, and the text of what builds them.
    ids: Vec<String>,
    /// The containers of the project before it.
    there: Vec<Container>,
}

fn told(to: &ConnectionContext, wish: Wish, prepared: &Prepared) -> Result<Told, ContractError> {
    let Prepared {
        order,
        resolved: model,
        warnings,
    } = prepared;
    let project = model.name.as_str();
    let there = tree::members(to, project)?;
    // What comes from elsewhere first is not tried out: Compose would ask
    // a registry even then.
    let (mut ready, mut lines, mut ids) = (Vec::new(), Vec::new(), Vec::new());
    let mut sign_ins = BTreeSet::new();
    let mut effects = Effects::default();
    if order.services.len() > MAX_IMAGES {
        return Err(ContractError::limit("the services of a project"));
    }
    for name in &order.services {
        let service = &model.services[name];
        let wanted = model.image(name);
        let (has, how) = image_first(to, model, wish, name)?;
        ids.push(format!("{wanted} {}", has.unwrap_or_default()));
        lines.push(match how {
            First::Nothing => {
                ready.push(name.clone());
                continue;
            }
            First::Built => {
                let from = service.get("build").map_or("", |b| text(b, "context"));
                let mut told =
                    format!("Image {wanted}: built from {from}. That runs what its Dockerfile says");
                match recipe(service) {
                    Some(recipe) => {
                        // The person agrees to this text of it.
                        ids.push(recipe.key);
                        let newest = service
                            .get("build")
                            .and_then(|b| b.get("pull"))
                            .and_then(Value::as_bool)
                            .unwrap_or_default();
                        for line in recipe.uses.told(to, newest)? {
                            told.push_str(". ");
                            told.push_str(&line);
                        }
                        let hosts = recipe.uses.places();
                        let mine = hosts.iter().filter_map(|h| registry::sign_in(to, h));
                        sign_ins.extend(mine.map(|s| s.told()));
                    }
                    None => told.push_str(
                        ". Sorite cannot read that file, so it does not know which images it begins with",
                    ),
                }
                told
            }
            First::Downloaded => {
                let host = registry::of_image(&wanted);
                sign_ins.extend(registry::sign_in(to, &host).map(|s| s.told()));
                format!("Image {wanted}: downloaded from {host}")
            }
        });
        let mut any = false;
        for c in there.iter().filter(|c| c.service == *name) {
            any = true;
            if wish == Wish::Run {
                lines.push(format!("Container {}: stays the one it is", c.name()));
                continue;
            }
            effects.destroys = true;
            lines.push(format!(
                "Container {}: replaced when its image is another one then. What was written \
                 inside the old one is lost",
                c.name()
            ));
        }
        if !any {
            lines.push(format!("Service {name}: created and started"));
        }
    }
    if !ready.is_empty() {
        let mut args: Vec<String> = Vec::new();
        if let Wish::Scale(n) = wish {
            args.push(format!("--scale={}={n}", ready[0]));
        }
        args.push("--".into());
        args.extend(ready);
        let command = match wish {
            Wish::Run => "compose-try-run",
            _ => "compose-try-up",
        };
        let tried = try_out(to, command, order, args)?;
        effects.destroys |= tried.destroys;
        lines.extend(tried.lines);
    }
    let elsewhere: BTreeSet<&str> = there
        .iter()
        .map(|c| c.folder.as_str())
        .filter(|f| !f.is_empty() && !same_folder(f, &order.options))
        .collect();
    let mut first: Vec<String> = elsewhere
        .into_iter()
        .map(|f| {
            format!("Containers of {project} were started from {f}. They become this project's")
        })
        .collect();
    first.extend(warnings.iter().cloned());
    first.append(&mut lines);
    first.extend(sign_ins);
    effects.lines = first;
    let able = reach::of_project(to, model, &order.services)?;
    Ok(Told {
        effects,
        able,
        ids,
        there,
    })
}

/// Whether a label names the folder of these options. Windows writes one
/// folder in several ways.
fn same_folder(label: &str, options: &[String]) -> bool {
    let plain = |t: &str| t.replace('\\', "/").to_lowercase();
    options
        .iter()
        .filter_map(|o| o.strip_prefix("--project-directory="))
        .any(|f| f == label || (cfg!(windows) && plain(f) == plain(label)))
}

/// A project made of the containers that are there, for what needs no
/// file. Only the services named in it can be touched.
fn from_containers(
    project: &str,
    service: Option<&str>,
    there: &[Container],
    networks: &[(String, String)],
) -> Order {
    // Compose forgets a network that no service uses.
    let used: serde_json::Map<String, Value> = networks
        .iter()
        .map(|(key, _)| (key.clone(), Value::Null))
        .collect();
    let mut services = serde_json::Map::new();
    let of = |c: &&Container| service.is_none_or(|s| c.service == s);
    for c in there.iter().filter(of) {
        // `db:service_started:false,cache:service_healthy:true`: Compose
        // stops those that need others first.
        let needed: serde_json::Map<String, Value> = c
            .needs
            .split(',')
            .filter_map(|n| n.split(':').next())
            .filter(|n| there.iter().filter(of).any(|c| c.service == *n) && *n != c.service)
            .map(|n| (n.to_owned(), json!({ "condition": "service_started" })))
            .collect();
        services.insert(
            c.service.clone(),
            json!({ "image": "none", "depends_on": needed, "networks": used }),
        );
    }
    let networks: serde_json::Map<String, Value> = networks
        .iter()
        .map(|(key, name)| (key.clone(), json!({ "name": name })))
        .collect();
    let names = services.keys().cloned().collect();
    let text = json!({ "name": project, "services": services, "networks": networks }).to_string();
    let options = vec![format!("--project-name={project}"), "--file=-".to_owned()];
    let mut hash = Hash::default();
    hash.add(text.as_bytes());
    Order {
        options,
        args: Vec::new(),
        text: text.into_bytes(),
        services: names,
        key: hex(&hash.end()),
    }
}

/// The containers of a project, or of one of its services.
fn there(
    to: &ConnectionContext,
    project: &str,
    service: Option<&str>,
) -> Result<Vec<Container>, ContractError> {
    let mut all = tree::members(to, project)?;
    all.retain(|c| service.is_none_or(|s| c.service == s));
    if all.is_empty() {
        return Err(crate::gone());
    }
    Ok(all)
}

/// Their ids, for what is the same for containers and a project.
pub fn ids(
    to: &ConnectionContext,
    project: &str,
    service: Option<&str>,
) -> Result<Vec<String>, ContractError> {
    let mut ids: Vec<String> = there(to, project, service)?
        .into_iter()
        .map(|c| c.id)
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

/// Start, stop or restart the containers that are there, in Compose's
/// order.
pub fn run_there(
    to: &ConnectionContext,
    command: &str,
    project: &str,
    service: Option<&str>,
) -> Result<ExecEnd, ContractError> {
    let order = from_containers(project, service, &there(to, project, service)?, &[]);
    let mut end = to.program.run(ExecRequest {
        body: Some(ExecBody::new(order.text)),
        ..ExecRequest::new(
            ProgramCall::new(command, Vec::<String>::new()).with_options(order.options),
        )
    })?;
    let why = reason(&end.errors);
    end.errors = (!why.is_empty()).then_some(why).into_iter().collect();
    Ok(end)
}

/// What Compose is asked for the logs of what is there.
pub fn logs(
    to: &ConnectionContext,
    project: &str,
    service: Option<&str>,
    lines: usize,
) -> Result<(ProgramCall, ExecBody), ContractError> {
    let there = there(to, project, service)?;
    let order = from_containers(project, service, &there, &[]);
    let call = ProgramCall::new(
        "compose-logs",
        [format!("--tail={}", (lines / there.len()).max(1))],
    )
    .with_options(order.options);
    Ok((call, ExecBody::new(order.text)))
}

fn down(to: &ConnectionContext, project: &str) -> Result<Order, ContractError> {
    let there = there(to, project, None)?;
    let networks = tree::networks_of(to, project)?;
    Ok(from_containers(project, None, &there, &networks))
}

/// What an action on a project or a service really does. `None`: not one
/// of Compose's.
pub fn needs(
    to: &ConnectionContext,
    known: &Known,
    action: &str,
    project: &str,
    service: Option<&str>,
) -> Result<Option<ActionNeeds>, ContractError> {
    if action == "compose-down" && service.is_none() {
        let order = down(to, project)?;
        let effects = try_out(to, "compose-try-down", &order, Vec::new())?;
        return Ok(Some(ActionNeeds {
            classes: vec![ServiceClass::Destroy],
            elevated: None,
            plan: Some(agreed(&order, &effects, &[])),
            changes: effects.lines,
        }));
    }
    let Some(wish) = Wish::of(action, to)? else {
        return Ok(None);
    };
    needs_with_file(to, known, wish, project, service).map(Some)
}

/// Carry out what the person agreed to. `None`: not one of Compose's.
pub fn invoke(
    cx: &CallContext,
    to: &ConnectionContext,
    known: &Known,
    action: &str,
    (project, service): (&str, Option<&str>),
    progress: &OperationSink,
) -> Result<Option<OperationEnd>, ContractError> {
    let wish = Wish::of(action, to)?;
    let is_down = action == "compose-down" && service.is_none();
    if wish.is_none() && !is_down {
        return Ok(None);
    }
    let agreed = to.agreed.as_deref().ok_or(ContractError::Stale)?;
    let (order, model, command) = match wish {
        None => (down(to, project)?, None, "compose-down"),
        Some(wish) => {
            let made = prepare(to, known, wish, project, service)?;
            let command = if agreed.starts_with(REPLACES) {
                "compose-replace"
            } else {
                "compose-up"
            };
            (made.order, Some((made.resolved, wish)), command)
        }
    };
    if agreed.get(1..).is_none_or(|a| !a.starts_with(&order.key)) {
        return Err(ContractError::Stale);
    }
    if cx.cancel().is_cancelled() {
        return Ok(Some(OperationEnd::CancelledLocally));
    }
    if let Some((model, wish)) = model {
        sign_in(to, &model, wish, &order.services)?;
    }
    let services = order.services.clone();
    if let Some(unknown) = carry_out(to, command, order, progress)? {
        return Ok(Some(unknown));
    }
    let Ok(mut now) = tree::members(to, project) else {
        return Ok(Some(OperationEnd::Uncertain {
            reason: "the engine did not answer afterwards".into(),
        }));
    };
    now.retain(|c| services.contains(&c.service));
    Ok(Some(OperationEnd::Completed {
        message: if is_down {
            taken_down(&now)
        } else {
            started(&now)
        },
    }))
}

/// Give Compose the order, once. `Some`: nobody knows how far it came.
fn carry_out(
    to: &ConnectionContext,
    command: &str,
    order: Order,
    progress: &OperationSink,
) -> Result<Option<OperationEnd>, ContractError> {
    progress.progress(None, "Waiting for Docker Compose");
    // Compose tells what it does in both outputs; what went wrong is kept.
    let wrong: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let sink = {
        let (progress, wrong) = (progress.clone(), Arc::clone(&wrong));
        LineSink::new(
            Arc::new(|| {}),
            Box::new(move |line| {
                let (words, said) = Said::read(line);
                let mut wrong = wrong.lock().unwrap_or_else(|p| p.into_inner());
                match said {
                    Some(said) if said.error => {
                        // Compose's last word on it.
                        wrong.clear();
                        wrong.push_back(short(&said.message));
                    }
                    Some(said) => {
                        if let Some(text) = said.progress() {
                            progress.progress(None, &text);
                        }
                    }
                    None if !words.is_empty() => {
                        if wrong.len() == 3 {
                            wrong.pop_front();
                        }
                        wrong.push_back(words.to_owned());
                    }
                    None => {}
                }
                None
            }),
        )
    };
    let end = to.program.run(ExecRequest {
        body: Some(ExecBody::new(order.text)),
        output: ExecOutput::Lines(sink),
        ..ExecRequest::new(ProgramCall::new(command, order.args).with_options(order.options))
    });
    let end = match end {
        Ok(end) => end,
        // Part of it may be done, and the engine finishes what it was asked.
        Err(ContractError::Cancelled) => {
            return Ok(Some(OperationEnd::Uncertain {
                reason: "Docker Compose was stopped on its way. What it had asked the engine for \
                         may still happen"
                    .into(),
            }));
        }
        Err(other) => return Err(other),
    };
    let wrong = {
        let mut wrong = wrong.lock().unwrap_or_else(|p| p.into_inner());
        wrong.make_contiguous().join(" ")
    };
    if end.code != Some(0) {
        return Err(ContractError::Failed {
            reason: format!("Docker Compose said: {wrong}. What it did before that stays"),
        });
    }
    Ok(None)
}

// ---- in a run configuration -------------------------------------------------

/// The file that changes this one when nobody chose others.
fn usual_override(file: &Path) -> Option<PathBuf> {
    let stem = file.file_stem()?.to_str()?;
    ["yaml", "yml"]
        .into_iter()
        .map(|end| file.with_file_name(format!("{stem}.override.{end}")))
        .find(|f| f.is_file())
}

/// The project a run configuration describes.
fn source_of_run(request: &RunRequest) -> Result<(Source, Vec<String>), ContractError> {
    let one = |key: &str| request.settings.get(key).map_or("", |v| v.trim());
    let words = |key: &str| -> Vec<String> {
        one(key)
            .split([',', ' ', '\n'])
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let files = |key: &str| -> Result<Vec<PathBuf>, ContractError> {
        let lines = one(key).lines().map(str::trim).filter(|l| !l.is_empty());
        lines.map(|l| in_folder(request, l)).collect()
    };
    if !request.variables.is_empty() {
        return Err(unavailable(
            "a Compose project takes its variables from its files, not from the configuration",
        ));
    }
    let file = in_folder(request, one("file"))?;
    let mut with = files("files")?;
    if with.is_empty() {
        with.extend(usual_override(&file));
    }
    let folder = file.parent().unwrap_or(&file).to_path_buf();
    let mut env = files("env")?;
    let usual = folder.join(".env");
    if env.is_empty() && usual.is_file() {
        env.push(usual);
    }
    let (profiles, services) = (words("profiles"), words("services"));
    let name = Some(one("name").to_owned()).filter(|n| !n.is_empty());
    if let Some(wrong) = profiles
        .iter()
        .chain(&services)
        .chain(&name)
        .find(|p| !is_word(p))
    {
        return Err(unavailable(format!(
            "`{wrong}` is not a name Compose takes"
        )));
    }
    let source = Source {
        folder,
        files: std::iter::once(file).chain(with).collect(),
        env,
        profiles,
        name,
    };
    Ok((source, services))
}

/// The resolved project with the mark of a run on the containers and the
/// networks it would create, and on nothing else.
///
/// A network that is there keeps what it has: with another label, Compose
/// takes it for a changed one and replaces it, whoever is in it. One that
/// another run made has that run's mark, which has to be written too.
fn marked(
    resolved: &[u8],
    services: &[String],
    mark: &str,
    networks: &BTreeMap<String, String>,
) -> Result<Vec<u8>, ContractError> {
    let mut all: Value = serde_json::from_slice(resolved).map_err(|_| ContractError::Stale)?;
    let label = |value: Option<&mut Value>, mark: &str| -> Result<(), ContractError> {
        let value = value.and_then(Value::as_object_mut);
        let value = value.ok_or(ContractError::Unsupported)?;
        let labels = value.entry("labels").or_insert_with(|| json!({}));
        if labels.is_null() {
            *labels = json!({});
        }
        let labels = labels.as_object_mut().ok_or(ContractError::Unsupported)?;
        labels.insert(MARK_LABEL.into(), json!(mark));
        Ok(())
    };
    for name in services {
        label(
            all.pointer_mut("/services").and_then(|s| s.get_mut(name)),
            mark,
        )?;
    }
    let project = text(&all, "name").to_owned();
    let made = all.get_mut("networks").and_then(Value::as_object_mut);
    for (key, network) in made.into_iter().flatten() {
        if network.get("external").is_some_and(|e| *e != json!(false)) {
            continue;
        }
        let name = Some(text(network, "name")).filter(|n| !n.is_empty());
        let name = name.map_or_else(|| format!("{project}_{key}"), str::to_owned);
        match networks.get(&name) {
            None => label(Some(network), mark)?,
            Some(other) if !other.is_empty() => label(Some(network), other)?,
            Some(_) => {}
        }
    }
    serde_json::to_vec(&all).map_err(|_| ContractError::Unsupported)
}

/// A run of a project, as it would be now.
struct Run {
    prepared: Prepared,
    told: Told,
    begins: String,
    terms: String,
}

fn run(to: &ConnectionContext, request: &RunRequest) -> Result<Run, ContractError> {
    let (source, mut asked) = source_of_run(request)?;
    let Resolved {
        text,
        model,
        warnings,
    } = resolve(to, &source)?;
    if let Some(unknown) = asked.iter().find(|s| !model.services.contains_key(*s)) {
        return Err(unavailable(format!(
            "{} has no service {unknown}, or it belongs to a profile you did not choose",
            model.name
        )));
    }
    if asked.is_empty() {
        asked = model.services.keys().cloned().collect();
    }
    // Whatever the project says, down to the value of a variable.
    let mut terms = Hash::default();
    terms.add(&text);
    let all: Vec<&str> = asked.iter().map(String::as_str).collect();
    let services: Vec<String> = model
        .with_what_they_need(&all)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let text = marked(
        &text,
        &services,
        &request.mark,
        &tree::networks_by_name(to)?,
    )?;
    let prepared = arrange(&source, Wish::Run, &asked, text, model, warnings)?;
    let mut told = told(to, Wish::Run, &prepared)?;
    if told.effects.destroys {
        let lines = told.effects.lines.iter();
        let what = lines
            .filter(|l| l.contains("replaced") || l.ends_with(": removed"))
            .cloned()
            .collect::<Vec<_>>();
        return Err(unavailable(format!(
            "what is there would have to change first, which a run does not do. {}. Start it in \
             Services once",
            what.join(". ")
        )));
    }
    for (name, what) in &told.able {
        terms.add(name.as_bytes());
        terms.add(what.as_bytes());
        told.effects.lines.push(format!("Service {name} {what}"));
    }
    for name in &prepared.order.services {
        // What a Dockerfile fetches, but not each word of it: it is the
        // code of a folder the person trusts, and changes all day.
        if let Some(recipe) = recipe(&prepared.resolved.services[name]) {
            for part in recipe.uses.images.iter().chain(&recipe.uses.reader) {
                terms.add(part.as_bytes());
            }
        }
    }
    let mut stopped: Vec<&str> = (told.there.iter())
        .filter(|c| prepared.order.services.contains(&c.service) && c.state != "running")
        .map(Container::name)
        .collect();
    stopped.sort_unstable();
    if !stopped.is_empty() {
        told.effects.lines.push(format!(
            "{} was there before, so it runs on when this ends",
            stopped.join(", ")
        ));
    }
    told.effects.lines.push(
        "When it ends, the containers and networks it created are removed. Volumes, images and \
         what was there before stay"
            .into(),
    );
    let begins = agreed(&prepared.order, &told.effects, &told.ids);
    Ok(Run {
        prepared,
        told,
        begins,
        terms: hex(&terms.end()),
    })
}

/// How a run configuration starts a project, and follows it.
pub fn plan_run(to: &ConnectionContext, request: &RunRequest) -> Result<RunPlan, ContractError> {
    let Run {
        prepared,
        told,
        begins,
        terms,
    } = run(to, request)?;
    let (order, model) = (prepared.order, prepared.resolved);
    let services: serde_json::Map<String, Value> = order
        .services
        .iter()
        .map(|name| (name.clone(), json!({ "image": "none" })))
        .collect();
    let follow = json!({ "name": model.name, "services": services }).to_string();
    let builds = order.services.iter().any(|s| {
        let line = format!("Image {}: built", model.image(s));
        told.effects.lines.iter().any(|l| l.starts_with(&line))
    });
    let what = format!(
        "This starts {} of the Compose project {}{}, which runs what is in {} on the engine",
        order.services.join(", "),
        model.name,
        if builds { ", builds images" } else { "" },
        if order.services.len() == 1 {
            "its image"
        } else {
            "their images"
        },
    );
    let call = ProgramCall::new("compose-run-logs", Vec::<String>::new()).with_options([
        format!("--project-name={}", model.name),
        "--file=-".to_owned(),
    ]);
    Ok(RunPlan {
        elevated: Some(crate::runs::words(what, reach::told(&told.able))),
        terms: Some(terms),
        changes: told.effects.lines,
        begins: Some(begins),
        input: Some(ExecBody::new(follow.into_bytes())),
        ..RunPlan::new(call)
    })
}

/// Start the project of a run, as it was planned.
pub fn begin_run(
    cx: &CallContext,
    to: &ConnectionContext,
    request: &RunRequest,
    progress: &OperationSink,
) -> Result<RunBegun, ContractError> {
    let Run {
        prepared, begins, ..
    } = run(to, request)?;
    if to.agreed.as_deref() != Some(&*begins) {
        return Err(ContractError::Stale);
    }
    let nothing = |end| RunBegun {
        end,
        about: Vec::new(),
    };
    if cx.cancel().is_cancelled() {
        return Ok(nothing(OperationEnd::CancelledLocally));
    }
    let Prepared {
        order,
        resolved: model,
        ..
    } = prepared;
    sign_in(to, &model, Wish::Run, &order.services)?;
    // What another waits for until it has ended says nothing by ending.
    let done: BTreeSet<&str> = model
        .services
        .values()
        .filter_map(|s| s.get("depends_on")?.as_object())
        .flatten()
        .filter(|(_, how)| text(how, "condition") == "service_completed_successfully")
        .map(|(name, _)| name.as_str())
        .collect();
    let mut services = order.services.clone();
    services.retain(|s| !done.contains(&**s));
    if let Some(unknown) = carry_out(to, "compose-up", order, progress)? {
        return Ok(nothing(unknown));
    }
    let mut now = tree::members(to, &model.name)?;
    now.retain(|c| services.contains(&c.service));
    Ok(RunBegun {
        end: OperationEnd::Completed {
            message: started(&now),
        },
        about: now.iter().filter_map(Container::id_of_row).collect(),
    })
}

fn taken_down(now: &[Container]) -> String {
    match now.len() {
        0 => "Taken down".into(),
        1 => "Taken down. 1 container that Compose does not know stays".into(),
        n => format!("Taken down. {n} containers that Compose does not know stay"),
    }
}

/// What runs now, with what a person may not expect.
fn started(now: &[Container]) -> String {
    let running = now.iter().filter(|c| c.state == "running").count();
    let failed: Vec<String> = now
        .iter()
        .filter(|c| c.state != "running" && !matches!(c.exit_code(), "" | "0"))
        .map(|c| format!("{} ended with exit code {}", c.name(), c.exit_code()))
        .collect();
    let mut out = match running {
        1 => "1 container runs".to_owned(),
        n => format!("{n} containers run"),
    };
    for one in failed.iter().take(3) {
        out += ". ";
        out += one;
    }
    out
}

/// The details of a project, or of a service, that a file describes.
pub fn detail(
    to: &ConnectionContext,
    known: &Known,
    project: &str,
    service: Option<&str>,
) -> Result<Vec<DetailSection>, ContractError> {
    let source = match known.file_of(to, project) {
        Ok(file) => Source::of(to, &file)?,
        // It has none here, or a broken one, which its own row tells.
        Err(ContractError::Stale | ContractError::Unavailable { .. }) => return Ok(Vec::new()),
        Err(other) => return Err(other),
    };
    let Resolved {
        model, warnings, ..
    } = resolve(to, &source)?;
    let services: Vec<String> = model
        .services
        .keys()
        .filter(|s| service.is_none_or(|one| one == *s))
        .cloned()
        .collect();
    let paths = |all: &[PathBuf]| {
        let all: Vec<_> = all.iter().map(|p| p.display().to_string()).collect();
        all.join(", ")
    };
    let row = |key: &str, value: String| DetailField {
        key: key.into(),
        value,
        sensitive: false,
    };
    let mut rows = vec![
        row("Files", paths(&source.files)),
        row("Files with variables", paths(&source.env)),
    ];
    if service.is_none() {
        let end = to.program.run(ExecRequest::new(
            ProgramCall::new("compose-config", ["--profiles"]).with_options(source.options()?),
        ))?;
        let all = String::from_utf8_lossy(&end.output);
        let mut others: Vec<&str> = all
            .lines()
            .map(str::trim)
            .filter(|p| !p.is_empty() && !source.profiles.iter().any(|x| x == p))
            .collect();
        others.sort_unstable();
        rows.push(row("Profiles", source.profiles.join(", ")));
        rows.push(row("Profiles you did not choose", others.join(", ")));
    }
    rows.push(row("Compose warns", warnings.join(" ")));
    rows.retain(|r| !r.value.is_empty());
    let mut out = vec![DetailSection::Fields {
        title: "Described by".into(),
        rows,
    }];
    let list = |v: &Value, key: &str| -> String {
        let all = v.get(key).and_then(Value::as_array).into_iter().flatten();
        let all: Vec<String> = all
            .map(|p| {
                let (from, inside) = (text(p, "published"), &p["target"]);
                if from.is_empty() {
                    inside.to_string()
                } else {
                    format!("{from} to {inside}")
                }
            })
            .collect();
        all.join(", ")
    };
    out.push(DetailSection::Table {
        title: "Services in the file".into(),
        columns: ["Service", "Image", "Needs", "Ports"]
            .map(Into::into)
            .to_vec(),
        rows: services
            .iter()
            .map(|name| {
                let s = &model.services[name];
                let needs = s.get("depends_on").and_then(Value::as_object);
                let needs: Vec<&str> = needs.into_iter().flatten().map(|(k, _)| &**k).collect();
                let image = model.image(name);
                [
                    name.clone(),
                    if model.builds(name) {
                        format!("{image} (built here)")
                    } else {
                        image
                    },
                    needs.join(", "),
                    list(s, "ports"),
                ]
                .map(Cell::Text)
                .to_vec()
            })
            .collect(),
    });
    let able = reach::of_project(to, &model, &services)?;
    if !able.is_empty() {
        out.push(DetailSection::Table {
            title: "Can do more on this computer than other containers".into(),
            columns: vec!["Service".into(), "What".into()],
            rows: able
                .into_iter()
                .map(|(name, what)| vec![Cell::Text(name), Cell::Text(what)])
                .collect(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compose 2.38 and 5.7 for the same new project.
    #[test]
    fn a_plan_reads_the_same_whichever_compose_made_it() {
        let two = [
            r#"{"dry-run":true,"id":"Volume \"shop_data\"","status":"Creating"}"#,
            r#"{"dry-run":true,"id":"Volume \"shop_data\"","status":"Created"}"#,
            r#"{"dry-run":true,"id":"Container shop-web-1","status":"Recreate"}"#,
            r#"{"dry-run":true,"id":"Container shop-web-1","status":"Recreated"}"#,
            r#"{"dry-run":true,"id":"Container shop-db-1","status":"Running"}"#,
        ];
        let five = [
            r#"{"id":"Volume shop_data","status":"Working","text":"Creating"}"#,
            r#"{"id":"Volume shop_data","status":"Done","text":"Created"}"#,
            r#"{"id":"Container shop-web-1","status":"Working","text":"Recreate"}"#,
            r#"{"id":"Container shop-web-1","status":"Done","text":"Recreated"}"#,
            r#"{"id":"Container shop-db-1","status":"Done","text":"Running"}"#,
        ];
        let read = Effects::read(two);
        assert_eq!(read, Effects::read(five));
        assert!(read.destroys);
        assert_eq!(
            read.lines,
            [
                "Container shop-db-1: stays as it is",
                "Container shop-web-1: replaced. What was written inside the old one is lost",
                "Volume shop_data: created",
            ]
        );
    }

    #[test]
    fn a_trial_waits_for_no_service_to_end() {
        let text = br#"{"services":{"a":{"depends_on":{"b":{"condition":"service_completed_successfully","required":true},"c":{"condition":"service_healthy"}}},"b":{"image":"x$$y"}}}"#;
        let tried: Value = serde_json::from_slice(&without_ends(text).unwrap()).unwrap();
        let needs = &tried["services"]["a"]["depends_on"];
        assert_eq!(needs["b"]["condition"], "service_started");
        assert_eq!(needs["b"]["required"], true);
        assert_eq!(needs["c"]["condition"], "service_healthy");
        assert_eq!(tried["services"]["b"]["image"], "x$$y");
        // Without services, as for what is stopped, it stays as it is.
        assert_eq!(
            without_ends(br#"{"name":"x"}"#).unwrap(),
            br#"{"name":"x"}"#
        );
        assert!(without_ends(b"services:").is_err());
    }

    #[test]
    fn a_word_of_compose_nobody_knows_is_never_told_as_harmless() {
        let read = Effects::read([r#"{"id":"Container a","status":"Done","text":"Swapped"}"#]);
        assert!(read.destroys);
        assert!(read.lines[0].contains("“Swapped”"), "{:?}", read.lines);
        assert!(!read.lines[0].contains("stays"));
    }
}
