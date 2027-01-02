//! What the Crash Lab window shows (P4E-055): why a program ended, its
//! threads with their stacks, and the programs and libraries that it had
//! loaded. And the same as text to pass on, without what is private.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_core::crash_lab::tools::{Crash, End, Frame, Kind, Module, State, Thread};
use ide_core::crash_lab::{Read, Source, last};

/// Lines of the list. What is left out is one line.
pub const MAX_LINES: usize = 20_000;

/// What a line stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Thread,
    Frame,
    /// Calls that are not in an open folder.
    Elsewhere,
    /// Why a stack ends, or that there is more.
    End,
    Modules,
    Module,
}

/// A line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub key: String,
    pub what: What,
    pub level: usize,
    pub name: String,
    pub more: String,
    /// All of the name, where the line shows less.
    pub whole: String,
    /// Open or closed, when there is more under it.
    pub expanded: Option<bool>,
    /// The source in an open folder.
    pub go: Option<(PathBuf, u32)>,
    /// It may not be what it seems.
    pub doubt: bool,
}

impl Line {
    fn new(key: String, what: What, level: usize, name: String) -> Self {
        Self {
            key,
            what,
            level,
            whole: name.clone(),
            name,
            more: String::new(),
            expanded: None,
            go: None,
            doubt: false,
        }
    }

    pub fn said(&self) -> String {
        match self.more.is_empty() {
            true => self.whole.clone(),
            false => format!("{}, {}", self.whole, self.more),
        }
    }
}

type Of = (usize, bool, u64);

/// State of the window.
#[derive(Debug)]
pub struct CrashLabModel {
    /// Calls that are not in an open folder are one line.
    pub only_here: bool,
    /// Lines that are not as they are at first.
    turned: BTreeSet<String>,
    turns: u64,
    lines: Vec<Line>,
    of: Option<Of>,
}

impl Default for CrashLabModel {
    fn default() -> Self {
        Self {
            only_here: true,
            turned: BTreeSet::new(),
            turns: 0,
            lines: Vec::new(),
            of: None,
        }
    }
}

/// Whether a file has a name that crash files have: `core`, `core.4711`,
/// `shop.core`, `shop.dmp`. Logs are opened from the window.
pub fn is_named_like_one(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    name == "core"
        || name.strip_prefix("core.").is_some_and(number)
        || [".core", ".dmp", ".mdmp"]
            .iter()
            .any(|end| name.ends_with(end))
}

/// A name without the arguments of its types: `shop::serve` of
/// `shop::serve::<shop::Cup>`.
pub fn short(name: &str) -> String {
    let (mut out, mut level) = (String::new(), 0_usize);
    let mut before = ' ';
    let mut rest = name;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("::<") {
            (level, rest, before) = (level + 1, after, '<');
            continue;
        }
        match c {
            '<' if level > 0 => level += 1,
            // Not the arrow in the type of a function.
            '>' if level > 0 && before != '-' => level -= 1,
            _ if level == 0 => out.push(c),
            _ => {}
        }
        (before, rest) = (c, &rest[c.len_utf8()..]);
    }
    out
}

/// What ended the program, in a sentence.
pub fn cause(crash: &Crash) -> String {
    let Some(cause) = &crash.cause else {
        return "What ended the program is not recorded. It may have been running.".into();
    };
    if crash.kind == Kind::Report {
        return match cause.name.is_empty() {
            true => "A panic that said nothing".into(),
            false => cause.name.clone(),
        };
    }
    let means = match cause.name.as_str() {
        "SIGSEGV" => "used memory that it may not use",
        "SIGABRT" => "ended itself, as after a panic or a failed assertion",
        "SIGBUS" => "used memory that is not there or not aligned",
        "SIGFPE" => "a wrong calculation, such as a division by zero",
        "SIGILL" => "an instruction that this processor does not know",
        "SIGTRAP" => "a breakpoint or a trap",
        "SIGKILL" => "ended by the system or by another program",
        _ => "",
    };
    let mut out = cause.name.clone();
    if !means.is_empty() {
        out = format!("{out}: {means}");
    }
    if let Some(address) = cause.address {
        out = format!("{out}, at address 0x{address:x}");
    }
    out
}

/// What was read, in a line.
pub fn summary(read: &Read) -> String {
    let crash = &read.crash;
    let n = crash.threads.len();
    let s = if n == 1 { "" } else { "s" };
    let kind = match crash.kind {
        Kind::Core => "Core file",
        Kind::Minidump => "Minidump",
        Kind::Report => return format!("Text with {n} panic{s}"),
    };
    let of = match (crash.program.is_empty(), crash.process) {
        (true, _) => String::new(),
        (false, None) => format!(" of {}", crash.program),
        (false, Some(id)) => format!(" of {} (process {id})", crash.program),
    };
    format!("{kind}{of}, {n} thread{s}")
}

/// What a person should know before they trust the lines.
pub fn notes(read: &Read) -> Vec<String> {
    let crash = &read.crash;
    // What is missing of the stack that matters most, where it is read first.
    let first = crash.threads.first().and_then(|t| end(crash, t));
    let mut out: Vec<String> = first.into_iter().collect();
    let than = match crash.kind {
        Kind::Report => "the text was written",
        _ => "the program was built",
    };
    match read.sources.values().filter(|s| s.newer).count() {
        0 => {}
        1 => out.push(format!(
            "1 source file was changed after {than}. Its lines may be others."
        )),
        n => out.push(format!(
            "{n} source files were changed after {than}. Their lines may be others."
        )),
    }
    if read.sources.values().any(|s| s.by_end) {
        out.push(
            "The program was built in another folder. Its source files were found by the end of \
             their path."
                .into(),
        );
    }
    if crash.cut {
        out.push("The file is not whole, or has more than is shown.".into());
    }
    out
}

/// What became of a file that was loaded.
fn state(module: &Module) -> &'static str {
    match module.state {
        State::NotNeeded => "not needed",
        State::Used => "same build, with source lines",
        State::NoLines => "same build, without source lines",
        State::Missing => "not found",
        State::OtherBuild => "another build, not used",
        State::Unknown => "its build is not recorded, not used",
        State::Damaged => "damaged, not used",
        State::OtherSystem => "of another system, not read yet",
    }
}

/// Why a stack ends before its beginning.
fn end(crash: &Crash, thread: &Thread) -> Option<String> {
    Some(match &thread.end {
        End::Whole => return None,
        End::NoMemory if crash.kind == Kind::Report => {
            "No stack. Run the program with RUST_BACKTRACE=1 to get one.".into()
        }
        End::Module(n) => {
            let module = crash.modules.get(*n)?;
            let name = last(&module.path);
            match module.state {
                State::OtherBuild => format!(
                    "The stack goes on. {name} was built again since. The program of this crash \
                     is needed."
                ),
                State::Missing => format!("The stack goes on. {name} is needed and not found."),
                State::OtherSystem => format!(
                    "The stack goes on through {name}. Programs of this system are not read yet."
                ),
                _ => format!("The stack goes on through {name}: {}.", state(module)),
            }
        }
        End::NoTable => "The stack goes on, but nothing says how to follow it.".into(),
        End::NoMemory => "The stack goes on in memory that the file does not have.".into(),
        End::TooDeep => "The stack goes on. Its beginning is not shown.".into(),
    })
}

fn place(crash: &Crash, frame: &Frame) -> String {
    if let Some((path, line)) = &frame.source {
        return format!("{}:{line}", last(path));
    }
    match (frame.module.and_then(|m| crash.modules.get(m)), frame.place) {
        (Some(module), Some(at)) => format!("{} at 0x{at:x}", last(&module.path)),
        (Some(module), None) => last(&module.path).to_owned(),
        (None, _) if frame.address == 0 => String::new(),
        (None, _) => format!("0x{:x}", frame.address),
    }
}

fn function(frame: &Frame) -> &str {
    match (&frame.function, frame.address) {
        (Some(name), _) => name,
        (None, 0) if frame.source.is_some() => "panic",
        (None, 0) => "a call of nothing",
        (None, _) => "a function without a name",
    }
}

fn thread_name(thread: &Thread) -> String {
    match (&thread.name, thread.id) {
        (Some(name), Some(id)) => format!("{name} ({id})"),
        (Some(name), None) => name.clone(),
        (None, Some(id)) => format!("Thread {id}"),
        (None, None) => "Thread".into(),
    }
}

/// A call, and where it is in an open folder.
fn call(
    crash: &Crash,
    frame: &Frame,
    source: Option<(&Source, u32)>,
    key: String,
    level: usize,
) -> Line {
    let whole = function(frame);
    let mut line = Line::new(key, What::Frame, level, whole.to_owned());
    line.name = short(whole);
    line.more = place(crash, frame);
    if frame.inlined {
        line.more.push_str(", inlined");
    }
    if let Some((source, at)) = source {
        line.go = Some((source.path.clone(), at));
        line.doubt = source.newer;
        if source.newer {
            line.more.push_str(", changed since");
        }
    }
    line
}

/// Where a call is in an open folder.
fn here<'a>(read: &'a Read, frame: &Frame) -> Option<(&'a Source, u32)> {
    let (name, line) = frame.source.as_ref()?;
    Some((read.sources.get(name)?, *line))
}

impl CrashLabModel {
    /// Bring the list up to date. Nothing is done while nothing changed.
    pub fn view(&mut self, read: &Read) {
        let of = (
            Arc::as_ptr(&read.crash) as usize,
            self.only_here,
            self.turns,
        );
        if self.of == Some(of) {
            return;
        }
        if self.of.is_some_and(|o| o.0 != of.0) {
            self.turned.clear();
        }
        let crash = &read.crash;
        let mut frames = crash.threads.iter().flat_map(|t| &t.frames);
        let fold = self.only_here && frames.any(|f| here(read, f).is_some());
        let mut out = Vec::new();
        for (n, thread) in crash.threads.iter().enumerate() {
            let key = format!("thread {n}");
            // The first one ended the program.
            let expanded = (n == 0) != self.turned.contains(&key);
            let first = (thread.frames.iter().find(|f| here(read, f).is_some()))
                .filter(|_| fold)
                .or(thread.frames.first());
            let mut line = Line::new(key.clone(), What::Thread, 1, thread_name(thread));
            line.more = first.map_or_else(String::new, |f| short(function(f)));
            line.expanded = Some(expanded);
            out.push(line);
            if expanded {
                self.stack(read, thread, &key, fold, &mut out);
            }
        }
        if !crash.modules.is_empty() {
            let n = crash.modules.len();
            let name = match n {
                1 => "1 program or library".to_owned(),
                n => format!("{n} programs and libraries"),
            };
            let mut line = Line::new("modules".into(), What::Modules, 1, name);
            let expanded = self.turned.contains(&line.key);
            line.expanded = Some(expanded);
            out.push(line);
            for (n, m) in crash.modules.iter().enumerate().filter(|_| expanded) {
                let name = last(&m.path).to_owned();
                let mut line = Line::new(format!("module {n}"), What::Module, 2, name);
                line.whole = match &m.build {
                    Some(id) => format!("{}, build {id}", m.path),
                    None => m.path.clone(),
                };
                line.more = state(m).to_owned();
                line.doubt = !matches!(m.state, State::NotNeeded | State::Used | State::NoLines);
                out.push(line);
            }
        }
        if out.len() > MAX_LINES {
            out.truncate(MAX_LINES);
            let text = "There is more than is listed.".to_owned();
            out.push(Line::new("more".into(), What::End, 1, text));
        }
        self.lines = out;
        self.of = Some(of);
    }

    fn stack(&self, read: &Read, thread: &Thread, key: &str, fold: bool, out: &mut Vec<Line>) {
        let crash = &read.crash;
        let mut at = 0;
        while let Some(frame) = thread.frames.get(at) {
            let source = here(read, frame);
            if !fold || source.is_some() {
                out.push(call(crash, frame, source, format!("{key}/{at}"), 2));
                at += 1;
                continue;
            }
            let rest = &thread.frames[at..];
            let n = rest.iter().take_while(|f| here(read, f).is_none()).count();
            let s = if n == 1 { "" } else { "s" };
            let name = format!("{n} call{s} outside the open folders");
            let mut line = Line::new(format!("{key}/from {at}"), What::Elsewhere, 2, name);
            let open = self.turned.contains(&line.key);
            line.expanded = Some(open);
            out.push(line);
            if open {
                let all = rest.iter().take(n).enumerate();
                out.extend(all.map(|(i, f)| call(crash, f, None, format!("{key}/{}", at + i), 3)));
            }
            at += n;
        }
        if let Some(text) = end(crash, thread) {
            let mut line = Line::new(format!("{key}/end"), What::End, 2, text);
            line.doubt = true;
            out.push(line);
        }
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Open a line or close it.
    pub fn toggle(&mut self, line: &Line) {
        if line.expanded.is_some() {
            if !self.turned.remove(&line.key) {
                self.turned.insert(line.key.clone());
            }
            self.turns += 1;
        }
    }

    /// Let everything go: the crash is closed.
    pub fn clear(&mut self) {
        *self = Self {
            only_here: self.only_here,
            ..Self::default()
        };
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// A path as it may be passed on: within its open folder, or only its name.
fn passed(read: &Read, roots: &[&Path], name: &str) -> String {
    let found = read.sources.get(name).and_then(|s| {
        let rel = roots.iter().find_map(|r| s.path.strip_prefix(r).ok())?;
        let parts = rel.components().map(|c| c.as_os_str().to_string_lossy());
        Some(parts.collect::<Vec<_>>().join("/"))
    });
    found.unwrap_or_else(|| last(name).to_owned())
}

/// The crash as text to pass on. It has no memory, no addresses of memory,
/// no path of this computer, and not what a panic said, which can hold
/// anything.
pub fn report(read: &Read, roots: &[&Path]) -> String {
    use std::fmt::Write as _;
    let crash = &read.crash;
    let mut out = String::new();
    let what = match (&crash.cause, crash.kind) {
        (_, Kind::Report) => "a panic (what it said is left out)",
        (Some(cause), _) => &cause.name,
        (None, _) => "not recorded",
    };
    let _ = writeln!(out, "Crash: {what}");
    if !crash.program.is_empty() {
        let _ = writeln!(out, "Program: {}", crash.program);
    }
    for (n, thread) in crash.threads.iter().enumerate() {
        let name = thread.name.as_deref().unwrap_or("no name");
        let _ = writeln!(out, "\nThread {} ({name})", n + 1);
        for (n, f) in thread.frames.iter().enumerate() {
            let place = match (&f.source, f.module) {
                (Some((path, line)), _) => format!("{}:{line}", passed(read, roots, path)),
                (None, Some(_)) => place(crash, f),
                (None, None) => String::new(),
            };
            let inlined = if f.inlined { " (inlined)" } else { "" };
            let _ = writeln!(out, "  {n}: {}{inlined}  {place}", function(f));
        }
        if let Some(text) = end(crash, thread) {
            let _ = writeln!(out, "  {text}");
        }
    }
    let used: Vec<&Module> = (crash.modules.iter())
        .filter(|m| m.state != State::NotNeeded)
        .collect();
    if !used.is_empty() {
        out.push_str("\nPrograms and libraries\n");
    }
    for m in used {
        let build = m.build.as_deref().unwrap_or("not recorded");
        let _ = writeln!(out, "  {}  build {build}  {}", last(&m.path), state(m));
    }
    out
}
