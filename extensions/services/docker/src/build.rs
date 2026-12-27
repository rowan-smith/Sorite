//! Building an image from a Dockerfile of the workspace. Buildx does it,
//! run by itself and not as a plugin.
//!
//! A build runs what the Dockerfile says, so the person agrees to its
//! exact text: that text is given to Buildx through its input. Only when a
//! file beside it says what to leave out (`Dockerfile.dockerignore`) does
//! Buildx have to read the Dockerfile itself; it is then compared once
//! more just before. The files of the folder are read when the build
//! starts, and the question says so.
//!
//! What a build writes may be sensitive. It is kept in memory for the
//! last few, until the connection is let go, and is shown as a stream.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

use ide_contracts::services::{
    ConnectionContext, ExecBody, ExecOutput, ExecRequest, LineSink, MAX_STREAM_BYTES,
    MAX_STREAM_LINES, OperationSink, ServiceFile,
};
use ide_contracts::{
    ActionNeeds, CallContext, ContractError, DetailField, DetailSection, LineLevel, OperationEnd,
    ProgramCall, ResourceNode, RunRequest, ServiceConnectionId,
};
use serde::Deserialize;

use crate::hash::{Hash, hex};
use crate::images;
use crate::registry::{self, SignIn};
use crate::runs::{self, in_folder};
use crate::tree::{self, short};

/// The kind of file, as the manifest calls it.
pub const FILE: &str = "dockerfile";
/// Longest Dockerfile read.
pub(crate) const MAX_READ: u64 = 1024 * 1024;
/// Builds whose output is kept.
const MAX_KEPT: usize = 8;
/// Most images one Dockerfile may begin with.
const MAX_IMAGES: usize = 32;
/// Most build arguments.
const MAX_ARGS: usize = 64;

fn unavailable(reason: impl Into<String>) -> ContractError {
    ContractError::Unavailable {
        reason: reason.into(),
    }
}

/// Every Dockerfile of the workspace. What says which files to leave out
/// has a name like one.
pub fn files(to: &ConnectionContext) -> Vec<ServiceFile> {
    let all = to.files.list();
    all.iter()
        .filter(|f| f.kind == FILE && !f.label.ends_with(".dockerignore"))
        .cloned()
        .collect()
}

/// A Dockerfile and what the person chose for it.
struct Source {
    file: PathBuf,
    text: String,
    /// The folder whose files the build may use.
    context: PathBuf,
    /// What says which of them to leave out, and whether it is this
    /// Dockerfile's own.
    ignore: Option<(PathBuf, bool)>,
    name: String,
    stage: Option<String>,
    platform: Option<String>,
    args: Vec<String>,
    newest: bool,
}

/// A name for the image of a file nobody named: its folder, and what the
/// file is called besides `Dockerfile`.
fn usual_name(file: &Path) -> String {
    let clean = |t: &str| -> String {
        let t: String = t
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        t.split('-')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("-")
    };
    let folder = file.parent().and_then(Path::file_name);
    let folder = clean(&folder.unwrap_or_default().to_string_lossy());
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let more = clean(
        name.strip_prefix("Dockerfile")
            .or_else(|| name.strip_suffix(".Dockerfile"))
            .unwrap_or_default(),
    );
    let all = [folder, more];
    let all: Vec<&str> = all
        .iter()
        .map(String::as_str)
        .filter(|p| !p.is_empty())
        .collect();
    if all.is_empty() {
        "image".into()
    } else {
        all.join("-")
    }
}

impl Source {
    fn of(to: &ConnectionContext, id: &str) -> Result<Self, ContractError> {
        let mut opened = to.files.open(id)?;
        let context = opened.files.remove("folder").and_then(|mut f| f.pop());
        Self::read(opened.path, context, |key| {
            let value = opened.settings.remove(key)?;
            (!value.trim().is_empty()).then(|| value.trim().to_owned())
        })
    }

    /// The Dockerfile of a run configuration. Its image has a name that no
    /// other has, and goes with the run.
    fn of_run(request: &RunRequest) -> Result<Self, ContractError> {
        let one = |key: &str| {
            let value = request.settings.get(key)?.trim();
            (!value.is_empty()).then(|| value.to_owned())
        };
        let file = one("file").ok_or_else(|| unavailable("it names no Dockerfile"))?;
        let context = one("context").map(|f| in_folder(request, &f)).transpose()?;
        Self::read(in_folder(request, &file)?, context, |key| match key {
            "image" => Some(runs::image_of(&request.mark)),
            key => one(key),
        })
    }

    fn read(
        file: PathBuf,
        context: Option<PathBuf>,
        mut one: impl FnMut(&str) -> Option<String>,
    ) -> Result<Self, ContractError> {
        if std::fs::metadata(&file).is_ok_and(|m| m.len() > MAX_READ) {
            return Err(ContractError::limit("the text of a Dockerfile"));
        }
        let text = std::fs::read(&file)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(|| unavailable("the Dockerfile cannot be read as text"))?;
        let name = one("image").unwrap_or_else(|| usual_name(&file));
        registry::image_name(&name)?;
        if name.contains('@') {
            return Err(unavailable(format!("`{name}` cannot be given to an image")));
        }
        let word = |what: &str, value: Option<String>, more: &str| match value {
            Some(v)
                if !v.starts_with('-')
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || more.contains(c)) =>
            {
                Ok(Some(v))
            }
            None => Ok(None),
            Some(v) => Err(unavailable(format!("`{v}` is no {what}"))),
        };
        let stage = word("stage", one("stage"), "._-")?;
        let platform = word("platform", one("platform"), "._-/,")?;
        let args: Vec<String> = one("args")
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        // Without a value Docker would look into the environment.
        if let Some(wrong) = args
            .iter()
            .find(|a| a.split_once('=').is_none_or(|(k, _)| k.is_empty()))
        {
            return Err(unavailable(format!(
                "`{wrong}` is no build argument, which is NAME=value"
            )));
        }
        if args.len() > MAX_ARGS {
            return Err(ContractError::limit("build arguments"));
        }
        let newest = one("newest").is_some_and(|v| v == "true");
        let context = context
            .or_else(|| file.parent().map(Path::to_path_buf))
            .ok_or(ContractError::Stale)?;
        if !context.is_dir() {
            return Err(unavailable(format!(
                "{} is not a folder",
                context.display()
            )));
        }
        let mut own = file.clone().into_os_string();
        own.push(".dockerignore");
        let ignore = [
            (PathBuf::from(own), true),
            (context.join(".dockerignore"), false),
        ]
        .into_iter()
        .find(|(p, _)| p.is_file());
        Ok(Self {
            file,
            text,
            context,
            ignore,
            name,
            stage,
            platform,
            args,
            newest,
        })
    }

    /// Buildx looks for the Dockerfile's own list only beside a file.
    fn by_path(&self) -> bool {
        self.ignore.as_ref().is_some_and(|(_, own)| *own)
    }

    fn call(&self) -> Result<ProgramCall, ContractError> {
        let path = |p: &Path| {
            p.to_str()
                .map(str::to_owned)
                .ok_or_else(|| unavailable("its folder has a name Sorite cannot hand on"))
        };
        let mut args = vec![format!("--tag={}", self.name)];
        args.push(if self.by_path() {
            format!("--file={}", path(&self.file)?)
        } else {
            "--file=-".into()
        });
        args.extend(self.stage.iter().map(|s| format!("--target={s}")));
        args.extend(self.platform.iter().map(|p| format!("--platform={p}")));
        args.extend(self.args.iter().map(|a| format!("--build-arg={a}")));
        if self.newest {
            args.push("--pull".into());
        }
        args.push("--".into());
        args.push(path(&self.context)?);
        Ok(ProgramCall::new("build", args))
    }

    /// The images it begins with, and one that reads it in Docker's place.
    fn uses(&self) -> Uses {
        let args = self.args.iter().filter_map(|a| a.split_once('='));
        let args = args.map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        Uses::read(&self.text, &args)
    }
}

/// What a Dockerfile fetches, as far as its text says so.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Uses {
    /// `# syntax=`: a program from a registry that reads the Dockerfile.
    pub reader: Option<String>,
    pub images: BTreeSet<String>,
    /// Some name holds a variable this cannot tell the value of.
    pub unclear: bool,
}

/// `text` with its `$NAME`, `${NAME}` and `${NAME:-other}` filled in.
/// `None` when one has no value here.
fn filled(text: &str, values: &BTreeMap<String, String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let (name, other);
        if let Some(inner) = rest.strip_prefix('{') {
            let (inside, after) = inner.split_once('}')?;
            (name, other) = inside
                .split_once(":-")
                .map_or((inside, None), |(n, o)| (n, Some(o)));
            rest = after;
        } else {
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            (name, other) = (&rest[..end], None);
            rest = &rest[end..];
        }
        let value = values.get(name).map(String::as_str);
        let value = value.filter(|v| !v.is_empty()).or(other)?;
        if value.contains('$') {
            return None;
        }
        out.push_str(value);
    }
    out.push_str(rest);
    Some(out)
}

impl Uses {
    /// `given`: the build arguments, which come before what the text says.
    pub(crate) fn read(text: &str, given: &BTreeMap<String, String>) -> Self {
        let mut out = Self::default();
        let mut stages = BTreeSet::new();
        for line in text.lines() {
            // Directives stand before everything else.
            let Some(rest) = line.trim().strip_prefix('#') else {
                break;
            };
            let Some((key, value)) = rest.split_once('=') else {
                break;
            };
            if key.trim().eq_ignore_ascii_case("syntax") {
                out.reader = Some(value.trim().to_owned());
            }
        }
        // Only an `ARG` above the first `FROM` counts in one.
        let mut values = BTreeMap::new();
        let mut above = true;
        for line in text.lines() {
            let mut words = line.split_whitespace();
            let first = words.next().unwrap_or_default();
            let from = if first.eq_ignore_ascii_case("ARG") && above {
                for word in words {
                    let (name, value) = word.split_once('=').unwrap_or((word, ""));
                    let value = value.trim_matches(['"', '\'']).to_owned();
                    let value = given.get(name).cloned().or_else(|| filled(&value, &values));
                    values.insert(name.to_owned(), value.unwrap_or_default());
                }
                None
            } else if first.eq_ignore_ascii_case("FROM") {
                above = false;
                let mut words = words.skip_while(|w| w.starts_with("--"));
                let image = words.next();
                if words.next().is_some_and(|w| w.eq_ignore_ascii_case("AS"))
                    && let Some(stage) = words.next()
                {
                    // Named after its image was looked at.
                    out.image(image, &stages, &values);
                    stages.insert(stage.to_lowercase());
                    continue;
                }
                image
            } else if first.eq_ignore_ascii_case("COPY") || first.eq_ignore_ascii_case("ADD") {
                words.find_map(|w| w.strip_prefix("--from="))
            } else {
                None
            };
            out.image(from, &stages, &values);
        }
        out
    }

    fn image(
        &mut self,
        name: Option<&str>,
        stages: &BTreeSet<String>,
        values: &BTreeMap<String, String>,
    ) {
        let Some(name) = name else { return };
        let Some(name) = filled(name, values) else {
            self.unclear = true;
            return;
        };
        if name != "scratch"
            && !stages.contains(&name.to_lowercase())
            && !name.bytes().all(|b| b.is_ascii_digit())
        {
            self.images.insert(name);
        }
    }

    /// The registries it goes to.
    pub(crate) fn places(&self) -> BTreeSet<String> {
        self.images
            .iter()
            .chain(&self.reader)
            .map(|i| registry::of_image(i))
            .collect()
    }

    /// What it fetches, for the person. `newest`: a newer image replaces
    /// one that is there.
    pub(crate) fn told(
        &self,
        to: &ConnectionContext,
        newest: bool,
    ) -> Result<Vec<String>, ContractError> {
        let mut lines = Vec::new();
        if let Some(reader) = &self.reader {
            lines.push(format!(
                "{reader} is downloaded if it is not there, and reads the Dockerfile"
            ));
        }
        if self.images.len() > MAX_IMAGES {
            return Err(ContractError::limit("the images a Dockerfile begins with"));
        }
        for image in &self.images {
            let host = registry::of_image(image);
            lines.push(match images::find(to, image)? {
                Some(i) if newest => format!(
                    "Uses {image}, {} now. Downloaded from {host} when that has a newer one",
                    short(&i.id)
                ),
                Some(i) => format!("Uses {image}, {}, which is there", short(&i.id)),
                None => format!("Uses {image}: downloaded from {host}"),
            });
        }
        if self.unclear {
            lines.push("It uses an image whose name the Dockerfile puts together".into());
        }
        Ok(lines)
    }
}

/// What a build does, and the text that is another one when that changes.
struct Plan {
    lines: Vec<String>,
    key: String,
    /// For the registries its images come from.
    sign_ins: Vec<SignIn>,
}

fn plan(to: &ConnectionContext, source: &Source) -> Result<Plan, ContractError> {
    let uses = source.uses();
    let mut lines = vec![format!(
        "Image {}: built from {}. That runs what its Dockerfile says",
        source.name,
        source.context.display()
    )];
    let there = images::find(to, &source.name)?;
    if let Some(t) = &there {
        lines.push(format!(
            "{} is {} now. That image stays, without this name",
            source.name,
            short(&t.id)
        ));
    }
    lines.push(match &source.ignore {
        Some((path, _)) => format!(
            "The files of the folder are read when it starts, but for those in {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ),
        None => {
            "All files of the folder may be read when it starts: it has no .dockerignore".into()
        }
    });
    lines.extend(uses.told(to, source.newest)?);
    let sign_ins: Vec<SignIn> = uses
        .places()
        .iter()
        .filter_map(|host| registry::sign_in(to, host))
        .collect();
    lines.extend(sign_ins.iter().map(SignIn::told));
    let mut hash = Hash::default();
    let call = source.call()?;
    for part in call.args.iter().chain(&lines) {
        hash.add(part.as_bytes());
    }
    hash.add(source.text.as_bytes());
    if let Some((path, _)) = &source.ignore {
        hash.add(&std::fs::read(path).map_err(|_| ContractError::Stale)?);
    }
    hash.add(there.map(|t| t.id).unwrap_or_default().as_bytes());
    Ok(Plan {
        lines,
        key: hex(&hash.end()),
        sign_ins,
    })
}

/// The build of a run configuration: what it does, the plan it is bound to,
/// and what the person agrees to beyond the text of the Dockerfile.
pub struct ForRun {
    pub lines: Vec<String>,
    pub key: String,
    pub terms: Vec<String>,
    /// The folder it is built from, for the person.
    pub from: String,
}

pub fn for_run(to: &ConnectionContext, request: &RunRequest) -> Result<ForRun, ContractError> {
    let source = Source::of_run(request)?;
    let uses = source.uses();
    let mut terms: Vec<String> = uses.images.iter().chain(&uses.reader).cloned().collect();
    terms.push(uses.unclear.to_string());
    let Plan { lines, key, .. } = plan(to, &source)?;
    Ok(ForRun {
        lines,
        key,
        terms,
        from: source.context.display().to_string(),
    })
}

/// Build the image of a run, as it was planned.
pub fn begin_run(
    cx: &CallContext,
    to: &ConnectionContext,
    request: &RunRequest,
    outputs: &Arc<Outputs>,
    progress: &OperationSink,
) -> Result<OperationEnd, ContractError> {
    let source = Source::of_run(request)?;
    // Its output is that of the file, for whoever looks there.
    let same = |f: &&ServiceFile| to.files.open(&f.id).is_ok_and(|o| o.path == source.file);
    let id = files(to).iter().find(same).map(|f| f.id.clone());
    let id = id.unwrap_or_else(|| source.file.display().to_string());
    carry_out(cx, to, &id, source, outputs, progress)
}

pub fn needs(to: &ConnectionContext, file: &str) -> Result<ActionNeeds, ContractError> {
    let plan = plan(to, &Source::of(to, file)?)?;
    Ok(ActionNeeds {
        changes: plan.lines,
        plan: Some(plan.key),
        ..ActionNeeds::default()
    })
}

pub fn node(to: &ConnectionContext, file: &ServiceFile) -> Option<ResourceNode> {
    let source = Source::of(to, &file.id);
    let (kind, about) = match &source {
        Ok(s) => ("dockerfile", s.name.clone()),
        Err(ContractError::Unavailable { reason }) => ("dockerfile-unread", reason.clone()),
        Err(other) => ("dockerfile-unread", other.to_string()),
    };
    tree::of_file(file, kind, about)
}

pub fn detail(to: &ConnectionContext, file: &str) -> Result<Vec<DetailSection>, ContractError> {
    let source = Source::of(to, file)?;
    let uses = source.uses();
    let list = |all: &BTreeSet<String>| all.iter().cloned().collect::<Vec<_>>().join(", ");
    let names: Vec<&str> = source
        .args
        .iter()
        .filter_map(|a| a.split('=').next())
        .collect();
    let row = |key: &str, value: String| DetailField {
        key: key.into(),
        value,
        sensitive: false,
    };
    let rows = vec![
        row("Image", source.name.clone()),
        row("File", source.file.display().to_string()),
        row("Folder it uses", source.context.display().to_string()),
        row(
            "Leaves out what is in",
            source
                .ignore
                .as_ref()
                .map(|(p, _)| p.display().to_string())
                .unwrap_or_default(),
        ),
        row("Stage", source.stage.clone().unwrap_or_default()),
        row("Platform", source.platform.clone().unwrap_or_default()),
        row("Build arguments", names.join(", ")),
        row("Begins with", list(&uses.images)),
        row("Read by", uses.reader.clone().unwrap_or_default()),
        row("Registries", list(&uses.places())),
    ];
    Ok(vec![DetailSection::Fields {
        title: "Builds".into(),
        rows: rows.into_iter().filter(|r| !r.value.is_empty()).collect(),
    }])
}

// ---- output ---------------------------------------------------------------

type Written = (LineLevel, SystemTime, String);

/// What the last build of one file wrote.
#[derive(Default)]
struct Output {
    lines: VecDeque<Written>,
    bytes: usize,
    /// The number of the first line kept.
    first: u64,
    running: bool,
}

#[derive(Default)]
struct Kept {
    all: BTreeMap<(ServiceConnectionId, String), Output>,
    /// The oldest first.
    order: VecDeque<(ServiceConnectionId, String)>,
}

/// What the last builds wrote.
#[derive(Default)]
pub struct Outputs {
    kept: Mutex<Kept>,
    more: Condvar,
}

impl std::fmt::Debug for Outputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Outputs")
    }
}

impl Outputs {
    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// A build begins. `false`: one of this file runs already.
    fn begin(&self, key: &(ServiceConnectionId, String)) -> bool {
        let mut kept = self.lock();
        let output = kept.all.entry(key.clone()).or_default();
        if output.running {
            return false;
        }
        // Whoever still reads goes on after what was there.
        output.first += output.lines.len() as u64;
        output.lines.clear();
        output.bytes = 0;
        output.running = true;
        kept.order.retain(|k| k != key);
        kept.order.push_back(key.clone());
        while kept.order.len() > MAX_KEPT {
            let Some(at) = kept.order.iter().position(|k| !kept.all[k].running) else {
                break;
            };
            if let Some(old) = kept.order.remove(at) {
                kept.all.remove(&old);
            }
        }
        true
    }

    fn add(&self, key: &(ServiceConnectionId, String), level: LineLevel, text: String) {
        let mut kept = self.lock();
        let Some(output) = kept.all.get_mut(key) else {
            return;
        };
        output.bytes += text.len();
        output.lines.push_back((level, SystemTime::now(), text));
        while output.lines.len() > MAX_STREAM_LINES || output.bytes > MAX_STREAM_BYTES {
            if let Some((.., old)) = output.lines.pop_front() {
                output.bytes -= old.len();
                output.first += 1;
            }
        }
        self.more.notify_all();
    }

    fn end(&self, key: &(ServiceConnectionId, String)) {
        if let Some(output) = self.lock().all.get_mut(key) {
            output.running = false;
        }
        self.more.notify_all();
    }

    /// The connection was let go: what its builds wrote goes too.
    pub fn forget(&self, connection: ServiceConnectionId) {
        let mut kept = self.lock();
        kept.all.retain(|(c, _), o| *c != connection || o.running);
        let Kept { all, order } = &mut *kept;
        order.retain(|k| all.contains_key(k));
    }

    /// Follow what builds of a file write, one after the other, until
    /// nobody looks any more.
    pub fn follow(
        self: &Arc<Self>,
        cx: &CallContext,
        connection: ServiceConnectionId,
        file: &str,
        sink: &LineSink,
    ) {
        let waiting = Arc::clone(self);
        cx.cancel().on_cancel(move || {
            // Under the lock, so that the reader is not just about to wait.
            let _kept = waiting.lock();
            waiting.more.notify_all();
        });
        let key = (connection, file.to_owned());
        let mut next = 0;
        let mut kept = self.lock();
        while !cx.cancel().is_cancelled() {
            if let Some(output) = kept.all.get(&key) {
                let from = next.max(output.first);
                for (level, at, text) in output.lines.iter().skip((from - output.first) as usize) {
                    sink.push(*level, Some(*at), text);
                }
                next = output.first + output.lines.len() as u64;
            } else {
                next = 0;
            }
            kept = self.more.wait(kept).unwrap_or_else(|p| p.into_inner());
        }
    }
}

/// One line Buildx writes with `--progress rawjson`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Said {
    vertexes: Vec<Vertex>,
    logs: Vec<Log>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Vertex {
    digest: String,
    name: String,
    started: Option<String>,
    completed: Option<String>,
    cached: bool,
    error: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Log {
    vertex: String,
    /// In base 64, as Go writes bytes.
    data: String,
}

/// Bytes written in base 64; nothing when they are not.
fn bytes(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0_u32, 0);
    for b in text.bytes() {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return Vec::new(),
        };
        held = (held << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    out
}

/// Puts what Buildx says into words.
#[derive(Default)]
struct Teller {
    /// Steps by their digest, numbered as they start.
    steps: BTreeMap<String, usize>,
    /// Steps whose end was told.
    ended: BTreeSet<String>,
    /// The start of a line whose end is still to come, for each step.
    open: BTreeMap<String, Vec<u8>>,
    wrong: Option<String>,
}

/// Longest line put together from pieces.
const MAX_OPEN: usize = 16 * 1024;

impl Teller {
    /// The lines to show, and what is being done now.
    fn read(&mut self, line: &str) -> (Vec<(LineLevel, String)>, Option<String>) {
        let line = line.trim();
        let Ok(said) = serde_json::from_str::<Said>(line) else {
            if line.is_empty() || line.starts_with('{') {
                return (Vec::new(), None);
            }
            self.wrong = Some(line.trim_start_matches("ERROR: ").to_owned());
            return (vec![(LineLevel::Error, line.to_owned())], None);
        };
        let (mut out, mut now) = (Vec::new(), None);
        for v in said.vertexes {
            if v.started.is_none() && v.error.is_empty() {
                continue;
            }
            let next = self.steps.len() + 1;
            let n = *self.steps.entry(v.digest.clone()).or_insert_with(|| {
                out.push((LineLevel::Normal, format!("#{next} {}", v.name)));
                next
            });
            if v.completed.is_none() && v.error.is_empty() {
                now = Some(v.name);
                continue;
            }
            if let Some(rest) = self.open.remove(&v.digest)
                && !rest.is_empty()
            {
                out.push((LineLevel::Normal, told(n, &rest)));
            }
            if !v.error.is_empty() {
                if self.ended.insert(v.digest) {
                    out.push((LineLevel::Error, format!("#{n} {}", v.error)));
                }
                self.wrong = Some(v.error);
            } else if v.cached && self.ended.insert(v.digest) {
                out.push((
                    LineLevel::Normal,
                    format!("#{n} nothing changed, taken as it was"),
                ));
            }
        }
        for log in said.logs {
            let n = self.steps.get(&log.vertex).copied().unwrap_or(0);
            let open = self.open.entry(log.vertex).or_default();
            open.extend(bytes(&log.data));
            while let Some(at) = open.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = open.drain(..=at).collect();
                out.push((LineLevel::Normal, told(n, &line)));
            }
            if open.len() > MAX_OPEN {
                out.push((LineLevel::Normal, told(n, open)));
                open.clear();
            }
        }
        (out, now)
    }
}

fn told(step: usize, line: &[u8]) -> String {
    format!("#{step} {}", String::from_utf8_lossy(line).trim_end())
}

/// Build what the person agreed to.
pub fn invoke(
    cx: &CallContext,
    to: &ConnectionContext,
    file: &str,
    outputs: &Arc<Outputs>,
    progress: &OperationSink,
) -> Result<OperationEnd, ContractError> {
    carry_out(cx, to, file, Source::of(to, file)?, outputs, progress)
}

/// Build what the person agreed to. What it writes is kept under `file`.
fn carry_out(
    cx: &CallContext,
    to: &ConnectionContext,
    file: &str,
    source: Source,
    outputs: &Arc<Outputs>,
    progress: &OperationSink,
) -> Result<OperationEnd, ContractError> {
    let key = (to.connection, file.to_owned());
    if !outputs.begin(&key) {
        return Err(unavailable("it is being built already"));
    }
    // However this ends.
    struct Ends<'a>(&'a Outputs, &'a (ServiceConnectionId, String));
    impl Drop for Ends<'_> {
        fn drop(&mut self) {
            self.0.end(self.1);
        }
    }
    let _ends = Ends(outputs, &key);
    let started = Instant::now();
    let plan = plan(to, &source)?;
    if to.agreed.as_deref() != Some(&*plan.key) {
        return Err(ContractError::Stale);
    }
    if cx.cancel().is_cancelled() {
        return Ok(OperationEnd::CancelledLocally);
    }
    for sign_in in &plan.sign_ins {
        progress.progress(None, "Signing in");
        sign_in.enter(to)?;
    }
    progress.progress(None, "Waiting for the builder");
    let wrong: Arc<Mutex<Option<String>>> = Arc::default();
    let sink = {
        let (progress, outputs, key) = (progress.clone(), Arc::clone(outputs), key.clone());
        let wrong = Arc::clone(&wrong);
        let mut teller = Teller::default();
        LineSink::new(
            Arc::new(|| {}),
            Box::new(move |line| {
                let (lines, now) = teller.read(line);
                for (level, text) in lines {
                    outputs.add(&key, level, text);
                }
                if let Some(now) = now {
                    progress.progress(None, &now);
                }
                if let Some(why) = teller.wrong.take() {
                    *wrong.lock().unwrap_or_else(|p| p.into_inner()) = Some(why);
                }
                None
            }),
        )
    };
    if source.by_path()
        && std::fs::read(&source.file).ok().as_deref() != Some(source.text.as_bytes())
    {
        return Err(ContractError::Stale);
    }
    let end = to.program.run(ExecRequest {
        body: (!source.by_path()).then(|| ExecBody::new(source.text.as_bytes())),
        output: ExecOutput::Lines(sink),
        ..ExecRequest::new(source.call()?)
    });
    let end = match end {
        Ok(end) => end,
        Err(ContractError::Cancelled) => {
            outputs.add(&key, LineLevel::Error, "The build was stopped.".into());
            return Ok(OperationEnd::Uncertain {
                reason: format!(
                    "the build was stopped. If it was at its end, {} may be there",
                    source.name
                ),
            });
        }
        Err(other) => return Err(other),
    };
    let there = images::find(to, &source.name);
    if end.code != Some(0) {
        if there.is_err() {
            return Ok(OperationEnd::Uncertain {
                reason: "the engine did not answer afterwards".into(),
            });
        }
        let wrong = wrong.lock().unwrap_or_else(|p| p.into_inner()).take();
        let wrong = wrong.unwrap_or_default();
        let wrong = wrong
            .rsplit_once("failed to solve: ")
            .map_or(&*wrong, |(_, w)| w);
        return Err(ContractError::Failed {
            reason: format!("the build failed: {wrong}. Its output says more"),
        });
    }
    let Ok(Some(image)) = there else {
        return Ok(OperationEnd::Uncertain {
            reason: format!("the engine does not show {}", source.name),
        });
    };
    let message = format!(
        "Built {} ({}) in {} s",
        source.name,
        short(&image.id),
        started.elapsed().as_secs().max(1)
    );
    outputs.add(&key, LineLevel::Normal, message.clone());
    Ok(OperationEnd::Completed { message })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dockerfile_says_what_it_fetches() {
        let uses = Uses::read(
            "# syntax=docker/dockerfile:1\n# a word\nFROM --platform=linux/amd64 rust:1 AS build\n\
             RUN cargo build\nfrom build as test\nFROM ghcr.io/ana/base\n\
             COPY --from=build /a /a\nCOPY --from=0 /a /a\nCOPY --from=tools:2 /b /b\n\
             FROM scratch\nFROM $BASE\n",
            &BTreeMap::new(),
        );
        assert_eq!(uses.reader.as_deref(), Some("docker/dockerfile:1"));
        let images: Vec<&str> = uses.images.iter().map(String::as_str).collect();
        assert_eq!(images, ["ghcr.io/ana/base", "rust:1", "tools:2"]);
        assert!(uses.unclear);
        let places: Vec<String> = uses.places().into_iter().collect();
        assert_eq!(places, ["docker.io", "ghcr.io"]);
        // Not at the top it is a remark.
        let late = Uses::read("FROM a\n# syntax=x\n", &BTreeMap::new());
        assert_eq!(late.reader, None);
    }

    #[test]
    fn arguments_above_the_first_from_are_filled_in() {
        let text = "ARG HOST=ghcr.io\nARG TAG\nARG BASE=$HOST/ana/base\n\
                    FROM ${BASE}:${TAG:-1}\nARG LATE=x\nFROM $LATE\n";
        let read = |given: &[(&str, &str)]| {
            let given = given
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            let uses = Uses::read(text, &given);
            (uses.images.into_iter().collect::<Vec<_>>(), uses.unclear)
        };
        // `LATE` stands below a `FROM`, so nobody knows it there.
        assert_eq!(read(&[]), (vec!["ghcr.io/ana/base:1".into()], true));
        assert_eq!(
            read(&[("HOST", "quay.io"), ("TAG", "2")]),
            (vec!["quay.io/ana/base:2".into()], true)
        );
    }

    #[test]
    fn an_image_is_called_after_its_folder() {
        for (file, name) in [
            ("/w/My Shop/Dockerfile", "my-shop"),
            ("/w/shop/Dockerfile.dev", "shop-dev"),
            ("/w/shop/api.Dockerfile", "shop-api"),
            ("/Dockerfile", "image"),
        ] {
            assert_eq!(usual_name(Path::new(file)), name);
        }
    }

    #[test]
    fn what_buildx_says_becomes_lines() {
        let mut t = Teller::default();
        let step = r#"{"vertexes":[{"digest":"a","name":"[1/2] RUN x","started":"t"}]}"#;
        assert_eq!(
            t.read(step),
            (
                vec![(LineLevel::Normal, "#1 [1/2] RUN x".into())],
                Some("[1/2] RUN x".into())
            )
        );
        // `hel`, then `lo\nyou`, and the rest when the step ends.
        assert_eq!(t.read(r#"{"logs":[{"vertex":"a","data":"aGVs"}]}"#).0, []);
        assert_eq!(
            t.read(r#"{"logs":[{"vertex":"a","data":"bG8KeW91"}]}"#).0,
            [(LineLevel::Normal, "#1 hello".into())]
        );
        let failed = r#"{"vertexes":[{"digest":"a","name":"n","started":"t","completed":"t","error":"exit code: 3"}]}"#;
        assert_eq!(
            t.read(failed).0,
            [
                (LineLevel::Normal, "#1 you".into()),
                (LineLevel::Error, "#1 exit code: 3".into())
            ]
        );
        assert_eq!(t.wrong.as_deref(), Some("exit code: 3"));
        t.read("ERROR: failed to solve: no such thing");
        assert_eq!(t.wrong.as_deref(), Some("failed to solve: no such thing"));
        assert_eq!(bytes("aGk="), b"hi");
        assert_eq!(bytes("a?"), b"");
    }

    #[test]
    fn output_is_bounded_and_read_from_where_it_is() {
        let outputs = Arc::new(Outputs::default());
        let key = (ServiceConnectionId(1), "f".to_owned());
        assert!(outputs.begin(&key));
        assert!(!outputs.begin(&key), "one at a time");
        for n in 0..MAX_STREAM_LINES + 5 {
            outputs.add(&key, LineLevel::Normal, n.to_string());
        }
        outputs.end(&key);
        assert_eq!(outputs.lock().all[&key].first, 5);
        for n in 0..MAX_KEPT {
            let other = (ServiceConnectionId(2), n.to_string());
            assert!(outputs.begin(&other));
            outputs.end(&other);
        }
        assert!(!outputs.lock().all.contains_key(&key), "the oldest goes");
        outputs.forget(ServiceConnectionId(2));
        assert!(outputs.lock().all.is_empty());
    }
}
