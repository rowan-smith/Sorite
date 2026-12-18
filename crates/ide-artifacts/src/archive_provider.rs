//! The built-in archive provider (`sorite.artifacts/archive`): ZIP and the
//! formats built on it (JAR, WAR, NuGet packages, Python wheels, VSIX).
//! Lists members as a tree, opens text members as read-only documents,
//! lists classes, modules and assemblies as symbols (a class maps to its
//! source when the archive carries it), and looks inside nested archives
//! within the nesting limit. Nothing is extracted, run or loaded.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};

use crate::ArtifactProvider;
use crate::archive::{Archive, NESTED};
use crate::model::{
    ArtifactError, ArtifactInput, ArtifactSymbol, Budget, DocumentEntry, Inspection, MetaNode,
    Probe, Provenance, VirtualDocument,
};

#[derive(Debug, Default)]
pub struct ArchiveProvider;

impl ArchiveProvider {
    pub fn new() -> Self {
        Self
    }
}

/// Extensions of archives looked into when nested.
const NESTED_ARCHIVES: &[&str] = &[
    "zip", "jar", "war", "ear", "aar", "nupkg", "snupkg", "whl", "egg", "vsix",
];

/// Members shown as text by extension.
const TEXT_EXTENSIONS: &[&str] = &[
    "txt",
    "md",
    "xml",
    "json",
    "properties",
    "mf",
    "nuspec",
    "toml",
    "cfg",
    "ini",
    "yaml",
    "yml",
    "java",
    "kt",
    "scala",
    "groovy",
    "cs",
    "fs",
    "vb",
    "py",
    "pyi",
    "js",
    "mjs",
    "cjs",
    "ts",
    "html",
    "css",
    "sql",
    "csv",
    "rst",
    "pom",
    "gradle",
    "sh",
    "bat",
    "cmd",
    "ps1",
    "targets",
    "props",
    "config",
    "list",
    "sf",
    "rs",
    "c",
    "h",
    "cpp",
    "hpp",
];

/// Members shown as text by name (no extension).
const TEXT_NAMES: &[&str] = &[
    "METADATA",
    "RECORD",
    "WHEEL",
    "INSTALLER",
    "LICENSE",
    "NOTICE",
    "README",
    "COPYING",
    "AUTHORS",
    "CHANGELOG",
    "REQUESTED",
];

fn is_zip(head: &[u8]) -> bool {
    head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06")
}

fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (_, ext) = name.rsplit_once('.')?;
    Some(ext.to_ascii_lowercase())
}

fn is_text(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    match extension(path) {
        Some(ext) => TEXT_EXTENSIONS.contains(&ext.as_str()),
        None => TEXT_NAMES.iter().any(|n| name.eq_ignore_ascii_case(n)),
    }
}

fn language(path: &str) -> Option<String> {
    let lang = match extension(path)?.as_str() {
        "java" => "java",
        "kt" => "kotlin",
        "xml" | "nuspec" | "pom" | "targets" | "props" | "config" => "xml",
        "json" => "json",
        "py" | "pyi" => "python",
        "md" => "markdown",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "cs" => "csharp",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" => "typescript",
        "html" => "html",
        "css" => "css",
        "rs" => "rust",
        "c" | "h" => "c",
        "cpp" | "hpp" => "cpp",
        _ => return None,
    };
    Some(lang.to_owned())
}

fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Text of a member, refusing binary content and cutting at the limit.
fn text_of(bytes: &[u8], max: usize) -> Result<(String, bool), ArtifactError> {
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err(ArtifactError::Unsupported(
            "this member is binary, not text".into(),
        ));
    }
    let text = String::from_utf8_lossy(bytes);
    if text.len() <= max {
        return Ok((text.into_owned(), false));
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Ok((text[..end].to_owned(), true))
}

struct Walk<'b> {
    budget: &'b Budget,
    expanded: u64,
    out: Inspection,
    /// Document keys, for mapping classes to sources.
    keys: BTreeSet<String>,
}

impl Walk<'_> {
    fn full(&mut self) -> bool {
        let items = self.out.nodes.len() + self.out.symbols.len();
        if items >= self.budget.limits.max_items {
            self.out.truncated = true;
            true
        } else {
            false
        }
    }

    /// List one archive's members under `prefix` (a nested key prefix) at
    /// tree depth `base`.
    fn list(
        &mut self,
        bytes: &[u8],
        prefix: &str,
        base: u16,
        nesting: u8,
    ) -> Result<(), ArtifactError> {
        let mut archive = Archive::open(bytes, self.budget)?;
        let mut order: Vec<usize> = (0..archive.entries.len()).collect();
        order.sort_by(|a, b| {
            let key = |i: &usize| {
                let e = &archive.entries[*i];
                e.path.clone().unwrap_or_else(|| e.raw_name.clone())
            };
            key(a).cmp(&key(b))
        });
        let mut folders = HashSet::new();
        for index in order {
            self.budget.check()?;
            if self.full() {
                return Ok(());
            }
            let entry = archive.entries[index].clone();
            let Some(path) = entry.path.clone() else {
                self.out.nodes.push(MetaNode {
                    depth: base,
                    label: entry.raw_name.clone(),
                    detail: None,
                    document: None,
                    warning: entry.problem.clone(),
                });
                continue;
            };
            let parts: Vec<&str> = path.split('/').collect();
            let folders_of = if entry.is_dir {
                parts.len()
            } else {
                parts.len() - 1
            };
            for i in 0..folders_of {
                let folder = parts[..=i].join("/");
                if folders.insert(folder) {
                    self.out.nodes.push(MetaNode {
                        depth: base + u16::try_from(i).unwrap_or(u16::MAX),
                        label: parts[i].to_owned(),
                        detail: None,
                        document: None,
                        warning: None,
                    });
                }
            }
            if entry.is_dir {
                continue;
            }
            let depth = base + u16::try_from(parts.len() - 1).unwrap_or(u16::MAX);
            let key = format!("{prefix}{path}");
            let document = (entry.problem.is_none()
                && is_text(&path)
                && entry.size <= self.budget.limits.max_document_bytes as u64)
                .then(|| key.clone());
            if let Some(key) = &document {
                self.keys.insert(key.clone());
                self.out.documents.push(DocumentEntry {
                    key: key.clone(),
                    title: key.clone(),
                    provenance: Provenance::Original,
                    tool: None,
                });
            }
            self.out.nodes.push(MetaNode {
                depth,
                label: parts[parts.len() - 1].to_owned(),
                detail: Some(if entry.compressed != entry.size {
                    format!("{} (stored {})", size(entry.size), size(entry.compressed))
                } else {
                    size(entry.size)
                }),
                document,
                warning: entry.problem.clone(),
            });
            self.symbol(prefix, &path);
            let ext = extension(&path).unwrap_or_default();
            if NESTED_ARCHIVES.contains(&ext.as_str()) && entry.problem.is_none() {
                if nesting >= self.budget.limits.max_nesting {
                    self.out.warnings.push(format!(
                        "{key}: not opened, archives are nested more than {} deep",
                        self.budget.limits.max_nesting
                    ));
                    continue;
                }
                let inner = match archive.read(index, self.budget, &mut self.expanded) {
                    Ok(b) => b,
                    Err(e @ (ArtifactError::Cancelled | ArtifactError::TimedOut)) => return Err(e),
                    Err(e @ ArtifactError::Limit(_))
                        if self.expanded > self.budget.limits.max_expanded_bytes =>
                    {
                        return Err(e);
                    }
                    Err(e) => {
                        self.out.warnings.push(format!("{key}: {e}"));
                        continue;
                    }
                };
                let nested_prefix = format!("{key}{NESTED}");
                match self.list(&inner, &nested_prefix, depth + 1, nesting + 1) {
                    Ok(()) => {}
                    Err(e @ (ArtifactError::Cancelled | ArtifactError::TimedOut)) => return Err(e),
                    Err(e) => self.out.warnings.push(format!("{key}: {e}")),
                }
            }
        }
        Ok(())
    }

    fn symbol(&mut self, prefix: &str, path: &str) {
        let ext = extension(path).unwrap_or_default();
        let (name, kind) = match ext.as_str() {
            "class" => {
                let Some(stem) = path.strip_suffix(".class") else {
                    return;
                };
                if stem.ends_with("module-info") || stem.ends_with("package-info") {
                    return;
                }
                let stem = stem
                    .strip_prefix("META-INF/versions/")
                    .and_then(|s| s.split_once('/').map(|(_, rest)| rest))
                    .unwrap_or(stem);
                (stem.replace('/', "."), "class")
            }
            "py" => {
                let Some(stem) = path.strip_suffix(".py") else {
                    return;
                };
                let module = stem.strip_suffix("/__init__").unwrap_or(stem);
                (module.replace('/', "."), "module")
            }
            "dll" | "exe" | "so" | "dylib" => {
                let name = path.rsplit('/').next().unwrap_or(path);
                (name.to_owned(), "assembly")
            }
            _ => return,
        };
        let document = (kind == "module").then(|| format!("{prefix}{path}"));
        self.out.symbols.push(ArtifactSymbol {
            name,
            kind: kind.to_owned(),
            document: document.filter(|k| self.keys.contains(k)),
            line: None,
            unmapped: None,
        });
    }

    /// Classes: the source member of the outer class, when the archive
    /// has it.
    fn map_classes(&mut self) {
        for symbol in &mut self.out.symbols {
            if symbol.kind != "class" {
                if symbol.document.is_none() && symbol.kind == "assembly" {
                    symbol.unmapped = Some("assemblies are read by their own inspector".into());
                }
                continue;
            }
            let outer = symbol.name.split('$').next().unwrap_or(&symbol.name);
            let relative = outer.replace('.', "/");
            let found = self
                .keys
                .iter()
                .find(|k| {
                    k.strip_suffix(".java")
                        .or_else(|| k.strip_suffix(".kt"))
                        .is_some_and(|stem| {
                            stem == relative || stem.ends_with(&format!("/{relative}"))
                        })
                })
                .cloned();
            match found {
                Some(key) => symbol.document = Some(key),
                None => {
                    symbol.unmapped = Some(format!("the archive has no source for {outer}"));
                }
            }
        }
    }
}

/// Read a small member as text for the summary, ignoring failures.
fn small_text(
    archive: &mut Archive<'_>,
    path: &str,
    budget: &Budget,
    expanded: &mut u64,
) -> Option<String> {
    let index = archive.find(path)?.index;
    if archive.entries[index].size > 64 * 1024 {
        return None;
    }
    let bytes = archive.read(index, budget, expanded).ok()?;
    text_of(&bytes, 64 * 1024).ok().map(|(t, _)| t)
}

fn tag<'t>(xml: &'t str, name: &str) -> Option<&'t str> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{name}>"))? + start;
    Some(xml[start..end].trim())
}

fn header_value<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == name).then(|| v.trim())
    })
}

/// What the archive is, and the facts shown first.
fn describe(input: &ArtifactInput, budget: &Budget) -> (String, Vec<(String, String)>) {
    let ext = extension(&input.name).unwrap_or_default();
    let mut summary = Vec::new();
    let Ok(mut archive) = Archive::open(&input.bytes, budget) else {
        return ("ZIP archive".into(), summary);
    };
    let mut expanded = 0;
    let paths: Vec<String> = archive
        .entries
        .iter()
        .filter_map(|e| e.path.clone())
        .collect();
    let mut add = |k: &str, v: &str| summary.push((k.to_owned(), v.to_owned()));
    let kind = if let Some(manifest) =
        small_text(&mut archive, "META-INF/MANIFEST.MF", budget, &mut expanded)
    {
        for key in [
            "Main-Class",
            "Automatic-Module-Name",
            "Implementation-Title",
            "Implementation-Version",
            "Created-By",
        ] {
            if let Some(v) = header_value(&manifest, key) {
                add(key, v);
            }
        }
        if ext == "war" {
            "Java web archive"
        } else {
            "Java archive"
        }
    } else if let Some(nuspec) = paths
        .iter()
        .find(|p| !p.contains('/') && p.ends_with(".nuspec"))
        .cloned()
        .and_then(|p| small_text(&mut archive, &p, budget, &mut expanded))
    {
        for key in ["id", "version", "authors", "license"] {
            if let Some(v) = tag(&nuspec, key) {
                add(key, v);
            }
        }
        "NuGet package"
    } else if let Some(metadata) = paths
        .iter()
        .find(|p| p.ends_with(".dist-info/METADATA") && p.matches('/').count() == 1)
        .cloned()
        .and_then(|p| small_text(&mut archive, &p, budget, &mut expanded))
    {
        for key in ["Name", "Version", "Requires-Python", "License"] {
            if let Some(v) = header_value(&metadata, key) {
                add(key, v);
            }
        }
        "Python wheel"
    } else if ext == "vsix" {
        "Visual Studio Code extension package"
    } else {
        "ZIP archive"
    };
    let files = archive.entries.iter().filter(|e| !e.is_dir).count();
    let stored: u64 = archive.entries.iter().map(|e| e.compressed).sum();
    let declared: u64 = archive.entries.iter().map(|e| e.size).sum();
    add("Entries", &files.to_string());
    add(
        "Size",
        &format!("{} (expands to {})", size(stored), size(declared)),
    );
    (kind.into(), summary)
}

impl ArtifactProvider for ArchiveProvider {
    fn id(&self) -> &str {
        "archive"
    }

    fn label(&self) -> &str {
        "Archives (ZIP, JAR, NuGet, wheel)"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        is_zip(probe.head)
    }

    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        let mut walk = Walk {
            budget,
            expanded: 0,
            out: Inspection::default(),
            keys: BTreeSet::new(),
        };
        walk.list(&input.bytes, "", 0, 0)?;
        walk.map_classes();
        let (kind, summary) = describe(input, budget);
        walk.out.kind = kind;
        walk.out.summary = summary;
        Ok(walk.out)
    }

    fn document(
        &self,
        input: &ArtifactInput,
        key: &str,
        budget: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        let segments: Vec<&str> = key.split(NESTED).collect();
        if segments.len() > usize::from(budget.limits.max_nesting) + 1 {
            return Err(ArtifactError::Limit("archives nested too deep".into()));
        }
        let mut expanded = 0;
        let mut data: Cow<'_, [u8]> = Cow::Borrowed(&input.bytes);
        for (i, segment) in segments.iter().enumerate() {
            let read = {
                let mut archive = Archive::open(&data, budget)?;
                let index = archive
                    .find(segment)
                    .ok_or_else(|| ArtifactError::NotFound(key.to_owned()))?
                    .index;
                archive.read(index, budget, &mut expanded)?
            };
            if i + 1 == segments.len() {
                let last = *segment;
                if !is_text(last) {
                    return Err(ArtifactError::Unsupported(format!(
                        "{last} is not shown as text"
                    )));
                }
                let (text, truncated) = text_of(&read, budget.limits.max_document_bytes)?;
                return Ok(VirtualDocument {
                    key: key.to_owned(),
                    title: key.to_owned(),
                    language: language(last),
                    text,
                    provenance: Provenance::Original,
                    mappings: Vec::new(),
                    unmapped: None,
                    truncated,
                    addresses: Vec::new(),
                });
            }
            data = Cow::Owned(read);
        }
        Err(ArtifactError::NotFound(key.to_owned()))
    }
}
