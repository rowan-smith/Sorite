//! References of a document: `#/components/schemas/Order`,
//! `schemas/order.yaml`, `common.yaml#/Money`.

use std::collections::BTreeMap;
use std::sync::Arc;

use ide_contracts::api::Files;
use ide_contracts::tree::{Node, Value};

/// Most files that are read for one document.
pub const MAX_FILES: usize = 256;

/// A place in a file, as steps of keys and indexes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Target {
    pub file: String,
    pub steps: Vec<String>,
}

/// Why a reference leads nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lost {
    /// It names an address on the web, which is not opened.
    Remote(String),
    /// It leads out of the folder.
    Outside(String),
    File {
        file: String,
        why: String,
    },
    /// The file is there and has no such place.
    Nothing(Target),
    TooMany,
}

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Remote(url) => write!(f, "{url} is on the web and is not opened"),
            Self::Outside(file) => write!(f, "{file} is outside the folder"),
            Self::File { file, why } => write!(f, "{file} cannot be read: {why}"),
            Self::Nothing(t) => write!(f, "{} has no {}", t.file, pointer(&t.steps)),
            Self::TooMany => write!(f, "more than {MAX_FILES} files are needed"),
        }
    }
}

/// `#/components/schemas/Order` of steps.
pub fn pointer(steps: &[String]) -> String {
    let mut out = String::from("#");
    for step in steps {
        out.push('/');
        out.push_str(&step.replace('~', "~0").replace('/', "~1"));
    }
    out
}

/// What a reference in `file` names. `Err` for one that no file answers.
pub fn target(file: &str, reference: &str) -> Result<Target, Lost> {
    let (path, fragment) = reference.split_once('#').unwrap_or((reference, ""));
    let lower = path.to_ascii_lowercase();
    if lower.contains("://") || lower.starts_with("urn:") || path.starts_with("//") {
        return Err(Lost::Remote(path.to_owned()));
    }
    let file = match path {
        "" => file.to_owned(),
        _ => beside(file, &decode(path)).ok_or_else(|| Lost::Outside(path.to_owned()))?,
    };
    let steps = match fragment.strip_prefix('/') {
        None if fragment.is_empty() => Vec::new(),
        // A name that the file gives to a place of its own (`$anchor`).
        None => vec![format!("#{}", decode(fragment))],
        Some(rest) => rest
            .split('/')
            .map(|s| decode(s).replace("~1", "/").replace("~0", "~"))
            .collect(),
    };
    Ok(Target { file, steps })
}

/// A path relative to the folder of `file`, and then to the folder that
/// all of them lie in.
fn beside(file: &str, path: &str) -> Option<String> {
    if path.starts_with(['/', '\\', '~']) || path.contains([':', '\0']) {
        return None;
    }
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// `%20` and the like.
fn decode(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| text.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// The value that steps lead to.
pub fn at<'a>(root: &'a Node, steps: &[String]) -> Option<&'a Node> {
    if let [only] = steps
        && let Some(name) = only.strip_prefix('#')
    {
        return anchor(root, name);
    }
    steps.iter().try_fold(root, |node, step| match &node.value {
        Value::Map(_) => node.value.get(step),
        Value::List(items) => items.get(step.parse::<usize>().ok()?),
        _ => None,
    })
}

fn anchor<'a>(root: &'a Node, name: &str) -> Option<&'a Node> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        for key in ["$anchor", "$dynamicAnchor"] {
            if node.value.get(key).and_then(|n| n.value.as_text()) == Some(name) {
                return Some(node);
            }
        }
        stack.extend(node.value.members().iter().map(|(_, n)| n));
        stack.extend(node.value.items());
    }
    None
}

/// Files that were read, each once.
pub struct Library<'a> {
    files: &'a dyn Files,
    read: BTreeMap<String, Result<Arc<Node>, String>>,
}

impl std::fmt::Debug for Library<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.read.keys()).finish()
    }
}

impl<'a> Library<'a> {
    pub fn new(files: &'a dyn Files) -> Self {
        Self {
            files,
            read: BTreeMap::new(),
        }
    }

    pub fn open(&mut self, file: &str) -> Result<Arc<Node>, Lost> {
        if !self.read.contains_key(file) {
            if self.read.len() >= MAX_FILES {
                return Err(Lost::TooMany);
            }
            self.read.insert(file.to_owned(), self.files.read(file));
        }
        self.read[file].clone().map_err(|why| Lost::File {
            file: file.to_owned(),
            why,
        })
    }

    /// What a reference in `file` names, and the file it is in.
    pub fn follow(&mut self, file: &str, reference: &str) -> Result<(Target, Arc<Node>), Lost> {
        let target = target(file, reference)?;
        let root = self.open(&target.file)?;
        match at(&root, &target.steps) {
            Some(_) => Ok((target, root)),
            None => Err(Lost::Nothing(target)),
        }
    }

    /// The files that were read, the first one first.
    pub fn names(&self) -> Vec<String> {
        self.read.keys().cloned().collect()
    }
}

/// The reference that an object is, if it is one.
pub fn of(node: &Node) -> Option<&str> {
    node.value.get("$ref")?.value.as_text()
}
