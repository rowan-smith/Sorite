//! Completion from the text alone: instructions, flags, stages and
//! variables. Images are not looked up anywhere.

use ide_language_api::analysis::CompletionItem;

use crate::parse::{File, INSTRUCTIONS, Instruction};
use crate::stages::{Stage, in_scope, stage_of};

/// LSP `CompletionItemKind` numbers.
mod kind {
    pub const VARIABLE: u32 = 6;
    pub const MODULE: u32 = 9;
    pub const PROPERTY: u32 = 10;
    pub const VALUE: u32 = 12;
    pub const KEYWORD: u32 = 14;
}

const DIRECTIVES: [(&str, &str); 3] = [
    ("syntax=", "The Dockerfile frontend that reads this file"),
    ("escape=", "The character that joins lines"),
    ("check=", "Which build checks run"),
];

/// Flags of an instruction, without `--`.
fn flags(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "FROM" => &[("platform=", "The platform of the image")],
        "ADD" => &[
            ("checksum=", "What a downloaded file must be"),
            ("chmod=", "Permissions of the files"),
            ("chown=", "Owner of the files"),
            ("exclude=", "Files left out"),
            ("keep-git-dir=", "Keep the .git folder of a repository"),
            ("link", "A layer of its own"),
            ("unpack=", "Whether an archive is unpacked"),
        ],
        "COPY" => &[
            ("chmod=", "Permissions of the files"),
            ("chown=", "Owner of the files"),
            ("exclude=", "Files left out"),
            ("from=", "Another stage, or an image"),
            ("link", "A layer of its own"),
            ("parents", "Keep the folders the files stand in"),
        ],
        "RUN" => &[
            ("device=", "A device the command may use"),
            ("mount=", "A cache, secret or folder while it runs"),
            ("network=", "Which network the command has"),
            ("security=", "How the command is contained"),
        ],
        "HEALTHCHECK" => &[
            ("interval=", "Time between checks"),
            ("retries=", "Failures until it counts as unhealthy"),
            ("start-interval=", "Time between checks while it starts"),
            ("start-period=", "Time it may take to start"),
            ("timeout=", "Longest a check may take"),
        ],
        _ => &[],
    }
}

/// What can stand in a flag's value.
fn values(name: &str, flag: &str) -> &'static [&'static str] {
    match (name, flag) {
        ("RUN", "network") => &["default", "none", "host"],
        ("RUN", "security") => &["sandbox", "insecure"],
        ("RUN", "mount") => &[
            "type=bind",
            "type=cache",
            "type=secret",
            "type=ssh",
            "type=tmpfs",
        ],
        ("ADD", "keep-git-dir" | "unpack") => &["true", "false"],
        ("FROM", "platform") => &["$BUILDPLATFORM", "$TARGETPLATFORM"],
        _ => &[],
    }
}

/// Collects what goes on from what is typed. The host replaces only the
/// letters, digits and `_` before the caret, so an item inserts the rest
/// from there on.
struct Offer<'a> {
    typed: &'a str,
    kept: usize,
    items: Vec<CompletionItem>,
}

impl<'a> Offer<'a> {
    fn new(typed: &'a str) -> Self {
        let word: usize = typed
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .map(char::len_utf8)
            .sum();
        Self {
            typed,
            kept: typed.len() - word,
            items: Vec::new(),
        }
    }

    fn add(&mut self, text: &str, kind: u32, detail: &str) {
        let fits = text
            .get(..self.typed.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(self.typed));
        if fits && text.len() > self.typed.len() {
            self.items.push(CompletionItem {
                label: text.to_owned(),
                kind,
                detail: (!detail.is_empty()).then(|| detail.to_owned()),
                insert: text[self.kept..].to_owned(),
            });
        }
    }
}

pub fn complete(text: &str, file: &File, stages: &[Stage], offset: usize) -> Vec<CompletionItem> {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[line_start..offset];
    let at = file
        .instructions
        .iter()
        .position(|one| one.range.start <= offset && offset <= one.range.end);
    let Some((at, one)) = at.map(|i| (i, &file.instructions[i])) else {
        return outside(file, line, line_start);
    };
    if offset > one.line.end
        || file
            .comments
            .iter()
            .any(|c| c.start < offset && offset <= c.end)
    {
        return Vec::new();
    }
    if offset <= one.keyword.end {
        return instructions(&text[one.keyword.start..offset]);
    }
    let typed_from = text[..offset]
        .rfind(char::is_whitespace)
        .map_or(0, |i| i + 1)
        .max(one.keyword.end);
    arguments(
        text,
        file,
        stages,
        (at, one),
        &text[typed_from..offset],
        offset,
    )
}

/// Above, between and below the instructions.
fn outside(file: &File, line: &str, line_start: usize) -> Vec<CompletionItem> {
    let trimmed = line.trim_start();
    let above_all = file.instructions.is_empty()
        || file
            .instructions
            .iter()
            .all(|one| one.range.start > line_start);
    if let Some(typed) = trimmed.strip_prefix('#') {
        let only_directives = file.comments.iter().all(|c| c.start >= line_start);
        if !above_all || !only_directives {
            return Vec::new();
        }
        let mut offer = Offer::new(typed.trim_start());
        for (name, detail) in DIRECTIVES {
            offer.add(name, kind::PROPERTY, detail);
        }
        return offer.items;
    }
    if trimmed.is_empty() {
        instructions("")
    } else {
        Vec::new()
    }
}

fn instructions(typed: &str) -> Vec<CompletionItem> {
    let lower = !typed.is_empty() && !typed.chars().any(char::is_uppercase);
    let mut offer = Offer::new(typed);
    for name in INSTRUCTIONS.iter().filter(|n| **n != "MAINTAINER") {
        let written = if lower {
            name.to_lowercase()
        } else {
            (*name).to_owned()
        };
        offer.add(&written, kind::KEYWORD, "");
    }
    offer.items
}

fn arguments(
    text: &str,
    file: &File,
    stages: &[Stage],
    (at, one): (usize, &Instruction),
    typed: &str,
    offset: usize,
) -> Vec<CompletionItem> {
    // `$NA`, `${NA`, also inside a longer word.
    if let Some(i) = typed.rfind('$') {
        let name = typed[i + 1..].strip_prefix('{').unwrap_or(&typed[i + 1..]);
        if name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            let mut offer = Offer::new(name);
            for variable in in_scope(text, file, stages, at) {
                offer.add(variable, kind::VARIABLE, "");
            }
            return offer.items;
        }
    }
    let earlier = stage_of(stages, at).unwrap_or(0).min(stages.len());
    let names = || {
        stages[..earlier]
            .iter()
            .filter_map(|s| s.named.as_ref())
            .map(|(_, name)| &text[name.clone()])
    };
    let before = one.words.iter().filter(|w| w.end < offset).count();
    if let Some(flag) = typed.strip_prefix("--")
        && before == 0
    {
        let Some((name, value)) = flag.split_once('=') else {
            let mut offer = Offer::new(typed);
            for (flag, detail) in flags(&one.name) {
                offer.add(&format!("--{flag}"), kind::PROPERTY, detail);
            }
            return offer.items;
        };
        // A mount is a list of its own: `type=cache,from=…`.
        let part = value.rsplit(',').next().unwrap_or(value);
        if name == "from" || (name == "mount" && part.starts_with("from=")) {
            let mut offer = Offer::new(part.strip_prefix("from=").unwrap_or(part));
            names().for_each(|n| offer.add(n, kind::MODULE, "stage"));
            return offer.items;
        }
        let mut offer = Offer::new(value);
        for value in values(&one.name, name) {
            offer.add(value, kind::VALUE, "");
        }
        return offer.items;
    }
    let mut offer = Offer::new(typed);
    match (one.name.as_str(), before) {
        ("FROM", 0) => {
            names().for_each(|n| offer.add(n, kind::MODULE, "stage"));
            offer.add("scratch", kind::VALUE, "An empty image");
        }
        ("FROM", 1) => {
            let upper = text[one.keyword.clone()].starts_with('F');
            offer.add(
                if upper { "AS" } else { "as" },
                kind::KEYWORD,
                "Name this stage",
            );
        }
        ("HEALTHCHECK", 0) => {
            offer.add("CMD", kind::KEYWORD, "The command that checks");
            offer.add("NONE", kind::KEYWORD, "No check, also not the image's");
        }
        ("ONBUILD", 0) => return instructions(typed),
        _ => {}
    }
    offer.items
}
