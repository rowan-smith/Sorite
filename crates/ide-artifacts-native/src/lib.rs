//! Native binary inspection (Phase 3 024): an artifact provider for ELF,
//! Mach-O and PE/COFF objects, executables and shared libraries, and for
//! static libraries (`ar` archives). It lists the format, architecture,
//! sections and symbols (demangled for Rust and C++), disassembles each
//! function (x86, x86-64 and AArch64), maps instructions to source lines
//! through DWARF line tables, and gives the address ranges a debugger's
//! instruction pointer leads to. It never runs, loads or relocates what it
//! reads, and it does not reconstruct source: machine code is shown as
//! machine code.
//!
//! Parsing is by the `object` and `gimli` crates (pure Rust, bounds
//! checked); disassembly by `iced-x86` and `yaxpeax-arm`.

pub mod crash;
mod disasm;
pub mod layout;
mod lines;
pub mod listing;
mod listings;
mod names;
pub mod size;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use ide_artifacts::{
    AddressRange, ArtifactError, ArtifactInput, ArtifactProvider, ArtifactSymbol, Budget,
    DocumentEntry, Inspection, Mapping, MappingTarget, MetaNode, Probe, Provenance, SourceAnchor,
    VirtualDocument,
};
use object::read::archive::ArchiveFile;
use object::{Object, ObjectKind, ObjectSection, ObjectSymbol, SectionKind, SymbolKind};

pub use disasm::Isa;
pub use listing::ListingKind;
pub use listings::NativeListings;

/// Members of a static library that are read.
const MAX_MEMBERS: usize = 512;
/// Bytes of one function or section disassembled; the rest is cut.
const MAX_CODE: usize = 1024 * 1024;

#[derive(Debug, Default)]
pub struct NativeProvider;

impl NativeProvider {
    pub fn new() -> Self {
        Self
    }
}

fn malformed(e: impl std::fmt::Display) -> ArtifactError {
    ArtifactError::Malformed(e.to_string())
}

/// Machine-code files this provider takes: by magic number, and for PE by
/// extension (a .NET assembly is taken by its own inspector first).
fn is_native(probe: &Probe<'_>) -> bool {
    let head = probe.head;
    let ext = probe.extension();
    let ext = ext.as_deref();
    head.starts_with(b"\x7fELF")
        || [
            [0xFE, 0xED, 0xFA, 0xCE],
            [0xCE, 0xFA, 0xED, 0xFE],
            [0xFE, 0xED, 0xFA, 0xCF],
            [0xCF, 0xFA, 0xED, 0xFE],
        ]
        .iter()
        .any(|m| head.starts_with(m))
        || (head.starts_with(b"!<arch>\n") && matches!(ext, Some("a" | "lib" | "rlib")))
        || (head.starts_with(b"MZ") && matches!(ext, Some("exe" | "dll" | "sys" | "efi")))
        // COFF objects: x86-64, x86 and ARM64 machine numbers.
        || (matches!(ext, Some("obj" | "o"))
            && [[0x64, 0x86], [0x4c, 0x01], [0x64, 0xAA]]
                .iter()
                .any(|m| head.starts_with(m)))
}

/// The key of the document that holds the function at `address` of a section.
fn disassembly_key(section: usize, address: u64) -> String {
    format!("asm/{section}/{address:x}")
}

/// One function (or, without symbols, one executable section).
#[derive(Debug, Clone)]
struct Function {
    section: usize,
    address: u64,
    size: u64,
    raw: String,
    name: String,
}

impl Function {
    fn key(&self, member: Option<&str>) -> String {
        let local = disassembly_key(self.section, self.address);
        match member {
            Some(m) => format!("{m}!/{local}"),
            None => local,
        }
    }
}

/// The functions of `file`, sorted by address, at most `limit`.
fn functions(file: &object::File<'_>, limit: usize) -> (Vec<Function>, Option<String>) {
    let mut note = None;
    let mut symbols: Vec<_> = file.symbols().collect();
    if symbols.is_empty() {
        symbols = file.dynamic_symbols().collect();
        note = Some(if symbols.is_empty() {
            "no symbol table (stripped): executable sections are shown whole".to_owned()
        } else {
            "no symbol table (stripped): functions come from the dynamic symbols".to_owned()
        });
    }
    let mut by_place: BTreeMap<(usize, u64), Function> = BTreeMap::new();
    for symbol in &symbols {
        if symbol.kind() != SymbolKind::Text || !symbol.is_definition() {
            continue;
        }
        let Some(section) = symbol.section_index() else {
            continue;
        };
        let Ok(raw) = symbol.name() else { continue };
        if raw.is_empty() {
            continue;
        }
        let place = (section.0, symbol.address());
        // Prefer a global name for an address several symbols share.
        if by_place.contains_key(&place) && !symbol.is_global() {
            continue;
        }
        by_place.insert(
            place,
            Function {
                section: section.0,
                address: symbol.address(),
                size: symbol.size(),
                raw: raw.to_owned(),
                name: display_name(file, raw),
            },
        );
    }
    let mut out: Vec<Function> = by_place.into_values().collect();
    // Sizes the symbol table leaves out: up to the next function or the
    // section's end.
    for i in 0..out.len() {
        if out[i].size != 0 {
            continue;
        }
        let next = out
            .get(i + 1)
            .filter(|n| n.section == out[i].section)
            .map(|n| n.address);
        let end = next.or_else(|| {
            file.section_by_index(object::SectionIndex(out[i].section))
                .ok()
                .map(|s| s.address() + s.size())
        });
        if let Some(end) = end {
            out[i].size = end.saturating_sub(out[i].address);
        }
    }
    out.retain(|f| f.size > 0);
    if out.is_empty() {
        for section in file.sections() {
            if section.kind() == SectionKind::Text && section.size() > 0 {
                out.push(Function {
                    section: section.index().0,
                    address: section.address(),
                    size: section.size(),
                    raw: String::new(),
                    name: format!("section {}", section.name().unwrap_or("?")),
                });
            }
        }
    }
    out.truncate(limit);
    (out, note)
}

/// The name to show: demangled, and on Mach-O without the underscore
/// the format adds to every C-level name.
fn display_name(file: &object::File<'_>, raw: &str) -> String {
    let name = names::demangle(raw);
    if name == raw
        && file.format() == object::BinaryFormat::MachO
        && let Some(stripped) = raw.strip_prefix('_')
        && !stripped.is_empty()
    {
        return stripped.to_owned();
    }
    name
}

fn code<'d>(file: &object::File<'d>, f: &Function) -> Result<&'d [u8], ArtifactError> {
    let section = file
        .section_by_index(object::SectionIndex(f.section))
        .map_err(malformed)?;
    let data = section.data().map_err(malformed)?;
    let start =
        f.address.checked_sub(section.address()).ok_or_else(|| {
            ArtifactError::Malformed(format!("{} lies before its section", f.name))
        })? as usize;
    let end = start.saturating_add(f.size as usize).min(data.len());
    if start > data.len() {
        return Err(ArtifactError::Malformed(format!(
            "{} lies past its section",
            f.name
        )));
    }
    Ok(&data[start..end.min(start + MAX_CODE)])
}

fn kind_label(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Relocatable => "object file",
        ObjectKind::Executable => "executable",
        ObjectKind::Dynamic => "shared library",
        ObjectKind::Core => "core dump",
        _ => "unknown",
    }
}

/// Source lines are read for linked images only: a relocatable object's
/// DWARF addresses wait for relocation, and with one section per function
/// they would be ambiguous.
fn lines_for<'d>(file: &object::File<'d>) -> (Option<lines::Lines<'d>>, Option<String>) {
    let linked = matches!(file.kind(), ObjectKind::Executable | ObjectKind::Dynamic);
    match lines::Lines::load(file) {
        Ok(None) => (None, Some("no debug information (DWARF): instructions are not mapped to source lines".into())),
        Ok(Some(_)) if !linked => (
            None,
            Some("an object file's line tables are not resolved (addresses wait for the linker); inspect the linked binary".into()),
        ),
        Ok(Some(l)) => (Some(l), None),
        Err(e) => (None, Some(format!("the debug information cannot be read: {e}"))),
    }
}

/// Paths of toolchain and dependency sources: their functions are shown
/// but not anchored for source-to-assembly navigation.
fn is_library_source(path: &str) -> bool {
    let p = path.replace('\\', "/");
    p.contains("/rustc/")
        || p.contains("/.cargo/registry/")
        || p.contains("/.rustup/")
        || p.starts_with("/usr/include/")
        || p.starts_with("/usr/lib/")
        || p.contains("/Program Files")
}

struct Rendered {
    text: String,
    mappings: Vec<Mapping>,
    addresses: Vec<(u32, u64)>,
}

/// One function laid out: two header lines, then one line per
/// instruction (`address  bytes  instruction  ; source:line`).
fn render(
    file: &object::File<'_>,
    f: &Function,
    isa: Option<Isa>,
    lines: Option<&lines::Lines<'_>>,
    budget: &Budget,
) -> Result<Rendered, ArtifactError> {
    let bytes = code(file, f)?;
    let mut text = String::new();
    let _ = writeln!(text, "; {}", f.name);
    let section = file
        .section_by_index(object::SectionIndex(f.section))
        .ok()
        .and_then(|s| s.name().ok().map(str::to_owned))
        .unwrap_or_default();
    let raw = if f.raw.is_empty() || f.raw == f.name {
        String::new()
    } else {
        format!("{}: ", f.raw)
    };
    let _ = writeln!(
        text,
        "; {raw}{section} 0x{:x}, {} bytes, {}",
        f.address,
        f.size,
        isa.map_or("architecture not disassembled", Isa::label)
    );
    let mut out = Rendered {
        text,
        mappings: Vec::new(),
        addresses: Vec::new(),
    };
    let mut line = 2u32;
    let Some(isa) = isa else {
        for chunk in bytes.chunks(16).take(4096) {
            let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
            let _ = writeln!(out.text, ".byte {}", hex.join(" "));
        }
        return Ok(out);
    };
    let mut last: Option<(String, u32)> = None;
    for (n, ins) in disasm::decode(isa, bytes, f.address).enumerate() {
        if n % 512 == 511 {
            budget.check()?;
        }
        if out.text.len() > budget.limits.max_document_bytes.saturating_sub(256) {
            out.text.push_str("; … cut at the document limit\n");
            break;
        }
        line += 1;
        let hex: String = ins
            .bytes
            .iter()
            .take(10)
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut row = format!("{:#010x}  {hex:<20}  {}", ins.address, ins.text);
        if let Some(lines) = lines
            && let Some((path, source_line)) = lines.at(ins.address)
        {
            if last.as_ref() != Some(&(path.clone(), source_line)) {
                let pad = 64usize.saturating_sub(row.chars().count()).max(1);
                let short = path.rsplit(['/', '\\']).next().unwrap_or(&path);
                let _ = write!(row, "{}; {short}:{source_line}", " ".repeat(pad));
            }
            out.mappings.push(Mapping {
                line,
                target: MappingTarget::Source {
                    path: path.clone(),
                    line: source_line,
                },
            });
            last = Some((path, source_line));
        }
        out.addresses.push((line, ins.address));
        out.text.push_str(&row);
        out.text.push('\n');
    }
    Ok(out)
}

/// Inspect one object (a whole file, or a member of a static library).
fn inspect_object(
    file: &object::File<'_>,
    member: Option<&str>,
    out: &mut Inspection,
    budget: &Budget,
) -> Result<(), ArtifactError> {
    let isa = Isa::of(file.architecture(), file.is_64());
    let depth = u16::from(member.is_some());
    if member.is_none() {
        out.summary
            .push(("Format".into(), format!("{:?}", file.format())));
        out.summary
            .push(("Architecture".into(), format!("{:?}", file.architecture())));
        out.summary
            .push(("Kind".into(), kind_label(file.kind()).into()));
        out.summary.push((
            "Endianness".into(),
            if file.is_little_endian() {
                "little".into()
            } else {
                "big".into()
            },
        ));
        if file.kind() == ObjectKind::Executable || file.kind() == ObjectKind::Dynamic {
            out.summary
                .push(("Entry".into(), format!("0x{:x}", file.entry())));
        }
    }
    if isa.is_none() {
        out.warnings.push(format!(
            "{}{:?} code is listed as bytes, not disassembled",
            member.map(|m| format!("{m}: ")).unwrap_or_default(),
            file.architecture()
        ));
    }
    let (lines, why) = lines_for(file);
    if member.is_none() {
        out.summary.push((
            "Debug info".into(),
            if lines.is_some() {
                "DWARF lines".into()
            } else {
                "none used".into()
            },
        ));
    }
    if let Some(why) = why {
        out.warnings.push(match member {
            Some(m) => format!("{m}: {why}"),
            None => why,
        });
    }
    if member.is_none() {
        out.nodes.push(MetaNode {
            depth: 0,
            label: "Sections".into(),
            detail: None,
            document: None,
            warning: None,
        });
        for section in file.sections().take(256) {
            out.nodes.push(MetaNode {
                depth: 1,
                label: section.name().unwrap_or("?").to_owned(),
                detail: Some(format!(
                    "{:?}, 0x{:x}, {} bytes",
                    section.kind(),
                    section.address(),
                    section.size()
                )),
                document: None,
                warning: None,
            });
        }
    }
    let room = budget
        .limits
        .max_items
        .saturating_sub(out.nodes.len() + out.symbols.len());
    let (functions, note) = functions(file, room / 3);
    if let Some(note) = note {
        out.warnings.push(note);
    }
    out.nodes.push(MetaNode {
        depth,
        label: "Functions".into(),
        detail: Some(functions.len().to_string()),
        document: None,
        warning: None,
    });
    let linked = matches!(file.kind(), ObjectKind::Executable | ObjectKind::Dynamic);
    for f in &functions {
        budget.check()?;
        let key = f.key(member);
        out.documents.push(DocumentEntry {
            key: key.clone(),
            title: format!("{} (assembly)", f.name),
            provenance: Provenance::Disassembled,
            tool: None,
        });
        out.nodes.push(MetaNode {
            depth: depth + 1,
            label: f.name.clone(),
            detail: Some(format!("0x{:x}, {} bytes", f.address, f.size)),
            document: Some(key.clone()),
            warning: None,
        });
        out.symbols.push(ArtifactSymbol {
            name: f.name.clone(),
            kind: "function".into(),
            document: Some(key.clone()),
            line: Some(1),
            unmapped: None,
        });
        if linked && member.is_none() {
            out.ranges.push(AddressRange {
                start: f.address,
                end: f.address + f.size,
                document: key.clone(),
            });
        }
        // Anchors for the project's own functions: source line to the
        // first instruction made from it.
        if let Some(lines) = &lines
            && lines
                .at(f.address)
                .is_some_and(|(p, _)| !is_library_source(&p))
        {
            let rendered = render(file, f, isa, Some(lines), budget)?;
            let mut seen = std::collections::HashSet::new();
            for m in &rendered.mappings {
                if out.anchors.len() >= budget.limits.max_mappings {
                    out.truncated = true;
                    break;
                }
                if let MappingTarget::Source { path, line } = &m.target
                    && seen.insert((path.clone(), *line))
                {
                    out.anchors.push(SourceAnchor {
                        path: path.clone(),
                        line: *line,
                        document: key.clone(),
                        document_line: m.line,
                    });
                }
            }
        }
    }
    Ok(())
}

impl ArtifactProvider for NativeProvider {
    fn id(&self) -> &str {
        "native"
    }

    fn label(&self) -> &str {
        "Native binary inspector"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        is_native(probe)
    }

    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        budget.check()?;
        let data: &[u8] = &input.bytes;
        let mut out = Inspection::default();
        if data.starts_with(b"!<arch>\n") {
            let archive = ArchiveFile::parse(data).map_err(malformed)?;
            out.kind = "Static library".into();
            let mut count = 0;
            for member in archive.members() {
                budget.check()?;
                let member = member.map_err(malformed)?;
                count += 1;
                if count > MAX_MEMBERS {
                    out.truncated = true;
                    out.warnings
                        .push(format!("only the first {MAX_MEMBERS} members are read"));
                    break;
                }
                let name = String::from_utf8_lossy(member.name()).into_owned();
                out.nodes.push(MetaNode {
                    depth: 0,
                    label: name.clone(),
                    detail: Some(format!("{} bytes", member.size())),
                    document: None,
                    warning: None,
                });
                let Ok(bytes) = member.data(data) else {
                    out.warnings.push(format!("{name}: cannot be read"));
                    continue;
                };
                // Symbol tables and other members that are not objects
                // are skipped.
                if let Ok(file) = object::File::parse(bytes) {
                    inspect_object(&file, Some(&name), &mut out, budget)?;
                }
            }
            out.summary.push(("Members".into(), count.to_string()));
        } else {
            let file = object::File::parse(data).map_err(malformed)?;
            out.kind = format!("Native {}", kind_label(file.kind()));
            inspect_object(&file, None, &mut out, budget)?;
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
        let data: &[u8] = &input.bytes;
        let (member, local) = match key.split_once("!/") {
            Some((m, l)) => (Some(m), l),
            None => (None, key),
        };
        let not_found = || ArtifactError::NotFound(key.into());
        let rest = local.strip_prefix("asm/").ok_or_else(not_found)?;
        let (section, address) = rest.split_once('/').ok_or_else(not_found)?;
        let section: usize = section.parse().map_err(|_| not_found())?;
        let address = u64::from_str_radix(address, 16).map_err(|_| not_found())?;
        let bytes: &[u8] = match member {
            None => data,
            Some(name) => {
                let archive = ArchiveFile::parse(data).map_err(malformed)?;
                let mut found = None;
                for m in archive.members().take(MAX_MEMBERS) {
                    let m = m.map_err(malformed)?;
                    if m.name() == name.as_bytes() {
                        found = Some(m.data(data).map_err(malformed)?);
                        break;
                    }
                }
                found.ok_or_else(not_found)?
            }
        };
        let file = object::File::parse(bytes).map_err(malformed)?;
        let (functions, _) = functions(&file, usize::MAX);
        let f = functions
            .iter()
            .find(|f| f.section == section && f.address == address)
            .ok_or_else(not_found)?;
        let isa = Isa::of(file.architecture(), file.is_64());
        let (lines, why) = lines_for(&file);
        let rendered = render(&file, f, isa, lines.as_ref(), budget)?;
        budget.check()?;
        let truncated = rendered.text.contains("; … cut at the document limit");
        Ok(VirtualDocument {
            key: key.into(),
            title: format!("{} (assembly)", f.name),
            language: Some("asm".into()),
            text: rendered.text,
            provenance: Provenance::Disassembled,
            mappings: rendered.mappings,
            unmapped: Some(
                why.unwrap_or_else(|| {
                    "this instruction has no line in the debug information".into()
                }),
            ),
            truncated,
            addresses: rendered.addresses,
        })
    }
}
