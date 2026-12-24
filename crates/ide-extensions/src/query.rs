//! The extension query (ADR 0070): one pure, bounded parser, matcher and
//! sorter that every frontend sends text to and renders the result of.
//!
//! Free text matches a case-insensitive substring of the name, id,
//! description, an author, the publisher, a category or a tag. `@` terms
//! filter by trust, status, category, tag, author and publisher, and
//! `@sort:` orders the result. Different keys combine with AND, repeated
//! values of one key with OR, and free words with AND. Unknown or
//! malformed terms are reported and ignored.

use std::cmp::Ordering;

use crate::status::Status;
use crate::{ExtensionRecord, Trust, categories};

/// Longest query text read, in bytes; the rest is reported and ignored.
pub const MAX_QUERY_BYTES: usize = 256;
/// Most terms read; the rest are reported and ignored.
pub const MAX_QUERY_TERMS: usize = 16;

/// A trust filter (`@bundled`, `@official`, `@verified`, `@thirdparty`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrustFilter {
    Bundled,
    Official,
    /// Matches nothing until signing exists.
    Verified,
    ThirdParty,
}

/// A status filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatusFilter {
    /// Every local record (kept for a future catalogue).
    Installed,
    /// Inactive or active.
    Enabled,
    Disabled,
    Active,
    Inactive,
    Failed,
    Incompatible,
    /// Awaiting permissions.
    Permissions,
}

/// What a query orders by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SortKey {
    #[default]
    Name,
    Author,
    Publisher,
    Category,
    Status,
    /// Newest first.
    Version,
    /// Resource sorts, largest first: by the processes only one extension
    /// uses, while the host measures them (EM-015).
    Memory,
    Cpu,
    /// The last measured activation, slowest first (EM-014).
    Activation,
}

impl SortKey {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "name" => Self::Name,
            "author" => Self::Author,
            "publisher" => Self::Publisher,
            "category" => Self::Category,
            "status" => Self::Status,
            "version" => Self::Version,
            "memory" => Self::Memory,
            "cpu" => Self::Cpu,
            "activation" => Self::Activation,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Author => "author",
            Self::Publisher => "publisher",
            Self::Category => "category",
            Self::Status => "status",
            Self::Version => "version",
            Self::Memory => "memory",
            Self::Cpu => "cpu",
            Self::Activation => "activation",
        }
    }

    /// Whether the key sorts by a measurement the host must supply
    /// ([`ExtensionQuery::run_measured`]); without one the order is by
    /// name.
    pub fn is_measured(self) -> bool {
        matches!(self, Self::Memory | Self::Cpu)
    }
}

/// What the host measured of the processes only one extension uses.
/// `None` where nothing was measured: never a guess.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub memory_kib: Option<u64>,
    pub cpu_percent: Option<f64>,
}

/// Usage per extension id.
pub type Measured = std::collections::BTreeMap<String, Usage>;

/// A parsed query. Built only by [`ExtensionQuery::parse`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtensionQuery {
    /// Free words, lower-case; each must match.
    pub words: Vec<String>,
    pub trust: Vec<TrustFilter>,
    pub status: Vec<StatusFilter>,
    /// Category ids (lower-case).
    pub categories: Vec<String>,
    /// Tag values (lower-case); also match categories.
    pub tags: Vec<String>,
    /// Author name substrings (lower-case).
    pub authors: Vec<String>,
    /// Publisher substrings (lower-case).
    pub publishers: Vec<String>,
    pub sort: SortKey,
    /// What was reported and ignored, for the view to show.
    pub problems: Vec<String>,
}

impl ExtensionQuery {
    /// Parse query text. Never fails: problems are listed in
    /// [`ExtensionQuery::problems`].
    pub fn parse(text: &str) -> Self {
        let mut query = Self::default();
        let mut text = text;
        if text.len() > MAX_QUERY_BYTES {
            let mut end = MAX_QUERY_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text = &text[..end];
            query.problems.push(format!(
                "the query is longer than {MAX_QUERY_BYTES} bytes; the rest is ignored"
            ));
        }
        let terms = split(text);
        if terms.len() > MAX_QUERY_TERMS {
            query
                .problems
                .push(format!("only the first {MAX_QUERY_TERMS} terms are used"));
        }
        for term in terms.into_iter().take(MAX_QUERY_TERMS) {
            query.term(&term);
        }
        query
    }

    fn term(&mut self, term: &str) {
        let Some(filter) = term.strip_prefix('@') else {
            let word = term.to_lowercase();
            if !self.words.contains(&word) {
                self.words.push(word);
            }
            return;
        };
        let (key, value) = match filter.split_once(':') {
            Some((key, value)) => (key.to_lowercase(), Some(value.to_lowercase())),
            None => (filter.to_lowercase(), None),
        };
        let push = |list: &mut Vec<String>, value: String| {
            if !list.contains(&value) {
                list.push(value);
            }
        };
        match (key.as_str(), value) {
            ("bundled", None) => self.trust.push(TrustFilter::Bundled),
            ("official", None) => self.trust.push(TrustFilter::Official),
            ("verified", None) => self.trust.push(TrustFilter::Verified),
            ("thirdparty", None) => self.trust.push(TrustFilter::ThirdParty),
            ("installed", None) => self.status.push(StatusFilter::Installed),
            ("enabled", None) => self.status.push(StatusFilter::Enabled),
            ("disabled", None) => self.status.push(StatusFilter::Disabled),
            ("active", None) => self.status.push(StatusFilter::Active),
            ("inactive", None) => self.status.push(StatusFilter::Inactive),
            ("failed", None) => self.status.push(StatusFilter::Failed),
            ("incompatible", None) => self.status.push(StatusFilter::Incompatible),
            ("permissions", None) => self.status.push(StatusFilter::Permissions),
            ("category", Some(value)) if !value.is_empty() => {
                if !categories::is_known(&value) {
                    self.problems
                        .push(format!("unknown category `{}`", shorten(&value)));
                }
                push(&mut self.categories, value);
            }
            ("tag", Some(value)) if !value.is_empty() => push(&mut self.tags, value),
            ("author", Some(value)) if !value.is_empty() => push(&mut self.authors, value),
            ("publisher", Some(value)) if !value.is_empty() => push(&mut self.publishers, value),
            ("sort", Some(value)) => match SortKey::parse(&value) {
                Some(key) => {
                    self.sort = key;
                }
                None => self
                    .problems
                    .push(format!("unknown sort `{}`", shorten(&value))),
            },
            _ => self
                .problems
                .push(format!("unknown term `@{}` is ignored", shorten(filter))),
        }
    }

    /// Whether nothing filters (the sort may still be set).
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
            && self.trust.is_empty()
            && self.status.is_empty()
            && self.categories.is_empty()
            && self.tags.is_empty()
            && self.authors.is_empty()
            && self.publishers.is_empty()
    }

    /// The query as canonical text (what chips write back).
    pub fn to_text(&self) -> String {
        let mut terms: Vec<String> = Vec::new();
        for t in &self.trust {
            terms.push(
                match t {
                    TrustFilter::Bundled => "@bundled",
                    TrustFilter::Official => "@official",
                    TrustFilter::Verified => "@verified",
                    TrustFilter::ThirdParty => "@thirdparty",
                }
                .into(),
            );
        }
        for s in &self.status {
            terms.push(
                match s {
                    StatusFilter::Installed => "@installed",
                    StatusFilter::Enabled => "@enabled",
                    StatusFilter::Disabled => "@disabled",
                    StatusFilter::Active => "@active",
                    StatusFilter::Inactive => "@inactive",
                    StatusFilter::Failed => "@failed",
                    StatusFilter::Incompatible => "@incompatible",
                    StatusFilter::Permissions => "@permissions",
                }
                .into(),
            );
        }
        let quoted = |key: &str, value: &str| {
            if value.contains(char::is_whitespace) {
                format!("@{key}:\"{value}\"")
            } else {
                format!("@{key}:{value}")
            }
        };
        terms.extend(self.categories.iter().map(|v| quoted("category", v)));
        terms.extend(self.tags.iter().map(|v| quoted("tag", v)));
        terms.extend(self.authors.iter().map(|v| quoted("author", v)));
        terms.extend(self.publishers.iter().map(|v| quoted("publisher", v)));
        if self.sort != SortKey::Name {
            terms.push(format!("@sort:{}", self.sort.name()));
        }
        for word in &self.words {
            if word.contains(char::is_whitespace) {
                terms.push(format!("\"{word}\""));
            } else {
                terms.push(word.clone());
            }
        }
        terms.join(" ")
    }

    /// Whether `record` passes every filter.
    pub fn matches(&self, record: &ExtensionRecord) -> bool {
        let facts = Facts::of(record);
        let any = |list: &[String], f: &dyn Fn(&str) -> bool| {
            list.is_empty() || list.iter().any(|v| f(v))
        };
        self.words.iter().all(|w| facts.text_contains(w))
            && (self.trust.is_empty() || self.trust.iter().any(|t| trust_matches(*t, facts.trust)))
            && (self.status.is_empty()
                || self.status.iter().any(|s| status_matches(*s, facts.status)))
            && any(&self.categories, &|v| facts.categories.contains(&v))
            && any(&self.tags, &|v| {
                facts.tags.iter().any(|t| t == v) || facts.categories.contains(&v)
            })
            && any(&self.authors, &|v| {
                facts.authors.iter().any(|a| a.contains(v))
            })
            && any(&self.publishers, &|v| facts.publisher.contains(v))
    }

    /// The indices of the matching records, in this query's order (ties by
    /// name, then id).
    pub fn run(&self, records: &[ExtensionRecord]) -> Vec<usize> {
        self.run_measured(records, &Measured::new())
    }

    /// [`Self::run`] with what the host measured, for the memory and CPU
    /// sorts (EM-015).
    pub fn run_measured(&self, records: &[ExtensionRecord], measured: &Measured) -> Vec<usize> {
        let mut hits: Vec<(usize, Facts<'_>)> = records
            .iter()
            .enumerate()
            .filter(|(_, r)| self.matches(r))
            .map(|(i, r)| {
                let mut facts = Facts::of(r);
                facts.usage = measured.get(&r.id).copied().unwrap_or_default();
                (i, facts)
            })
            .collect();
        hits.sort_by(|(_, a), (_, b)| {
            self.compare(a, b)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(b.id))
        });
        hits.into_iter().map(|(i, _)| i).collect()
    }

    fn compare(&self, a: &Facts<'_>, b: &Facts<'_>) -> Ordering {
        // Records without the sorted value go last.
        let last = |a: Option<&String>, b: Option<&String>| match (a, b) {
            (Some(a), Some(b)) => a.cmp(b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        match self.sort {
            SortKey::Name => Ordering::Equal,
            // Largest first; one that is not measured goes last.
            SortKey::Memory => b.usage.memory_kib.cmp(&a.usage.memory_kib),
            SortKey::Cpu => match (a.usage.cpu_percent, b.usage.cpu_percent) {
                (Some(a), Some(b)) => b.total_cmp(&a),
                (a, b) => b.is_some().cmp(&a.is_some()),
            },
            // Slowest first; one that was never activated goes last.
            SortKey::Activation => b.activation.cmp(&a.activation),
            SortKey::Author => last(a.authors.first(), b.authors.first()),
            SortKey::Publisher => {
                let p = |f: &Facts<'_>| (!f.publisher.is_empty()).then(|| f.publisher.clone());
                last(p(a).as_ref(), p(b).as_ref())
            }
            SortKey::Category => {
                let rank = |f: &Facts<'_>| {
                    f.categories
                        .first()
                        .and_then(|c| categories::CATEGORIES.iter().position(|v| v == c))
                };
                rank(a).cmp(&rank(b))
            }
            SortKey::Status => a.status.cmp(&b.status),
            SortKey::Version => match (&a.version, &b.version) {
                (Some(a), Some(b)) => b.cmp(a),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            },
        }
    }
}

/// What a query looks at, lower-cased once per record.
struct Facts<'a> {
    id: &'a str,
    name: String,
    description: String,
    authors: Vec<String>,
    publisher: String,
    categories: Vec<&'static str>,
    tags: Vec<String>,
    trust: Trust,
    status: Status,
    version: Option<semver::Version>,
    activation: Option<std::time::Duration>,
    usage: Usage,
}

impl<'a> Facts<'a> {
    fn of(record: &'a ExtensionRecord) -> Self {
        let m = record.manifest.as_ref();
        Facts {
            id: &record.id,
            name: m.map_or_else(|| record.id.to_lowercase(), |m| m.name.to_lowercase()),
            description: m.map_or_else(String::new, |m| m.description.to_lowercase()),
            authors: m.map_or_else(Vec::new, |m| {
                m.metadata
                    .authors
                    .iter()
                    .map(|a| a.name.to_lowercase())
                    .collect()
            }),
            publisher: m.map_or_else(String::new, |m| m.publisher.to_lowercase()),
            categories: m.map_or_else(|| vec!["other"], categories::effective),
            tags: m.map_or_else(Vec::new, |m| m.metadata.tags.clone()),
            trust: record.trust(),
            status: record.status().status,
            version: m.and_then(|m| semver::Version::parse(&m.version).ok()),
            activation: record.history.activation_time().map(|a| a.took),
            usage: Usage::default(),
        }
    }

    fn text_contains(&self, word: &str) -> bool {
        self.name.contains(word)
            || self.id.to_lowercase().contains(word)
            || self.description.contains(word)
            || self.authors.iter().any(|a| a.contains(word))
            || self.publisher.contains(word)
            || self.categories.iter().any(|c| c.contains(word))
            || self.tags.iter().any(|t| t.contains(word))
    }
}

fn trust_matches(filter: TrustFilter, trust: Trust) -> bool {
    match filter {
        TrustFilter::Bundled => trust == Trust::Bundled,
        TrustFilter::Official => trust.is_official(),
        TrustFilter::Verified => trust.is_verified(),
        TrustFilter::ThirdParty => trust == Trust::ThirdParty,
    }
}

fn status_matches(filter: StatusFilter, status: Status) -> bool {
    match filter {
        StatusFilter::Installed => true,
        StatusFilter::Enabled => status.is_enabled(),
        StatusFilter::Disabled => status == Status::Disabled,
        StatusFilter::Active => status == Status::Active,
        StatusFilter::Inactive => status == Status::Inactive,
        StatusFilter::Failed => status == Status::Failed,
        StatusFilter::Incompatible => status == Status::Incompatible,
        StatusFilter::Permissions => status == Status::AwaitingPermissions,
    }
}

/// Split on whitespace, keeping double-quoted runs together (quotes
/// removed): `@author:"Acme Ltd" rust`.
fn split(text: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    terms.push(std::mem::take(&mut current));
                }
            }
            c if c.is_control() => {}
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        terms.push(current);
    }
    terms
}

fn shorten(text: &str) -> String {
    text.chars().take(32).collect()
}
