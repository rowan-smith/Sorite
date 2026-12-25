//! Discovery metadata of manifest format 5 (ADR 0070): authors, categories,
//! tags, licence, links and platform compatibility.
//!
//! Everything here is self-declared and only describes the extension. It is
//! never a trust signal: bundled, official and verified come from the
//! host's provenance ([`crate::Trust`]). Links are shown, never fetched.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::categories;
use crate::manifest::{ManifestError, Problems};

/// Most `[[authors]]` entries.
pub const MAX_AUTHORS: usize = 16;
/// Longest author name, in bytes.
pub const MAX_AUTHOR_NAME: usize = 128;
/// Most declared categories.
pub const MAX_CATEGORIES: usize = 4;
/// Most tags.
pub const MAX_TAGS: usize = 16;
/// Longest tag, in bytes.
pub const MAX_TAG: usize = 32;
/// Longest licence expression, in bytes.
pub const MAX_LICENSE: usize = 128;
/// Longest link, in bytes.
pub const MAX_URL: usize = 512;

/// Whether an author is a person or an organisation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthorKind {
    #[default]
    Person,
    Organisation,
}

/// One author, as declared. No e-mail addresses: only a name, its kind and
/// an optional https link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub kind: AuthorKind,
    pub url: Option<String>,
}

/// An operating system an extension supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Linux,
    Macos,
    Windows,
}

impl Platform {
    pub fn name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
        }
    }

    /// The platform this build runs on (`None` on any other).
    pub fn current() -> Option<Self> {
        if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(target_os = "macos") {
            Some(Self::Macos)
        } else if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else {
            None
        }
    }
}

/// Validated discovery metadata. Formats 1 to 4 have it empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub authors: Vec<Author>,
    /// Known category ids, in declared order (unknown ones were dropped
    /// with a warning).
    pub categories: Vec<String>,
    /// Lower-case tags, deduplicated, in declared order.
    pub tags: Vec<String>,
    /// SPDX licence expression, as written.
    pub license: Option<String>,
    pub repository: Option<String>,
    pub homepage: Option<String>,
    /// Supported platforms; `None` means all.
    pub platforms: Option<BTreeSet<Platform>>,
}

impl Metadata {
    /// Whether this build's platform is supported, with the reason if not.
    pub fn platform_supported(&self) -> Result<(), String> {
        let Some(platforms) = &self.platforms else {
            return Ok(());
        };
        let names = platforms
            .iter()
            .map(|p| p.name())
            .collect::<Vec<_>>()
            .join(", ");
        match Platform::current() {
            Some(current) if platforms.contains(&current) => Ok(()),
            Some(current) => Err(format!("supports {names} only, not {}", current.name())),
            None => Err(format!("supports {names} only")),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawAuthor {
    name: String,
    #[serde(default)]
    kind: AuthorKind,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCompatibility {
    #[serde(default)]
    platforms: Option<Vec<Platform>>,
}

/// The format 5 fields as read, before validation.
#[derive(Debug, Default)]
pub(crate) struct RawMetadata {
    pub authors: Vec<RawAuthor>,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub license: Option<String>,
    pub repository: Option<String>,
    pub homepage: Option<String>,
    pub compatibility: Option<RawCompatibility>,
}

impl RawMetadata {
    /// The fields present, for the format gate.
    pub(crate) fn used(&self) -> Vec<&'static str> {
        let mut used = Vec::new();
        for (field, present) in [
            ("authors", !self.authors.is_empty()),
            ("categories", !self.categories.is_empty()),
            ("tags", !self.tags.is_empty()),
            ("license", self.license.is_some()),
            ("repository", self.repository.is_some()),
            ("homepage", self.homepage.is_some()),
            ("compatibility", self.compatibility.is_some()),
        ] {
            if present {
                used.push(field);
            }
        }
        used
    }

    /// Validate into [`Metadata`], reporting every problem.
    pub(crate) fn validate(self, p: &mut Problems) -> Metadata {
        let invalid = |message: String| ManifestError::InvalidMetadata(message);
        let mut authors = Vec::new();
        if self.authors.len() > MAX_AUTHORS {
            p.error(
                "authors",
                invalid(format!("more than {MAX_AUTHORS} authors")),
            );
        }
        for (i, raw) in self.authors.into_iter().take(MAX_AUTHORS).enumerate() {
            let name = raw.name.trim().to_owned();
            if name.is_empty() || name.len() > MAX_AUTHOR_NAME || has_control(&name) {
                p.error(
                    format!("authors.{i}.name"),
                    invalid(format!(
                        "an author name needs 1 to {MAX_AUTHOR_NAME} bytes of text"
                    )),
                );
                continue;
            }
            if name.contains('@') {
                p.error(
                    format!("authors.{i}.name"),
                    invalid("author names hold no e-mail addresses".into()),
                );
                continue;
            }
            let url = raw
                .url
                .and_then(|u| link(&u, &format!("authors.{i}.url"), p));
            authors.push(Author {
                name,
                kind: raw.kind,
                url,
            });
        }

        let mut categories = Vec::new();
        if self.categories.len() > MAX_CATEGORIES {
            p.error(
                "categories",
                invalid(format!("more than {MAX_CATEGORIES} categories")),
            );
        }
        for (i, id) in self.categories.iter().take(MAX_CATEGORIES).enumerate() {
            if categories::is_known(id) {
                if !categories.contains(id) {
                    categories.push(id.clone());
                }
            } else {
                p.warn(
                    format!("categories.{i}"),
                    invalid(format!(
                        "unknown category `{}` is ignored (known: {})",
                        truncate(id),
                        categories::CATEGORIES.join(", ")
                    )),
                );
            }
        }

        let mut tags = Vec::new();
        if self.tags.len() > MAX_TAGS {
            p.error("tags", invalid(format!("more than {MAX_TAGS} tags")));
        }
        for (i, tag) in self.tags.iter().take(MAX_TAGS).enumerate() {
            if valid_tag(tag) {
                if !tags.contains(tag) {
                    tags.push(tag.clone());
                }
            } else {
                p.error(
                    format!("tags.{i}"),
                    invalid(format!(
                        "tag `{}` must be 1 to {MAX_TAG} bytes of a-z, 0-9 and -",
                        truncate(tag)
                    )),
                );
            }
        }

        let license = self.license.and_then(|text| match check_license(&text) {
            Ok(()) => Some(text),
            Err(message) => {
                p.error("license", invalid(message));
                None
            }
        });
        let repository = self.repository.and_then(|u| link(&u, "repository", p));
        let homepage = self.homepage.and_then(|u| link(&u, "homepage", p));
        let platforms = match self.compatibility.and_then(|c| c.platforms) {
            Some(list) if list.is_empty() => {
                p.error(
                    "compatibility.platforms",
                    invalid("list at least one platform, or leave `platforms` out for all".into()),
                );
                None
            }
            Some(list) => Some(list.into_iter().collect()),
            None => None,
        };
        Metadata {
            authors,
            categories,
            tags,
            license,
            repository,
            homepage,
            platforms,
        }
    }
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

fn truncate(text: &str) -> String {
    text.chars().take(40).filter(|c| !c.is_control()).collect()
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_TAG
        && tag
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// An SPDX licence expression (SPDX 2 syntax and identifiers, `NOASSERTION`
/// and `LicenseRef-` allowed), checked with the `spdx` crate.
pub(crate) fn check_license(text: &str) -> Result<(), String> {
    if text.is_empty() || text.len() > MAX_LICENSE {
        return Err(format!(
            "a licence needs 1 to {MAX_LICENSE} bytes (an SPDX expression)"
        ));
    }
    spdx::Expression::parse(text).map(|_| ()).map_err(|e| {
        format!(
            "`{}` is not an SPDX licence expression: {}",
            truncate(text),
            e.reason
        )
    })
}

/// An https link to show (never fetched): bounded, printable, with a host
/// and no user information.
fn link(url: &str, path: &str, p: &mut Problems) -> Option<String> {
    let invalid = |why: &str| {
        ManifestError::InvalidMetadata(format!("`{}` is not a valid link: {why}", truncate(url)))
    };
    let Some(rest) = url.strip_prefix("https://") else {
        p.error(path, invalid("only https links are allowed"));
        return None;
    };
    if url.len() > MAX_URL {
        p.error(path, invalid("too long"));
        return None;
    }
    if !url.bytes().all(|b| b.is_ascii_graphic()) {
        p.error(
            path,
            invalid("spaces and non-ASCII characters must be percent-encoded"),
        );
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        p.error(path, invalid("it needs a host and no user name"));
        return None;
    }
    Some(url.to_owned())
}
