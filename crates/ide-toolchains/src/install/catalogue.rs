//! The tool catalogue: which tools Sorite may fetch, from where, with
//! which pinned hash, under which licence. It is data shipped with Sorite
//! (format 1); a workspace can never add entries, sources or URLs.

use serde::Deserialize;

use crate::model::{Arch, Os};

pub const FORMAT: u32 = 1;
/// Largest artefact accepted.
pub const MAX_ARTIFACT_BYTES: u64 = 2 << 30;

/// How a tool may be provided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Class {
    /// Sorite may ship it inside its own archives (decided per tool in
    /// Phase 5 with the owner; nothing is bundled yet).
    Bundle,
    /// Sorite may download it from the vendor after approval.
    Download,
    /// The vendor's installer or licence acceptance is needed: Sorite
    /// links to it and rediscovers afterwards.
    Guided,
    /// Sorite finds and uses an existing installation only.
    DiscoverOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Archive {
    TarGz,
    Zip,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Consent is given and remembered per source.
    pub id: String,
    pub name: String,
    /// The only host its downloads may come from.
    pub host: String,
    /// Usable without the user enabling it in settings. Every shipped
    /// source is off until the owner decides otherwise.
    #[serde(default)]
    pub enabled_by_default: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub os: Os,
    pub arch: Arch,
    /// `gnu` or `musl` on Linux.
    #[serde(default)]
    pub libc: Option<String>,
    pub url: String,
    pub sha256: String,
    /// The vendor's own published SHA-512, verified too when given.
    #[serde(default)]
    pub sha512: Option<String>,
    pub size: u64,
    pub archive: Archive,
    /// Leading path components dropped when unpacking.
    #[serde(default)]
    pub strip: usize,
    /// The executables' folder inside the unpacked tree.
    #[serde(default = "default_bin")]
    pub bin: String,
    /// The vendor's published checksum list the pinned hash was taken
    /// from. None of the catalogued vendors signs its archives in a
    /// scheme Sorite verifies, so the pinned hash is the protection and
    /// the plan says so.
    pub checksums: String,
    /// Also fetch `checksums` (a `sha256  name` list) at install time and
    /// require that it lists the same hash for this file.
    #[serde(default)]
    pub cross_check: bool,
}

fn default_bin() -> String {
    "bin".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub version: String,
    #[serde(rename = "artifact", default)]
    pub artifacts: Vec<Artifact>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogueTool {
    /// Tool id from the probes (`node`, `dotnet`).
    pub tool: String,
    pub ecosystem: String,
    pub class: Class,
    pub licence: String,
    /// What was checked, where and when.
    pub licence_review: String,
    #[serde(default)]
    pub source: Option<String>,
    /// For guided tools: the vendor's own page.
    #[serde(default)]
    pub guide: Option<String>,
    #[serde(rename = "release", default)]
    pub releases: Vec<Release>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub format: u32,
    /// Date of the last licence and hash review.
    pub reviewed: String,
    #[serde(rename = "source", default)]
    pub sources: Vec<Source>,
    #[serde(rename = "tool", default)]
    pub tools: Vec<CatalogueTool>,
}

impl Catalogue {
    pub fn parse(text: &str) -> Result<Self, String> {
        let c: Catalogue = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        c.check()?;
        Ok(c)
    }

    fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("catalogue format {} is not {FORMAT}", self.format));
        }
        for t in &self.tools {
            let fail = |m: String| Err(format!("{}: {m}", t.tool));
            if t.licence.is_empty() || t.licence_review.is_empty() {
                return fail("a licence and its review are required".into());
            }
            let downloads = t.class == Class::Download || t.class == Class::Bundle;
            if !downloads && !t.releases.is_empty() {
                return fail("only downloadable tools list releases".into());
            }
            if t.class == Class::Guided
                && t.guide
                    .as_deref()
                    .is_none_or(|g| !g.starts_with("https://"))
            {
                return fail("a guided tool needs an https guide page".into());
            }
            if !downloads {
                continue;
            }
            let Some(source) = t
                .source
                .as_deref()
                .and_then(|s| self.sources.iter().find(|x| x.id == s))
            else {
                return fail("names no known source".into());
            };
            for r in &t.releases {
                for a in &r.artifacts {
                    if host_of(&a.url) != Some(source.host.as_str()) {
                        return fail(format!("{} is not https on {}", a.url, source.host));
                    }
                    if a.sha256.len() != 64 || !a.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return fail(format!("{}: sha256 must be 64 hex digits", a.url));
                    }
                    if a.cross_check && host_of(&a.checksums) != Some(source.host.as_str()) {
                        return fail(format!("{}: checksums not on {}", a.checksums, source.host));
                    }
                    if a.bin.split(['/', '\\']).any(|p| p == "..") || a.bin.starts_with('/') {
                        return fail(format!("{}: bin must stay inside", a.url));
                    }
                    if a.sha512.as_ref().is_some_and(|h| {
                        h.len() != 128 || !h.bytes().all(|b| b.is_ascii_hexdigit())
                    }) {
                        return fail(format!("{}: sha512 must be 128 hex digits", a.url));
                    }
                    if a.size == 0 || a.size > MAX_ARTIFACT_BYTES {
                        return fail(format!("{}: size out of range", a.url));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn tool(&self, id: &str) -> Option<&CatalogueTool> {
        self.tools.iter().find(|t| t.tool == id)
    }

    /// The bundled catalogue.
    pub fn bundled() -> Self {
        Self::parse(include_str!("../../catalogue.toml")).expect("bundled catalogue is valid")
    }

    pub fn source(&self, id: &str) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id)
    }
}

/// The host of an `https://` URL (no userinfo, no port).
pub fn host_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty() && !host.contains(['@', ':'])).then_some(host)
}
