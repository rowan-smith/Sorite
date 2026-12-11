//! Generated JavaScript and its source map (Phase 3 025).
//!
//! The inspector reads a `.js`, `.mjs` or `.cjs` file a build wrote (from
//! TypeScript, a bundler or a minifier) with its source map, inline as a
//! `data:` URL or as `<name>.map` beside it, and shows:
//!
//! - the generated text, each line mapped to the original source line of
//!   its first mapping segment;
//! - the original sources the map embeds (`sourcesContent`), each line
//!   mapped back to the first generated line made from it;
//! - source anchors, so the host goes from an original file in the
//!   workspace to the generated lines.
//!
//! A line without a segment of its own is left unmapped: nothing is
//! inferred. A malformed or oversized map is reported as a warning; the
//! generated text is still shown. Nothing is run.

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, ArtifactSymbol, Budget, DocumentEntry,
    Inspection, Mapping, MappingTarget, MetaNode, Probe, Provenance, SourceAnchor, VirtualDocument,
};

use crate::sourcemap::{self, RecordedMap};

/// The generated file's document.
pub const GENERATED_KEY: &str = "generated";

fn is_generated_js(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".js", ".mjs", ".cjs"].iter().any(|e| lower.ends_with(e))
}

/// Where the map came from, and the map or why it could not be read.
struct Found {
    origin: String,
    map: Result<RecordedMap, String>,
}

/// Generated JavaScript inspector.
#[derive(Debug, Default)]
pub struct GeneratedProvider;

impl GeneratedProvider {
    pub fn new() -> Self {
        Self
    }

    fn map_of(input: &ArtifactInput, text: &str, budget: &Budget) -> Option<Found> {
        let max = budget.limits.max_mappings;
        let companion = format!("{}.map", input.name);
        let url = sourcemap::url_in(text);
        if let Some(url) = &url
            && let Some(inline) = sourcemap::inline_map(url)
        {
            return Some(Found {
                origin: "inline (data: URL)".into(),
                map: inline.and_then(|t| sourcemap::parse_recorded(&t, max)),
            });
        }
        if let Some(bytes) = input.companion(&companion) {
            let map = if bytes.len() as u64 > sourcemap::MAX_MAP_BYTES {
                Err("source map: too large".into())
            } else {
                sourcemap::parse_recorded(&String::from_utf8_lossy(bytes), max)
            };
            return Some(Found {
                origin: companion,
                map,
            });
        }
        url.map(|url| Found {
            map: Err(format!(
                "the map `{url}` is not read: only an inline map or `{companion}` beside the file is"
            )),
            origin: url,
        })
    }

    fn build(&self, input: &ArtifactInput, budget: &Budget) -> Result<Built, ArtifactError> {
        let text = String::from_utf8_lossy(&input.bytes).into_owned();
        budget.check()?;
        let limits = &budget.limits;
        let mut inspection = Inspection {
            kind: "Generated JavaScript".into(),
            ..Inspection::default()
        };
        let lines = text.lines().count();
        inspection.summary.push(("Lines".into(), lines.to_string()));
        let found = Self::map_of(input, &text, budget);
        let mut generated_mappings = Vec::new();
        let mut originals: Vec<VirtualDocument> = Vec::new();
        let mut unmapped = Some("this file names no source map".to_owned());
        match found {
            None => {
                inspection
                    .summary
                    .push(("Source map".into(), "none".into()));
            }
            Some(Found {
                origin,
                map: Err(why),
            }) => {
                inspection.summary.push(("Source map".into(), origin));
                inspection.warnings.push(why.clone());
                unmapped = Some(why);
            }
            Some(Found {
                origin,
                map: Ok(map),
            }) => {
                budget.check()?;
                inspection.summary.push(("Source map".into(), origin));
                if let Some(file) = &map.file {
                    inspection.summary.push(("Map for".into(), file.clone()));
                }
                inspection
                    .summary
                    .push(("Sources".into(), map.sources.len().to_string()));
                inspection
                    .summary
                    .push(("Mapping segments".into(), map.segments.len().to_string()));
                inspection
                    .summary
                    .push(("Names".into(), map.names.to_string()));
                let embedded = map.contents.iter().filter(|c| c.is_some()).count();
                inspection.summary.push((
                    "Embedded sources".into(),
                    format!("{embedded} of {}", map.sources.len()),
                ));
                unmapped =
                    Some("no mapping segment starts on this line (nothing is inferred)".to_owned());
                // Generated line -> the original line of its first segment.
                let mut last_line = None;
                for segment in &map.segments {
                    if last_line == Some(segment.line) {
                        continue;
                    }
                    last_line = Some(segment.line);
                    if generated_mappings.len() >= limits.max_mappings {
                        inspection.truncated = true;
                        break;
                    }
                    let path = map.sources[segment.source as usize].clone();
                    generated_mappings.push(Mapping {
                        line: segment.line + 1,
                        target: MappingTarget::Source {
                            path: path.clone(),
                            line: segment.source_line + 1,
                        },
                    });
                }
                // Original line -> its first generated line.
                let mut first: std::collections::BTreeMap<(u32, u32), u32> =
                    std::collections::BTreeMap::new();
                for segment in &map.segments {
                    first
                        .entry((segment.source, segment.source_line))
                        .and_modify(|l| *l = (*l).min(segment.line))
                        .or_insert(segment.line);
                }
                for (&(source, source_line), &line) in &first {
                    if inspection.anchors.len() >= limits.max_mappings {
                        inspection.truncated = true;
                        break;
                    }
                    inspection.anchors.push(SourceAnchor {
                        path: map.sources[source as usize].clone(),
                        line: source_line + 1,
                        document: GENERATED_KEY.into(),
                        document_line: line + 1,
                    });
                }
                for (index, path) in map.sources.iter().enumerate() {
                    budget.check()?;
                    inspection.nodes.push(MetaNode {
                        depth: 0,
                        label: path.clone(),
                        detail: Some(if map.contents[index].is_some() {
                            "embedded in the map".into()
                        } else {
                            "not embedded".into()
                        }),
                        document: map.contents[index]
                            .as_ref()
                            .map(|_| format!("source/{index}")),
                        warning: None,
                    });
                    let key = format!("source/{index}");
                    let embedded = map.contents[index].clone();
                    if inspection.symbols.len() < limits.max_items {
                        inspection.symbols.push(ArtifactSymbol {
                            name: path.clone(),
                            kind: "source".into(),
                            document: embedded.as_ref().map(|_| key.clone()),
                            line: embedded.as_ref().map(|_| 1),
                            unmapped: embedded
                                .is_none()
                                .then(|| "the map does not embed this source".into()),
                        });
                    }
                    let Some(content) = embedded else {
                        continue;
                    };
                    let mappings: Vec<Mapping> = first
                        .range((index as u32, 0)..(index as u32 + 1, 0))
                        .take(limits.max_mappings)
                        .map(|(&(_, source_line), &line)| Mapping {
                            line: source_line + 1,
                            target: MappingTarget::Document {
                                key: GENERATED_KEY.into(),
                                line: line + 1,
                            },
                        })
                        .collect();
                    inspection.documents.push(DocumentEntry {
                        key: key.clone(),
                        title: path.clone(),
                        provenance: Provenance::Original,
                        tool: None,
                    });
                    let truncated = content.len() > limits.max_document_bytes;
                    let mut content = content;
                    if truncated {
                        let mut cut = limits.max_document_bytes;
                        while !content.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        content.truncate(cut);
                    }
                    let lines = content.lines().count() as u32;
                    originals.push(VirtualDocument {
                        key,
                        title: path.clone(),
                        language: language_of(path),
                        text: content,
                        provenance: Provenance::Original,
                        mappings: mappings
                            .into_iter()
                            .filter(|m| m.line <= lines.max(1))
                            .collect(),
                        unmapped: Some("no generated code comes from this line".into()),
                        truncated,
                        addresses: Vec::new(),
                    });
                }
            }
        }
        inspection.documents.insert(
            0,
            DocumentEntry {
                key: GENERATED_KEY.into(),
                title: input.name.clone(),
                provenance: Provenance::Generated,
                tool: None,
            },
        );
        let truncated = text.len() > limits.max_document_bytes;
        let mut text = text;
        if truncated {
            let mut cut = limits.max_document_bytes;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            inspection
                .warnings
                .push("the generated file is longer than the document limit and was cut".into());
        }
        let shown = text.lines().count() as u32;
        generated_mappings.retain(|m| m.line <= shown.max(1));
        let generated = VirtualDocument {
            key: GENERATED_KEY.into(),
            title: input.name.clone(),
            language: Some("javascript".into()),
            text,
            provenance: Provenance::Generated,
            mappings: generated_mappings,
            unmapped,
            truncated,
            addresses: Vec::new(),
        };
        Ok(Built {
            inspection,
            generated,
            originals,
        })
    }
}

struct Built {
    inspection: Inspection,
    generated: VirtualDocument,
    originals: Vec<VirtualDocument>,
}

fn language_of(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    Some(
        if lower.ends_with(".ts") || lower.ends_with(".tsx") || lower.ends_with(".mts") {
            "typescript"
        } else if lower.ends_with(".js") || lower.ends_with(".jsx") || lower.ends_with(".mjs") {
            "javascript"
        } else {
            return None;
        }
        .into(),
    )
}

impl ArtifactProvider for GeneratedProvider {
    fn id(&self) -> &str {
        "generated"
    }

    fn label(&self) -> &str {
        "Generated JavaScript inspector"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        // Text, not a binary that happens to be named `.js`.
        is_generated_js(probe.name) && !probe.head.contains(&0)
    }

    fn companions(&self, name: &str) -> Vec<String> {
        vec![format!("{name}.map")]
    }

    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        Ok(self.build(input, budget)?.inspection)
    }

    fn document(
        &self,
        input: &ArtifactInput,
        key: &str,
        budget: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        let built = self.build(input, budget)?;
        if key == GENERATED_KEY {
            return Ok(built.generated);
        }
        built
            .originals
            .into_iter()
            .find(|d| d.key == key)
            .ok_or_else(|| ArtifactError::NotFound(key.into()))
    }
}
