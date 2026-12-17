//! Compiler listings (Phase 3 024): assembly, LLVM IR and Rust MIR as a
//! compiler writes them. This module only reads the text: the lines that
//! map to source (`.loc` in assembly, `!dbg` locations in LLVM IR), the
//! functions with their instruction counts, and a comparison of two
//! listings (a debug and a release build). The host runs the compiler.

use std::collections::{BTreeMap, HashMap};

use ide_artifacts::{
    ArtifactSymbol, DocumentEntry, FunctionChange, Inspection, LISTING_KEY, Mapping, MappingTarget,
    Provenance, SourceAnchor, VirtualDocument,
};

use crate::names;

/// What a listing holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListingKind {
    Assembly,
    LlvmIr,
    Mir,
}

impl ListingKind {
    /// Stable id of the kind (`assembly`, `llvm-ir`, `mir`).
    pub fn id(self) -> &'static str {
        match self {
            ListingKind::Assembly => "assembly",
            ListingKind::LlvmIr => "llvm-ir",
            ListingKind::Mir => "mir",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [ListingKind::Assembly, ListingKind::LlvmIr, ListingKind::Mir]
            .into_iter()
            .find(|k| k.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            ListingKind::Assembly => "assembly",
            ListingKind::LlvmIr => "LLVM IR",
            ListingKind::Mir => "MIR",
        }
    }

    pub fn language(self) -> &'static str {
        match self {
            ListingKind::Assembly => "asm",
            ListingKind::LlvmIr => "llvm",
            ListingKind::Mir => "mir",
        }
    }
}

/// Source lines of a listing's lines, in order, at most `max`.
pub fn mappings(kind: ListingKind, text: &str, max: usize) -> Vec<Mapping> {
    match kind {
        ListingKind::Assembly => asm_mappings(text, max),
        ListingKind::LlvmIr => ir_mappings(text, max),
        ListingKind::Mir => Vec::new(),
    }
}

/// Split a directive's operands, keeping quoted strings whole.
fn operands(rest: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = rest.trim().chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() || c == ',' {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut s = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => {
                        if let Some(n) = chars.next() {
                            s.push(n);
                        }
                    }
                    c => s.push(c),
                }
            }
            out.push(s);
        } else {
            let mut s = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == ',' {
                    break;
                }
                s.push(c);
                chars.next();
            }
            out.push(s);
        }
    }
    out
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || name.starts_with(['/', '\\']) || name.get(1..2) == Some(":") {
        name.to_owned()
    } else {
        format!("{}/{name}", dir.trim_end_matches(['/', '\\']))
    }
}

/// GNU assembler `.file N "dir" "name"` / `.file N "path"` and
/// `.loc N line col` directives: every instruction after a `.loc` comes
/// from that line.
fn asm_mappings(text: &str, max: usize) -> Vec<Mapping> {
    let mut files: HashMap<String, String> = HashMap::new();
    let mut compilation: Option<String> = None;
    let mut cv_files: HashMap<String, String> = HashMap::new();
    let mut current: Option<(String, u32)> = None;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix(".file") {
            let ops = operands(rest);
            if ops.len() >= 2 && ops[0].chars().all(|c| c.is_ascii_digit()) {
                let named = ops.len() >= 3 && !ops[2].starts_with("md5");
                if named && ops[0] == "0" {
                    // DWARF 5: file 0 names the compilation directory,
                    // which relative directories of the others are under.
                    compilation = Some(ops[1].clone());
                }
                let path = if named {
                    join(&ops[1], &ops[2])
                } else {
                    ops[1].clone()
                };
                let path = match &compilation {
                    Some(base) => join(base, &path),
                    None => path,
                };
                if files.len() < 100_000 {
                    files.insert(ops[0].clone(), path);
                }
            }
            continue;
        }
        // CodeView (MSVC targets): `.cv_file N "path" ...` and
        // `.cv_loc function file line column`.
        if let Some(rest) = trimmed.strip_prefix(".cv_file") {
            let ops = operands(rest);
            if ops.len() >= 2 && files.len() < 100_000 {
                cv_files.insert(ops[0].clone(), ops[1].clone());
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix(".cv_loc") {
            let ops = operands(rest);
            current = match (ops.get(1).and_then(|f| cv_files.get(f)), ops.get(2)) {
                (Some(path), Some(n)) => match n.parse::<u32>() {
                    Ok(0) | Err(_) => None,
                    Ok(n) => Some((path.clone(), n)),
                },
                _ => None,
            };
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix(".loc") {
            let ops = operands(rest);
            current = match (ops.first().and_then(|f| files.get(f)), ops.get(1)) {
                (Some(path), Some(n)) => match n.parse::<u32>() {
                    Ok(0) | Err(_) => None,
                    Ok(n) => Some((path.clone(), n)),
                },
                _ => None,
            };
            continue;
        }
        let is_instruction = line.starts_with([' ', '\t'])
            && !trimmed.is_empty()
            && !trimmed.starts_with(['.', '#', ';', '/', '@']);
        if is_instruction && let Some((path, n)) = &current {
            if out.len() >= max {
                break;
            }
            out.push(Mapping {
                line: i as u32 + 1,
                target: MappingTarget::Source {
                    path: path.clone(),
                    line: *n,
                },
            });
        }
    }
    out
}

/// LLVM IR: an instruction's `!dbg !N` names a `DILocation` whose scope
/// leads to a `DIFile`.
fn ir_mappings(text: &str, max: usize) -> Vec<Mapping> {
    // Metadata definitions: `!N = …`.
    let mut metadata: HashMap<&str, &str> = HashMap::new();
    for line in text.lines() {
        if let Some((id, body)) = line.split_once(" = ")
            && id.starts_with('!')
            && id[1..].chars().all(|c| c.is_ascii_digit())
            && metadata.len() < 1_000_000
        {
            metadata.insert(id, body);
        }
    }
    let field = |body: &str, name: &str| -> Option<String> {
        let at = body.find(&format!("{name}: "))? + name.len() + 2;
        let rest = &body[at..];
        if let Some(quoted) = rest.strip_prefix('"') {
            Some(quoted[..quoted.find('"')?].to_owned())
        } else {
            let end = rest.find([',', ')']).unwrap_or(rest.len());
            Some(rest[..end].trim().to_owned())
        }
    };
    let mut file_of_scope: HashMap<String, Option<String>> = HashMap::new();
    let mut resolve_file = |scope: &str| -> Option<String> {
        if let Some(known) = file_of_scope.get(scope) {
            return known.clone();
        }
        let mut id = scope.to_owned();
        let mut found = None;
        for _ in 0..64 {
            let Some(body) = metadata.get(id.as_str()) else {
                break;
            };
            if body.contains("DIFile(") {
                let name = field(body, "filename").unwrap_or_default();
                let dir = field(body, "directory").unwrap_or_default();
                found = Some(join(&dir, &name));
                break;
            }
            match field(body, "file").or_else(|| field(body, "scope")) {
                Some(next) if next.starts_with('!') => id = next,
                _ => break,
            }
        }
        file_of_scope.insert(scope.to_owned(), found.clone());
        found
    };
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if !line.starts_with("  ") {
            continue;
        }
        let Some(at) = line.rfind("!dbg !") else {
            continue;
        };
        let id: String = line[at + 5..]
            .chars()
            .take_while(|c| *c == '!' || c.is_ascii_digit())
            .collect();
        let Some(body) = metadata.get(id.as_str()) else {
            continue;
        };
        if !body.contains("DILocation(") {
            continue;
        }
        let (Some(n), Some(scope)) = (
            field(body, "line").and_then(|l| l.parse::<u32>().ok()),
            field(body, "scope"),
        ) else {
            continue;
        };
        if n == 0 {
            continue;
        }
        let Some(path) = resolve_file(&scope) else {
            continue;
        };
        if out.len() >= max {
            break;
        }
        out.push(Mapping {
            line: i as u32 + 1,
            target: MappingTarget::Source { path, line: n },
        });
    }
    out
}

/// Functions of a listing and the instructions (statements) in each,
/// by demangled name, in order of appearance.
pub fn functions(kind: ListingKind, text: &str) -> Vec<(String, usize)> {
    scan(kind, text)
        .into_iter()
        .map(|(n, c, _)| (n, c))
        .collect()
}

/// The label a line of assembly defines (`name:`, perhaps followed by a
/// comment such as clang's `# @name`).
fn label_of(line: &str) -> Option<&str> {
    let (head, rest) = line
        .split_once([' ', '\t'])
        .map_or((line, ""), |(h, r)| (h, r.trim_start()));
    let label = head.strip_suffix(':')?;
    (rest.is_empty() || rest.starts_with(['#', ';', '/', '@'])).then_some(label)
}

/// A label without the quotes an assembler needs around some names;
/// `None` for an unbalanced quote.
fn unquote(label: &str) -> Option<&str> {
    match label.strip_prefix('"') {
        Some(rest) => rest.strip_suffix('"').filter(|r| !r.contains('"')),
        None => Some(label),
    }
}

/// Functions of a listing and the (1-based) line each starts on.
pub fn function_lines(kind: ListingKind, text: &str) -> Vec<(String, u32)> {
    scan(kind, text)
        .into_iter()
        .map(|(n, _, l)| (n, l))
        .collect()
}

fn scan(kind: ListingKind, text: &str) -> Vec<(String, usize, u32)> {
    let mut out: Vec<(String, usize, u32)> = Vec::new();
    let mut open = false;
    // Mach-O (Apple targets): every label that starts with `L` or `l` is
    // assembler-local, and every C-level name has a leading underscore.
    let mach_o = kind == ListingKind::Assembly && text.contains("__TEXT,");
    for (index, line) in text.lines().enumerate() {
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        match kind {
            ListingKind::Assembly => {
                if !line.starts_with([' ', '\t'])
                    && let Some(label) = label_of(line)
                    // MSVC targets quote names that need it (`"?f@@YAHH@Z":`).
                    && let Some(label) = unquote(label)
                    && !label.is_empty()
                    && !label.starts_with(['.', '"', '#'])
                    && !(mach_o && label.starts_with(['L', 'l']))
                    && !(label.starts_with('L')
                        && label
                            .chars()
                            .nth(1)
                            .is_some_and(|c| c.is_ascii_uppercase() || c == '_'))
                    && !label.starts_with("Ltmp")
                    && !label.contains(char::is_whitespace)
                {
                    let name = if mach_o {
                        label.strip_prefix('_').unwrap_or(label)
                    } else {
                        label
                            .strip_prefix('_')
                            .filter(|l| l.starts_with("_Z") || l.starts_with("_R"))
                            .unwrap_or(label)
                    };
                    out.push((names::demangle(name), 0, number));
                    open = true;
                } else if open {
                    let t = line.trim_start();
                    if line.starts_with([' ', '\t'])
                        && !t.is_empty()
                        && !t.starts_with(['.', '#', ';', '/', '@'])
                        && let Some(last) = out.last_mut()
                    {
                        last.1 += 1;
                    }
                }
            }
            ListingKind::LlvmIr => {
                if let Some(rest) = line.strip_prefix("define ") {
                    let name = rest
                        .split_once('@')
                        .map(|(_, n)| n.split('(').next().unwrap_or(n).trim_matches('"'))
                        .unwrap_or("?");
                    out.push((names::demangle(name), 0, number));
                    open = true;
                } else if line == "}" {
                    open = false;
                } else if open {
                    let t = line.trim();
                    if line.starts_with("  ")
                        && !t.is_empty()
                        && !t.starts_with(';')
                        && let Some(last) = out.last_mut()
                    {
                        last.1 += 1;
                    }
                }
            }
            ListingKind::Mir => {
                if let Some(rest) = line.strip_prefix("fn ") {
                    let name = rest.split('(').next().unwrap_or(rest).trim();
                    out.push((name.to_owned(), 0, number));
                    open = true;
                } else if line == "}" {
                    open = false;
                } else if open {
                    let t = line.trim();
                    if t.ends_with(';')
                        && !t.starts_with("debug ")
                        && !t.starts_with("let ")
                        && let Some(last) = out.last_mut()
                    {
                        last.1 += 1;
                    }
                }
            }
        }
        if out.len() >= 100_000 {
            break;
        }
    }
    out
}

/// A listing as an inspection with one read-only document: the summary
/// (`facts`, name and value pairs the host knows), the functions as
/// symbols on their lines, and source anchors from the mappings, so the
/// usual artifact navigation works in both directions. `text` is already
/// bounded by the host (`truncated` says whether it was cut).
pub fn inspection(
    kind: ListingKind,
    text: String,
    truncated: bool,
    title: String,
    facts: Vec<(String, String)>,
    limits: &ide_artifacts::Limits,
) -> (Inspection, VirtualDocument) {
    let mappings = mappings(kind, &text, limits.max_mappings);
    let mut inspection = Inspection {
        kind: format!("Compiler listing ({})", kind.label()),
        summary: facts,
        ..Inspection::default()
    };
    inspection.documents.push(DocumentEntry {
        key: LISTING_KEY.into(),
        title: title.clone(),
        provenance: Provenance::Generated,
        tool: None,
    });
    for (name, line) in function_lines(kind, &text) {
        if inspection.symbols.len() >= limits.max_items {
            inspection.truncated = true;
            break;
        }
        inspection.symbols.push(ArtifactSymbol {
            name,
            kind: "function".into(),
            document: Some(LISTING_KEY.into()),
            line: Some(line),
            unmapped: None,
        });
    }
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
    let unmapped = match kind {
        ListingKind::Mir => Some("MIR does not record source lines per statement".to_owned()),
        _ if mappings.is_empty() => {
            Some("the compiler wrote no source lines (no debug information)".to_owned())
        }
        _ => None,
    };
    if truncated {
        inspection.truncated = true;
        inspection
            .warnings
            .push("the listing is longer than the document limit and was cut".into());
    }
    let document = VirtualDocument {
        key: LISTING_KEY.into(),
        title,
        language: Some(kind.language().into()),
        text,
        provenance: Provenance::Generated,
        mappings,
        unmapped,
        truncated,
        addresses: Vec::new(),
    };
    (inspection, document)
}

/// Functions whose instruction counts differ between two listings, by
/// name, at most `limit`.
pub fn compare(kind: ListingKind, before: &str, after: &str, limit: usize) -> Vec<FunctionChange> {
    let mut all: BTreeMap<String, (Option<usize>, Option<usize>)> = BTreeMap::new();
    for (name, n) in functions(kind, before) {
        let e = all.entry(name).or_default();
        e.0 = Some(e.0.unwrap_or(0) + n);
    }
    for (name, n) in functions(kind, after) {
        let e = all.entry(name).or_default();
        e.1 = Some(e.1.unwrap_or(0) + n);
    }
    all.into_iter()
        .filter(|(_, (b, a))| b != a)
        .take(limit)
        .map(|(name, (before, after))| FunctionChange {
            name,
            before,
            after,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "\t.file\t\"a.c\"\n\t.file\t0 \"/w\" \"a.c\" md5 0x1\n_Z2sqi:\n\t.loc\t0 1 0\n\tpushq\t%rbp\n\t.loc\t0 2 10 prologue_end\n\timull\t%edi, %edi\n.Ltmp0:\n\tretq\n";

    /// Apple targets (Mach-O): `L`/`l` labels are assembler-local and C
    /// names carry a leading underscore.
    #[test]
    fn mach_o_locals_are_not_functions() {
        let text = "\t.section\t__TEXT,__text,regular,pure_instructions\n\t.globl\t__ZN6shapes4areaERKNS_4RectE\n__ZN6shapes4areaERKNS_4RectE:           ; @_ZN6shapes4areaERKNS_4RectE\nLfunc_begin0:\n\tsub\tsp, sp, #16\nLtmp1:\n\tret\nLfunc_end0:\n_main:\n\tmov\tw0, #0\n\tret\nltmp0:\nLdebug_info_start0:\n";
        assert_eq!(
            functions(ListingKind::Assembly, text),
            [
                ("shapes::area(shapes::Rect const&)".into(), 2),
                ("main".into(), 2)
            ]
        );
    }

    /// MSVC targets quote decorated names; they are unquoted and
    /// demangled like any other.
    #[test]
    fn quoted_msvc_names_are_functions() {
        let text = "\"?area@shapes@@YAHAEBURect@1@@Z\":       # @\"?area@shapes@@YAHAEBURect@1@@Z\"\n\tmovl\t(%rcx), %eax\n\tretq\nmain:                                   # @main\n\txorl\t%eax, %eax\n\tretq\n\"bad:\n";
        assert_eq!(
            functions(ListingKind::Assembly, text),
            [
                ("shapes::area(shapes::Rect const&)".into(), 2),
                ("main".into(), 2)
            ]
        );
    }

    #[test]
    fn assembly_lines_map_through_loc() {
        let m = mappings(ListingKind::Assembly, ASM, 100);
        let lines: Vec<(u32, String, u32)> = m
            .into_iter()
            .map(|m| match m.target {
                MappingTarget::Source { path, line } => (m.line, path, line),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            lines,
            [
                (5, "/w/a.c".into(), 1),
                (7, "/w/a.c".into(), 2),
                (9, "/w/a.c".into(), 2)
            ]
        );
        assert_eq!(
            functions(ListingKind::Assembly, ASM),
            [("sq(int)".into(), 3)]
        );
    }

    #[test]
    fn codeview_lines_map_through_cv_loc() {
        let asm = "\t.cv_file\t1 \"C:\\\\w\\\\src\\\\lib.rs\" \"AB\" 1\nf:\n\t.cv_func_id 0\n\t.cv_loc\t0 1 9 0\n\tret\n";
        assert_eq!(
            mappings(ListingKind::Assembly, asm, 10),
            [Mapping {
                line: 5,
                target: MappingTarget::Source {
                    path: "C:\\w\\src\\lib.rs".into(),
                    line: 9
                }
            }]
        );
    }

    #[test]
    fn relative_directories_are_under_the_compilation_directory() {
        let asm = "\t.file\t0 \"/w\" \"/w/src/a.c\" md5 0x1\n\t.file\t1 \"src\" \"a.c\" md5 0x1\nf:\n\t.loc\t1 3 0\n\tret\n";
        assert_eq!(
            mappings(ListingKind::Assembly, asm, 10)[0].target,
            MappingTarget::Source {
                path: "/w/src/a.c".into(),
                line: 3
            }
        );
        let clang = "_Z1fv:                                  # @_Z1fv\n# %bb.0:\n\tret\n";
        assert_eq!(functions(ListingKind::Assembly, clang), [("f()".into(), 1)]);
    }

    #[test]
    fn ir_lines_map_through_dilocation() {
        let ir = "define i32 @f(i32 %x) !dbg !4 {\n  %1 = mul i32 %x, %x, !dbg !9\n  ret i32 %1, !dbg !9\n}\n!1 = !DIFile(filename: \"a.c\", directory: \"/w\")\n!4 = distinct !DISubprogram(name: \"f\", scope: !1, file: !1, line: 1)\n!9 = !DILocation(line: 2, column: 3, scope: !4)\n";
        let m = mappings(ListingKind::LlvmIr, ir, 10);
        assert_eq!(m.len(), 2);
        assert_eq!(
            m[0].target,
            MappingTarget::Source {
                path: "/w/a.c".into(),
                line: 2
            }
        );
        assert_eq!(functions(ListingKind::LlvmIr, ir), [("f".into(), 2)]);
    }

    #[test]
    fn listings_compare_by_function() {
        let before = "f:\n\tnop\n\tnop\ng:\n\tret\n";
        let after = "f:\n\tnop\n";
        assert_eq!(
            compare(ListingKind::Assembly, before, after, 10),
            [
                FunctionChange {
                    name: "f".into(),
                    before: Some(2),
                    after: Some(1)
                },
                FunctionChange {
                    name: "g".into(),
                    before: Some(1),
                    after: None
                }
            ]
        );
    }
}
