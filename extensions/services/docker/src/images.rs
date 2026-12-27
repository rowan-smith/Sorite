//! What a person can do with images: give them another name, send them to
//! a registry, fetch them from one and remove them. A name can move to
//! another image at any time, so everything is about the image and the
//! name the person saw, and is looked at again just before it is done.

use std::collections::BTreeMap;

use ide_contracts::services::{ConnectionContext, ExecRequest, OperationSink};
use ide_contracts::{
    ActionNeeds, CallContext, Cell, ContractError, DetailField, DetailSection, NodeId,
    OperationEnd, ProgramCall,
};
use serde::Deserialize;

use crate::hash::{Hash, hex};
use crate::inspect::{nothing, said};
use crate::registry::{self, Entry};
use crate::stores;
use crate::tree::{self, Target, short};
use crate::work::{self, Ran, completed, uncertain};

/// Layers listed of one image.
const MAX_LAYERS: usize = 200;

/// What the engine says about one image.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Image {
    pub id: String,
    #[serde(deserialize_with = "nothing")]
    pub repo_tags: Vec<String>,
    #[serde(deserialize_with = "nothing")]
    repo_digests: Vec<String>,
    architecture: String,
    variant: String,
    os: String,
    author: String,
    #[serde(deserialize_with = "nothing")]
    config: Config,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Config {
    user: String,
    working_dir: String,
    #[serde(deserialize_with = "nothing")]
    env: Vec<String>,
    #[serde(deserialize_with = "nothing")]
    entrypoint: Vec<String>,
    #[serde(deserialize_with = "nothing")]
    cmd: Vec<String>,
    #[serde(deserialize_with = "nothing")]
    exposed_ports: BTreeMap<String, serde::de::IgnoredAny>,
    #[serde(deserialize_with = "nothing")]
    volumes: BTreeMap<String, serde::de::IgnoredAny>,
    #[serde(deserialize_with = "nothing")]
    labels: BTreeMap<String, String>,
}

/// One step an image was made in, the newest first.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Step {
    created_at: String,
    created_by: String,
    comment: String,
    size: String,
}

/// The image a name or an id leads to now, when the engine has it.
pub fn find(to: &ConnectionContext, name: &str) -> Result<Option<Image>, ContractError> {
    let end = to
        .program
        .run(ExecRequest::new(ProgramCall::new("image", ["--", name])))?;
    if end.code == Some(0) {
        let all: Vec<Image> =
            serde_json::from_slice(&end.output).map_err(|_| ContractError::Unavailable {
                reason: "the installed Docker program described an image in a way Sorite cannot \
                         read"
                    .into(),
            })?;
        return Ok(all.into_iter().next());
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

/// More about an image than the list says.
pub fn detail(to: &ConnectionContext, id: &str) -> Result<Vec<DetailSection>, ContractError> {
    let Some(image) = find(to, id)? else {
        return Ok(Vec::new());
    };
    let row = |key: &str, value: String| DetailField {
        key: key.into(),
        value,
        sensitive: false,
    };
    let fields = |title: &str, rows: Vec<DetailField>| DetailSection::Fields {
        title: title.into(),
        rows: rows.into_iter().filter(|r| !r.value.is_empty()).collect(),
    };
    let c = &image.config;
    let keys = |m: &BTreeMap<String, serde::de::IgnoredAny>| {
        m.keys().map(String::as_str).collect::<Vec<_>>().join(", ")
    };
    let mut out = vec![fields(
        "What it is",
        vec![
            row("Names", image.repo_tags.join(", ")),
            row("In registries", image.repo_digests.join(", ")),
            row(
                "For",
                [&*image.os, &image.architecture, &image.variant]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            row("Made by", image.author.clone()),
        ],
    )];
    out.push(fields(
        "How it starts",
        vec![
            row("Program", c.entrypoint.join(" ")),
            row("Command", c.cmd.join(" ")),
            row("Folder", c.working_dir.clone()),
            row("User", c.user.clone()),
            row("Ports", keys(&c.exposed_ports)),
            row("Volumes", keys(&c.volumes)),
        ],
    ));
    // As with a container: a variable is where secrets are given.
    out.push(fields(
        "Environment",
        c.env
            .iter()
            .map(|line| {
                let (name, value) = line.split_once('=').unwrap_or((line, ""));
                DetailField {
                    key: name.into(),
                    value: value.into(),
                    sensitive: true,
                }
            })
            .collect(),
    ));
    out.push(fields(
        "Labels",
        c.labels.iter().map(|(k, v)| row(k, v.clone())).collect(),
    ));
    out.retain(|s| !matches!(s, DetailSection::Fields { rows, .. } if rows.is_empty()));
    out.push(layers(to, id)?);
    Ok(out)
}

fn layers(to: &ConnectionContext, id: &str) -> Result<DetailSection, ContractError> {
    let end = to.program.run(ExecRequest::new(ProgramCall::new(
        "history",
        ["--format={{json .}}", "--", id],
    )))?;
    if end.code != Some(0) {
        return Err(said("Docker could not say how it was made", &end.errors));
    }
    let steps = end
        .output
        .split(|b| *b == b'\n')
        .filter_map(|l| serde_json::from_slice::<Step>(l).ok());
    Ok(DetailSection::Table {
        title: "Layers, the newest first".into(),
        columns: ["Made by", "Size", "Made"].map(Into::into).to_vec(),
        rows: steps
            .take(MAX_LAYERS)
            .map(|s| {
                // An imported image only has a remark.
                let by = if s.created_by.trim().is_empty() {
                    &s.comment
                } else {
                    &s.created_by
                };
                let by = by.split_whitespace().collect::<Vec<_>>();
                [by.join(" "), s.size, s.created_at]
                    .map(Cell::Text)
                    .to_vec()
            })
            .collect(),
    })
}

/// What a person wants with images.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Wish<'a> {
    Tag {
        id: &'a str,
        new: String,
    },
    Push {
        id: &'a str,
        name: &'a str,
        own: bool,
    },
    Pull {
        name: String,
        own: bool,
    },
    /// Each by its id and the name it is listed under.
    /// And how many more there are that stay.
    Remove(Vec<(String, String)>, usize),
}

impl<'a> Wish<'a> {
    fn of(
        to: &ConnectionContext,
        action: &str,
        nodes: &'a [NodeId],
    ) -> Result<Option<Self>, ContractError> {
        let own = to.input.get("own").is_some_and(|v| v == "true");
        let named = || {
            let name = to.input.get("name").map_or("", String::as_str);
            registry::image_name(name).map(str::to_owned)
        };
        let images = || {
            nodes
                .iter()
                .map(|n| match Target::of(n) {
                    Some(Target::Image(id, name)) => Ok((id, name)),
                    _ => Err(ContractError::Unsupported),
                })
                .collect::<Result<Vec<_>, _>>()
        };
        Ok(Some(match action {
            "image-pull" => Self::Pull {
                name: named()?,
                own,
            },
            "image-remove" => Self::Remove(
                images()?
                    .into_iter()
                    .map(|(id, name)| (id.to_owned(), name.to_owned()))
                    .collect(),
                0,
            ),
            "images-unused" => {
                let named = to.input.get("named").is_some_and(|v| v == "true");
                let (all, more) = stores::some_of(tree::images_nobody_has(to, named)?)?;
                Self::Remove(all, more)
            }
            "image-tag" | "image-push" => match (action, images()?.as_slice()) {
                ("image-tag", [(id, _)]) => Self::Tag { id, new: named()? },
                (_, [(id, name)]) if !name.is_empty() => Self::Push { id, name, own },
                _ => return Err(ContractError::Unsupported),
            },
            _ => return Ok(None),
        }))
    }
}

/// What it would do, and the text that is another one when that changes.
struct Plan {
    lines: Vec<String>,
    key: String,
    entry: Entry,
}

fn plan(to: &ConnectionContext, wish: &Wish<'_>) -> Result<Plan, ContractError> {
    let mut lines = Vec::new();
    let mut hash = Hash::default();
    let mut entry = Entry::None;
    let id_of = |i: &Option<Image>| i.as_ref().map(|i| i.id.clone()).unwrap_or_default();
    match wish {
        Wish::Tag { id, new } => {
            let image = find(to, id)?.ok_or_else(crate::gone)?;
            let there = find(to, new)?;
            match &there {
                Some(t) if t.id == image.id => {
                    lines.push(format!("{new} is a name of this image already"));
                }
                Some(t) => {
                    lines.push(format!(
                        "{new} is a name of another image, {}",
                        short(&t.id)
                    ));
                    lines.push(lost(t, new));
                }
                None => lines.push(format!("{} gets the name {new}", short(id))),
            }
            for part in ["tag", id, new, &id_of(&there)] {
                hash.add(part.as_bytes());
            }
        }
        Wish::Push { id, name, own } => {
            // Sent by its name: that has to be the image they saw.
            let image = find(to, name)?.ok_or_else(crate::gone)?;
            if image.id != *id {
                return Err(ContractError::Stale);
            }
            let host = registry::of_image(name);
            entry = Entry::of(to, &host, *own);
            lines.push(format!(
                "Sent to {host}. A {name} that is there is replaced"
            ));
            lines.push(entry.told(&host));
            for part in ["push", id, name] {
                hash.add(part.as_bytes());
            }
        }
        Wish::Pull { name, own } => {
            let host = registry::of_image(name);
            entry = Entry::of(to, &host, *own);
            lines.push(format!("Downloaded from {host}"));
            lines.push(entry.told(&host));
            let there = find(to, name)?;
            if let Some(t) = &there {
                lines.push(format!(
                    "{name} is {} here now. It becomes what {host} has",
                    short(&t.id)
                ));
            }
            for part in ["pull", name, &id_of(&there)] {
                hash.add(part.as_bytes());
            }
        }
        Wish::Remove(images, more) => {
            hash.add(b"remove");
            for (id, name) in images {
                let image = find(to, id)?.ok_or_else(crate::gone)?;
                if !name.is_empty() && !image.repo_tags.iter().any(|t| t == name) {
                    return Err(ContractError::Stale);
                }
                lines.push(if name.is_empty() {
                    format!("{}: deleted, with the layers nothing else uses", short(id))
                } else {
                    lost(&image, name)
                });
                for part in [&**id, name].into_iter().chain(others(&image, name)) {
                    hash.add(part.as_bytes());
                }
            }
            lines.extend(stores::left(*more));
        }
    }
    for line in &lines {
        hash.add(line.as_bytes());
    }
    Ok(Plan {
        lines,
        key: hex(&hash.end()),
        entry,
    })
}

/// The names of an image but this one.
fn others<'a>(image: &'a Image, name: &'a str) -> impl Iterator<Item = &'a str> {
    image
        .repo_tags
        .iter()
        .map(String::as_str)
        .filter(move |t| *t != name)
}

/// What becomes of an image that loses this name.
fn lost(image: &Image, name: &str) -> String {
    let left: Vec<&str> = others(image, name).collect();
    if left.is_empty() {
        format!("{name}: its only name. Without it the image is not found by a name any more")
    } else {
        format!(
            "{name}: only this name goes. The image stays as {}",
            left.join(", ")
        )
    }
}

/// `None`: not an action on images.
pub fn needs(
    to: &ConnectionContext,
    action: &str,
    nodes: &[NodeId],
) -> Result<Option<ActionNeeds>, ContractError> {
    let Some(wish) = Wish::of(to, action, nodes)? else {
        return Ok(None);
    };
    let mut plan = plan(to, &wish)?;
    if let Wish::Remove(images, _) = &wish {
        // The last name takes the image with it.
        for (line, (_, name)) in plan.lines.iter_mut().zip(images) {
            if line.starts_with(&format!("{name}: its only name")) {
                *line = format!("{name}: deleted, with the layers nothing else uses");
            }
        }
    }
    Ok(Some(ActionNeeds {
        changes: plan.lines,
        plan: Some(plan.key),
        ..ActionNeeds::default()
    }))
}

/// Download an image that is not there, for something that needs it.
pub fn fetch(
    to: &ConnectionContext,
    name: &str,
    progress: &OperationSink,
) -> Result<OperationEnd, ContractError> {
    if let Some(sign_in) = registry::sign_in(to, &registry::of_image(name)) {
        progress.progress(None, "Signing in");
        sign_in.enter(to)?;
    }
    let stopped = "it was stopped on its way. The engine may have it, or parts of it";
    match work::run(
        to,
        ProgramCall::new("pull", ["--", name]),
        progress,
        stopped,
    )? {
        Ran::Well(_) => Ok(completed(format!("{name} is there"))),
        Ran::Badly(wrong) => Err(work::failed(&wrong)),
        Ran::Unknown(end) => Ok(end),
    }
}

/// `None`: not an action on images.
pub fn invoke(
    cx: &CallContext,
    to: &ConnectionContext,
    action: &str,
    nodes: &[NodeId],
    progress: &OperationSink,
) -> Result<Option<OperationEnd>, ContractError> {
    let Some(wish) = Wish::of(to, action, nodes)? else {
        return Ok(None);
    };
    let Plan { key, entry, .. } = plan(to, &wish)?;
    if to.agreed.as_deref() != Some(&*key) {
        return Err(ContractError::Stale);
    }
    if cx.cancel().is_cancelled() {
        return Ok(Some(OperationEnd::CancelledLocally));
    }
    let call = match &wish {
        Wish::Tag { id, new } => ProgramCall::new("tag", ["--", id, new]),
        Wish::Push { name, own, .. } => {
            ProgramCall::new(if *own { "push-own" } else { "push" }, ["--", name])
        }
        Wish::Pull { name, own } => {
            ProgramCall::new(if *own { "pull-own" } else { "pull" }, ["--", name])
        }
        Wish::Remove(images, _) => {
            let which = images
                .iter()
                .map(|(id, name)| if name.is_empty() { &**id } else { name });
            ProgramCall::new("image-rm", std::iter::once("--").chain(which))
        }
    };
    if let Entry::As(_) = entry {
        progress.progress(None, "Signing in");
        entry.enter(to)?;
    }
    let stopped = match &wish {
        Wish::Push { .. } => "it was stopped on its way. The registry may have it, or parts of it",
        Wish::Pull { .. } => "it was stopped on its way. The engine may have it, or parts of it",
        _ => "the engine had been asked already",
    };
    let all = match work::run(to, call, progress, stopped)? {
        Ran::Well(all) => all,
        // Each stands for itself: some can be gone when one is not.
        Ran::Badly(wrong) => {
            if let Wish::Remove(images, _) = &wish
                && images.len() > 1
            {
                let mut left = 0;
                for (id, name) in images {
                    let which = if name.is_empty() { id } else { name };
                    left += usize::from(find(to, which)?.is_some());
                }
                return Err(work::in_part(images.len() - left, left, &wrong));
            }
            return Err(work::failed(&wrong));
        }
        Ran::Unknown(end) => return Ok(Some(end)),
    };
    Ok(Some(match &wish {
        Wish::Tag { id, new } => match find(to, new) {
            Ok(Some(i)) if i.id == *id => completed(format!("It is {new} too")),
            _ => uncertain(format!("the engine does not show {new}")),
        },
        Wish::Push { name, .. } => {
            let host = registry::of_image(name);
            let digest = all
                .iter()
                .filter_map(|l| l.split_once("digest: "))
                .filter_map(|(_, d)| d.split_whitespace().next())
                .next_back();
            completed(match digest {
                Some(digest) => format!("{host} has it as {}", short(digest)),
                None => format!("Sent to {host}"),
            })
        }
        Wish::Pull { name, .. } => match find(to, name) {
            Ok(Some(i)) if all.iter().any(|l| l.contains("up to date")) => {
                completed(format!("{name} was the newest already, {}", short(&i.id)))
            }
            Ok(Some(i)) => completed(format!("{name} is {} now", short(&i.id))),
            _ => uncertain(format!("the engine does not show {name}")),
        },
        Wish::Remove(images, _) => {
            let deleted = all.iter().filter(|l| l.starts_with("Deleted: ")).count();
            match (images.len(), deleted) {
                (1, 0) => completed("The name is gone. The image stays"),
                (1, _) => completed("Removed"),
                (n, _) => completed(format!("Removed {n}")),
            }
        }
    }))
}
