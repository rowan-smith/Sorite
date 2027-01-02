//! MSBuild's binary log (`.binlog`): records in a gzip stream. Since format
//! 18 (MSBuild 17.10, .NET SDK 8.0.300) each record has its length, and
//! MSBuild promises that older readers can pass over what they do not know.
//! Older logs are refused.
//!
//! A log can hold environment variables, properties and source files. None
//! of them are kept but a project's configuration, platform and framework.
//! It is read as a stream: only its texts and the steps stay in memory.

use std::collections::HashMap;
use std::io::{self, BufReader, Read};

use flate2::read::MultiGzDecoder;

use crate::{
    Finding, Level, MAX_LISTED, MAX_STEPS, Reason, Report, Step, Tool, Why, covered, most_at_once,
};

/// The oldest format whose records can be passed over.
const OLDEST: i32 = 18;
/// The newest way of writing records that is known here. Later formats keep
/// to it as long as they say so.
const READER: i32 = 28;
/// The most that is unpacked of one log.
pub const MAX_UNPACKED: u64 = 4 << 30;
/// The most that is kept of the texts, and of one text.
const MAX_TEXTS: usize = 256 << 20;
const MAX_TEXT: usize = 4 << 10;
/// Texts are numbered from here. 0 is none and 1 is the empty one.
const FIRST_TEXT: i32 = 10;
/// 100 nanoseconds, .NET's ticks.
const TICKS: f64 = 1e7;

/// Why a log is not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Stopped,
    Cannot(String),
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        let why = match e.kind() {
            io::ErrorKind::UnexpectedEof => "it ends too early".to_owned(),
            _ => e.to_string(),
        };
        Failure::Cannot(format!("This binary log cannot be read: {why}."))
    }
}

/// The start of a gzip stream.
pub fn is_report(start: &[u8]) -> bool {
    start.starts_with(&[0x1f, 0x8b])
}

/// Read a log. `stop` is asked now and then.
///
/// # Errors
///
/// What is wrong with it, or that it was stopped.
pub fn read(file: impl Read, stop: &dyn Fn() -> bool) -> Result<Report, Failure> {
    let unpacked = BufReader::with_capacity(1 << 16, MultiGzDecoder::new(file));
    let mut input = Input {
        from: unpacked.take(MAX_UNPACKED),
    };
    let damaged = || Failure::Cannot("This is not a binary log of MSBuild.".into());
    let version = input.fixed32().map_err(|_| damaged())?;
    if !(1..10_000).contains(&version) {
        return Err(damaged());
    }
    if version < OLDEST {
        return Err(Failure::Cannot(format!(
            "This log has format {version}. Sorite reads formats from {OLDEST} on, which \
             MSBuild 17.10 and the .NET SDK 8.0.300 were the first to write."
        )));
    }
    let needs = input.fixed32().map_err(|_| damaged())?;
    if needs > READER {
        return Err(Failure::Cannot(format!(
            "This log was written by a newer MSBuild in a form that Sorite does not know \
             (format {version})."
        )));
    }
    let mut log = Log::default();
    let mut body = Vec::new();
    for n in 0_u64.. {
        if n % 1_024 == 0 && stop() {
            return Err(Failure::Stopped);
        }
        let kind = match input.number() {
            Ok(0) => break,
            Ok(kind) => kind,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof && log.began.is_some() => {
                log.cut = true;
                break;
            }
            Err(e) => return Err(e.into()),
        };
        let len = match input.number() {
            Ok(len) => u64::try_from(len).map_err(|_| damaged())?,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                log.cut = true;
                break;
            }
            Err(e) => return Err(e.into()),
        };
        // The files of the projects, and what no reader here needs.
        let keep = match kind {
            TEXT => Some(MAX_TEXT as u64),
            LIST | BUILD_STARTED..=MESSAGE | EVALUATED | SKIPPED => Some(len),
            _ => None,
        };
        let wanted = keep.unwrap_or(0).min(len);
        if wanted > MAX_RECORD {
            return Err(Failure::Cannot("A record of this log is too large.".into()));
        }
        body.clear();
        let got = (&mut input.from).take(wanted).read_to_end(&mut body)? as u64;
        let rest = io::copy(&mut (&mut input.from).take(len - got), &mut io::sink())?;
        if got + rest < len {
            log.cut = true;
            break;
        }
        if keep.is_some() {
            log.record(kind, &body).map_err(|Damaged| {
                Failure::Cannot("This binary log cannot be read: a record is damaged.".into())
            })?;
        }
    }
    log.report()
}

/// The most that one record with events or a list may take.
const MAX_RECORD: u64 = 64 << 20;

const BUILD_STARTED: i32 = 1;
const BUILD_FINISHED: i32 = 2;
const PROJECT_STARTED: i32 = 3;
const PROJECT_FINISHED: i32 = 4;
const TARGET_STARTED: i32 = 5;
const TARGET_FINISHED: i32 = 6;
const TASK_STARTED: i32 = 7;
const TASK_FINISHED: i32 = 8;
const ERROR: i32 = 9;
const WARNING: i32 = 10;
const MESSAGE: i32 = 11;
const EVALUATED: i32 = 15;
const SKIPPED: i32 = 18;
const LIST: i32 = 23;
const TEXT: i32 = 24;

struct Input<R> {
    from: io::Take<R>,
}

impl<R: Read> Input<R> {
    fn fixed32(&mut self) -> io::Result<i32> {
        let mut bytes = [0; 4];
        self.from.read_exact(&mut bytes)?;
        Ok(i32::from_le_bytes(bytes))
    }

    /// 7 bits in each byte, the lowest first.
    fn number(&mut self) -> io::Result<i32> {
        let mut value = 0_u32;
        for shift in (0..35).step_by(7) {
            let mut byte = [0];
            self.from.read_exact(&mut byte)?;
            value |= u32::from(byte[0] & 0x7f) << shift;
            if byte[0] < 0x80 {
                return Ok(value.cast_signed());
            }
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a number is damaged",
        ))
    }
}

/// A record does not hold what it must.
struct Damaged;

/// The body of one record.
struct Body<'a>(&'a [u8]);

impl Body<'_> {
    fn number(&mut self) -> Result<i32, Damaged> {
        let mut value = 0_u32;
        for shift in (0..35).step_by(7) {
            let (byte, rest) = self.0.split_first().ok_or(Damaged)?;
            self.0 = rest;
            value |= u32::from(byte & 0x7f) << shift;
            if *byte < 0x80 {
                return Ok(value.cast_signed());
            }
        }
        Err(Damaged)
    }

    fn truth(&mut self) -> Result<bool, Damaged> {
        let (byte, rest) = self.0.split_first().ok_or(Damaged)?;
        self.0 = rest;
        Ok(*byte != 0)
    }

    fn ticks(&mut self) -> Result<i64, Damaged> {
        let (bytes, rest) = self.0.split_first_chunk().ok_or(Damaged)?;
        self.0 = rest;
        Ok(i64::from_le_bytes(*bytes))
    }

    fn place(&mut self) -> Result<Place, Damaged> {
        let mut all = [0; 7];
        for one in &mut all {
            *one = self.number()?;
        }
        let [node, project, target, task, _, _, evaluation] = all;
        Ok(Place {
            node,
            project,
            target,
            task,
            evaluation,
        })
    }
}

/// Where in the build an event belongs. Negative: nowhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
struct Place {
    node: i32,
    project: i32,
    target: i32,
    task: i32,
    evaluation: i32,
}

/// What a step is known by while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Project(i32, i32),
    Target(i32, i32, i32),
    Task(i32, i32, i32, i32),
}

/// The fields that each event begins with.
#[derive(Default)]
struct Fields {
    text: i32,
    place: Place,
    time: Option<i64>,
    code: i32,
    file: i32,
    line: i32,
    arguments: Vec<i32>,
}

/// A step that has not ended, and what ran inside it.
struct Open {
    step: u32,
    began: i64,
    inside: Vec<(f64, f64)>,
    parent: Option<Key>,
}

/// What a project was evaluated with: configuration, platform, framework.
#[derive(Clone, Default, PartialEq)]
struct Evaluated {
    configuration: String,
    platform: String,
    framework: String,
}

#[derive(Default)]
struct Log {
    texts: Vec<Box<str>>,
    kept: usize,
    /// Of each list, the three properties that are wanted.
    lists: Vec<Option<Box<[i32; 3]>>>,
    /// The numbers of the names of those properties.
    names: [Option<i32>; 3],
    began: Option<i64>,
    ended: Option<i64>,
    last: i64,
    ok: Option<bool>,
    version: Option<String>,
    evaluated: HashMap<i32, Evaluated>,
    steps: Vec<Step>,
    levels: Vec<Level>,
    open: HashMap<Key, Open>,
    /// Without steps inside them: these are what the work is made of.
    leaves: Vec<(f64, f64)>,
    /// What each target said about itself.
    targets_ran: usize,
    current: usize,
    /// The targets that said that they are built, until they say why.
    asked: HashMap<Key, ()>,
    reasons: Vec<Reason>,
    findings: Vec<Finding>,
    top: Vec<String>,
    too_many: bool,
    texts_lost: bool,
    cut: bool,
    language: bool,
}

const PROPERTIES: [&str; 3] = ["Configuration", "Platform", "TargetFramework"];

impl Log {
    fn text(&self, at: i32) -> Option<&str> {
        let at = usize::try_from(at.checked_sub(FIRST_TEXT)?).ok()?;
        self.texts.get(at).map(AsRef::as_ref)
    }

    fn owned(&self, at: i32) -> Option<String> {
        self.text(at).filter(|t| !t.is_empty()).map(str::to_owned)
    }

    fn record(&mut self, kind: i32, body: &[u8]) -> Result<(), Damaged> {
        if kind == TEXT {
            self.add_text(body);
            return Ok(());
        }
        let mut body = Body(body);
        if kind == LIST {
            return self.add_list(&mut body);
        }
        let mut fields = Self::fields(&mut body)?;
        if let Some(time) = fields.time {
            self.last = self.last.max(time);
        }
        let time = fields.time.unwrap_or(self.last);
        match kind {
            BUILD_STARTED => self.began = Some(time),
            BUILD_FINISHED => {
                self.ended = Some(time);
                self.ok = Some(body.truth()?);
            }
            PROJECT_STARTED => self.project(&fields, time, &mut body)?,
            TARGET_STARTED => {
                let name = body.number()?;
                let (_, file) = (body.number()?, body.number()?);
                let at = fields.place;
                let key = Key::Target(at.node, at.project, at.target);
                let parent = (self.inner_target(at)).unwrap_or(Key::Project(at.node, at.project));
                self.start(key, Level::Target, name, file, time, Some(parent));
                self.targets_ran += 1;
            }
            TASK_STARTED => {
                let name = body.number()?;
                let (_, file) = (body.number()?, body.number()?);
                let at = fields.place;
                let key = Key::Task(at.node, at.project, at.target, at.task);
                let parent = Key::Target(at.node, at.project, at.target);
                self.start(key, Level::Task, name, file, time, Some(parent));
            }
            PROJECT_FINISHED => {
                body.number()?;
                let ok = body.truth()?;
                let at = fields.place;
                self.end(Key::Project(at.node, at.project), time, ok);
            }
            TARGET_FINISHED => {
                let ok = body.truth()?;
                let at = fields.place;
                let key = Key::Target(at.node, at.project, at.target);
                self.asked.remove(&key);
                self.end(key, time, ok);
            }
            TASK_FINISHED => {
                let ok = body.truth()?;
                let at = fields.place;
                let key = Key::Task(at.node, at.project, at.target, at.task);
                self.end(key, time, ok);
            }
            ERROR | WARNING => {
                // Its own place follows the common fields.
                body.number()?;
                fields.code = body.number()?;
                fields.file = body.number()?;
                body.number()?;
                fields.line = body.number()?;
                self.finding(kind == ERROR, &fields);
            }
            MESSAGE => self.message(&fields),
            EVALUATED => {
                let (_, _, properties) = (body.number()?, body.number()?, body.number()?);
                let found = self.evaluation(properties);
                self.evaluated.insert(fields.place.evaluation, found);
            }
            SKIPPED => self.current += usize::from(self.skipped(&mut body)?),
            _ => {}
        }
        Ok(())
    }

    fn add_text(&mut self, body: &[u8]) {
        if self.kept >= MAX_TEXTS {
            self.texts_lost = true;
            self.texts.push("".into());
            return;
        }
        let text = String::from_utf8_lossy(body);
        self.kept += text.len() + size_of::<Box<str>>();
        if let Some(at) = PROPERTIES.iter().position(|p| *p == text) {
            let number = i32::try_from(self.texts.len()).unwrap_or(i32::MAX - FIRST_TEXT);
            self.names[at] = Some(number + FIRST_TEXT);
        }
        self.texts.push(text.into());
    }

    fn add_list(&mut self, body: &mut Body<'_>) -> Result<(), Damaged> {
        let mut found = [0; 3];
        for _ in 0..body.number()? {
            let (name, value) = (body.number()?, body.number()?);
            if let Some(at) = self.names.iter().position(|n| *n == Some(name)) {
                found[at] = value;
            }
        }
        let any = found != [0; 3];
        self.lists.push(any.then(|| Box::new(found)));
        Ok(())
    }

    fn fields(body: &mut Body<'_>) -> Result<Fields, Damaged> {
        let flags = body.number()?;
        let has = |bit: u32| flags & (1 << bit) != 0;
        let mut fields = Fields::default();
        if has(2) {
            fields.text = body.number()?;
        }
        if has(0) {
            fields.place = body.place()?;
        }
        // The thread, the help word and the sender.
        for bit in [4, 1, 3] {
            if has(bit) {
                body.number()?;
            }
        }
        if has(5) {
            fields.time = Some(body.ticks()?);
            body.number()?;
        }
        if has(16) {
            for _ in 0..3 {
                body.number()?;
            }
        }
        if has(6) {
            body.number()?;
        }
        if has(7) {
            fields.code = body.number()?;
        }
        if has(8) {
            fields.file = body.number()?;
        }
        if has(9) {
            body.number()?;
        }
        if has(10) {
            fields.line = body.number()?;
        }
        for bit in 11..=13 {
            if has(bit) {
                body.number()?;
            }
        }
        if has(14) {
            // Each takes a byte at least, so a wrong count ends the record.
            for _ in 0..body.number()? {
                fields.arguments.push(body.number()?);
            }
        }
        if has(15) {
            body.number()?;
        }
        Ok(fields)
    }

    /// Seconds since the build began.
    fn since(&self, time: i64) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let ticks = time.saturating_sub(self.began.unwrap_or(time)) as f64;
        (ticks / TICKS).max(0.0)
    }

    fn project(&mut self, fields: &Fields, time: i64, body: &mut Body<'_>) -> Result<(), Damaged> {
        let parent = if body.truth()? {
            let at = body.place()?;
            Some(Key::Task(at.node, at.project, at.target, at.task))
                .filter(|k| self.open.contains_key(k))
        } else {
            None
        };
        let file = body.number()?;
        let at = fields.place;
        let key = Key::Project(at.node, at.project);
        let path = self.owned(file).unwrap_or_default();
        let name = path.rsplit(['/', '\\']).next().unwrap_or("").to_owned();
        if parent.is_none() && self.top.len() < 3 && !self.top.contains(&name) {
            self.top.push(name.clone());
        }
        let known = self.evaluated.get(&at.evaluation);
        let detail = known.map(|e| e.framework.clone()).unwrap_or_default();
        if let Some(step) = self.start(key, Level::Project, 0, file, time, parent) {
            let step = &mut self.steps[step as usize];
            (step.name, step.detail) = (name, detail);
        }
        Ok(())
    }

    /// The target of the same project that is running and has this one built.
    fn inner_target(&self, at: Place) -> Option<Key> {
        let same = |k: &Key| matches!(k, Key::Target(n, p, _) if (*n, *p) == (at.node, at.project));
        let open = self.open.iter().filter(|(k, _)| same(k));
        open.max_by_key(|(_, o)| o.step).map(|(k, _)| *k)
    }

    fn start(
        &mut self,
        key: Key,
        level: Level,
        name: i32,
        file: i32,
        time: i64,
        parent: Option<Key>,
    ) -> Option<u32> {
        if self.steps.len() >= MAX_STEPS {
            self.too_many = true;
            return None;
        }
        let at = u32::try_from(self.steps.len()).ok()?;
        let project = match key {
            Key::Project(..) => None,
            Key::Target(node, project, _) | Key::Task(node, project, ..) => {
                self.open.get(&Key::Project(node, project)).map(|o| o.step)
            }
        };
        self.steps.push(Step {
            name: self.text(name).unwrap_or_default().to_owned(),
            project,
            start: self.since(time),
            file: self.owned(file),
            ..Step::default()
        });
        self.levels.push(level);
        let open = Open {
            step: at,
            began: time,
            inside: Vec::new(),
            parent,
        };
        self.open.insert(key, open);
        Some(at)
    }

    fn end(&mut self, key: Key, time: i64, ok: bool) {
        let Some(mut open) = self.open.remove(&key) else {
            return;
        };
        let (start, end) = (self.since(open.began), self.since(time.max(open.began)));
        let step = &mut self.steps[open.step as usize];
        step.time = end - start;
        step.failed = !ok;
        let level = self.levels[open.step as usize];
        step.own = (step.time - covered(start, end, &mut open.inside)).max(0.0);
        if level == Level::Task && open.inside.is_empty() {
            self.leaves.push((start, end));
        }
        let Some(parent) = open.parent else {
            return;
        };
        let nested =
            level == Level::Project || matches!(parent, Key::Target(..)) && level == Level::Target;
        let Some(parent) = self.open.get_mut(&parent) else {
            return;
        };
        // A target of a project, and a task of a target, are what that one
        // does. What they waited for, it waited for.
        if nested {
            parent.inside.push((start, end));
        } else {
            parent.inside.append(&mut open.inside);
        }
    }

    fn evaluation(&self, list: i32) -> Evaluated {
        let at = list
            .checked_sub(FIRST_TEXT)
            .and_then(|i| usize::try_from(i).ok());
        let Some(Some(found)) = at.and_then(|i| self.lists.get(i)) else {
            return Evaluated::default();
        };
        let [configuration, platform, framework] = found.map(|v| self.owned(v).unwrap_or_default());
        Evaluated {
            configuration,
            platform,
            framework,
        }
    }

    /// Whether a target was left out because its outputs are current.
    fn skipped(&self, body: &mut Body<'_>) -> Result<bool, Damaged> {
        for _ in 0..5 {
            body.number()?;
        }
        body.truth()?;
        body.number()?;
        const OUTPUTS_UP_TO_DATE: i32 = 3;
        Ok(body.number()? == OUTPUTS_UP_TO_DATE)
    }

    fn finding(&mut self, error: bool, fields: &Fields) {
        if self.findings.len() >= MAX_LISTED {
            return;
        }
        let finding = Finding {
            error,
            code: self.owned(fields.code).unwrap_or_default(),
            text: self.filled(fields),
            file: self.owned(fields.file),
            line: u32::try_from(fields.line).unwrap_or(0),
        };
        // One that is found in two projects is said twice.
        if !self.findings.contains(&finding) {
            self.findings.push(finding);
        }
    }

    /// The text of an event with its arguments in their places.
    fn filled(&self, fields: &Fields) -> String {
        let form = self.text(fields.text).unwrap_or_default();
        if fields.arguments.is_empty() {
            return form.to_owned();
        }
        let mut text = String::with_capacity(form.len());
        let mut rest = form;
        while let Some(at) = rest.find('{') {
            text.push_str(&rest[..at]);
            rest = &rest[at..];
            let inner = rest.find('}').map(|end| (&rest[1..end], &rest[end + 1..]));
            let argument = inner.and_then(|(n, after)| {
                let value = fields.arguments.get(n.parse::<usize>().ok()?)?;
                Some((self.text(*value).unwrap_or_default(), after))
            });
            match argument {
                Some((value, after)) => {
                    text.push_str(value);
                    rest = after;
                }
                None => {
                    text.push('{');
                    rest = &rest[1..];
                }
            }
        }
        text + rest
    }

    /// What MSBuild says about a target before it builds it. It says so in
    /// the language of the person; only English is known here.
    fn message(&mut self, fields: &Fields) {
        let at = fields.place;
        let form = self.text(fields.text).unwrap_or_default();
        if at.target < 0 {
            if self.version.is_none()
                && let Some(version) = form.strip_prefix("MSBuild version = \"")
            {
                let version = version.trim_end_matches('"');
                self.version = Some(version.split('+').next().unwrap_or(version).to_owned());
            }
            return;
        }
        if at.task >= 0 {
            return;
        }
        let key = Key::Target(at.node, at.project, at.target);
        if form.starts_with("Building target \"") {
            self.language = true;
            self.asked.insert(key, ());
            return;
        }
        if !self.asked.contains_key(&key) {
            return;
        }
        self.asked.remove(&key);
        let text = self.filled(fields);
        let quoted: Vec<&str> = text.split('"').skip(1).step_by(2).collect();
        let first = quoted.first().map(|q| (*q).to_owned());
        let (why, file) = if text.starts_with("No input files were specified") {
            (Why::Always, None)
        } else if text.starts_with("Input file \"") && text.contains("\" is newer than") {
            let output = quoted.get(1).map(|q| (*q).to_owned());
            (Why::Newer { output }, first)
        } else if text.starts_with("Output file \"") && text.contains("does not exist") {
            (Why::Missing, first)
        } else {
            (Why::Said(text.clone()), None)
        };
        let Some(open) = self.open.get(&key) else {
            return;
        };
        if self.reasons.len() < MAX_LISTED {
            let step = &self.steps[open.step as usize];
            self.reasons.push(Reason {
                step: step.name.clone(),
                project: step.project,
                why,
                file,
            });
        }
    }

    fn report(mut self) -> Result<Report, Failure> {
        let Some(began) = self.began else {
            let why = "This binary log holds no build.";
            return Err(Failure::Cannot(why.into()));
        };
        let end = self.ended.unwrap_or(self.last);
        // What had not ended when the log was cut, or a tool was killed.
        let mut left: Vec<(Key, u32)> = self.open.iter().map(|(k, o)| (*k, o.step)).collect();
        left.sort_by_key(|(_, step)| std::cmp::Reverse(*step));
        for (key, _) in left {
            self.end(key, end, false);
        }
        let mut notes = Vec::new();
        if self.cut || self.ended.is_none() {
            notes.push("The log ends before the build does.".into());
        }
        if self.too_many {
            notes.push(format!("Only the first {MAX_STEPS} steps are shown."));
        }
        if self.texts_lost {
            notes.push("The log holds too much text. Some names are missing.".into());
        }
        if !self.language {
            notes.push(
                "No reason for building a target was found. MSBuild writes them in the language \
                 of the person who builds, and Sorite knows the English ones."
                    .into(),
            );
        }
        notes.push("MSBuild does not record which step waited for which.".into());
        let mut kind: Vec<(&'static str, String)> = Vec::new();
        let one = |name, of: fn(&Evaluated) -> &str| {
            let mut all: Vec<&str> = self.evaluated.values().map(of).collect();
            all.retain(|v| !v.is_empty());
            all.sort_unstable();
            all.dedup();
            (!all.is_empty()).then(|| (name, all.join(", ")))
        };
        kind.extend(one("Configuration", |e| &e.configuration));
        kind.extend(one("Platform", |e| &e.platform));
        kind.extend(one("Framework", |e| &e.framework));
        kind.extend(self.version.clone().map(|v| ("MSBuild", v)));
        let work = self.leaves.iter().map(|(start, end)| end - start).sum();
        let title = match self.top.is_empty() {
            true => "MSBuild".to_owned(),
            false => self.top.join(", "),
        };
        Ok(Report {
            tool: Tool::MsBuild,
            title,
            kind,
            began: moment(began),
            wall: self.since(end),
            work,
            most: most_at_once(self.leaves.iter().copied()),
            allowed: None,
            ok: self.ok,
            fresh: Some(self.current),
            ran: self.targets_ran,
            steps: self.steps,
            levels: self.levels,
            chain: None,
            reasons: self.language.then_some(self.reasons),
            findings: self.findings,
            notes,
        })
    }
}

/// .NET's ticks since the year 1 as `2027-01-02T07:50:12`, in the zone that
/// the log uses.
fn moment(ticks: i64) -> Option<String> {
    let seconds = ticks.checked_div(10_000_000)?;
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days since 1 March of the year 0, in eras of 400 years.
    let days = days + 306;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let in_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * in_year + 2) / 153;
    let (d, m) = (in_year - (153 * month + 2) / 5 + 1, (month + 2) % 12 + 1);
    let year = year + era * 400 + i64::from(m <= 2);
    (1900..3000).contains(&year).then(|| {
        let (h, min, s) = (rest / 3_600, rest / 60 % 60, rest % 60);
        format!("{year:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_of_dotnet_is_a_date() {
        // 1970-01-01, and the last second of a leap day.
        assert_eq!(
            moment(621_355_968_000_000_000).unwrap(),
            "1970-01-01T00:00:00"
        );
        let leap = 621_355_968_000_000_000 + 951_868_799 * 10_000_000;
        assert_eq!(moment(leap).unwrap(), "2000-02-29T23:59:59");
        assert_eq!(moment(0), None);
    }
}
