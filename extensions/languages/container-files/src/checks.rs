//! What is certainly wrong or deprecated in the text. The codes are the
//! names BuildKit gives its own checks, where it has the check. Whatever
//! depends on the image a stage begins with is not reported.

use std::ops::Range;

use ide_language_api::analysis::{AnalysisDiagnostic, AnalysisFix, DiagnosticSeverity, TextEdit};

use crate::parse::{File, INSTRUCTIONS, Instruction};
use crate::stages::{Stage, pairs, stage_named, stage_of, variables};

/// Arguments every build has without naming them.
const GIVEN: [&str; 8] = [
    "BUILDPLATFORM",
    "BUILDOS",
    "BUILDARCH",
    "BUILDVARIANT",
    "TARGETPLATFORM",
    "TARGETOS",
    "TARGETARCH",
    "TARGETVARIANT",
];

/// Parts of a name that say it holds a secret.
const SECRET: [&str; 10] = [
    "apikey",
    "auth",
    "credential",
    "credentials",
    "key",
    "password",
    "pword",
    "passwd",
    "secret",
    "token",
];

struct Found(Vec<AnalysisDiagnostic>);

impl Found {
    fn add(
        &mut self,
        range: Range<usize>,
        severity: DiagnosticSeverity,
        code: &str,
        message: String,
    ) {
        self.0.push(AnalysisDiagnostic {
            range,
            severity,
            message,
            code: Some(code.into()),
            fix: None,
        });
    }

    fn fix(&mut self, title: &str, range: Range<usize>, text: String) {
        if let Some(last) = self.0.last_mut() {
            last.fix = Some(AnalysisFix {
                title: title.into(),
                edits: vec![TextEdit { range, text }],
            });
        }
    }
}

pub fn check(text: &str, file: &File, stages: &[Stage]) -> Vec<AnalysisDiagnostic> {
    use DiagnosticSeverity::{Error, Warning};
    let mut out = Found(Vec::new());
    let mut no_from = false;
    let global: Vec<&str> = file
        .instructions
        .iter()
        .take_while(|one| one.name != "FROM")
        .filter(|one| one.name == "ARG")
        .flat_map(|one| pairs(text, one))
        .map(|p| &text[p.name])
        .collect();
    for (i, one) in file.instructions.iter().enumerate() {
        let known = INSTRUCTIONS.contains(&one.name.as_str());
        if !known {
            let written = &text[one.keyword.clone()];
            out.add(
                one.keyword.clone(),
                Error,
                "UnknownInstruction",
                format!("{written} is not an instruction"),
            );
            if let Some(near) = nearest(&one.name) {
                out.fix(
                    &format!("Change to {near}"),
                    one.keyword.clone(),
                    near.to_owned(),
                );
            }
            continue;
        }
        if stage_of(stages, i).is_none() && one.name != "ARG" && !no_from {
            no_from = true;
            out.add(
                one.keyword.clone(),
                Error,
                "NoBuildStage",
                format!("{} stands before the first FROM", one.name),
            );
        }
        for doc in one.heredocs.iter().filter(|h| !h.closed) {
            out.add(
                one.keyword.clone(),
                Error,
                "UnfinishedHeredoc",
                format!("No line ends the text that begins with <<{}", doc.word),
            );
        }
        if one.words.is_empty() && one.name != "RUN" {
            out.add(
                one.keyword.clone(),
                Error,
                "MissingArguments",
                format!("{} needs something after it", one.name),
            );
            continue;
        }
        match one.name.as_str() {
            "FROM" => from(text, file, stages, one, &global, &mut out),
            "MAINTAINER" => {
                out.add(
                    one.keyword.clone(),
                    Warning,
                    "MaintainerDeprecated",
                    "MAINTAINER is deprecated, a label says the same".into(),
                );
                let words = &text[one.words[0].start..one.words[one.words.len() - 1].end];
                if !words.contains(['"', '\\', '\n', '$']) {
                    let label = format!("LABEL org.opencontainers.image.authors=\"{words}\"");
                    out.fix("Change to a label", one.line.clone(), label);
                }
            }
            "ENV" | "ARG" => secrets(text, one, &mut out),
            "CMD" | "ENTRYPOINT" | "SHELL" => list_form(text, one, &mut out),
            _ => {}
        }
        if matches!(one.name.as_str(), "ENV" | "LABEL") && !text[one.words[0].clone()].contains('=')
        {
            legacy_pair(text, one, &mut out);
        }
    }
    repeated(file, stages, &mut out);
    out.0.sort_by_key(|d| (d.range.start, d.range.end));
    out.0
}

fn from(
    text: &str,
    file: &File,
    stages: &[Stage],
    one: &Instruction,
    global: &[&str],
    out: &mut Found,
) {
    use DiagnosticSeverity::{Error, Warning};
    let named = one.words.get(1).map(|w| &text[w.clone()]);
    let is_as = named.is_some_and(|w| w.eq_ignore_ascii_case("as"));
    if one.words.len() == 2 || one.words.len() > 3 || (one.words.len() == 3 && !is_as) {
        out.add(
            one.words[1].start..one.line.end,
            Error,
            "FromArguments",
            "FROM takes an image, and AS with a name after it".into(),
        );
        return;
    }
    let names = one
        .flags
        .iter()
        .map(|f| f.value.clone())
        .chain(one.words.first().cloned());
    for used in names.flat_map(|r| variables(text, r, file.escape)) {
        let name = &text[used.clone()];
        // `${NAME:-other}` says what to take without it.
        let has_other = text[used.end..].starts_with(":-");
        if !global.contains(&name) && !GIVEN.contains(&name) && !has_other {
            out.add(
                used.clone(),
                Warning,
                "UndefinedArgInFrom",
                format!("No ARG above the first FROM is called {name}"),
            );
        }
    }
    let [_, word, name] = one.words.as_slice() else {
        return;
    };
    let written = &text[one.keyword.clone()];
    let as_ = &text[word.clone()];
    let upper = |s: &str| s.bytes().all(|b| b.is_ascii_uppercase());
    let lower = |s: &str| s.bytes().all(|b| b.is_ascii_lowercase());
    if (upper(written) && !upper(as_)) || (lower(written) && !lower(as_)) {
        let right = if upper(written) { "AS" } else { "as" };
        out.add(
            word.clone(),
            Warning,
            "FromAsCasing",
            format!("{written} and {as_} are written differently"),
        );
        out.fix(&format!("Change to {right}"), word.clone(), right.into());
    }
    let label = &text[name.clone()];
    if ["scratch", "context"].contains(&label.to_ascii_lowercase().as_str()) {
        out.add(
            name.clone(),
            Error,
            "ReservedStageName",
            format!("A stage cannot be called {label}"),
        );
    } else if label.bytes().any(|b| b.is_ascii_uppercase()) {
        out.add(
            name.clone(),
            Warning,
            "StageNameCasing",
            format!("The name of a stage is written in small letters: {label}"),
        );
    }
    let before = stages.partition_point(|s| {
        s.named
            .as_ref()
            .map_or(s.image.as_ref(), |(_, n)| Some(n))
            .is_some_and(|r| r.start < name.start)
    });
    if stage_named(text, &stages[..before], label).is_some() {
        out.add(
            name.clone(),
            Warning,
            "DuplicateStageName",
            format!("An earlier stage is called {label} too"),
        );
    }
}

fn secrets(text: &str, one: &Instruction, out: &mut Found) {
    for pair in pairs(text, one) {
        let name = &text[pair.name.clone()];
        let lower = name.to_ascii_lowercase();
        let mut parts = lower.split('_');
        if lower.split('_').any(|p| p == "public") || !parts.any(|p| SECRET.contains(&p)) {
            continue;
        }
        out.add(
            pair.name,
            DiagnosticSeverity::Warning,
            "SecretsUsedInArgOrEnv",
            format!(
                "{name} looks like a secret, and {} keeps its value in the image; RUN --mount=type=secret does not",
                one.name
            ),
        );
    }
}

/// `CMD ["a", "b"]` that is no JSON runs in a shell, brackets and all.
fn list_form(text: &str, one: &Instruction, out: &mut Found) {
    let words = one.words[0].start..one.words[one.words.len() - 1].end;
    let written = &text[words.clone()];
    let shell = one.name == "SHELL";
    if !written.starts_with('[') && !shell {
        return;
    }
    // Joined lines are one line for Docker.
    let joined: String = one
        .words
        .iter()
        .map(|w| &text[w.clone()])
        .collect::<Vec<_>>()
        .join(" ");
    if serde_json::from_str::<Vec<String>>(&joined).is_ok() {
        return;
    }
    let (severity, message) = if shell {
        (
            DiagnosticSeverity::Error,
            "SHELL takes a list such as [\"/bin/sh\", \"-c\"]".to_owned(),
        )
    } else {
        (
            DiagnosticSeverity::Warning,
            format!(
                "This is no list of texts in double quotes, so {} runs all of it in a shell",
                one.name
            ),
        )
    };
    out.add(words, severity, "InvalidListForm", message);
}

fn legacy_pair(text: &str, one: &Instruction, out: &mut Found) {
    let pair = &pairs(text, one)[0];
    let name = &text[pair.name.clone()];
    let Some(value) = pair.value.clone() else {
        out.add(
            pair.name.clone(),
            DiagnosticSeverity::Error,
            "MissingArguments",
            format!("{name} has no value"),
        );
        return;
    };
    out.add(
        pair.name.clone(),
        DiagnosticSeverity::Warning,
        "LegacyKeyValueFormat",
        format!("Write {name}=value, the form without = is deprecated"),
    );
    let written = &text[value.clone()];
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:$@+,".contains(c);
    if !written.is_empty() && written.chars().all(|c| plain(c) || c == ' ') {
        let value_ = if written.chars().all(plain) {
            format!("{name}={written}")
        } else {
            format!("{name}=\"{written}\"")
        };
        out.fix("Write it with =", pair.name.start..value.end, value_);
    }
}

/// Only the last of these counts in a stage.
fn repeated(file: &File, stages: &[Stage], out: &mut Found) {
    for name in ["CMD", "ENTRYPOINT", "HEALTHCHECK"] {
        let mut last: Option<(Option<usize>, usize)> = None;
        for (i, one) in file.instructions.iter().enumerate() {
            if one.name != name {
                continue;
            }
            let stage = stage_of(stages, i);
            if let Some((s, earlier)) = last
                && s == stage
            {
                out.add(
                    file.instructions[earlier].keyword.clone(),
                    DiagnosticSeverity::Warning,
                    "MultipleInstructionsDisallowed",
                    format!("A later {name} of this stage replaces this one"),
                );
            }
            last = Some((stage, i));
        }
    }
}

/// The instruction one typing mistake away, if there is only one.
fn nearest(name: &str) -> Option<&'static str> {
    let mut near = INSTRUCTIONS.iter().filter(|i| one_away(name, i));
    let first = near.next()?;
    near.next().is_none().then_some(first)
}

/// One letter more, less or different, or two swapped.
fn one_away(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    let end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a, b) = (&a[..a.len() - end], &b[..b.len() - end]);
    matches!((a, b), ([_], []) | ([], [_]) | ([_], [_]))
        || matches!((a, b), ([x, y], [v, w]) if x == w && y == v)
}
