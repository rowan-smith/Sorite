//! Discovery: expand each probe's locations, find executables, read
//! versions (metadata first; running a tool last, supervised, and never
//! a workspace binary without permission), check health, and order the
//! installations by precedence. Synchronous and bounded; the caller runs
//! it on a worker and may cancel it.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use regex::Regex;

use crate::arch::{self, Runs};
use crate::components;
use crate::host::{Host, Registry, RunLimits, RunOutcome, Runner, is_absolute};
use crate::model::{
    Diagnostic, Health, Installation, Origin, Os, OverrideScope, Problem, Snapshot, Stats,
    ToolKind, VersionSource,
};
use crate::probe::{Location, Locator, Probes, ToolProbe, VersionFrom};

/// Bounds of one discovery run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Installation folders looked at per tool (after `*` expansion).
    pub max_roots_per_tool: usize,
    /// Entries read from one folder while expanding `*`.
    pub max_entries_per_folder: usize,
    /// Installations kept in one snapshot.
    pub max_installations: usize,
    /// Programs run (version commands and locators) in one run.
    pub max_commands: usize,
    /// Programs run on top of `max_commands`, only for debug adapters:
    /// their versions decide which capabilities are verified (an adapter
    /// whose version is unknown fails closed for agents, AG-011), so many
    /// other tools on a machine must not spend the budget they need.
    pub max_adapter_commands: usize,
    pub command: RunLimits,
    /// Bytes read from one metadata file.
    pub max_metadata_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_roots_per_tool: 512,
            max_entries_per_folder: 1024,
            max_installations: 4096,
            max_commands: 16,
            max_adapter_commands: 4,
            command: RunLimits {
                timeout: Duration::from_secs(3),
                max_bytes: 64 * 1024,
            },
            max_metadata_bytes: 1024 * 1024,
        }
    }
}

/// An explicit choice of executable or installation folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Override {
    pub tool: String,
    pub scope: OverrideScope,
    pub path: PathBuf,
}

/// What discovery may do.
pub struct Options<'a> {
    pub overrides: &'a [Override],
    /// Whether an executable may be run to read its version. The caller
    /// refuses binaries inside workspace folders without execution
    /// permission.
    pub may_run: &'a (dyn Fn(&Path) -> bool + Sync),
    /// `None`: nothing is ever run.
    pub runner: Option<&'a dyn Runner>,
    pub registry: Option<&'a dyn Registry>,
    pub cancel: Option<&'a AtomicBool>,
    pub limits: Limits,
}

impl std::fmt::Debug for Options<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("overrides", &self.overrides)
            .field("runs", &self.runner.is_some())
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            overrides: &[],
            may_run: &|_| true,
            runner: None,
            registry: None,
            cancel: None,
            limits: Limits::default(),
        }
    }
}

struct Run<'a> {
    host: &'a Host,
    options: &'a Options<'a>,
    stats: Stats,
    truncated: bool,
    /// The tool being probed is a debug adapter (see
    /// [`Limits::max_adapter_commands`]).
    adapter: bool,
}

/// The installation of `tool` a quick discovery of `probes` finds on
/// `host`: folders listed and files read, nothing run, overrides first.
/// For callers that need one program before the full snapshot exists
/// (Git at startup); the snapshot remains the source of truth.
pub fn find_tool(
    probes: &Probes,
    tool: &str,
    host: &Host,
    overrides: &[Override],
) -> Option<PathBuf> {
    let options = Options {
        overrides,
        may_run: &|_| false,
        runner: None,
        ..Options::default()
    };
    let snapshot = discover(&[probes], host, &options);
    snapshot
        .of(tool)
        .iter()
        .find(|i| i.health.usable())
        .map(|i| i.executable.clone())
}

/// Discover the tools of `probes` on `host`.
pub fn discover(probes: &[&Probes], host: &Host, options: &Options<'_>) -> Snapshot {
    let started = Instant::now();
    let mut run = Run {
        host,
        options,
        stats: Stats::default(),
        truncated: false,
        adapter: false,
    };
    let mut installations: Vec<Installation> = Vec::new();
    let mut diagnostics = Vec::new();
    let mut cancelled = false;
    'sets: for set in probes {
        for (index, tool) in set.set.tools.iter().enumerate() {
            if options.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                cancelled = true;
                break 'sets;
            }
            run.adapter = tool.kind == crate::ToolKind::DebugAdapter;
            let (found, searched, mut problems) =
                run.tool(set.ecosystem(), tool, &set.patterns[index]);
            if found.is_empty() {
                diagnostics.push(Diagnostic {
                    tool: tool.id.clone(),
                    ecosystem: set.ecosystem().to_owned(),
                    problem: Problem::Missing,
                    detail: String::new(),
                    searched: searched.clone(),
                });
            }
            for i in &found {
                let (problem, detail) = match &i.health {
                    Health::Ok | Health::Confined(_) => continue,
                    Health::Broken(why) => (Problem::Broken, why.clone()),
                    Health::Inaccessible(why) => (Problem::Inaccessible, why.clone()),
                    Health::WrongArchitecture { found, host } => (
                        Problem::WrongArchitecture,
                        format!(
                            "{} is built for {}, this machine is {}",
                            i.executable.display(),
                            found
                                .iter()
                                .map(|a| a.label())
                                .collect::<Vec<_>>()
                                .join(", "),
                            host.label()
                        ),
                    ),
                };
                diagnostics.push(Diagnostic {
                    tool: tool.id.clone(),
                    ecosystem: set.ecosystem().to_owned(),
                    problem,
                    detail,
                    searched: vec![i.executable.clone()],
                });
            }
            diagnostics.append(&mut problems);
            let room = options.limits.max_installations
                - installations.len().min(options.limits.max_installations);
            if found.len() > room {
                run.truncated = true;
            }
            installations.extend(found.into_iter().take(room));
        }
    }
    installations.sort_by(|a, b| a.tool.cmp(&b.tool).then_with(|| a.precedence(b)));
    run.stats.wall = started.elapsed();
    Snapshot {
        ecosystems: probes.iter().map(|p| p.ecosystem().to_owned()).collect(),
        installations,
        diagnostics,
        stats: run.stats,
        cancelled,
        truncated: run.truncated,
    }
}

impl Run<'_> {
    /// Installations of one tool, the places searched, and override
    /// problems.
    fn tool(
        &mut self,
        ecosystem: &str,
        tool: &ToolProbe,
        patterns: &[Regex],
    ) -> (Vec<Installation>, Vec<PathBuf>, Vec<Diagnostic>) {
        let mut found: Vec<Installation> = Vec::new();
        let mut searched: Vec<PathBuf> = Vec::new();
        let mut problems = Vec::new();
        for o in self.options.overrides.iter().filter(|o| o.tool == tool.id) {
            match self.override_install(tool, o) {
                Ok((root, exe, shim)) => {
                    found.push(self.install(
                        ecosystem,
                        tool,
                        patterns,
                        root,
                        exe,
                        Origin::Override(o.scope),
                        shim,
                    ));
                }
                Err(detail) => problems.push(Diagnostic {
                    tool: tool.id.clone(),
                    ecosystem: ecosystem.to_owned(),
                    problem: Problem::InvalidOverride,
                    detail,
                    searched: vec![o.path.clone()],
                }),
            }
        }
        let mut roots_seen = 0usize;
        for location in &tool.locations {
            if !location.os.is_empty() && !location.os.contains(&self.host.os) {
                continue;
            }
            let roots = self.roots(location, &mut searched);
            for root in roots {
                if roots_seen >= self.options.limits.max_roots_per_tool {
                    self.truncated = true;
                    break;
                }
                roots_seen += 1;
                let bin = normalize(&root.join(&location.bin));
                let bins = if location.bin.contains('*') {
                    self.glob(&bin.to_string_lossy())
                } else {
                    vec![bin]
                };
                // A managed location counts only inside a completed
                // installation (its manifest is written before the
                // atomic rename that makes it appear).
                let manifest = if location.origin == Origin::Managed {
                    match managed_manifest(&root) {
                        Some(m) => Some(m),
                        None => continue,
                    }
                } else {
                    None
                };
                for bin in bins {
                    if let Some((exe, shim)) = self.find_in(&bin, tool) {
                        let mut found_one = self.install(
                            ecosystem,
                            tool,
                            patterns,
                            root.clone(),
                            exe,
                            location.origin.clone(),
                            shim || location.shim,
                        );
                        if let Some((dir, m)) = &manifest
                            && m.tool == tool.id
                        {
                            found_one.version = Some(m.version.clone());
                            found_one.version_source = Some(VersionSource::File(
                                dir.join(crate::install::store::MANIFEST),
                            ));
                        }
                        found.push(found_one);
                    }
                }
            }
        }
        if tool.path {
            // Package managers' shared command folders, whatever the
            // language: found even when a desktop launch left them off
            // `PATH`.
            for shared in SHARED_BINS {
                if !shared.os.contains(&self.host.os) {
                    continue;
                }
                let Some(dir) = expand_vars(self.host, shared.dir) else {
                    continue;
                };
                let dir = PathBuf::from(self.on_system(shared.dir, dir));
                searched.push(dir.clone());
                if let Some((exe, shim)) = self.find_in(&dir, tool) {
                    let origin = match shared.manager {
                        None => Origin::System,
                        Some(name) => Origin::PackageManager(name.to_owned()),
                    };
                    found.push(self.install(
                        ecosystem,
                        tool,
                        patterns,
                        dir.parent().unwrap_or(&dir).to_path_buf(),
                        exe,
                        origin,
                        shim || shared.shims,
                    ));
                }
            }
            let mut dirs: Vec<PathBuf> = self.host.path.clone();
            for d in &self.host.login_path {
                if !dirs.contains(d) {
                    dirs.push(d.clone());
                }
            }
            for dir in dirs {
                searched.push(dir.clone());
                if let Some((exe, shim)) = self.find_in(&dir, tool) {
                    let root = match dir.file_name() {
                        Some(n) if n == "bin" => dir.parent().unwrap_or(&dir).to_path_buf(),
                        _ => dir.clone(),
                    };
                    found.push(self.install(
                        ecosystem,
                        tool,
                        patterns,
                        root,
                        exe,
                        Origin::Path,
                        shim,
                    ));
                }
            }
        }
        // Where each folder sits on the launch PATH (then the login
        // shell's): system folders and PATH are ordered by it.
        let order: Vec<&PathBuf> = self
            .host
            .path
            .iter()
            .chain(
                self.host
                    .login_path
                    .iter()
                    .filter(|d| !self.host.path.contains(d)),
            )
            .collect();
        for i in &mut found {
            if let Some(dir) = i.executable.parent() {
                i.path_order = order
                    .iter()
                    .position(|d| d.as_path() == dir)
                    .map(|n| n as u32);
            }
        }
        // One entry per executable (after links) and version, the best
        // origin kept. Several versions behind one executable (the .NET
        // host and its SDKs) stay; a copy without a version goes.
        found.sort_by(|a, b| a.precedence(b));
        let mut kept: Vec<(PathBuf, Option<String>)> = Vec::new();
        found.retain(|i| {
            let key = canonical(&i.executable);
            let duplicate = kept
                .iter()
                .any(|(k, v)| *k == key && (*v == i.version || i.version.is_none()));
            if !duplicate {
                kept.push((key, i.version.clone()));
            }
            !duplicate
        });
        searched.dedup();
        (found, searched, problems)
    }

    fn override_install(
        &mut self,
        tool: &ToolProbe,
        o: &Override,
    ) -> Result<(PathBuf, PathBuf, bool), String> {
        if !is_absolute(self.host.os, &o.path) {
            return Err(format!("{} is not an absolute path", o.path.display()));
        }
        let meta = std::fs::metadata(&o.path)
            .map_err(|e| format!("{}: {}", o.path.display(), io_reason(&e)))?;
        if meta.is_file() {
            let dir = o.path.parent().unwrap_or(Path::new("/"));
            let root = if dir.file_name().is_some_and(|n| n == "bin") {
                dir.parent().unwrap_or(dir)
            } else {
                dir
            };
            return Ok((root.to_path_buf(), o.path.clone(), false));
        }
        for bin in [o.path.clone(), o.path.join("bin")] {
            if let Some((exe, shim)) = self.find_in(&bin, tool) {
                return Ok((o.path.clone(), exe, shim));
            }
        }
        Err(format!(
            "{} contains no {}",
            o.path.display(),
            tool.executables.join(" or ")
        ))
    }

    /// The concrete roots of a location.
    /// A literal system path (written `/…` in the probe, not reached
    /// through `~` or a variable) under the host's system root.
    fn on_system(&self, pattern: &str, expanded: String) -> String {
        match &self.host.system_root {
            Some(root) if pattern.starts_with('/') => {
                root.join(&expanded[1..]).to_string_lossy().into_owned()
            }
            _ => expanded,
        }
    }

    fn roots(&mut self, location: &Location, searched: &mut Vec<PathBuf>) -> Vec<PathBuf> {
        let mut out = Vec::new();
        match &location.locator {
            None => {
                let managed = format!("${}/", crate::install::MANAGED_VAR);
                let former = format!("${}/", crate::install::FORMER_VAR);
                let earlier = location.roots.iter().filter_map(|p| {
                    let rest = p.strip_prefix(&managed)?;
                    Some(format!("{former}{rest}"))
                });
                let earlier: Vec<String> = earlier.collect();
                for pattern in location.roots.iter().chain(&earlier) {
                    let Some(expanded) = expand_vars(self.host, pattern) else {
                        continue;
                    };
                    let expanded = self.on_system(pattern, expanded);
                    searched.push(PathBuf::from(&expanded));
                    out.extend(self.glob(&expanded));
                }
            }
            Some(Locator::Command { program, args }) => {
                let Some(expanded) = expand_vars(self.host, program) else {
                    return out;
                };
                let program = PathBuf::from(self.on_system(program, expanded));
                searched.push(program.clone());
                if !is_absolute(self.host.os, &program) || !program.is_file() {
                    return out;
                }
                if let Some(text) = self.run_program(&program, args) {
                    out.extend(
                        text.lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .map(PathBuf::from)
                            .filter(|p| is_absolute(self.host.os, p) && p.is_dir())
                            .take(16),
                    );
                }
            }
            Some(Locator::Registry { key, value }) => {
                let Some(registry) = self
                    .options
                    .registry
                    .filter(|_| self.host.os == Os::Windows)
                else {
                    return out;
                };
                searched.push(PathBuf::from(format!("registry {key}")));
                let keys: Vec<String> = match key.split_once("\\*") {
                    Some((base, rest)) => registry
                        .subkeys(base)
                        .into_iter()
                        .take(64)
                        .map(|sub| format!("{base}\\{sub}{rest}"))
                        .collect(),
                    None => vec![key.clone()],
                };
                out.extend(
                    keys.iter()
                        .filter_map(|k| registry.value(k, value))
                        .map(|v| PathBuf::from(v.trim_end_matches(['\\', '/'])))
                        .filter(|p| is_absolute(self.host.os, p)),
                );
            }
        }
        out
    }

    /// Expand `*` components (bounded).
    fn glob(&mut self, pattern: &str) -> Vec<PathBuf> {
        // This process's own paths use `\` on Windows, whatever machine
        // is described.
        let windows_paths = self.host.os == Os::Windows || cfg!(windows);
        let separators: &[char] = if windows_paths { &['/', '\\'] } else { &['/'] };
        let mut current: Vec<PathBuf> = vec![PathBuf::new()];
        let mut first = true;
        for part in pattern.split(separators) {
            if first {
                first = false;
                // Leading "" (Unix root) or "C:".
                current = vec![if part.is_empty() {
                    PathBuf::from("/")
                } else if windows_paths && part.ends_with(':') {
                    PathBuf::from(format!("{part}\\"))
                } else {
                    PathBuf::from(part)
                }];
                continue;
            }
            if part.is_empty() || part == "." {
                continue;
            }
            if !part.contains('*') {
                current.iter_mut().for_each(|p| p.push(part));
                continue;
            }
            let mut next = Vec::new();
            for dir in &current {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    continue;
                };
                self.stats.folders_read += 1;
                let mut names: Vec<String> = entries
                    .take(self.options.limits.max_entries_per_folder)
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink()))
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|n| wildcard(part, n))
                    .collect();
                names.sort();
                for name in names {
                    next.push(dir.join(name));
                    if next.len() >= self.options.limits.max_roots_per_tool {
                        self.truncated = true;
                        break;
                    }
                }
            }
            current = next;
        }
        current.retain(|p| p.is_dir());
        current
    }

    /// The first executable of `tool` in `dir`, and whether it is a shim.
    fn find_in(&mut self, dir: &Path, tool: &ToolProbe) -> Option<(PathBuf, bool)> {
        for name in &tool.executables {
            for (file, shim) in self.host.executable_names(name) {
                let path = dir.join(&file);
                if path.is_file() || std::fs::symlink_metadata(&path).is_ok() {
                    return Some((path, shim));
                }
            }
        }
        if tool.versioned_names {
            let entries = std::fs::read_dir(dir).ok()?;
            self.stats.folders_read += 1;
            let mut best: Option<(u32, PathBuf)> = None;
            for entry in entries
                .take(self.options.limits.max_entries_per_folder)
                .flatten()
            {
                let file = entry.file_name().to_string_lossy().into_owned();
                let stem = file.strip_suffix(".exe").unwrap_or(&file);
                for name in &tool.executables {
                    if let Some(major) = stem
                        .strip_prefix(name.as_str())
                        .and_then(|r| r.strip_prefix('-'))
                        .and_then(|m| m.parse::<u32>().ok())
                        && best.as_ref().is_none_or(|(b, _)| major > *b)
                    {
                        best = Some((major, entry.path()));
                    }
                }
            }
            return best.map(|(_, p)| (p, false));
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn install(
        &mut self,
        ecosystem: &str,
        tool: &ToolProbe,
        patterns: &[Regex],
        root: PathBuf,
        executable: PathBuf,
        origin: Origin,
        shim: bool,
    ) -> Installation {
        let (archs, mut health) = match arch::of_file(&executable) {
            Ok(archs) => (archs.unwrap_or_default(), health_of(&executable)),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                (Vec::new(), Health::Inaccessible(io_reason(&e)))
            }
            Err(e)
                if std::fs::symlink_metadata(&executable).is_ok()
                    && e.kind() == std::io::ErrorKind::NotFound =>
            {
                (Vec::new(), Health::Broken("the link points nowhere".into()))
            }
            Err(e) => (Vec::new(), Health::Broken(io_reason(&e))),
        };
        if health == Health::Ok
            && let Some(host) = self.host.arch
            && arch::runs_on(&archs, host, self.host.os) == Runs::No
        {
            health = Health::WrongArchitecture {
                found: archs.clone(),
                host,
            };
        }
        let (version, version_source, version_note) =
            self.version(tool, patterns, &root, &executable, shim, health.usable());
        // It ran, only to fail at telling its version (a launcher without
        // what it launches): it will not do more. Not being started says
        // less, for that can pass.
        if version.is_none()
            && health.usable()
            && let Some(why) = version_note.as_ref().filter(|n| {
                let own = executable.file_name().unwrap_or_default().to_string_lossy();
                **n == format!("`{own}` {EXITED_BADLY}")
            })
        {
            health = Health::Broken(why.clone());
        }
        let mut found = Installation {
            tool: tool.id.clone(),
            ecosystem: ecosystem.to_owned(),
            kind: tool.kind,
            version,
            version_source,
            version_note,
            archs,
            root,
            executable,
            origin,
            health,
            shim,
            path_order: None,
            host: tool.host.clone(),
            components: Vec::new(),
        };
        // A launcher's folder holds none of what it forwards to.
        if found.health.usable() && !shim {
            found.components = components::check(&tool.components, &found, self.host);
        }
        found
    }

    fn version(
        &mut self,
        tool: &ToolProbe,
        patterns: &[Regex],
        root: &Path,
        executable: &Path,
        shim: bool,
        usable: bool,
    ) -> (Option<String>, Option<VersionSource>, Option<String>) {
        let mut note = None;
        for (rule, re) in tool.versions.iter().zip(patterns) {
            let capture = |text: &str| {
                re.captures(text)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().trim().chars().take(64).collect::<String>())
                    .filter(|v| !v.is_empty())
            };
            match rule.from {
                VersionFrom::File => {
                    let file = root.join(rule.file.as_deref().unwrap_or_default());
                    if let Some(text) = self.read_bounded(&file)
                        && let Some(v) = capture(&text)
                    {
                        return (Some(v), Some(VersionSource::File(file)), None);
                    }
                }
                VersionFrom::Path => {
                    // The installation folder, else the executable's path.
                    for path in [root, executable] {
                        let text = path.to_string_lossy().replace('\\', "/");
                        if let Some(v) = capture(&text) {
                            // A command rule that failed first says why.
                            return (Some(v), Some(VersionSource::Path), note);
                        }
                    }
                }
                VersionFrom::Command => {
                    if shim {
                        // A launcher may install or switch versions when run.
                        note = Some("not run: it is a launcher".into());
                        continue;
                    }
                    if !usable {
                        continue;
                    }
                    if !(self.options.may_run)(executable) {
                        note = Some("not run: its folder has no execution permission".into());
                        continue;
                    }
                    let program = match &rule.program {
                        None => executable.to_path_buf(),
                        Some(name) => match sibling(executable, name) {
                            Some(p) => p,
                            None => {
                                note = Some(format!("not run: no `{name}` beside it"));
                                continue;
                            }
                        },
                    };
                    if program != executable && !(self.options.may_run)(&program) {
                        note = Some("not run: its folder has no execution permission".into());
                        continue;
                    }
                    let shown = program
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    match self.run_program_why(&program, &rule.args) {
                        Ok(text) => match capture(&text) {
                            Some(v) => return (Some(v), Some(VersionSource::Command), None),
                            None => {
                                let first: String =
                                    text.lines().next().unwrap_or("").chars().take(80).collect();
                                note = Some(format!("`{shown}` printed no version: {first:?}"));
                            }
                        },
                        Err(why) => note = Some(format!("`{shown}` {why}")),
                    }
                }
            }
        }
        (None, None, note)
    }

    fn run_program(&mut self, program: &Path, args: &[String]) -> Option<String> {
        self.run_program_why(program, args).ok()
    }

    /// The program's output, or why there is none.
    fn run_program_why(&mut self, program: &Path, args: &[String]) -> Result<String, String> {
        let runner = self.options.runner.ok_or("was not run")?;
        let limits = &self.options.limits;
        let budget = limits.max_commands
            + if self.adapter {
                limits.max_adapter_commands
            } else {
                0
            };
        if self.stats.spawned >= budget {
            return Err("was not run: this discovery's command budget is spent".into());
        }
        if !(self.options.may_run)(program) {
            return Err("was not run: its folder has no execution permission".into());
        }
        self.stats.spawned += 1;
        match runner.run(program, args, self.options.limits.command) {
            RunOutcome::Done {
                success: true,
                stdout,
            } => Ok(String::from_utf8_lossy(&stdout).into_owned()),
            RunOutcome::Done { success: false, .. } => Err(EXITED_BADLY.into()),
            RunOutcome::TimedOut => Err(format!(
                "timed out after {} s",
                self.options.limits.command.timeout.as_secs_f32()
            )),
            RunOutcome::TooLarge => Err("printed too much".into()),
            RunOutcome::Failed(why) => Err(format!("could not start: {why}")),
        }
    }

    fn read_bounded(&mut self, file: &Path) -> Option<String> {
        let handle = std::fs::File::open(file).ok()?;
        self.stats.files_read += 1;
        let mut bytes = Vec::new();
        handle
            .take(self.options.limits.max_metadata_bytes)
            .read_to_end(&mut bytes)
            .ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// The manifest of the managed installation `root` is in (the root or
/// one of its four nearest ancestors).
fn managed_manifest(root: &Path) -> Option<(PathBuf, crate::install::store::Manifest)> {
    root.ancestors()
        .take(5)
        .find_map(|dir| crate::install::store::Manifest::read(dir).map(|m| (dir.to_path_buf(), m)))
}

/// How a program that ran and failed is described.
const EXITED_BADLY: &str = "exited with an error";

fn health_of(executable: &Path) -> Health {
    let Ok(meta) = std::fs::metadata(executable) else {
        return Health::Broken("the link points nowhere".into());
    };
    if !meta.is_file() {
        return Health::Broken("not a file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return Health::Broken("not executable".into());
        }
    }
    let text = executable.to_string_lossy().replace('\\', "/");
    if text.starts_with("/snap/") {
        return Health::Confined("Snap: it may not see every file".into());
    }
    if text.contains("/flatpak/exports/") {
        return Health::Confined("Flatpak: it may not see every file".into());
    }
    Health::Ok
}

fn io_reason(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "does not exist".into(),
        std::io::ErrorKind::PermissionDenied => "permission denied".into(),
        _ => e.to_string(),
    }
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Lexical `..` and `.` removal.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A folder where a package manager (or the system) puts the commands it
/// installs for every language.
struct SharedBin {
    /// `None`: the operating system's own folder (apt, dnf and pacman
    /// install there).
    manager: Option<&'static str>,
    dir: &'static str,
    os: &'static [Os],
    /// Its entries forward to the real installation.
    shims: bool,
}

const UNIX: &[Os] = &[Os::Linux, Os::Macos];
const LINUX: &[Os] = &[Os::Linux];
const MACOS: &[Os] = &[Os::Macos];
const WINDOWS: &[Os] = &[Os::Windows];

const fn shared(
    manager: Option<&'static str>,
    dir: &'static str,
    os: &'static [Os],
    shims: bool,
) -> SharedBin {
    SharedBin {
        manager,
        dir,
        os,
        shims,
    }
}

/// Searched, for every tool that may be on `PATH`, before `PATH` itself.
const SHARED_BINS: &[SharedBin] = &[
    shared(Some("homebrew"), "/opt/homebrew/bin", MACOS, false),
    shared(Some("homebrew"), "/usr/local/bin", MACOS, false),
    shared(
        Some("homebrew"),
        "/home/linuxbrew/.linuxbrew/bin",
        LINUX,
        false,
    ),
    shared(Some("homebrew"), "~/.linuxbrew/bin", LINUX, false),
    shared(Some("macports"), "/opt/local/bin", MACOS, false),
    shared(Some("nix"), "~/.nix-profile/bin", UNIX, false),
    shared(
        Some("nix"),
        "/nix/var/nix/profiles/default/bin",
        UNIX,
        false,
    ),
    shared(Some("snap"), "/snap/bin", LINUX, false),
    shared(
        Some("flatpak"),
        "/var/lib/flatpak/exports/bin",
        LINUX,
        false,
    ),
    shared(
        Some("flatpak"),
        "~/.local/share/flatpak/exports/bin",
        LINUX,
        false,
    ),
    shared(None, "/usr/local/bin", LINUX, false),
    shared(None, "/usr/bin", UNIX, false),
    shared(Some("scoop"), "$SCOOP/shims", WINDOWS, true),
    shared(Some("scoop"), "~/scoop/shims", WINDOWS, true),
    shared(Some("scoop"), "$SCOOP_GLOBAL/shims", WINDOWS, true),
    shared(Some("scoop"), "$ProgramData/scoop/shims", WINDOWS, true),
    shared(Some("chocolatey"), "$ChocolateyInstall/bin", WINDOWS, true),
    shared(
        Some("chocolatey"),
        "$ProgramData/chocolatey/bin",
        WINDOWS,
        true,
    ),
    shared(
        Some("winget"),
        "$LOCALAPPDATA/Microsoft/WinGet/Links",
        WINDOWS,
        false,
    ),
    shared(Some("winget"), "$ProgramFiles/WinGet/Links", WINDOWS, false),
];

/// `~`, `$NAME` and `${NAME}` expanded; `None` when one is unset.
pub fn expand_vars(host: &Host, pattern: &str) -> Option<String> {
    static VAR: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let var =
        VAR.get_or_init(|| Regex::new(r"\$\{([^}]+)\}|\$([A-Za-z_][A-Za-z0-9_]*)").expect("valid"));
    let mut text = pattern.to_owned();
    if let Some(rest) = text.strip_prefix('~') {
        if !(rest.is_empty() || rest.starts_with(['/', '\\'])) {
            return None;
        }
        text = format!("{}{rest}", host.home.as_ref()?.display());
    }
    let mut missing = false;
    let out = var.replace_all(&text, |c: &regex::Captures<'_>| {
        let name = c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str());
        match host.var(name) {
            Some(v) => v.to_owned(),
            None => {
                missing = true;
                String::new()
            }
        }
    });
    (!missing).then(|| out.into_owned())
}

/// `*` matches any run of characters within one name.
pub(crate) fn wildcard(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !name.starts_with(first) || name.len() < first.len() + last.len() || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    for middle in &parts[1..parts.len() - 1] {
        match rest.find(middle) {
            Some(at) => rest = &rest[at + middle.len()..],
            None => return false,
        }
    }
    true
}

/// Ecosystems of `probes` whose languages include one of `languages`.
pub fn ecosystems_for<'a>(probes: &'a [Probes], languages: &[&str]) -> Vec<&'a Probes> {
    probes
        .iter()
        .filter(|p| {
            p.set
                .languages
                .iter()
                .any(|l| languages.contains(&l.as_str()))
        })
        .collect()
}

/// Probe sets indexed by ecosystem.
pub fn by_ecosystem(probes: &[Probes]) -> HashMap<&str, &Probes> {
    probes.iter().map(|p| (p.ecosystem(), p)).collect()
}

/// Every tool kind (for listings).
pub const KINDS: &[ToolKind] = &[
    ToolKind::Sdk,
    ToolKind::Compiler,
    ToolKind::Runtime,
    ToolKind::LanguageServer,
    ToolKind::DebugAdapter,
    ToolKind::BuildTool,
    ToolKind::PackageManager,
    ToolKind::FormatterOrLinter,
    ToolKind::Profiler,
    ToolKind::VcsClient,
    ToolKind::ServiceClient,
    ToolKind::Decompiler,
];

/// `name` beside the link-free form of `executable` (with the platform's
/// executable suffix), if it is a file there: the same installation's
/// other program (`/usr/bin/lldb-dap-18` resolves to
/// `/usr/lib/llvm-18/bin/lldb-dap`, whose sibling is `lldb`).
fn sibling(executable: &Path, name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return None;
    }
    let real = std::fs::canonicalize(executable).ok()?;
    let candidate = real
        .parent()?
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    candidate.is_file().then_some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_and_variables() {
        assert!(wildcard("*", "anything"));
        assert!(wildcard("cpython-*", "cpython-3.12.1-linux"));
        assert!(!wildcard("cpython-*", "pypy-3"));
        assert!(wildcard("*-x86_64-*", "1.80.0-x86_64-unknown"));
        assert!(!wildcard("a*a", "a"));
        let host = Host::new(
            Os::Linux,
            None,
            Some("/home/u".into()),
            [("CARGO_HOME".to_owned(), "/opt/cargo".to_owned())].into(),
        );
        assert_eq!(
            expand_vars(&host, "~/.pyenv").as_deref(),
            Some("/home/u/.pyenv")
        );
        assert_eq!(
            expand_vars(&host, "$CARGO_HOME/bin").as_deref(),
            Some("/opt/cargo/bin")
        );
        assert_eq!(
            expand_vars(&host, "${CARGO_HOME}x").as_deref(),
            Some("/opt/cargox")
        );
        assert_eq!(expand_vars(&host, "$PYENV_ROOT/versions"), None);
        assert_eq!(expand_vars(&host, "~other/x"), None);
        assert_eq!(
            normalize(Path::new("/a/sdk/8.0/../..")),
            PathBuf::from("/a")
        );
    }
}
