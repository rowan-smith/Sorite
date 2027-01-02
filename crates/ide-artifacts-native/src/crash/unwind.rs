//! From one frame to the one that called it, by the unwind tables that a
//! program carries for exceptions.

use std::io::{Read, Seek};

use gimli::{
    BaseAddresses, CfaRule, EhFrame, EndianSlice, EvaluationResult, Location, Register,
    RegisterRule, RunTimeEndian, UnwindContext, UnwindSection as _, Value,
};
use object::read::ReadCache;
use object::{Object as _, ObjectSection as _, ObjectSegment as _, ObjectSymbol as _};

use super::{From, Memory, int, word};
use crate::size::{Blocks, MAX_FILE};

type Slice<'a> = EndianSlice<'a, RunTimeEndian>;
/// A function, its file and line, and whether it was put into the next one.
pub(super) type Named = (Option<String>, Option<(String, u32)>, bool);

/// The stack pointer and the return address, as the tables number them.
const SP: usize = 7;
const PC: usize = 16;
/// Functions in one another at one place.
const MAX_INLINED: usize = 64;
/// Parts of a rule that is a small program.
const MAX_STEPS: u32 = 1_000;
/// Bytes of the tables of one program.
const MAX_LINES: u64 = 2 * 1024 * 1024 * 1024;

/// The registers of a thread, by the numbers of the tables. `None`: what it
/// held is not known.
#[derive(Debug, Clone)]
pub(super) struct Registers([Option<u64>; 17]);

impl Registers {
    /// From a status note of Linux.
    pub(super) fn of_status(of: &[u8]) -> Option<Self> {
        // rax, rdx, rcx, rbx, rsi, rdi, rbp, rsp, r8 to r15, rip.
        let order = [
            10, 12, 11, 5, 13, 14, 4, 19, 9, 8, 7, 6, 3, 2, 1, 0, 16_usize,
        ];
        let mut out = [None; 17];
        for (into, from) in out.iter_mut().zip(order) {
            *into = Some(word(of, 112 + from * 8)?);
        }
        Some(Self(out))
    }

    /// From a thread of a minidump of 64-bit x86.
    pub(super) fn of_context(of: &[u8]) -> Option<Self> {
        // rax, rdx, rcx, rbx, rsi, rdi, rbp, rsp, r8 to r15, rip.
        let order = [
            0, 2, 1, 3, 6, 7, 5, 4, 8, 9, 10, 11, 12, 13, 14, 15, 16_usize,
        ];
        let mut out = [None; 17];
        for (into, from) in out.iter_mut().zip(order) {
            *into = Some(word(of, 0x78 + from * 8)?);
        }
        Some(Self(out))
    }

    pub(super) fn pc(&self) -> Option<u64> {
        self.0[PC]
    }

    pub(super) fn sp(&self) -> Option<u64> {
        self.0[SP]
    }

    fn get(&self, register: Register) -> Option<u64> {
        *self.0.get(usize::from(register.0))?
    }

    /// Back from a function that has not begun.
    pub(super) fn returned<R: Read + Seek>(&self, memory: &mut Memory<R>) -> Option<Self> {
        let sp = self.sp()?;
        let mut out = self.clone();
        out.0[PC] = Some(memory.word(sp)?);
        out.0[SP] = Some(sp.checked_add(8)?);
        Some(out)
    }
}

pub(super) enum Step {
    /// The caller, and whether its address is that of an instruction which
    /// a signal interrupted.
    To(Box<Registers>, bool),
    Whole,
    NoTable,
    NoMemory,
}

/// What is needed of a program or library.
pub(super) struct Loaded {
    /// Address, size in the file and place in it, of each part in memory.
    parts: Vec<(u64, u64, u64)>,
    bases: BaseAddresses,
    sections: Vec<(&'static str, Vec<u8>)>,
    /// Address, size and name of each function.
    symbols: Vec<(u64, u64, String)>,
}

/// The sections that name source files and lines.
const LINES: [gimli::SectionId; 10] = [
    gimli::SectionId::DebugAbbrev,
    gimli::SectionId::DebugAddr,
    gimli::SectionId::DebugAranges,
    gimli::SectionId::DebugInfo,
    gimli::SectionId::DebugLine,
    gimli::SectionId::DebugLineStr,
    gimli::SectionId::DebugRanges,
    gimli::SectionId::DebugRngLists,
    gimli::SectionId::DebugStr,
    gimli::SectionId::DebugStrOffsets,
];

impl Loaded {
    /// Read a program. `None`: it is another build than `build`.
    pub(super) fn read<F: Read + Seek>(mut file: F, build: &str) -> Result<Option<Self>, ()> {
        let len = file.seek(std::io::SeekFrom::End(0)).map_err(drop)?;
        if len > MAX_FILE {
            return Err(());
        }
        let cache = ReadCache::new(Blocks::new(file));
        let file = object::File::parse(&cache).map_err(drop)?;
        let id = file.build_id().map_err(drop)?.unwrap_or(&[]);
        let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
        if id != build {
            return Ok(None);
        }
        let mut sections = Vec::new();
        let mut left = MAX_LINES;
        let wanted = [".eh_frame", ".eh_frame_hdr"].into_iter();
        for name in wanted.chain(LINES.into_iter().map(gimli::SectionId::name)) {
            let Some(section) = file.section_by_name(name) else {
                continue;
            };
            // Without all of them there are no lines, but still a stack.
            let Some(rest) = left.checked_sub(section.size()) else {
                sections.truncate(2);
                break;
            };
            left = rest;
            if let Ok(data) = section.uncompressed_data() {
                sections.push((name, data.into_owned()));
            }
        }
        let address = |name: &str| Some(file.section_by_name(name)?.address());
        let mut bases = BaseAddresses::default();
        if let Some(at) = address(".eh_frame") {
            bases = bases.set_eh_frame(at);
        }
        if let Some(at) = address(".eh_frame_hdr") {
            bases = bases.set_eh_frame_hdr(at);
        }
        if let Some(at) = address(".text") {
            bases = bases.set_text(at);
        }
        if let Some(at) = address(".got") {
            bases = bases.set_got(at);
        }
        let mut symbols: Vec<(u64, u64, String)> = (file.symbols())
            .chain(file.dynamic_symbols())
            .filter(|s| s.kind() == object::SymbolKind::Text && s.is_definition())
            .filter_map(|s| Some((s.address(), s.size(), s.name().ok()?.to_owned())))
            .collect();
        symbols.sort_by_key(|s| s.0);
        let parts = (file.segments())
            .map(|s| {
                let (from, len) = s.file_range();
                (s.address(), len, from)
            })
            .collect();
        Ok(Some(Self {
            parts,
            bases,
            sections,
            symbols,
        }))
    }

    fn section(&self, name: &str) -> Option<Slice<'_>> {
        let (_, data) = self.sections.iter().find(|s| s.0 == name)?;
        Some(Slice::new(data, RunTimeEndian::Little))
    }
}

/// A program or library, ready to be asked.
pub(super) struct Image<'a> {
    of: &'a Loaded,
    frames: EhFrame<Slice<'a>>,
    table: Option<gimli::ParsedEhFrameHdr<Slice<'a>>>,
    lines: Option<addr2line::Context<Slice<'a>>>,
    context: UnwindContext<usize>,
}

impl<'a> Image<'a> {
    pub(super) fn new(of: &'a Loaded) -> Self {
        let empty = Slice::new(&[], RunTimeEndian::Little);
        let data = |name: &str| of.section(name).unwrap_or(empty);
        let mut frames = EhFrame::from(data(".eh_frame"));
        frames.set_address_size(8);
        let table = (of.section(".eh_frame_hdr"))
            .and_then(|d| gimli::EhFrameHdr::from(d).parse(&of.bases, 8).ok());
        let lines = of.section(".debug_info").and_then(|_| {
            let load = |id: gimli::SectionId| Ok::<_, gimli::Error>(data(id.name()));
            addr2line::Context::from_dwarf(gimli::Dwarf::load(load).ok()?).ok()
        });
        Self {
            of,
            frames,
            table,
            lines,
            context: UnwindContext::new(),
        }
    }

    pub(super) fn has_lines(&self) -> bool {
        self.lines.is_some()
    }

    /// The address in the program of a part of memory, `by` after its
    /// beginning.
    pub(super) fn place(&self, by: u64, from: From) -> Option<u64> {
        let mut parts = self.of.parts.iter();
        match from {
            From::File(at) => {
                let offset = at.checked_add(by)?;
                parts.find_map(|(at, len, from)| {
                    let inside = offset.checked_sub(*from).filter(|n| n < len)?;
                    at.checked_add(inside)
                })
            }
            From::Loaded => {
                let first = parts.map(|p| p.0).min()?;
                // Programs are loaded by whole pages.
                (first & !0xfff).checked_add(by)
            }
        }
    }

    /// The functions at a place, the innermost first.
    pub(super) fn names(&self, place: u64) -> Vec<Named> {
        let mut out: Vec<Named> = Vec::new();
        if let Some(lines) = &self.lines
            && let Ok(mut frames) = lines.find_frames(place).skip_all_loads()
        {
            while let Ok(Some(frame)) = frames.next() {
                let name = frame.function.and_then(|f| {
                    let name = f.raw_name().ok()?.into_owned();
                    Some(crate::names::demangle(&name))
                });
                let source = frame
                    .location
                    .and_then(|l| Some((l.file?.to_owned(), l.line?)));
                out.push((name, source, true));
                if out.len() >= MAX_INLINED {
                    break;
                }
            }
        }
        // All but the last are inside of the last.
        if let Some(last) = out.last_mut() {
            last.2 = false;
        }
        let symbol = || {
            let n = self.of.symbols.partition_point(|s| s.0 <= place);
            let (at, size, name) = self.of.symbols.get(n.checked_sub(1)?)?;
            let inside = *size == 0 || place - at < *size;
            inside.then(|| crate::names::demangle(name))
        };
        match out.as_mut_slice() {
            [] => out.push((symbol(), None, false)),
            [only] if only.0.is_none() => only.0 = symbol(),
            _ => {}
        }
        out
    }

    /// The frame that called the one at `place`. `moved` is how far the
    /// program lies from the addresses in its file.
    pub(super) fn step<R: Read + Seek>(
        &mut self,
        place: u64,
        now: &Registers,
        memory: &mut Memory<R>,
        moved: u64,
    ) -> Step {
        let Self {
            of,
            frames,
            table,
            context,
            ..
        } = self;
        let bases = &of.bases;
        let cie = |f: &EhFrame<Slice<'a>>, b: &BaseAddresses, o| f.cie_from_offset(b, o);
        let found = (table.as_ref().and_then(|t| t.table()))
            .and_then(|t| t.fde_for_address(frames, bases, place, cie).ok())
            .or_else(|| frames.fde_for_address(bases, place, cie).ok());
        let Some(fde) = found else {
            return Step::NoTable;
        };
        let Ok(row) = fde.unwind_info_for_address(frames, bases, context, place) else {
            return Step::NoTable;
        };
        let encoding = fde.cie().encoding();
        let cfa = match *row.cfa() {
            CfaRule::RegisterAndOffset { register, offset } => {
                now.get(register).map(|at| at.wrapping_add_signed(offset))
            }
            CfaRule::Expression(e) => {
                (e.get(frames).ok()).and_then(|e| evaluate(e, encoding, now, memory, moved, None))
            }
        };
        let Some(cfa) = cfa else {
            return Step::NoMemory;
        };
        let back = fde.cie().return_address_register();
        let mut next = Registers([None; 17]);
        for n in 0..17_u16 {
            let register = Register(n);
            let held = now.get(register);
            let rule = row.register(register);
            let at = |offset: i64| cfa.wrapping_add_signed(offset);
            next.0[usize::from(n)] = match rule {
                // The caller's stack pointer is what the rule above gives.
                None | Some(RegisterRule::SameValue) if usize::from(n) == SP => Some(cfa),
                Some(RegisterRule::Undefined) if register == back => return Step::Whole,
                None if register == back => return Step::NoTable,
                // Those that a function must keep; what the others held is
                // gone, but no rule asks for them.
                None | Some(RegisterRule::SameValue) => held,
                Some(RegisterRule::Undefined) => None,
                Some(RegisterRule::Offset(o)) => memory.word(at(o)),
                Some(RegisterRule::ValOffset(o)) => Some(at(o)),
                Some(RegisterRule::Register(r)) => now.get(r),
                Some(RegisterRule::Constant(c)) => Some(c),
                Some(RegisterRule::Expression(e)) => (e.get(frames).ok())
                    .and_then(|e| evaluate(e, encoding, now, memory, moved, Some(cfa)))
                    .and_then(|at| memory.word(at)),
                Some(RegisterRule::ValExpression(e)) => (e.get(frames).ok())
                    .and_then(|e| evaluate(e, encoding, now, memory, moved, Some(cfa))),
                Some(_) => None,
            };
        }
        match next.pc() {
            None => Step::NoMemory,
            Some(0) => Step::Whole,
            Some(_) => Step::To(Box::new(next), fde.is_signal_trampoline()),
        }
    }
}

/// Work out a rule that is a small program.
fn evaluate<R: Read + Seek>(
    rule: gimli::Expression<Slice<'_>>,
    encoding: gimli::Encoding,
    now: &Registers,
    memory: &mut Memory<R>,
    moved: u64,
    first: Option<u64>,
) -> Option<u64> {
    let mut run = rule.evaluation(encoding);
    run.set_max_iterations(MAX_STEPS);
    if let Some(first) = first {
        run.set_initial_value(first);
    }
    let mut state = run.evaluate().ok()?;
    for _ in 0..MAX_STEPS {
        state = match state {
            EvaluationResult::Complete => break,
            EvaluationResult::RequiresMemory { address, size, .. } => {
                let mut bytes = [0; 8];
                memory.read(address, bytes.get_mut(..usize::from(size))?)?;
                let value = u64::from_le_bytes(int(&bytes, 0)?);
                run.resume_with_memory(Value::Generic(value)).ok()?
            }
            EvaluationResult::RequiresRegister { register, .. } => {
                let value = Value::Generic(now.get(register)?);
                run.resume_with_register(value).ok()?
            }
            EvaluationResult::RequiresRelocatedAddress(at) => {
                let at = at.wrapping_add(moved);
                run.resume_with_relocated_address(at).ok()?
            }
            _ => return None,
        };
    }
    match run.result().first()?.location {
        Location::Address { address } => Some(address),
        _ => None,
    }
}
