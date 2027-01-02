//! What a file says about itself: the libraries it needs, its identity and
//! the protections it was linked with.

use object::read::ReadRef;
use object::read::elf::{FileHeader, ProgramHeader};
use object::read::pe::{ImageNtHeaders, ImageOptionalHeader};
use object::{FileFlags, Object, ObjectKind, elf, macho, pe};

const MAX_LIBRARIES: usize = 64;

pub(super) fn of<'d, R: ReadRef<'d>>(file: &object::File<'d, R>) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Ok(libraries) = file.import_libraries() {
        let mut names: Vec<String> = Vec::new();
        let mut more = 0;
        for library in libraries.flatten() {
            let name = String::from_utf8_lossy(library.name()).into_owned();
            if names.contains(&name) {
                continue;
            }
            if names.len() == MAX_LIBRARIES {
                more += 1;
            } else {
                names.push(name);
            }
        }
        if !names.is_empty() {
            let mut all = names.join(", ");
            if more > 0 {
                all.push_str(&format!(" and {more} more"));
            }
            out.push(("Needs", all));
        }
    }
    let hex = |bytes: &[u8]| bytes.iter().take(32).map(|b| format!("{b:02x}")).collect();
    if let Ok(Some(id)) = file.build_id() {
        out.push(("Build id", hex(id)));
    } else if let Ok(Some(id)) = file.mach_uuid() {
        out.push(("Build id", hex(&id)));
    } else if let Ok(Some(pdb)) = file.pdb_info() {
        out.push(("Build id", hex(&pdb.guid())));
    }
    let (with, without) = protections(file);
    if !with.is_empty() {
        out.push(("Protections", with.join(", ")));
    }
    if !without.is_empty() {
        out.push(("Without", without.join(", ")));
    }
    out
}

/// Whether an ELF file that is loaded at any address is a program: it
/// names what loads it, or says so.
pub(super) fn is_program<'d, R: ReadRef<'d>>(file: &object::File<'d, R>) -> bool {
    fn of<'d, Elf: FileHeader, R: ReadRef<'d>>(
        file: &object::read::elf::ElfFile<'d, Elf, R>,
    ) -> bool {
        let endian = file.endian();
        let mut headers = file.elf_program_headers().iter();
        file.entry() != 0 && headers.any(|h| h.p_type(endian) == elf::PT_INTERP)
    }
    match file {
        object::File::Elf32(f) => of(f),
        object::File::Elf64(f) => of(f),
        _ => false,
    }
}

type Said = (Vec<&'static str>, Vec<&'static str>);

fn said(all: &[(bool, &'static str)]) -> Said {
    let of = |is: bool| all.iter().filter(|a| a.0 == is).map(|a| a.1).collect();
    (of(true), of(false))
}

fn protections<'d, R: ReadRef<'d>>(file: &object::File<'d, R>) -> Said {
    // The linker decides them.
    if file.kind() == ObjectKind::Relocatable {
        return Said::default();
    }
    match file {
        object::File::Elf32(f) => elf_protections(f),
        object::File::Elf64(f) => elf_protections(f),
        object::File::Pe32(f) => pe_protections(f.nt_headers()),
        object::File::Pe64(f) => pe_protections(f.nt_headers()),
        object::File::MachO32(_) | object::File::MachO64(_) => match file.flags() {
            FileFlags::MachO { flags } => said(&[
                (flags.contains(macho::MH_PIE), "loaded at a random address"),
                (
                    !flags.contains(macho::MH_ALLOW_STACK_EXECUTION),
                    "stack not executable",
                ),
            ]),
            _ => Said::default(),
        },
        _ => Said::default(),
    }
}

fn elf_protections<'d, Elf, R>(file: &object::read::elf::ElfFile<'d, Elf, R>) -> Said
where
    Elf: FileHeader,
    R: ReadRef<'d>,
{
    let endian = file.endian();
    let headers = file.elf_program_headers();
    if headers.is_empty() {
        return Said::default();
    }
    let of = |kind| headers.iter().find(|h| h.p_type(endian) == kind);
    let (mut now, mut pie) = (false, false);
    if let Ok(table) = file.elf_dynamic_table() {
        for entry in table.iter() {
            let value = entry.val;
            match entry.tag {
                elf::DT_BIND_NOW => now = true,
                elf::DT_FLAGS => now |= value & elf::DF_BIND_NOW.0 != 0,
                elf::DT_FLAGS_1 => {
                    now |= value & elf::DF_1_NOW.0 != 0;
                    pie = value & elf::DF_1_PIE.0 != 0;
                }
                _ => {}
            }
        }
    }
    let shared = file.elf_header().e_type(endian) == elf::ET_DYN;
    let stack = of(elf::PT_GNU_STACK).map(|h| h.p_flags(endian));
    let relro = of(elf::PT_GNU_RELRO).is_some();
    let mut all = vec![
        (shared || pie, "loaded at a random address"),
        (
            stack.is_some_and(|f| !f.contains(elf::PF_X)),
            "stack not executable",
        ),
    ];
    all.push(match (relro, now) {
        (true, true) => (true, "tables read-only after loading"),
        (true, false) => (true, "some tables read-only after loading"),
        (false, _) => (false, "tables read-only after loading"),
    });
    said(&all)
}

fn pe_protections<Pe: ImageNtHeaders>(headers: &Pe) -> Said {
    let flags = headers.optional_header().dll_characteristics();
    said(&[
        (
            flags.contains(pe::IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE),
            "loaded at a random address",
        ),
        (
            flags.contains(pe::IMAGE_DLLCHARACTERISTICS_NX_COMPAT),
            "data not executable",
        ),
        (
            flags.contains(pe::IMAGE_DLLCHARACTERISTICS_GUARD_CF),
            "control flow guard",
        ),
    ])
}
