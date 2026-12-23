//! Differential verification of semantic capabilities (ADR 0108 stage 2,
//! "Verified hybrid intelligence"). Language independent and test-only: a
//! language brings a fixture, a way to observe each provider and what it
//! accepts as equivalent.
//!
//! The judge is never another provider. Every observation is compared with
//! **reviewed** expectations; where there are none, a disagreement between
//! providers is recorded as unresolved, however many of them agree.
//!
//! An [`Observation`] is normalised by the code that takes it (workspace
//! paths, UTF-8 byte offsets, one vocabulary of kinds). What a provider
//! says differently stays visible: a [`Rule`] names each value it treats
//! as equivalent and why, and applies to one field of one capability.
#![allow(dead_code)]
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use ide_core::contracts::Confidence;

/// Where a fact is and what it is about: the workspace path, the byte
/// offset of its name in the UTF-8 text, and the name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub path: String,
    pub byte: usize,
    pub name: String,
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{} `{}`", self.path, self.byte, self.name)
    }
}

/// One normalised fact. A field the provider does not state is absent,
/// which is not the same as an empty value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Item {
    pub key: Key,
    pub values: BTreeMap<&'static str, String>,
}

/// What an observation was made of. Two are only comparable when equal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// The documents' text, unsaved edits included.
    pub text: String,
    /// The build context (target framework, configuration).
    pub build: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The provider has no such capability. Never an empty answer.
    Unsupported(String),
    /// It has it and did not answer.
    Failed(String),
    Items {
        items: Vec<Item>,
        /// Why the answer may not cover everything.
        partial: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// The provider and its version.
    pub provider: String,
    /// Part of Sorite rather than a compiler-backed provider.
    pub native: bool,
    pub confidence: Confidence,
    pub context: Context,
    pub answer: Answer,
}

/// Values of one field that mean the same for a capability.
pub struct Rule {
    pub field: &'static str,
    /// The expected value, the provider's value.
    pub same: fn(&str, &str) -> bool,
    pub why: &'static str,
}

/// A reviewed difference: what this provider does instead, and why that
/// is legitimate.
pub struct Accepted {
    /// The start of [`Observation::provider`].
    pub provider: &'static str,
    /// The item's name; empty for any.
    pub name: &'static str,
    /// The field, or "missing" or "extra".
    pub what: &'static str,
    pub why: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Sorite's own analysis states something wrong.
    NativeDefect,
    ReferenceDefect,
    /// Reviewed and legitimate.
    ProviderDifference,
    Unsupported,
    /// Labelled approximate, and left out what it could not establish.
    Incomplete,
    /// About another text or build context, so not compared.
    Mismatched,
    /// No reviewed expectation decides it.
    Unresolved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub provider: String,
    pub class: Class,
    pub detail: String,
}

/// One provider against the expectations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub provider: String,
    pub confidence: Confidence,
    /// Items expected, given, and given with every stated value right.
    pub expected: usize,
    pub given: usize,
    pub right: usize,
    /// Expected values the provider does not state, by field.
    pub unstated: BTreeMap<&'static str, usize>,
    pub findings: Vec<Finding>,
}

impl Verdict {
    pub fn count(&self, class: Class) -> usize {
        self.findings.iter().filter(|f| f.class == class).count()
    }
}

/// Compare one observation with the reviewed `expected` items.
pub fn judge(
    expected: &[Item],
    context: &Context,
    seen: &Observation,
    rules: &[Rule],
    accepted: &[Accepted],
) -> Verdict {
    let mut verdict = Verdict {
        provider: seen.provider.clone(),
        confidence: seen.confidence,
        expected: expected.len(),
        given: 0,
        right: 0,
        unstated: BTreeMap::new(),
        findings: Vec::new(),
    };
    let mut find = |class, detail: String| {
        verdict.findings.push(Finding {
            provider: seen.provider.clone(),
            class,
            detail,
        });
    };
    let (items, partial) = match &seen.answer {
        Answer::Unsupported(why) => {
            find(Class::Unsupported, why.clone());
            return verdict;
        }
        Answer::Failed(why) => {
            find(defect(seen), format!("no answer: {why}"));
            return verdict;
        }
        _ if seen.context != *context => {
            find(
                Class::Mismatched,
                format!("answered for {}", seen.context.build),
            );
            return verdict;
        }
        Answer::Items { items, partial } => (items, partial),
    };
    let accept = |name: &str, what: &str| {
        accepted
            .iter()
            .find(|a| {
                seen.provider.starts_with(a.provider)
                    && (a.name.is_empty() || a.name == name)
                    && a.what == what
            })
            .map(|a| a.why)
    };
    let mut given: BTreeMap<&Key, &Item> = BTreeMap::new();
    for item in items {
        // The same fact twice is a difference a person would see.
        if given.insert(&item.key, item).is_some() {
            find(defect(seen), format!("{} is given twice", item.key));
        }
    }
    let total = given.len();
    let mut right = 0;
    let mut unstated = BTreeMap::new();
    for want in expected {
        let Some(got) = given.remove(&want.key) else {
            let class = match accept(&want.key.name, "missing") {
                Some(_) => Class::ProviderDifference,
                None if seen.confidence == Confidence::Authoritative && partial.is_none() => {
                    defect(seen)
                }
                None => Class::Incomplete,
            };
            let why = accept(&want.key.name, "missing").unwrap_or("not given");
            find(class, format!("{}: {why}", want.key));
            continue;
        };
        let mut agrees = true;
        for (field, value) in &want.values {
            let Some(stated) = got.values.get(field) else {
                *unstated.entry(*field).or_default() += 1;
                continue;
            };
            let same = value == stated
                || rules
                    .iter()
                    .any(|r| r.field == *field && (r.same)(value, stated));
            if same {
                continue;
            }
            agrees = false;
            let (class, why) = match accept(&want.key.name, field) {
                Some(why) => (Class::ProviderDifference, format!(" ({why})")),
                None => (defect(seen), String::new()),
            };
            find(
                class,
                format!(
                    "{}: {field} is `{stated}`, expected `{value}`{why}",
                    want.key
                ),
            );
        }
        right += usize::from(agrees);
    }
    for (key, _) in given {
        let (class, why) = match accept(&key.name, "extra") {
            Some(why) => (Class::ProviderDifference, why),
            None => (defect(seen), "given, and not expected"),
        };
        find(class, format!("{key}: {why}"));
    }
    verdict.given = total;
    verdict.right = right;
    verdict.unstated = unstated;
    verdict
}

fn defect(seen: &Observation) -> Class {
    if seen.native {
        Class::NativeDefect
    } else {
        Class::ReferenceDefect
    }
}

/// Compare providers with each other where nothing was reviewed. Every
/// disagreement is unresolved, also when all but one agree.
pub fn disagreements(seen: &[Observation]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (i, a) in seen.iter().enumerate() {
        for b in &seen[i + 1..] {
            let (Answer::Items { items: x, .. }, Answer::Items { items: y, .. }) =
                (&a.answer, &b.answer)
            else {
                continue;
            };
            let provider = format!("{} / {}", a.provider, b.provider);
            if a.context != b.context {
                findings.push(Finding {
                    provider,
                    class: Class::Mismatched,
                    detail: "different text or build context".into(),
                });
                continue;
            }
            let (x, y): (BTreeSet<_>, BTreeSet<_>) = (x.iter().collect(), y.iter().collect());
            for item in x.symmetric_difference(&y) {
                findings.push(Finding {
                    provider: provider.clone(),
                    class: Class::Unresolved,
                    detail: format!("{} {:?}", item.key, item.values),
                });
            }
        }
    }
    findings
}

/// The table of one capability, for the ledger.
pub fn report(capability: &str, verdicts: &[Verdict]) -> String {
    let mut out = format!(
        "### {capability}\n\n| Provider | Confidence | Expected | Given | Right | Not stated | Findings |\n| --- | --- | --- | --- | --- | --- | --- |\n"
    );
    for v in verdicts {
        let mut classes: BTreeMap<Class, usize> = BTreeMap::new();
        for f in &v.findings {
            *classes.entry(f.class).or_default() += 1;
        }
        out.push_str(&format!(
            "| {} | {:?} | {} | {} | {} | {:?} | {:?} |\n",
            v.provider, v.confidence, v.expected, v.given, v.right, v.unstated, classes
        ));
    }
    for v in verdicts {
        for f in &v.findings {
            out.push_str(&format!("- {}: {:?}: {}\n", f.provider, f.class, f.detail));
        }
    }
    out
}

/// The byte offset of zero-based `line` and UTF-16 `character`.
pub fn byte_at(text: &str, line: u32, character: u32) -> usize {
    let start: usize = text
        .split_inclusive('\n')
        .take(line as usize)
        .map(str::len)
        .sum();
    let mut units = 0;
    for (byte, ch) in text[start..].char_indices() {
        if units >= character as usize {
            return start + byte;
        }
        units += ch.len_utf16();
    }
    text.len()
}
