//! .NET assembly inspection (Phase 3 022): the `sorite.csharp/assembly`
//! artifact provider.
//!
//! The metadata reader here is Sorite's own: small, safe Rust, reading
//! only what the viewer shows (PE headers, metadata tables, signatures,
//! method bodies, portable PDB sequence points) with every offset, count
//! and depth checked. No assembly is loaded or run. Decompiled C# comes
//! from ILSpy's `ilspycmd` (MIT) when the person has installed it, run by
//! the host under supervision; without it the IL view still works.

pub mod il;
pub mod metadata;
pub mod model;
pub mod pdb;
pub mod reader;
pub mod render;
pub mod sig;

use std::collections::BTreeMap;

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, ArtifactSymbol, Budget, DocumentEntry,
    Inspection, Mapping, MappingTarget, MetaNode, Probe, Provenance, SourceAnchor, ToolArg,
    ToolRequest, VirtualDocument,
};

use model::Assembly;

/// The message shown when `ilspycmd` is not installed.
pub const ILSPY_MISSING: &str = "Decompiled C# needs ILSpy's command-line decompiler (MIT). \
Install it with `dotnet tool install --global ilspycmd`; the IL view works without it.";

/// Inspects managed assemblies (`.dll`, `.exe`, `.winmd`).
#[derive(Debug, Default)]
pub struct AssemblyProvider;

impl AssemblyProvider {
    pub fn new() -> Self {
        Self
    }
}

fn malformed(e: reader::Malformed) -> ArtifactError {
    ArtifactError::Malformed(e.0)
}

fn il_key(reflection: &str) -> String {
    format!("il/{reflection}")
}

fn cs_key(reflection: &str) -> String {
    format!("cs/{reflection}")
}

/// Read the symbols for this assembly: embedded first, then a `.pdb`
/// beside it. A PDB of another build is ignored with a warning.
fn symbols(
    asm: &Assembly<'_>,
    input: &ArtifactInput,
    budget: &Budget,
    warnings: &mut Vec<String>,
) -> Option<pdb::Symbols> {
    let expected = pdb::expected_id(&asm.image);
    match pdb::embedded(&asm.image, budget.limits.max_entry_bytes) {
        Ok(Some(bytes)) => match pdb::read(&bytes, expected) {
            Ok(s) => return Some(s),
            Err(e) => warnings.push(format!("embedded symbols: {e}")),
        },
        Ok(None) => {}
        Err(e) => warnings.push(format!("embedded symbols: {e}")),
    }
    let name = pdb_name(&input.name);
    match input.companion(&name) {
        Some(bytes) => match pdb::read(bytes, expected) {
            Ok(s) => Some(s),
            Err(e) => {
                warnings.push(format!("{name}: {e}; source lines are not shown"));
                None
            }
        },
        None => {
            warnings.push(format!(
                "no symbols ({name} not found): IL is not mapped to source lines"
            ));
            None
        }
    }
}

fn pdb_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, _)) => format!("{stem}.pdb"),
        None => format!("{name}.pdb"),
    }
}

/// Whether the PE header in `head` names a CLI (.NET) header: `None` when
/// the header is not within `head`, so the full read decides. A native
/// DLL (no CLI header) is left to the native inspector.
fn has_cli_header(head: &[u8]) -> Option<bool> {
    let u16_at = |at: usize| {
        head.get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let u32_at = |at: usize| {
        head.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let pe = u32_at(0x3c)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return Some(false);
    }
    let optional = pe + 24;
    let directories = match u16_at(optional)? {
        0x10b => optional + 96,
        0x20b => optional + 112,
        _ => return Some(false),
    };
    let count = u32_at(directories - 4)?;
    if count <= 14 {
        return Some(false);
    }
    Some(u32_at(directories + 14 * 8)? != 0)
}

fn check_of(budget: &Budget) -> impl Fn() -> bool + '_ {
    move || budget.check().is_ok()
}

impl ArtifactProvider for AssemblyProvider {
    fn id(&self) -> &str {
        "assembly"
    }

    fn label(&self) -> &str {
        ".NET assembly inspector"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        probe.head.starts_with(b"MZ")
            && matches!(probe.extension().as_deref(), Some("dll" | "exe" | "winmd"))
            && has_cli_header(probe.head) != Some(false)
    }

    fn companions(&self, name: &str) -> Vec<String> {
        vec![pdb_name(name)]
    }

    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        let asm = Assembly::read(&input.bytes).map_err(malformed)?;
        budget.check()?;
        let mut out = Inspection {
            kind: ".NET assembly".into(),
            ..Inspection::default()
        };
        out.summary.push(("Name".into(), asm.name.clone()));
        if !asm.version.is_empty() {
            out.summary.push(("Version".into(), asm.version.clone()));
        }
        out.summary.push(("Runtime".into(), asm.md.version.clone()));
        out.summary
            .push(("Types".into(), asm.types.len().to_string()));
        let symbols = symbols(&asm, input, budget, &mut out.warnings);
        out.summary.push((
            "Symbols".into(),
            if symbols.is_some() {
                "portable PDB".into()
            } else {
                "none".into()
            },
        ));
        out.nodes.push(MetaNode {
            depth: 0,
            label: "References".into(),
            detail: Some(asm.references.len().to_string()),
            document: None,
            warning: None,
        });
        for reference in &asm.references {
            out.nodes.push(MetaNode {
                depth: 1,
                label: reference.clone(),
                detail: None,
                document: None,
                warning: None,
            });
        }
        // Namespaces, then types (outermost first), then members.
        let mut namespaces: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for ty in &asm.types {
            if ty.name == "<Module>" {
                continue;
            }
            let mut outer = ty;
            for _ in 0..model::MAX_DEPTH {
                match outer.enclosing.and_then(|o| asm.type_def(o).ok()) {
                    Some(o) => outer = o,
                    None => break,
                }
            }
            namespaces
                .entry(outer.namespace.clone())
                .or_default()
                .push(ty.rid);
        }
        let limit = budget.limits.max_items;
        'namespaces: for (namespace, types) in &namespaces {
            out.nodes.push(MetaNode {
                depth: 0,
                label: if namespace.is_empty() {
                    "(global namespace)".into()
                } else {
                    namespace.clone()
                },
                detail: None,
                document: None,
                warning: None,
            });
            for rid in types {
                budget.check()?;
                if out.nodes.len() + out.symbols.len() >= limit {
                    out.truncated = true;
                    break 'namespaces;
                }
                let ty = asm.type_def(*rid).map_err(malformed)?;
                let display = asm.type_def_name(*rid, '.').map_err(malformed)?;
                let reflection = asm.type_def_name(*rid, '+').map_err(malformed)?;
                let key = il_key(&reflection);
                let rendered =
                    render::render_type(&asm, ty, symbols.as_ref(), false, &check_of(budget));
                budget.check()?;
                out.warnings
                    .extend(rendered.warnings.iter().take(20).cloned());
                let kind = ty.kind(&asm);
                out.documents.push(DocumentEntry {
                    key: key.clone(),
                    title: format!("{display} (IL)"),
                    provenance: Provenance::Disassembled,
                    tool: None,
                });
                out.documents.push(DocumentEntry {
                    key: cs_key(&reflection),
                    title: format!("{display} (C#)"),
                    provenance: Provenance::Decompiled,
                    tool: Some(ToolRequest {
                        tool: "ilspycmd".into(),
                        args: vec![
                            ToolArg::Text("-t".into()),
                            ToolArg::Text(reflection.clone()),
                            ToolArg::Input,
                        ],
                        language: Some("csharp".into()),
                        missing: ILSPY_MISSING.into(),
                    }),
                });
                out.nodes.push(MetaNode {
                    depth: 1,
                    label: display
                        .strip_prefix(&format!("{namespace}."))
                        .unwrap_or(&display)
                        .to_owned(),
                    detail: Some(kind.into()),
                    document: Some(key.clone()),
                    warning: None,
                });
                out.symbols.push(ArtifactSymbol {
                    name: display.clone(),
                    kind: kind.into(),
                    document: Some(key.clone()),
                    line: Some(2),
                    unmapped: None,
                });
                for (method, line) in &rendered.methods {
                    let Some(m) = asm.methods.iter().find(|m| m.rid == *method) else {
                        continue;
                    };
                    out.nodes.push(MetaNode {
                        depth: 2,
                        label: m.name.clone(),
                        detail: Some("method".into()),
                        document: Some(key.clone()),
                        warning: None,
                    });
                    out.symbols.push(ArtifactSymbol {
                        name: format!("{display}.{}", m.name),
                        kind: "method".into(),
                        document: Some(key.clone()),
                        line: Some(*line),
                        unmapped: None,
                    });
                }
                for f in asm.fields.iter().filter(|f| f.owner == *rid) {
                    out.nodes.push(MetaNode {
                        depth: 2,
                        label: f.name.clone(),
                        detail: Some("field".into()),
                        document: Some(key.clone()),
                        warning: None,
                    });
                }
                for p in asm.properties.iter().filter(|p| p.owner == *rid) {
                    out.nodes.push(MetaNode {
                        depth: 2,
                        label: p.name.clone(),
                        detail: Some("property".into()),
                        document: Some(key.clone()),
                        warning: None,
                    });
                }
                for (line, path, source_line) in &rendered.sources {
                    if out.anchors.len() >= budget.limits.max_mappings {
                        out.truncated = true;
                        break;
                    }
                    // One anchor per source line: its first instruction.
                    if out.anchors.last().is_some_and(|a| {
                        a.path == *path && a.line == *source_line && a.document == key
                    }) {
                        continue;
                    }
                    out.anchors.push(SourceAnchor {
                        path: path.clone(),
                        line: *source_line,
                        document: key.clone(),
                        document_line: *line,
                    });
                }
            }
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
        let reflection = key
            .strip_prefix("il/")
            .ok_or_else(|| ArtifactError::NotFound(key.into()))?;
        let asm = Assembly::read(&input.bytes).map_err(malformed)?;
        let ty = asm
            .types
            .iter()
            .find(|t| asm.type_def_name(t.rid, '+').is_ok_and(|n| n == reflection))
            .ok_or_else(|| ArtifactError::NotFound(key.into()))?;
        let mut warnings = Vec::new();
        let symbols = symbols(&asm, input, budget, &mut warnings);
        let rendered = render::render_type(&asm, ty, symbols.as_ref(), true, &check_of(budget));
        budget.check()?;
        let mut text = rendered.text;
        let mut truncated = false;
        if text.len() > budget.limits.max_document_bytes {
            let mut end = budget.limits.max_document_bytes;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            truncated = true;
        }
        let line_count = text.lines().count() as u32;
        let mappings: Vec<Mapping> = rendered
            .sources
            .into_iter()
            .filter(|(line, _, _)| *line <= line_count)
            .take(budget.limits.max_mappings)
            .map(|(line, path, source_line)| Mapping {
                line,
                target: MappingTarget::Source {
                    path,
                    line: source_line,
                },
            })
            .collect();
        let unmapped = if symbols.is_none() {
            Some(warnings.join("; "))
        } else {
            Some("compiler-generated code has no source line".into())
        };
        Ok(VirtualDocument {
            key: key.into(),
            title: format!("{} (IL)", reflection.replace('+', ".")),
            language: Some("il".into()),
            text,
            provenance: Provenance::Disassembled,
            mappings,
            unmapped,
            truncated,
            addresses: Vec::new(),
        })
    }
}
