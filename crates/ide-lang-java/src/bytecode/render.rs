//! A class file laid out as text: the header, fields, and each method's
//! instructions with offsets, locals, exception table and the source
//! line each instruction came from.

use super::class::{self, ClassFile, Member};
use super::opcodes;

/// A class rendered as a disassembled document.
#[derive(Debug, Default)]
pub struct Rendered {
    pub text: String,
    /// Method index and the line of its header.
    pub methods: Vec<(usize, u32)>,
    /// Document line, recorded source path, source line.
    pub sources: Vec<(u32, String, u32)>,
    pub warnings: Vec<String>,
}

struct Out {
    text: String,
    line: u32,
}

impl Out {
    fn push(&mut self, s: &str) {
        self.text.push_str(s);
        self.text.push('\n');
        self.line += 1;
    }
}

/// Lay out `class`. `check` says whether to go on (cancellation and
/// deadline); a method that cannot be decoded is shown with the reason.
pub fn render(class: &ClassFile, path: &str, check: &dyn Fn() -> bool) -> Rendered {
    let mut out = Out {
        text: String::new(),
        line: 0,
    };
    let mut rendered = Rendered::default();
    out.push(&format!(
        "// {path}: Java {} (class file {}.{})",
        class.java_version(),
        class.major,
        class.minor
    ));
    let mut header = modifiers(class.access, Target::Class);
    header.push_str(class.kind());
    header.push(' ');
    header.push_str(&class.dotted());
    if let Some(s) = class
        .super_name
        .as_deref()
        .filter(|s| *s != "java/lang/Object")
    {
        header.push_str(&format!(" extends {}", s.replace('/', ".")));
    }
    if !class.interfaces.is_empty() {
        let word = if class.access & class::ACC_INTERFACE != 0 {
            "extends"
        } else {
            "implements"
        };
        let names: Vec<String> = class
            .interfaces
            .iter()
            .map(|i| i.replace('/', "."))
            .collect();
        header.push_str(&format!(" {word} {}", names.join(", ")));
    }
    out.push(&header);
    let source = class.source_path();
    match &source {
        Some(path) => out.push(&format!("// Source: {path}")),
        None => out.push("// Source: not recorded"),
    }
    if let Some(sig) = &class.signature {
        out.push(&format!("// Signature: {sig}"));
    }
    out.push("{");
    for field in &class.fields {
        let mut line = format!(
            "  {}{} {}",
            modifiers(field.access, Target::Field),
            field_type(&field.descriptor),
            field.name
        );
        if let Some(value) = &field.constant {
            line.push_str(&format!(" = {value}"));
        }
        line.push(';');
        out.push(&line);
    }
    for (index, method) in class.methods.iter().enumerate() {
        if !check() {
            rendered.warnings.push("stopped early".into());
            break;
        }
        out.push("");
        rendered.methods.push((index, out.line + 1));
        out.push(&format!("  {};", method_header(class, method)));
        let Some(code) = &method.code else {
            continue;
        };
        out.push(&format!(
            "    // max_stack {}, max_locals {}, {} bytes",
            code.max_stack,
            code.max_locals,
            code.code.len()
        ));
        let mut locals: Vec<&class::LocalVariable> = code.locals.iter().collect();
        locals.sort_by_key(|l| (l.index, l.start));
        for local in locals {
            out.push(&format!(
                "    // local {} {}: {} (L{}..L{})",
                local.index,
                local.name,
                field_type(&local.descriptor),
                local.start,
                local.start as u32 + local.length as u32
            ));
        }
        let instructions = match opcodes::decode(class, &code.code, check) {
            Ok(i) => i,
            Err(e) => {
                out.push(&format!("    // cannot decode: {e}"));
                rendered
                    .warnings
                    .push(format!("{}.{}: {e}", class.dotted(), method.name));
                continue;
            }
        };
        let mut last_line = None;
        for ins in &instructions {
            let source_line = code
                .lines
                .iter()
                .take_while(|(pc, _)| *pc as u32 <= ins.offset)
                .last()
                .map(|(_, l)| *l as u32);
            let mut text = format!("    L{}: {}", ins.offset, ins.name);
            if !ins.operands.is_empty() {
                text.push(' ');
                text.push_str(&ins.operands);
            }
            if source_line != last_line
                && let Some(l) = source_line
            {
                let pad = 48usize.saturating_sub(text.chars().count()).max(1);
                text.push_str(&" ".repeat(pad));
                text.push_str(&format!("// line {l}"));
            }
            last_line = source_line;
            out.push(&text);
            if let (Some(path), Some(l)) = (&source, source_line) {
                rendered.sources.push((out.line, path.clone(), l));
            }
        }
        for h in &code.handlers {
            let caught = if h.catch_type == 0 {
                "any (finally)".to_owned()
            } else {
                class
                    .class_name(h.catch_type)
                    .map(|n| n.replace('/', "."))
                    .unwrap_or_else(|e| format!("? ({e})"))
            };
            out.push(&format!(
                "    // try L{}..L{} catch {caught} -> L{}",
                h.start, h.end, h.handler
            ));
        }
    }
    out.push("}");
    rendered.text = out.text;
    rendered
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Class,
    Field,
    Method,
}

fn modifiers(access: u16, target: Target) -> String {
    let mut out = String::new();
    let mut add = |flag: u16, word: &str| {
        if access & flag != 0 {
            out.push_str(word);
            out.push(' ');
        }
    };
    add(class::ACC_PUBLIC, "public");
    add(class::ACC_PRIVATE, "private");
    add(class::ACC_PROTECTED, "protected");
    add(class::ACC_STATIC, "static");
    if target != Target::Class || access & class::ACC_INTERFACE == 0 {
        add(class::ACC_FINAL, "final");
    }
    match target {
        Target::Method => {
            add(class::ACC_SYNCHRONIZED, "synchronized");
            add(class::ACC_NATIVE, "native");
            if access & class::ACC_INTERFACE == 0 {
                add(class::ACC_ABSTRACT, "abstract");
            }
            add(class::ACC_BRIDGE, "/* bridge */");
            add(class::ACC_VARARGS, "/* varargs */");
        }
        Target::Field => {
            add(class::ACC_VOLATILE, "volatile");
            add(class::ACC_TRANSIENT, "transient");
        }
        Target::Class => {
            if access & (class::ACC_INTERFACE | class::ACC_ANNOTATION) == 0 {
                add(class::ACC_ABSTRACT, "abstract");
            }
        }
    }
    add(class::ACC_SYNTHETIC, "/* synthetic */");
    out
}

/// `public int add(java.lang.String, int) throws java.io.IOException`
pub fn method_header(class: &ClassFile, method: &Member) -> String {
    let (params, ret) = method_types(&method.descriptor);
    let mut out = modifiers(method.access, Target::Method);
    let simple = class.name.rsplit('/').next().unwrap_or(&class.name);
    match method.name.as_str() {
        "<init>" => out.push_str(&simple.replace('$', ".")),
        "<clinit>" => {
            out.push_str("static {}");
            return out;
        }
        name => {
            out.push_str(&ret);
            out.push(' ');
            out.push_str(name);
        }
    }
    out.push('(');
    out.push_str(&params.join(", "));
    out.push(')');
    if !method.throws.is_empty() {
        let names: Vec<String> = method.throws.iter().map(|t| t.replace('/', ".")).collect();
        out.push_str(&format!(" throws {}", names.join(", ")));
    }
    out
}

/// A field descriptor as a Java type (`[Ljava/lang/String;` is
/// `java.lang.String[]`); a damaged one is shown as written.
pub fn field_type(descriptor: &str) -> String {
    let mut chars = descriptor.chars().peekable();
    match one_type(&mut chars) {
        Some(t) if chars.next().is_none() => t,
        _ => descriptor.to_owned(),
    }
}

/// Parameter types and return type of a method descriptor.
pub fn method_types(descriptor: &str) -> (Vec<String>, String) {
    let mut chars = descriptor.chars().peekable();
    let mut params = Vec::new();
    if chars.next() != Some('(') {
        return (Vec::new(), descriptor.to_owned());
    }
    while chars.peek().is_some_and(|c| *c != ')') {
        match one_type(&mut chars) {
            Some(t) => params.push(t),
            None => return (Vec::new(), descriptor.to_owned()),
        }
        if params.len() > 255 {
            return (Vec::new(), descriptor.to_owned());
        }
    }
    chars.next();
    let ret = if chars.peek() == Some(&'V') {
        chars.next();
        "void".to_owned()
    } else {
        match one_type(&mut chars) {
            Some(t) => t,
            None => return (params, descriptor.to_owned()),
        }
    };
    (params, ret)
}

fn one_type(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    let mut dims = 0;
    while chars.peek() == Some(&'[') {
        chars.next();
        dims += 1;
        if dims > 255 {
            return None;
        }
    }
    let base = match chars.next()? {
        'B' => "byte".to_owned(),
        'C' => "char".to_owned(),
        'D' => "double".to_owned(),
        'F' => "float".to_owned(),
        'I' => "int".to_owned(),
        'J' => "long".to_owned(),
        'S' => "short".to_owned(),
        'Z' => "boolean".to_owned(),
        'L' => {
            let mut name = String::new();
            loop {
                match chars.next()? {
                    ';' => break,
                    '/' => name.push('.'),
                    c => name.push(c),
                }
            }
            name
        }
        _ => return None,
    };
    Some(base + &"[]".repeat(dims))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_read_as_java_types() {
        assert_eq!(field_type("[[Ljava/lang/String;"), "java.lang.String[][]");
        assert_eq!(field_type("J"), "long");
        assert_eq!(field_type("Q"), "Q");
        assert_eq!(
            method_types("(Ljava/lang/String;I[B)V"),
            (
                vec!["java.lang.String".into(), "int".into(), "byte[]".into()],
                "void".into()
            )
        );
        assert_eq!(method_types("(I").1, "(I");
    }
}
