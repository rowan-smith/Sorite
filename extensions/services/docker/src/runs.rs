//! What a run configuration starts (DS-015): a container of an image, one
//! of an image that is built first, or a Compose project.
//!
//! Everything a run creates carries its mark: a label on containers and
//! networks, and a name of its own for an image. Exactly that is removed
//! when the run ends. What was there before is never stopped or removed.
//!
//! The command itself is `docker container run`, which the task runner
//! runs and stops. Variables are named in it and never written out: their
//! values are only in its environment.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_contracts::services::{ConnectionContext, ExecRequest, OperationSink, RunBegun};
use ide_contracts::{
    CallContext, ContractError, NodeId, OperationEnd, ProgramCall, RunPlan, RunRequest,
    service_line,
};

use crate::build::{self, Outputs};
use crate::compose;
use crate::hash::{Hash, hex};
use crate::images;
use crate::inspect::{self, Container, Mount};
use crate::registry;
use crate::tree::{self, Target};
use crate::work::completed;

/// The label with the mark of the run something was created for.
pub const MARK_LABEL: &str = "dev.sorite.run";
/// Longest question, which the host cuts at 256.
const MAX_WORDS: usize = 250;
/// Where the workspace folder is inside, when nobody said.
const INSIDE: &str = "/work";
/// Most ports and mounts.
const MAX_LINES: usize = 64;

fn unavailable(reason: impl Into<String>) -> ContractError {
    ContractError::Unavailable {
        reason: reason.into(),
    }
}

/// The name of the image that is built for a run.
pub fn image_of(mark: &str) -> String {
    format!("sorite-run:{mark}")
}

/// The question about a run: what it does, and what more it can do.
pub fn words(what: String, more: Option<String>) -> String {
    let Some(more) = more else {
        return what;
    };
    let all = format!("{what}. {more}");
    if all.len() <= MAX_WORDS {
        return all;
    }
    format!("{what}. It can do more on this computer than others, as said above")
}

/// A path of the configuration, which stays inside its folder whatever
/// links there are.
pub fn in_folder(request: &RunRequest, path: &str) -> Result<PathBuf, ContractError> {
    let full = if path == "." {
        request.folder.clone()
    } else {
        request.folder.join(path)
    };
    let real = std::fs::canonicalize(&full)
        .map_err(|_| unavailable(format!("there is no `{path}` in the folder")))?;
    let folder = std::fs::canonicalize(&request.folder).map_err(|_| ContractError::Stale)?;
    if real.starts_with(folder) {
        Ok(full)
    } else {
        Err(unavailable(format!("`{path}` leads out of the folder")))
    }
}

/// A container as a configuration describes it.
#[derive(Debug, Default)]
struct Wanted {
    options: Vec<String>,
    command: Vec<String>,
    /// For what it can do outside itself.
    reach: Container,
    lines: Vec<String>,
    /// Folders inside and the ones they are here.
    folders: Vec<(String, PathBuf)>,
}

/// The parts of one mount go into one argument, with commas between them.
fn part(text: &str) -> Result<&str, ContractError> {
    if text.contains([',', '"', '\n']) {
        return Err(unavailable(format!(
            "Docker cannot be told of `{text}`: it has a comma or a quotation mark"
        )));
    }
    Ok(text)
}

/// A folder inside a container.
fn inside(text: &str) -> Result<&str, ContractError> {
    let sound = text.starts_with('/') && text.len() > 1 && !text.split('/').any(|p| p == "..");
    if sound {
        part(text)
    } else {
        Err(unavailable(format!(
            "`{text}` is no folder inside a container, such as /data"
        )))
    }
}

/// `[address:]port:port[/udp]`, or only the port inside.
fn port(line: &str) -> Result<(String, Option<String>), ContractError> {
    let wrong = || {
        unavailable(format!(
            "`{line}` is no port. Write one as 8080:80, the one of this computer first"
        ))
    };
    let (ports, protocol) = line.rsplit_once('/').unwrap_or((line, "tcp"));
    let number = |t: &str| t.parse::<u16>().is_ok_and(|n| n > 0);
    if !matches!(protocol, "tcp" | "udp" | "sctp") {
        return Err(wrong());
    }
    let (here, there) = ports.rsplit_once(':').unwrap_or(("", ports));
    let (address, here) = here.rsplit_once(':').unwrap_or(("127.0.0.1", here));
    let bare = address.trim_start_matches('[').trim_end_matches(']');
    let at: std::net::IpAddr = bare.parse().map_err(|_| wrong())?;
    if !number(there) || !(here.is_empty() || number(here)) {
        return Err(wrong());
    }
    let open = (!at.is_loopback()).then(|| {
        let which = if here.is_empty() { "a free port" } else { here };
        format!("answers other computers at {address}, {which}")
    });
    Ok((
        format!("--publish={address}:{here}:{there}/{protocol}"),
        open,
    ))
}

impl Wanted {
    fn mount(&mut self, source: &Path, at: &str, changes: bool) -> Result<(), ContractError> {
        let here = source
            .to_str()
            .ok_or_else(|| unavailable("its folder has a name Sorite cannot hand on"))?;
        self.options.push(format!(
            "--mount=type=bind,source={},target={at}{}",
            part(here)?,
            if changes { "" } else { ",readonly" }
        ));
        self.reach.mounts.push(Mount {
            r#type: "bind".into(),
            source: here.to_owned(),
            destination: at.to_owned(),
            rw: changes,
            ..Mount::default()
        });
        self.folders.push((at.to_owned(), source.to_path_buf()));
        Ok(())
    }

    /// `source:/inside[:ro]`, where the source is a volume, a path that
    /// starts with `.` in the folder, or any full path.
    fn mount_line(&mut self, request: &RunRequest, line: &str) -> Result<(), ContractError> {
        let (rest, changes) = match line.strip_suffix(":ro") {
            Some(rest) => (rest, false),
            None => (line.strip_suffix(":rw").unwrap_or(line), true),
        };
        let at = rest.rfind(":/").filter(|at| *at > 0).ok_or_else(|| {
            unavailable(format!(
                "`{line}` is no mount. Write one as data:/var/lib/data or ./web:/srv:ro"
            ))
        })?;
        let (source, target) = (&rest[..at], inside(&rest[at + 1..])?);
        let path = Path::new(source);
        let in_it = source
            .strip_prefix("./")
            .or_else(|| source.strip_prefix(".\\"));
        if source == "." || in_it.is_some() {
            let path = in_it.unwrap_or_default().trim_start_matches(['/', '\\']);
            let path = in_folder(request, if path.is_empty() { "." } else { path })?;
            return self.mount(&path, target, changes);
        }
        if path.is_absolute() {
            return self.mount(path, target, changes);
        }
        let name = source.starts_with(|c: char| c.is_ascii_alphanumeric())
            && source
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
        if !name {
            return Err(unavailable(format!(
                "`{source}` is no volume and no path. A path of the folder starts with ./"
            )));
        }
        self.options.push(format!(
            "--mount=type=volume,source={source},target={target}{}",
            if changes { "" } else { ",readonly" }
        ));
        self.reach.mounts.push(Mount {
            r#type: "volume".into(),
            name: source.to_owned(),
            destination: target.to_owned(),
            rw: changes,
            ..Mount::default()
        });
        Ok(())
    }

    fn of(to: &ConnectionContext, request: &RunRequest) -> Result<Self, ContractError> {
        let mut out = Self::default();
        let one = |key: &str| {
            let value = request.settings.get(key)?.trim();
            (!value.is_empty()).then_some(value)
        };
        let lines = |key: &str| -> Result<Vec<&str>, ContractError> {
            let all: Vec<&str> = one(key)
                .unwrap_or_default()
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            if all.len() > MAX_LINES {
                return Err(ContractError::limit("the lines of a setting"));
            }
            Ok(all)
        };
        out.options
            .push(format!("--label={MARK_LABEL}={}", request.mark));
        let at = inside(one("inside").unwrap_or(INSIDE))?;
        let shared = match one("folder") {
            Some("read") => Some(false),
            Some("change") => Some(true),
            _ => None,
        };
        if let Some(changes) = shared {
            out.mount(&request.folder, at, changes)?;
        }
        for line in lines("mounts")? {
            out.mount_line(request, line)?;
        }
        out.volumes(to)?;
        for line in lines("ports")? {
            let (option, open) = port(line)?;
            out.options.push(option);
            out.lines.push(format!("Port {line}"));
            out.lines.extend(open.map(|o| format!("It {o}")));
        }
        if let Some(network) = one("network") {
            if network.contains(':') || network.starts_with('-') {
                return Err(unavailable(format!("`{network}` is no name of a network")));
            }
            out.options.push(format!("--network={network}"));
            network.clone_into(&mut out.reach.host_config.network_mode);
        }
        match (one("workdir"), shared) {
            (Some(folder), _) => out.options.push(format!("--workdir={}", inside(folder)?)),
            (None, Some(_)) => out.options.push(format!("--workdir={at}")),
            (None, None) => {}
        }
        if let Some(user) = one("user") {
            let sound = user
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-:".contains(c));
            if !sound || user.starts_with('-') {
                return Err(unavailable(format!("`{user}` is no user")));
            }
            out.options.push(format!("--user={user}"));
        }
        // Only the names: Docker takes the values from its environment.
        out.options
            .extend(request.variables.iter().map(|v| format!("--env={v}")));
        // Every line is one argument, as it is.
        let command = request.settings.get("command").map_or("", String::as_str);
        out.command = command
            .trim_end_matches('\n')
            .lines()
            .map(str::to_owned)
            .collect();
        Ok(out)
    }

    /// What the volumes really are, and those that are not there yet.
    fn volumes(&mut self, to: &ConnectionContext) -> Result<(), ContractError> {
        let mut names: Vec<String> = self
            .reach
            .mounts
            .iter()
            .filter(|m| m.r#type == "volume")
            .map(|m| m.name.clone())
            .collect();
        names.sort_unstable();
        names.dedup();
        if names.is_empty() {
            return Ok(());
        }
        let there = inspect::volumes_there(to, &names)?;
        for mount in &mut self.reach.mounts {
            if let Some(v) = there.iter().find(|v| v.name == mount.name) {
                mount.driver.clone_from(&v.driver);
                mount.device = v.clone().device().map(|(_, d)| d).unwrap_or_default();
            }
        }
        for name in names {
            let made = there.iter().any(|v| v.name == name);
            self.lines.push(format!(
                "Volume {name}: {}, and stays when this ends",
                if made { "used" } else { "created" }
            ));
        }
        Ok(())
    }

    fn call(&self, image: &str) -> ProgramCall {
        let mut args = self.options.clone();
        args.push("--".into());
        args.push(image.to_owned());
        args.extend(self.command.iter().cloned());
        ProgramCall::new("run", args)
    }
}

/// The parts of a run of one container.
struct Planned {
    wanted: Wanted,
    image: String,
    begins: Option<String>,
    lines: Vec<String>,
    terms: Vec<String>,
    what: String,
}

fn planned(to: &ConnectionContext, request: &RunRequest) -> Result<Planned, ContractError> {
    let wanted = Wanted::of(to, request)?;
    if request.run == "dockerfile" {
        let build = build::for_run(to, request)?;
        return Ok(Planned {
            wanted,
            image: image_of(&request.mark),
            begins: Some(build.key),
            lines: build.lines,
            terms: build.terms,
            what: format!(
                "This builds an image from {}, which runs what its Dockerfile says, and runs a \
                 container of it on the engine",
                build.from
            ),
        });
    }
    let name = request.settings.get("image").map_or("", String::as_str);
    let image = registry::image_name(name)?.to_owned();
    let there = images::find(to, &image)?;
    let host = registry::of_image(&image);
    let mut lines = vec![match &there {
        Some(i) => format!("Image {image}: {}, which is there", tree::short(&i.id)),
        None => format!("Image {image}: downloaded from {host}"),
    }];
    if there.is_none() {
        lines.extend(registry::sign_in(to, &host).map(|s| s.told()));
    }
    let mut hash = Hash::default();
    for part in std::iter::once(&image).chain(&lines) {
        hash.add(part.as_bytes());
    }
    Ok(Planned {
        what: format!("This runs a container of {image} on the engine, with what is in it"),
        begins: there.is_none().then(|| hex(&hash.end())),
        terms: vec![image.clone()],
        wanted,
        image,
        lines,
    })
}

/// How a run configuration starts.
pub fn plan(to: &ConnectionContext, request: &RunRequest) -> Result<RunPlan, ContractError> {
    if request.run == "compose" {
        return compose::plan_run(to, request);
    }
    let Planned {
        wanted,
        image,
        begins,
        mut lines,
        mut terms,
        what,
    } = planned(to, request)?;
    let mut able = wanted.reach.reach();
    lines.extend(wanted.lines.iter().cloned());
    for line in &wanted.lines {
        if let Some(open) = line.strip_prefix("It ") {
            able.push(open.to_owned());
        }
    }
    let able = able.join(", ");
    if !able.is_empty() {
        lines.push(format!("The container {able}"));
    }
    lines.push(if begins.is_some() && request.run == "dockerfile" {
        "When it ends, the container and the image are removed, with what was written inside".into()
    } else {
        "When it ends, the container is removed, with what was written inside it".into()
    });
    terms.push(able.clone());
    let mut hash = Hash::default();
    for part in &terms {
        hash.add(part.as_bytes());
    }
    let more = (!able.is_empty()).then(|| format!("It {able}."));
    Ok(RunPlan {
        elevated: Some(words(what, more)),
        terms: Some(hex(&hash.end())),
        changes: lines,
        begins,
        folders: wanted.folders.clone(),
        ..RunPlan::new(wanted.call(&image))
    })
}

/// Do what comes before the command: download, build or start.
pub fn begin(
    cx: &CallContext,
    to: &ConnectionContext,
    request: &RunRequest,
    outputs: &Arc<Outputs>,
    progress: &OperationSink,
) -> Result<RunBegun, ContractError> {
    if request.run == "compose" {
        return compose::begin_run(cx, to, request, progress);
    }
    let end = if request.run == "dockerfile" {
        build::begin_run(cx, to, request, outputs, progress)?
    } else {
        let Planned { image, begins, .. } = planned(to, request)?;
        if begins.is_none() || begins.as_deref() != to.agreed.as_deref() {
            return Err(ContractError::Stale);
        }
        images::fetch(to, &image, progress)?
    };
    Ok(RunBegun {
        end,
        about: Vec::new(),
    })
}

/// Remove what a run created. Containers are asked to stop first, so that
/// a database can finish what it is writing.
pub fn clean_up(
    to: &ConnectionContext,
    mark: &str,
    nodes: &[NodeId],
) -> Result<OperationEnd, ContractError> {
    let (mut containers, mut networks, mut images) = (Vec::new(), Vec::new(), Vec::new());
    for node in nodes {
        match Target::of(node) {
            Some(Target::Container(id)) => containers.push(id),
            Some(Target::Network(id)) => networks.push(id),
            Some(Target::Image(_, name)) if name == image_of(mark) => images.push(name),
            _ => {}
        }
    }
    let mut wrong = Vec::new();
    let mut run = |command: &str, options: &[&str], what: &[&str]| -> Result<(), ContractError> {
        if what.is_empty() {
            return Ok(());
        }
        let args = options.iter().chain(&["--"]).chain(what).copied();
        let end = to
            .program
            .run(ExecRequest::new(ProgramCall::new(command, args)))?;
        if end.code != Some(0) {
            wrong.extend(end.errors);
        }
        Ok(())
    };
    run("stop", &[], &containers)?;
    run("remove", &["--force", "--volumes"], &containers)?;
    run("network-rm", &[], &networks)?;
    run("image-rm", &[], &images)?;
    // What is gone already is said as an error too: only what is still
    // there counts.
    let left = tree::marked(to, mark)?;
    if left.is_empty() {
        return Ok(completed("Removed"));
    }
    let names: Vec<&str> = left.iter().map(|n| n.label.as_str()).collect();
    Err(ContractError::Failed {
        reason: service_line(&format!(
            "{} is still there. Docker said: {}",
            names.join(", "),
            wrong.join(" ")
        )),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The paths decide how long the question gets, and they are longest on
    /// macOS and Windows. It never leaves out that there is more.
    #[test]
    fn a_question_that_gets_too_long_says_that_there_is_more() {
        let what = || "This runs a container of shop:1 on the engine".to_owned();
        let more = |path: &str| Some(format!("It can change {path}."));
        assert_eq!(words(what(), None), what());
        assert_eq!(
            words(what(), more("/home/ana/shop")),
            format!("{}. It can change /home/ana/shop.", what())
        );
        assert_eq!(
            words(what(), more(&"/private/var/folders".repeat(12))),
            format!(
                "{}. It can do more on this computer than others, as said above",
                what()
            )
        );
    }
}
