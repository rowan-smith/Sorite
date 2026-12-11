//! Python bytecode listings (Phase 3 025).
//!
//! The selected interpreter lists its own bytecode: a fixed script
//! (`bytecode.py`) compiles the source with `compile()` (nothing is
//! imported or run) or reads a `.pyc` of the interpreter's own version
//! with `marshal`, and prints every code object with `dis`, one record
//! per line. This module plans that run and reads the records into a
//! listing: code object metadata, instructions with offsets and
//! operands, and source lines. The interpreter decides the opcodes, so
//! the listing is right for its version and implementation.

use ide_artifacts::{
    ArtifactError, ArtifactSymbol, DocumentEntry, Inspection, LISTING_KEY, Limits, ListingInput,
    ListingKindInfo, ListingOutput, ListingPlan, ListingProvider, ListingRequest, Mapping,
    MappingTarget, Provenance, SourceAnchor, ToolArg, VirtualDocument,
};

/// The script the interpreter runs.
pub const SCRIPT: &str = include_str!("bytecode.py");

/// The one listing kind.
pub const KIND: &str = "bytecode";

fn is_python(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.ends_with(".py") || lower.ends_with(".pyw") || lower.ends_with(".pyc")
}

/// Undo the script's escaping of `\` and newlines.
fn unescape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push_str("\\n"),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Python bytecode from the selected interpreter.
#[derive(Debug, Default)]
pub struct BytecodeListings;

impl BytecodeListings {
    pub fn new() -> Self {
        Self
    }
}

impl ListingProvider for BytecodeListings {
    fn id(&self) -> &str {
        "bytecode"
    }

    fn label(&self) -> &str {
        "Python bytecode"
    }

    fn kinds(&self, file_name: &str) -> Vec<ListingKindInfo> {
        if is_python(file_name) {
            vec![ListingKindInfo {
                id: KIND.into(),
                label: "Python bytecode".into(),
                profiles: false,
            }]
        } else {
            Vec::new()
        }
    }

    fn plan(&self, input: &ListingInput<'_>) -> Result<Vec<ListingPlan>, String> {
        if !is_python(input.file_name) || input.request.kind != KIND {
            return Err(format!(
                "{} has no `{}` listing",
                input.file_name, input.request.kind
            ));
        }
        // -I: isolated (no user site, no environment, no script folder on
        // the path); -S: no `site`; -B: write no .pyc.
        let mut args: Vec<ToolArg> = ["-I", "-S", "-B", "-c", SCRIPT]
            .into_iter()
            .map(|a| ToolArg::Text(a.into()))
            .collect();
        args.push(ToolArg::Input);
        Ok(vec![ListingPlan {
            tool: "python".into(),
            args,
            env_prefixes: Vec::new(),
            facts: Vec::new(),
        }])
    }

    fn read(
        &self,
        _request: &ListingRequest,
        output: ListingOutput,
        limits: &Limits,
    ) -> Result<(Inspection, VirtualDocument), ArtifactError> {
        Ok(read(output, limits))
    }
}

/// The records the script printed, as a listing.
pub fn read(output: ListingOutput, limits: &Limits) -> (Inspection, VirtualDocument) {
    let mut inspection = Inspection {
        kind: "Python bytecode".into(),
        summary: output.facts,
        ..Inspection::default()
    };
    let mut text = String::new();
    let mut mappings = Vec::new();
    let mut line: u32 = 0;
    let mut file = String::new();
    let mut codes = 0usize;
    let mut push = |text: &mut String, s: &str| {
        text.push_str(s);
        text.push('\n');
        line += 1;
        line
    };
    for record in output.text.lines() {
        let fields: Vec<String> = record.split('\t').map(unescape).collect();
        let field = |i: usize| fields.get(i).map_or("", String::as_str);
        match field(0) {
            "!" => {
                let origin = if field(3) == "pyc" {
                    "a .pyc file"
                } else {
                    "source (compile() only: nothing imported or run)"
                };
                inspection
                    .summary
                    .push(("Implementation".into(), field(1).into()));
                inspection
                    .summary
                    .push(("Python version".into(), field(2).into()));
                push(
                    &mut text,
                    &format!("# {} {}, from {origin}", field(1), field(2)),
                );
            }
            "#" => {
                codes += 1;
                file = field(3).to_owned();
                let depth = field(4).parse::<usize>().unwrap_or(0).min(16);
                push(&mut text, "");
                let at = push(
                    &mut text,
                    &format!(
                        "{}code {}  (line {})",
                        "  ".repeat(depth),
                        field(1),
                        field(2)
                    ),
                );
                if inspection.symbols.len() < limits.max_items {
                    inspection.symbols.push(ArtifactSymbol {
                        name: field(1).into(),
                        kind: if depth == 0 { "module" } else { "code" }.into(),
                        document: Some(LISTING_KEY.into()),
                        line: Some(at),
                        unmapped: None,
                    });
                } else {
                    inspection.truncated = true;
                }
            }
            "=" => {
                push(&mut text, &format!("    {}: {}", field(1), field(2)));
            }
            "@" => {
                let target = if field(5) == ">" { ">>" } else { "  " };
                let at = push(
                    &mut text,
                    format!("  {target} {:>6}  {:<24} {}", field(2), field(3), field(4)).trim_end(),
                );
                if let Ok(source_line) = field(1).parse::<u32>()
                    && source_line > 0
                    && !file.is_empty()
                    && mappings.len() < limits.max_mappings
                {
                    mappings.push(Mapping {
                        line: at,
                        target: MappingTarget::Source {
                            path: file.clone(),
                            line: source_line,
                        },
                    });
                }
            }
            _ => {}
        }
        if text.len() >= limits.max_document_bytes {
            inspection.truncated = true;
            break;
        }
    }
    if text.len() > limits.max_document_bytes {
        let mut cut = limits.max_document_bytes;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        if let Some(end) = text.rfind('\n') {
            text.truncate(end + 1);
        }
        let lines = text.lines().count() as u32;
        mappings.retain(|m| m.line <= lines);
        inspection
            .symbols
            .retain(|s| s.line.is_none_or(|l| l <= lines));
    }
    let truncated = output.truncated || inspection.truncated;
    if truncated {
        inspection.truncated = true;
        inspection
            .warnings
            .push("the listing is longer than the document limit and was cut".into());
    }
    inspection
        .summary
        .push(("Code objects".into(), codes.to_string()));
    for mapping in &mappings {
        if let MappingTarget::Source { path, line } = &mapping.target {
            inspection.anchors.push(SourceAnchor {
                path: path.clone(),
                line: *line,
                document: LISTING_KEY.into(),
                document_line: mapping.line,
            });
        }
    }
    inspection.documents.push(DocumentEntry {
        key: LISTING_KEY.into(),
        title: output.title.clone(),
        provenance: Provenance::Disassembled,
        tool: None,
    });
    let unmapped = Some("this instruction has no source line".to_owned());
    let document = VirtualDocument {
        key: LISTING_KEY.into(),
        title: output.title,
        language: Some("python-bytecode".into()),
        text,
        provenance: Provenance::Disassembled,
        mappings,
        unmapped,
        truncated,
        addresses: Vec::new(),
    };
    (inspection, document)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDS: &str = "!\tCPython\t3.13.1\tsource\n#\t<module>\t1\t/w/m.py\t0\n=\tflags\t0x0\n@\t0\t0\tRESUME\t\t\n@\t1\t2\tLOAD_CONST\t1\t\n#\tf\t3\t/w/m.py\t1\n@\t4\t0\tLOAD_FAST\tx\t>\n@\t-\t2\tRETURN_VALUE\t\t\n";

    fn output(text: &str) -> ListingOutput {
        ListingOutput {
            text: text.into(),
            truncated: false,
            title: "m.py (Python bytecode)".into(),
            facts: vec![("Source".into(), "m.py".into())],
        }
    }

    #[test]
    fn records_become_code_objects_instructions_and_lines() {
        let (inspection, document) = read(output(RECORDS), &Limits::default());
        inspection.check(&Limits::default()).unwrap();
        document.check(&Limits::default()).unwrap();
        assert!(
            inspection
                .summary
                .contains(&("Python version".into(), "3.13.1".into()))
        );
        let names: Vec<&str> = inspection.symbols.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["<module>", "f"]);
        let lines: Vec<&str> = document.text.lines().collect();
        let f = inspection.symbols[1].line.unwrap() as usize;
        assert_eq!(lines[f - 1], "  code f  (line 3)");
        let load = lines.iter().position(|l| l.contains("LOAD_FAST")).unwrap() as u32 + 1;
        assert!(lines[load as usize - 1].contains(">>"));
        assert_eq!(
            document.mapping(load).unwrap().target,
            MappingTarget::Source {
                path: "/w/m.py".into(),
                line: 4
            }
        );
        // Line 0 (RESUME) and `-` have no source line.
        assert_eq!(document.mappings.len(), 2);
        assert_eq!(inspection.anchors.len(), 2);
    }

    #[test]
    fn plans_are_isolated_and_only_for_python_files() {
        let request = ListingRequest::new(KIND, ide_artifacts::BuildProfile::Debug);
        let plans = BytecodeListings
            .plan(&ListingInput {
                file_name: "m.py",
                request: &request,
                text: "",
                context: &[],
            })
            .unwrap();
        assert_eq!(plans[0].tool, "python");
        assert_eq!(
            plans[0].args[..3],
            [
                ToolArg::Text("-I".into()),
                ToolArg::Text("-S".into()),
                ToolArg::Text("-B".into())
            ]
        );
        assert_eq!(plans[0].args.last(), Some(&ToolArg::Input));
        assert!(BytecodeListings.kinds("m.txt").is_empty());
        assert_eq!(BytecodeListings.kinds("cache/m.cpython-313.pyc").len(), 1);
    }

    #[test]
    fn garbage_and_long_output_stay_bounded() {
        let limits = Limits {
            max_document_bytes: 200,
            ..Limits::default()
        };
        let mut text = String::from("!\tCPython\t3.12.0\tsource\n#\t<module>\t1\t/w/m.py\t0\n");
        for i in 0..100 {
            text.push_str(&format!("@\t{i}\t{i}\tNOP\t\t\n\t\t\tjunk\\\n"));
        }
        let (inspection, document) = read(output(&text), &limits);
        document.check(&limits).unwrap();
        assert!(document.truncated && inspection.truncated);
        assert!(
            document
                .mappings
                .iter()
                .all(|m| m.line as usize <= document.text.lines().count())
        );
    }
}
