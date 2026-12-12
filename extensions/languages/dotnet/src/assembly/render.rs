//! IL text of one type, with the source line each instruction came from.

use std::fmt::Write as _;

use super::il::{ClauseKind, read_body};
use super::metadata::table;
use super::model::{Assembly, Context, MethodInfo, TypeInfo};
use super::pdb::Symbols;
use super::sig;

/// A rendered type: its text (or only its line count), where each method
/// starts, and source lines for instructions.
#[derive(Debug, Default)]
pub struct Rendered {
    pub text: String,
    pub lines: u32,
    /// Method row and the line of its `.method` header.
    pub methods: Vec<(u32, u32)>,
    /// Line, source path and source line.
    pub sources: Vec<(u32, String, u32)>,
    pub warnings: Vec<String>,
}

impl Rendered {
    fn line(&mut self, full: bool, text: impl FnOnce() -> String) {
        self.lines += 1;
        if full {
            self.text.push_str(&text());
            self.text.push('\n');
        }
    }
}

fn visibility_type(flags: u32) -> &'static str {
    match flags & 7 {
        1 | 2 => "public",
        3 => "private",
        4 => "family",
        5 => "assembly",
        6 => "famandassem",
        7 => "famorassem",
        _ => "private",
    }
}

fn visibility_member(flags: u16) -> &'static str {
    match flags & 7 {
        1 => "private",
        2 => "famandassem",
        3 => "assembly",
        4 => "family",
        5 => "famorassem",
        6 => "public",
        _ => "compilercontrolled",
    }
}

pub fn method_header(asm: &Assembly<'_>, m: &MethodInfo) -> String {
    let ctx = Context {
        type_def: Some(m.owner),
        method: Some(m.rid),
    };
    let mut words = vec![visibility_member(m.flags)];
    if m.flags & 0x10 != 0 {
        words.push("static");
    }
    if m.flags & 0x40 != 0 {
        words.push("virtual");
    }
    if m.flags & 0x80 != 0 {
        words.push("hidebysig");
    }
    if m.flags & 0x400 != 0 {
        words.push("abstract");
    }
    if m.flags & 0x800 != 0 {
        words.push("specialname");
    }
    let signature = asm
        .md
        .blob(m.signature)
        .and_then(|b| sig::method_sig(asm, b, &ctx));
    let names = asm.param_names(m);
    match signature {
        Ok(s) => {
            let params: Vec<String> = s
                .params
                .iter()
                .enumerate()
                .map(
                    |(i, ty)| match names.iter().find(|(seq, _)| usize::from(*seq) == i + 1) {
                        Some((_, name)) if !name.is_empty() => format!("{ty} {name}"),
                        _ => ty.clone(),
                    },
                )
                .collect();
            let generics = asm
                .generic_names(table::METHOD_DEF, m.rid)
                .map(|g| format!("<{}>", g.join(", ")))
                .unwrap_or_default();
            format!(
                ".method {} {}{} {}{generics}({})",
                words.join(" "),
                if s.has_this { "instance " } else { "" },
                s.ret,
                m.name,
                params.join(", ")
            )
        }
        Err(e) => format!(
            ".method {} {} /* signature: {e} */",
            words.join(" "),
            m.name
        ),
    }
}

/// Render `ty`. `full`: produce the text (otherwise only lines are
/// counted and names are not resolved).
pub fn render_type(
    asm: &Assembly<'_>,
    ty: &TypeInfo,
    symbols: Option<&Symbols>,
    full: bool,
    check: &dyn Fn() -> bool,
) -> Rendered {
    let mut out = Rendered::default();
    let name = asm
        .type_def_name(ty.rid, '.')
        .unwrap_or_else(|_| ty.name.clone());
    out.line(full, || {
        format!(
            "// {name} ({}) in {} {}",
            ty.kind(asm),
            asm.name,
            asm.version
        )
    });
    out.line(full, || {
        let mut header = format!(
            ".class {}{} {name}",
            visibility_type(ty.flags),
            if ty.flags & 0x20 != 0 {
                " interface abstract"
            } else {
                ""
            }
        );
        if let Some(base) = sig::base_name(asm, ty.extends) {
            let _ = write!(header, " extends {base}");
        }
        header
    });
    out.line(full, || "{".into());
    for f in asm.fields.iter().filter(|f| f.owner == ty.rid) {
        out.line(full, || {
            let ctx = Context {
                type_def: Some(ty.rid),
                method: None,
            };
            let ft = asm
                .md
                .blob(f.signature)
                .and_then(|b| sig::field_type(asm, b, &ctx))
                .unwrap_or_else(|e| format!("/* {e} */"));
            format!(
                "  .field {}{} {ft} {}",
                visibility_member(f.flags),
                if f.flags & 0x10 != 0 { " static" } else { "" },
                f.name
            )
        });
    }
    for p in asm.properties.iter().filter(|p| p.owner == ty.rid) {
        out.line(full, || {
            let ctx = Context {
                type_def: Some(ty.rid),
                method: None,
            };
            let pt = asm
                .md
                .blob(p.signature)
                .and_then(|b| sig::property_type(asm, b, &ctx))
                .unwrap_or_else(|e| format!("/* {e} */"));
            format!("  .property {pt} {}", p.name)
        });
    }
    for m in asm.methods.iter().filter(|m| m.owner == ty.rid) {
        if !check() {
            out.warnings
                .push("stopped before every method was read".into());
            break;
        }
        out.line(full, String::new);
        out.methods.push((m.rid, out.lines + 1));
        out.line(full, || format!("  {}", method_header(asm, m)));
        out.line(full, || "  {".into());
        if m.rva == 0 {
            out.line(full, || {
                "    // no body (abstract, extern or runtime)".into()
            });
            out.line(full, || "  }".into());
            continue;
        }
        let ctx = Context {
            type_def: Some(ty.rid),
            method: Some(m.rid),
        };
        let body = match read_body(asm, m.rva, &ctx, check) {
            Ok(body) => body,
            Err(e) => {
                out.warnings.push(format!("{}.{}: {e}", name, m.name));
                out.line(full, || format!("    // the body cannot be read: {e}"));
                out.line(full, || "  }".into());
                continue;
            }
        };
        out.line(full, || {
            format!(
                "    // Code size {} ({:#x})",
                body.code_size, body.code_size
            )
        });
        out.line(full, || format!("    .maxstack {}", body.max_stack));
        if body.locals_token != 0 {
            out.line(full, || {
                let rid = body.locals_token & 0x00FF_FFFF;
                let types = asm
                    .md
                    .get(table::STAND_ALONE_SIG, rid, 0)
                    .and_then(|b| asm.md.blob(b))
                    .and_then(|b| sig::locals(asm, b, &ctx));
                match types {
                    Ok(types) => {
                        let list: Vec<String> = types
                            .iter()
                            .enumerate()
                            .map(|(i, t)| format!("{t} V_{i}"))
                            .collect();
                        format!(
                            "    .locals {}({})",
                            if body.init_locals { "init " } else { "" },
                            list.join(", ")
                        )
                    }
                    Err(e) => format!("    // locals cannot be read: {e}"),
                }
            });
        }
        for clause in &body.clauses {
            out.line(full, || {
                let handler = match clause.kind {
                    ClauseKind::Catch => format!(
                        "catch {}",
                        asm.type_token_name(clause.extra, 0)
                            .unwrap_or_else(|_| "?".into())
                    ),
                    ClauseKind::Filter => format!("filter IL_{:04x}", clause.extra),
                    ClauseKind::Finally => "finally".into(),
                    ClauseKind::Fault => "fault".into(),
                };
                format!(
                    "    // .try IL_{:04x} to IL_{:04x} {handler} handler IL_{:04x} to IL_{:04x}",
                    clause.try_start, clause.try_end, clause.handler_start, clause.handler_end
                )
            });
        }
        let points = symbols.and_then(|s| s.methods.get(&m.rid).map(|p| (s, p)));
        let mut point = 0;
        let mut current: Option<(String, u32)> = None;
        for instruction in &body.instructions {
            if let Some((symbols, points)) = points {
                while point < points.len() && points[point].offset <= instruction.offset {
                    let p = &points[point];
                    current = (p.line != 0)
                        .then(|| {
                            symbols
                                .documents
                                .get(&p.document)
                                .map(|d| (d.clone(), p.line))
                        })
                        .flatten();
                    point += 1;
                }
            }
            out.line(full, || {
                format!("    IL_{:04x}: {}", instruction.offset, instruction.text)
            });
            if let Some((path, line)) = &current {
                out.sources.push((out.lines, path.clone(), *line));
            }
        }
        out.line(full, || "  }".into());
    }
    out.line(full, || "}".into());
    out
}
