//! The Java class inspector (`sorite.java/bytecode`, Phase 3 023): class
//! files and JARs. Reads the constant pool, class metadata, fields and
//! methods, and lays each class out as disassembled bytecode with offsets,
//! locals, exception tables and source lines (`LineNumberTable`). Lines
//! map to the source the JAR carries, or to the source path recorded at
//! build time. Decompiled Java comes from Vineflower (Apache-2.0), run by
//! the host when it is installed. Nothing is loaded or executed.

pub mod class;
pub mod opcodes;
pub mod render;

use ide_artifacts::archive::Archive;
use ide_artifacts::{
    ArchiveProvider, ArtifactError, ArtifactInput, ArtifactProvider, ArtifactSymbol, Budget,
    DocumentEntry, Inspection, Mapping, MappingTarget, MetaNode, Probe, Provenance, SourceAnchor,
    ToolArg, ToolRequest, VirtualDocument,
};

use class::ClassFile;

/// Shown when Vineflower cannot be found.
pub const VINEFLOWER_MISSING: &str = "Decompiled Java needs the Vineflower decompiler (Apache-2.0) as a `vineflower` command, for example a script on PATH that runs `java -jar vineflower.jar \"$@\"`. The bytecode view works without it.";

const BYTECODE: &str = "bytecode/";
const JAVA: &str = "java/";

#[derive(Debug, Default)]
pub struct ClassProvider {
    archive: ArchiveProvider,
}

impl ClassProvider {
    pub fn new() -> Self {
        Self::default()
    }
}

fn malformed(e: class::Malformed) -> ArtifactError {
    ArtifactError::Malformed(e.0)
}

fn is_class_file(probe: &Probe<'_>) -> bool {
    probe.head.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE])
        && probe.extension().as_deref() == Some("class")
}

fn is_jar(probe: &Probe<'_>) -> bool {
    (probe.head.starts_with(b"PK\x03\x04") || probe.head.starts_with(b"PK\x05\x06"))
        && matches!(probe.extension().as_deref(), Some("jar" | "war"))
}

/// The classes to show: (member path or file name, bytes).
fn classes<'a>(
    input: &'a ArtifactInput,
    budget: &Budget,
    archive: &mut Option<Archive<'a>>,
) -> Result<Vec<(String, Vec<u8>)>, ArtifactError> {
    if input.bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) {
        return Ok(vec![(input.name.clone(), input.bytes.to_vec())]);
    }
    let zip = archive.insert(Archive::open(&input.bytes, budget)?);
    let members: Vec<(usize, String)> = zip
        .entries
        .iter()
        .filter(|e| !e.is_dir && e.problem.is_none())
        .filter_map(|e| Some((e.index, e.path.clone()?)))
        .filter(|(_, p)| p.ends_with(".class"))
        .collect();
    let mut expanded = 0;
    let mut out = Vec::new();
    for (index, path) in members {
        budget.check()?;
        if out.len() >= budget.limits.max_items {
            break;
        }
        let bytes = zip.read(index, budget, &mut expanded)?;
        out.push((path, bytes));
    }
    Ok(out)
}

fn decompile_request(path: &str, single: bool) -> ToolRequest {
    let mut args = vec![ToolArg::Text("--log-level=error".into())];
    if !single {
        // The class and its nested classes (`Cart$Line`) share the prefix.
        let stem = path.strip_suffix(".class").unwrap_or(path);
        args.push(ToolArg::Text(format!("--only={stem}")));
    }
    args.push(ToolArg::Input);
    ToolRequest {
        tool: "vineflower".into(),
        args,
        language: Some("java".into()),
        missing: VINEFLOWER_MISSING.into(),
    }
}

impl ArtifactProvider for ClassProvider {
    fn id(&self) -> &str {
        "bytecode"
    }

    fn label(&self) -> &str {
        "Java class inspector"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        is_class_file(probe) || is_jar(probe)
    }

    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        let single = input.bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]);
        let mut out = if single {
            Inspection {
                kind: "Java class".into(),
                ..Inspection::default()
            }
        } else {
            // The archive view (members, manifest, text documents), with
            // its class entries replaced by decoded ones.
            self.archive.inspect(input, budget)?
        };
        let mut archive = None;
        let classes = classes(input, budget, &mut archive)?;
        // The archive lists classes by member name; decoded classes
        // replace those entries. A class that cannot be decoded, and the
        // classes of nested archives, stay as the archive lists them.
        let (listed, others): (Vec<ArtifactSymbol>, Vec<ArtifactSymbol>) =
            std::mem::take(&mut out.symbols)
                .into_iter()
                .partition(|s| s.kind == "class");
        out.symbols = others;
        let mut decoded = std::collections::HashSet::new();
        let check = || budget.check().is_ok();
        let mut count = 0usize;
        let mut versions = std::collections::BTreeSet::new();
        for (path, bytes) in &classes {
            budget.check()?;
            if out.nodes.len() + out.symbols.len() + out.documents.len() >= budget.limits.max_items
            {
                out.truncated = true;
                break;
            }
            let class = match ClassFile::parse(bytes) {
                Ok(c) => c,
                Err(e) => {
                    out.warnings.push(format!("{path}: {e}"));
                    continue;
                }
            };
            count += 1;
            versions.insert(class.major);
            decoded.insert(
                path.strip_suffix(".class")
                    .unwrap_or(path)
                    .replace('/', "."),
            );
            let key = format!("{BYTECODE}{path}");
            let name = class.dotted();
            let rendered = render::render(&class, path, &check);
            budget.check()?;
            out.warnings
                .extend(rendered.warnings.iter().take(10).cloned());
            out.documents.push(DocumentEntry {
                key: key.clone(),
                title: format!("{name} (bytecode)"),
                provenance: Provenance::Disassembled,
                tool: None,
            });
            // Nested classes are decompiled inside their outer class.
            if !class.name.contains('$') {
                out.documents.push(DocumentEntry {
                    key: format!("{JAVA}{path}"),
                    title: format!("{name} (Java)"),
                    provenance: Provenance::Decompiled,
                    tool: Some(decompile_request(path, single)),
                });
            }
            out.nodes.push(MetaNode {
                depth: 0,
                label: name.clone(),
                detail: Some(format!("{} (Java {})", class.kind(), class.java_version())),
                document: Some(key.clone()),
                warning: None,
            });
            out.symbols.push(ArtifactSymbol {
                name: name.replace('$', "."),
                kind: class.kind().into(),
                document: Some(key.clone()),
                line: Some(2),
                unmapped: None,
            });
            for field in &class.fields {
                out.nodes.push(MetaNode {
                    depth: 1,
                    label: field.name.clone(),
                    detail: Some(render::field_type(&field.descriptor)),
                    document: Some(key.clone()),
                    warning: None,
                });
            }
            for (index, line) in &rendered.methods {
                let method = &class.methods[*index];
                out.nodes.push(MetaNode {
                    depth: 1,
                    label: render::method_header(&class, method),
                    detail: Some("method".into()),
                    document: Some(key.clone()),
                    warning: None,
                });
                if !method.name.starts_with('<') {
                    out.symbols.push(ArtifactSymbol {
                        name: format!("{}.{}", name.replace('$', "."), method.name),
                        kind: "method".into(),
                        document: Some(key.clone()),
                        line: Some(*line),
                        unmapped: None,
                    });
                }
            }
            let mut last: Option<(u32, &str)> = None;
            for (line, source, source_line) in &rendered.sources {
                if out.anchors.len() >= budget.limits.max_mappings {
                    out.truncated = true;
                    break;
                }
                // One anchor per source line and method run: its first
                // instruction.
                if last == Some((*source_line, source.as_str())) {
                    continue;
                }
                last = Some((*source_line, source.as_str()));
                out.anchors.push(SourceAnchor {
                    path: source.clone(),
                    line: *source_line,
                    document: key.clone(),
                    document_line: *line,
                });
            }
        }
        out.symbols
            .extend(listed.into_iter().filter(|s| !decoded.contains(&s.name)));
        out.summary.push(("Classes".into(), count.to_string()));
        if let (Some(lo), Some(hi)) = (versions.first(), versions.last()) {
            let java = |m: u16| {
                if m <= 48 {
                    format!("1.{}", m - 44)
                } else {
                    (m - 44).to_string()
                }
            };
            out.summary.push((
                "Java".into(),
                if lo == hi {
                    java(*lo)
                } else {
                    format!("{} to {}", java(*lo), java(*hi))
                },
            ));
        }
        out.warnings.truncate(100);
        Ok(out)
    }

    fn document(
        &self,
        input: &ArtifactInput,
        key: &str,
        budget: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        let Some(path) = key.strip_prefix(BYTECODE) else {
            // Archive members (manifest, bundled sources) as the archive
            // inspector shows them.
            return self.archive.document(input, key, budget);
        };
        let single = input.bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]);
        let mut archive = None;
        let bytes = if single {
            if path != input.name {
                return Err(ArtifactError::NotFound(key.into()));
            }
            input.bytes.to_vec()
        } else {
            let zip = archive.insert(Archive::open(&input.bytes, budget)?);
            let index = zip
                .find(path)
                .map(|e| e.index)
                .ok_or_else(|| ArtifactError::NotFound(key.into()))?;
            zip.read(index, budget, &mut 0)?
        };
        let class = ClassFile::parse(&bytes).map_err(malformed)?;
        let check = || budget.check().is_ok();
        let rendered = render::render(&class, path, &check);
        budget.check()?;
        let mut text = rendered.text;
        let mut truncated = false;
        if text.len() > budget.limits.max_document_bytes {
            let mut end = budget.limits.max_document_bytes;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            if let Some(nl) = text.rfind('\n') {
                text.truncate(nl + 1);
            }
            truncated = true;
        }
        let lines = text.lines().count() as u32;
        // The source the JAR carries wins over the recorded path.
        let bundled = class
            .source_path()
            .filter(|p| archive.as_ref().is_some_and(|z| z.find(p).is_some()));
        let mappings: Vec<Mapping> = rendered
            .sources
            .into_iter()
            .filter(|(line, _, _)| *line <= lines)
            .take(budget.limits.max_mappings)
            .map(|(line, path, source_line)| Mapping {
                line,
                target: match &bundled {
                    Some(member) => MappingTarget::Document {
                        key: member.clone(),
                        line: source_line,
                    },
                    None => MappingTarget::Source {
                        path,
                        line: source_line,
                    },
                },
            })
            .collect();
        let unmapped = if class.source_file.is_none() {
            Some("the class records no source file (compiled without -g:source)".into())
        } else if mappings.is_empty() {
            Some("the class records no line numbers (compiled without -g:lines)".into())
        } else {
            Some("this line has no source line (compiler-generated code)".into())
        };
        Ok(VirtualDocument {
            key: key.into(),
            title: format!("{} (bytecode)", class.dotted()),
            language: Some("jvm-bytecode".into()),
            text,
            provenance: Provenance::Disassembled,
            mappings,
            unmapped,
            truncated,
            addresses: Vec::new(),
        })
    }
}
