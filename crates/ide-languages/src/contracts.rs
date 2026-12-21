//! Contract files and the code generated from them (P4-015): protobuf,
//! FlatBuffers and Thrift, as cross-language relation anchors.
//!
//! - **Contract side**: the declarations of a `.proto`, `.fbs` or
//!   `.thrift` file (messages, tables, structs, enums, unions, services),
//!   read line by line outside comments, plus the file itself.
//! - **Generated side**: a file is generated from a contract only when its
//!   first lines carry the generator's own marker and the input can be
//!   named: protoc's `source: x.proto` line, or the naming rule of flatc
//!   (`x_generated.h` from `x.fbs`) and of the Thrift C++ generator
//!   (`x_types.h` from `x.thrift`). Its type declarations (from the
//!   syntax index) are anchored under the contract name they were
//!   generated for: the same name, or a name the generator derives from
//!   it (`SchemaBuilder`, `CartServiceClient`), said in the evidence.
//!
//! Nothing here guesses from names alone: a declaration is linked only
//! inside a file whose metadata names the contract file. Contract files
//! are matched by file name; two contract files with the same name make
//! the link ambiguous, and the host says so.

use std::sync::Arc;

use ide_language_api::relations::{
    Anchor, DeclaredName, End, FileInput, MAX_ANCHORS_PER_FILE, RelationKind, RelationProvider,
    RelationSpec, clip, utf16_column,
};

/// Lines of a generated file read for its generator's marker.
const HEADER_LINES: usize = 20;

/// The contract formats Sorite links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Idl {
    Protobuf,
    FlatBuffers,
    Thrift,
}

impl Idl {
    pub const ALL: [Idl; 3] = [Idl::Protobuf, Idl::FlatBuffers, Idl::Thrift];

    pub fn key(self) -> &'static str {
        match self {
            Idl::Protobuf => "proto",
            Idl::FlatBuffers => "fbs",
            Idl::Thrift => "thrift",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Idl::Protobuf => "protobuf",
            Idl::FlatBuffers => "FlatBuffers",
            Idl::Thrift => "Thrift",
        }
    }

    /// Keywords that declare a linkable name.
    fn keywords(self) -> &'static [&'static str] {
        match self {
            Idl::Protobuf => &["message", "enum", "service"],
            Idl::FlatBuffers => &["table", "struct", "enum", "union", "rpc_service"],
            Idl::Thrift => &["struct", "union", "exception", "enum", "service", "senum"],
        }
    }

    /// Suffixes the generator adds to a contract name for the types it
    /// derives from it (a builder, a client, a service base).
    fn derived_suffixes(self) -> &'static [&'static str] {
        match self {
            Idl::Protobuf => &[
                "BlockingStub",
                "FutureStub",
                "ImplBase",
                "Client",
                "Server",
                "Base",
                "Grpc",
                "Stub",
            ],
            Idl::FlatBuffers => &["Builder", "Traits", "T"],
            Idl::Thrift => &[
                "ConcurrentClient",
                "ProcessorFactory",
                "IfFactory",
                "Processor",
                "Client",
                "Null",
                "If",
            ],
        }
    }
}

/// The contract side: declarations of one format's files.
#[derive(Debug)]
pub struct ContractDeclarations {
    idl: Idl,
    spec: RelationSpec,
}

/// The generated side: files generated from contracts.
#[derive(Debug)]
pub struct GeneratedBindings {
    spec: RelationSpec,
}

/// Every contract provider: one per format, and the generated side.
pub fn providers() -> Vec<Arc<dyn RelationProvider>> {
    let mut out: Vec<Arc<dyn RelationProvider>> = Idl::ALL
        .into_iter()
        .map(|idl| {
            Arc::new(ContractDeclarations {
                idl,
                spec: RelationSpec {
                    id: match idl {
                        Idl::Protobuf => "sorite.relations.protobuf",
                        Idl::FlatBuffers => "sorite.relations.flatbuffers",
                        Idl::Thrift => "sorite.relations.thrift",
                    },
                    kinds: &[RelationKind::GeneratorInput, RelationKind::ContractBinding],
                    extensions: match idl {
                        Idl::Protobuf => &["proto"],
                        Idl::FlatBuffers => &["fbs"],
                        Idl::Thrift => &["thrift"],
                    },
                    file_names: &[],
                    heuristic: false,
                },
            }) as Arc<dyn RelationProvider>
        })
        .collect();
    out.push(Arc::new(GeneratedBindings {
        spec: RelationSpec {
            id: "sorite.relations.generated",
            kinds: &[RelationKind::GeneratorInput, RelationKind::ContractBinding],
            extensions: GENERATED_EXTENSIONS,
            file_names: &[],
            heuristic: false,
        },
    }));
    out
}

/// Extensions protoc, flatc and the Thrift generator write that Sorite
/// has a declaration query for (or links at file level only).
const GENERATED_EXTENSIONS: &[&str] = &[
    "h", "hh", "hpp", "cc", "cpp", "cxx", "tcc", "go", "cs", "java", "py", "pyi", "rs", "ts", "js",
    "kt", "swift", "dart", "php", "rb",
];

/// `line` with comments removed, given whether a block comment is open;
/// returns the code (same byte offsets, comments as spaces) and whether a
/// block comment is still open.
fn strip_comments(line: &str, mut in_block: bool, hash_comments: bool) -> (String, bool) {
    let mut out = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut quoted = false;
    while i < bytes.len() {
        if in_block {
            if line[i..].starts_with("*/") {
                in_block = false;
                out.push_str("  ");
                i += 2;
            } else {
                let c = line[i..].chars().next().unwrap_or(' ');
                out.extend(std::iter::repeat_n(' ', c.len_utf8()));
                i += c.len_utf8();
            }
            continue;
        }
        let rest = &line[i..];
        if !quoted && (rest.starts_with("//") || (hash_comments && rest.starts_with('#'))) {
            break;
        }
        if !quoted && rest.starts_with("/*") {
            in_block = true;
            out.push_str("  ");
            i += 2;
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        if c == '"' {
            quoted = !quoted;
        }
        out.push(c);
        i += c.len_utf8();
    }
    (out, in_block)
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

impl RelationProvider for ContractDeclarations {
    fn spec(&self) -> &RelationSpec {
        &self.spec
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        let idl = self.idl;
        let file = input.file_name();
        // Matched without case: generators change it (flatc's Rust output
        // for `Order.fbs` is `order_generated.rs`), and so do file systems.
        let lower = file.to_lowercase();
        out.push(Anchor {
            kind: RelationKind::GeneratorInput,
            end: End::Target,
            key: clip(&format!("{}:{lower}", idl.key())),
            name: clip(file),
            line: 0,
            character: 0,
            evidence: format!("{} contract", idl.label()),
            file_level: true,
        });
        // Open declarations by brace depth, for nested protobuf messages.
        let mut scopes: Vec<(usize, String)> = Vec::new();
        let mut depth = 0usize;
        let mut pending: Option<String> = None;
        let mut in_block = false;
        for (n, raw) in input.text.lines().enumerate() {
            if out.len() >= MAX_ANCHORS_PER_FILE {
                break;
            }
            let (code, open) = strip_comments(raw, in_block, idl == Idl::Thrift);
            in_block = open;
            let mut i = 0;
            let bytes = code.as_bytes();
            while i < bytes.len() {
                let c = code[i..].chars().next().unwrap_or(' ');
                if c == '{' {
                    depth += 1;
                    if let Some(name) = pending.take() {
                        scopes.push((depth, name));
                    }
                    i += 1;
                    continue;
                }
                if c == '}' {
                    if scopes.last().is_some_and(|(d, _)| *d == depth) {
                        scopes.pop();
                    }
                    depth = depth.saturating_sub(1);
                    i += 1;
                    continue;
                }
                if !is_name_char(c)
                    || (i > 0 && code[..i].chars().next_back().is_some_and(is_name_char))
                {
                    i += c.len_utf8();
                    continue;
                }
                let word_end = code[i..]
                    .find(|c: char| !is_name_char(c))
                    .map(|e| i + e)
                    .unwrap_or(code.len());
                let word = &code[i..word_end];
                if idl.keywords().contains(&word) {
                    let after = &code[word_end..];
                    let name_start = word_end + (after.len() - after.trim_start().len());
                    let name_end = code[name_start..]
                        .find(|c: char| !is_name_char(c))
                        .map(|e| name_start + e)
                        .unwrap_or(code.len());
                    let name = &code[name_start..name_end];
                    if !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) {
                        let mut qualified: Vec<&str> =
                            scopes.iter().map(|(_, s)| s.as_str()).collect();
                        qualified.push(name);
                        let qualified = qualified.join(".");
                        out.push(Anchor {
                            kind: RelationKind::ContractBinding,
                            end: End::Target,
                            key: clip(&format!("{}:{lower}#{qualified}", idl.key())),
                            name: clip(name),
                            line: n as u32,
                            character: utf16_column(raw, name_start),
                            evidence: format!("{} {word}", idl.label()),
                            file_level: false,
                        });
                        pending = Some(qualified);
                    }
                    i = name_end.max(word_end);
                    continue;
                }
                i = word_end;
            }
        }
    }
}

/// The contract a generated file names, from its first lines and name.
pub fn generated_from(rel: &str, text: &str) -> Option<(Idl, String, u32, String)> {
    let file = rel.rsplit('/').next().unwrap_or(rel);
    let (stem, _) = file.rsplit_once('.')?;
    let head: Vec<&str> = text.lines().take(HEADER_LINES).collect();
    let has = |marker: &str| head.iter().position(|l| l.contains(marker));
    if let Some(line) =
        has("Generated by the protocol buffer compiler").or_else(|| has("protoc-gen-"))
    {
        let source = head.iter().enumerate().find_map(|(n, l)| {
            let t = l.trim().trim_start_matches(['/', '#', '*', ' ']);
            let rest = t.strip_prefix("source:")?.trim();
            let name = rest.rsplit(['/', '\\']).next()?.trim();
            name.ends_with(".proto").then(|| (n, name.to_owned()))
        });
        let (n, input) = source.unwrap_or((line, String::new()));
        if input.is_empty() {
            return None;
        }
        return Some((Idl::Protobuf, input, n as u32, "protoc".into()));
    }
    if let Some(line) = has("automatically generated by the FlatBuffers compiler") {
        let base = stem.strip_suffix("_generated")?;
        return Some((
            Idl::FlatBuffers,
            format!("{base}.fbs"),
            line as u32,
            "flatc".into(),
        ));
    }
    if let Some(line) = has("Autogenerated by Thrift Compiler") {
        let base = stem
            .strip_suffix("_types")
            .or_else(|| stem.strip_suffix("_constants"))?;
        return Some((
            Idl::Thrift,
            format!("{base}.thrift"),
            line as u32,
            "the Thrift compiler".into(),
        ));
    }
    None
}

/// The contract names a generated type name stands for: itself, and the
/// name a generator derived it from (with the suffix it added).
fn contract_names(idl: Idl, name: &str) -> Vec<(String, Option<&'static str>)> {
    let mut out = vec![(name.to_owned(), None)];
    if idl == Idl::Protobuf && name.contains('_') {
        // Nested messages: `Outer_Inner` (Go, C++).
        out.push((name.replace('_', "."), None));
    }
    for suffix in idl.derived_suffixes() {
        if let Some(base) = name.strip_suffix(suffix)
            && !base.is_empty()
            && !base.ends_with('_')
        {
            out.push((base.to_owned(), Some(*suffix)));
        }
    }
    out
}

impl RelationProvider for GeneratedBindings {
    fn spec(&self) -> &RelationSpec {
        &self.spec
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        let Some((idl, contract, line, generator)) = generated_from(input.rel, input.text) else {
            return;
        };
        let lower = contract.to_lowercase();
        out.push(Anchor {
            kind: RelationKind::GeneratorInput,
            end: End::Source,
            key: clip(&format!("{}:{lower}", idl.key())),
            name: clip(&contract),
            line,
            character: 0,
            evidence: format!("generated by {generator} from {contract}"),
            file_level: true,
        });
        let declared: Vec<DeclaredName> = (input.declarations)();
        for d in declared.iter().filter(|d| d.is_type) {
            for (name, derived) in contract_names(idl, &d.name) {
                if out.len() >= MAX_ANCHORS_PER_FILE {
                    return;
                }
                out.push(Anchor {
                    kind: RelationKind::ContractBinding,
                    end: End::Source,
                    key: clip(&format!("{}:{lower}#{name}", idl.key())),
                    name: clip(&d.name),
                    line: d.line,
                    character: d.character,
                    evidence: match derived {
                        None => format!("generated by {generator} from {contract}"),
                        Some(suffix) => format!(
                            "generated by {generator} from {contract} (`{suffix}` added to {name})"
                        ),
                    },
                    file_level: false,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(
        provider: &dyn RelationProvider,
        rel: &str,
        text: &str,
        decls: Vec<DeclaredName>,
    ) -> Vec<Anchor> {
        let mut out = Vec::new();
        let declarations = move || decls.clone();
        provider.anchors(
            &FileInput {
                rel,
                text,
                declarations: &declarations,
            },
            &mut out,
        );
        out
    }

    fn decl(name: &str, line: u32) -> DeclaredName {
        DeclaredName {
            name: name.into(),
            is_type: true,
            line,
            character: 7,
        }
    }

    #[test]
    fn contract_declarations_are_read_outside_comments() {
        let all = providers();
        let proto = &all[0];
        let found = run(
            proto.as_ref(),
            "api/cart.proto",
            "syntax = \"proto3\";\n// message Old {}\nmessage Cart {\n  message Line { int32 qty = 1; }\n  /* enum Gone { } */\n  enum State { OPEN = 0; }\n}\nservice CartService {\n  rpc Get (Cart) returns (Cart);\n}\n",
            Vec::new(),
        );
        let keys: Vec<(&str, u32, u32)> = found
            .iter()
            .map(|a| (a.key.as_str(), a.line, a.character))
            .collect();
        assert_eq!(
            keys,
            [
                ("proto:cart.proto", 0, 0),
                ("proto:cart.proto#Cart", 2, 8),
                ("proto:cart.proto#Cart.Line", 3, 10),
                ("proto:cart.proto#Cart.State", 5, 7),
                ("proto:cart.proto#CartService", 7, 8),
            ]
        );
        let fbs = run(
            all[1].as_ref(),
            "format/Schema.fbs",
            "namespace org.x;\ntable Schema { fields:[Field]; }\nenum Endianness:short { Little, Big }\nunion Type { Int }\n",
            Vec::new(),
        );
        assert_eq!(
            fbs.iter()
                .skip(1)
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["Schema", "Endianness", "Type"]
        );
        let thrift = run(
            all[2].as_ref(),
            "parquet.thrift",
            "# struct Old {}\nstruct FileMetaData {\n 1: required i32 version\n}\nenum Type { BOOLEAN = 0 }\nservice Reader {}\n",
            Vec::new(),
        );
        assert_eq!(
            thrift
                .iter()
                .skip(1)
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["FileMetaData", "Type", "Reader"]
        );
    }

    #[test]
    fn generated_files_link_only_with_their_generator_marker() {
        let generated = providers().pop().unwrap();
        let go = run(
            generated.as_ref(),
            "gen/cart.pb.go",
            "// Code generated by protoc-gen-go. DO NOT EDIT.\n// source: api/cart.proto\n\npackage api\n",
            vec![
                decl("Cart", 10),
                decl("Cart_Line", 20),
                decl("CartServiceClient", 30),
            ],
        );
        let keys: Vec<&str> = go.iter().map(|a| a.key.as_str()).collect();
        assert!(keys.contains(&"proto:cart.proto"));
        assert!(keys.contains(&"proto:cart.proto#Cart"));
        assert!(keys.contains(&"proto:cart.proto#Cart.Line"));
        assert!(keys.contains(&"proto:cart.proto#CartService"));
        let flat = run(
            generated.as_ref(),
            "cpp/src/generated/Schema_generated.h",
            "// automatically generated by the FlatBuffers compiler, do not modify\n",
            vec![decl("SchemaBuilder", 40)],
        );
        assert_eq!(flat[0].key, "fbs:schema.fbs");
        assert!(flat.iter().any(|a| a.key == "fbs:schema.fbs#Schema"
            && a.evidence.contains("`Builder` added")));
        let thrift = run(
            generated.as_ref(),
            "gen/parquet_types.h",
            "/**\n * Autogenerated by Thrift Compiler (0.23.0)\n */\n",
            vec![decl("FileMetaData", 5)],
        );
        assert_eq!(thrift[0].key, "thrift:parquet.thrift");
        // Same names, no generator marker: nothing.
        let plain = run(
            generated.as_ref(),
            "src/Schema_generated.h",
            "// hand written\n",
            vec![decl("Schema", 1)],
        );
        assert!(plain.is_empty());
        // A protoc file that names no input links nothing.
        assert!(
            generated_from("x.pb.h", "// Generated by the protocol buffer compiler.\n").is_none()
        );
    }
}
