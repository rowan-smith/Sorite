//! Minidumps: what Windows writes of a program that crashed, and what some
//! tools write on other systems.

use std::io::{Read, Seek};

use object::read::{ReadCache, ReadRef as _};

use super::unwind::Registers;
use super::{
    Cause, Core, Found, From, Kind, MAX_MODULES, MAX_THREADS, Mapping, Module, Segment, State,
    cannot, int, signal, word,
};
use crate::size::{Blocks, Failure};

const MAX_STREAMS: u32 = 1_024;
const MAX_RANGES: u64 = 1_000_000;
/// Bytes of a name.
const MAX_NAME: u32 = 64 * 1024;

/// Kinds of streams.
const THREADS: u32 = 3;
const MODULES: u32 = 4;
const MEMORY: u32 = 5;
const EXCEPTION: u32 = 6;
const SYSTEM: u32 = 7;
const ALL_MEMORY: u32 = 9;
const MORE: u32 = 15;
const NAMES: u32 = 24;
/// What Linux says of the files in memory, as text.
const MAPS: u32 = 0x4767_0009;

type File<'a, R> = &'a ReadCache<Blocks<R>>;

fn number(from: &[u8], at: usize) -> Option<u32> {
    int(from, at).map(u32::from_le_bytes)
}

fn bytes<R: Read + Seek>(file: File<'_, R>, at: u64, len: u64) -> Option<&[u8]> {
    file.read_bytes_at(at, len).ok()
}

fn name<R: Read + Seek>(file: File<'_, R>, at: u64) -> Option<String> {
    let len = number(bytes(file, at, 4)?, 0)?.min(MAX_NAME);
    let text = bytes(file, at.checked_add(4)?, len.into())?;
    let (pairs, _) = text.as_chunks::<2>();
    let all: Vec<u16> = pairs.iter().map(|b| u16::from_le_bytes(*b)).collect();
    Some(String::from_utf16_lossy(&all))
}

/// The id of a build, from what the linker wrote for its debugger.
fn build(of: &[u8]) -> Option<String> {
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    match of.get(..4)? {
        b"LEpB" => Some(hex(&of[4..])).filter(|id| !id.is_empty()),
        b"RSDS" => {
            let id = of.get(4..20)?;
            let (a, b) = (number(id, 0)?, u16::from_le_bytes(int(id, 4)?));
            let c = u16::from_le_bytes(int(id, 6)?);
            let age = number(of, 20)?;
            Some(format!("{a:08x}{b:04x}{c:04x}{}-{age:x}", hex(&id[8..])))
        }
        _ => None,
    }
}

/// What Windows calls an exception.
fn exception(code: u32, first: Option<u64>) -> String {
    let name = match code {
        0xc000_0005 => match first {
            Some(0) => "Access violation while reading",
            Some(1) => "Access violation while writing",
            Some(8) => "Access violation while running code",
            _ => "Access violation",
        },
        0x8000_0003 => "Breakpoint",
        0xc000_0006 => "Error while reading a page",
        0xc000_001d => "Illegal instruction",
        0xc000_008e => "Division of a real number by zero",
        0xc000_0094 => "Division of a whole number by zero",
        0xc000_0095 => "Overflow of a whole number",
        0xc000_0096 => "Privileged instruction",
        0xc000_00fd => "Stack overflow",
        0xc000_0374 => "Damaged heap",
        0xc000_0409 => "Fast failure",
        0xe043_4352 => "Exception of .NET",
        0xe06d_7363 => "Exception of C++",
        _ => return format!("Exception 0x{code:08x}"),
    };
    format!("{name} (0x{code:08x})")
}

impl<R: Read + Seek> Core<R> {
    pub(super) fn minidump(
        file: File<'_, R>,
        again: R,
        len: u64,
        stop: &dyn Fn() -> bool,
    ) -> Result<Self, Failure> {
        let none = || cannot("This minidump is damaged.");
        let head = bytes(file, 0, 32).ok_or_else(none)?;
        let (count, at) = number(head, 8).zip(number(head, 12)).ok_or_else(none)?;
        let count = count.min(MAX_STREAMS);
        let table = bytes(file, at.into(), u64::from(count) * 12).ok_or_else(none)?;
        let mut streams = Vec::new();
        for (kind, len, at) in table.chunks_exact(12).filter_map(|s| {
            let (kind, len) = number(s, 0).zip(number(s, 4))?;
            Some((kind, len, number(s, 8)?))
        }) {
            streams.push((kind, bytes(file, at.into(), len.into()), at));
        }
        let find = |kind| (streams.iter()).find_map(|s| (s.0 == kind).then_some(s.1).flatten());
        let system = find(SYSTEM).ok_or_else(none)?;
        let machine = u16::from_le_bytes(int(system, 0).ok_or_else(none)?);
        if machine != 9 {
            return Err(cannot(
                "This minidump is not of a 64-bit x86 program. Others are not read yet.",
            ));
        }
        // 2: Windows. Others follow Breakpad, where 0x8201 is Linux.
        let platform = number(system, 20).unwrap_or(0);
        let (windows, linux) = (platform <= 3, platform == 0x8201);
        let mut out = Self::empty(Kind::Minidump, again);
        if streams.iter().any(|s| s.1.is_none()) {
            out.crash.cut = true;
        }
        out.crash.process = find(MORE)
            .filter(|m| number(m, 4).is_some_and(|flags| flags & 1 != 0))
            .and_then(|m| number(m, 8))
            .map(i64::from);
        out.add_modules(file, find(MODULES).unwrap_or(&[]), linux);
        if let Some(maps) = find(MAPS).filter(|_| linux) {
            out.maps(&String::from_utf8_lossy(maps));
        }
        if stop() {
            return Err(Failure::Cancelled);
        }
        out.ranges(find(MEMORY), find(ALL_MEMORY), len);
        let names = find(NAMES).unwrap_or(&[]).get(4..).unwrap_or(&[]);
        let name_of = |id: u32| {
            let found = names.chunks_exact(12).find(|n| number(n, 0) == Some(id))?;
            name(file, word(found, 4)?).filter(|n| !n.is_empty())
        };
        let context = |from: &[u8], at: usize| {
            let (len, at) = number(from, at).zip(number(from, at + 4))?;
            Registers::of_context(bytes(file, at.into(), len.into())?)
        };
        let all = find(THREADS).ok_or_else(none)?;
        let count = number(all, 0).ok_or_else(none)? as usize;
        // Some writers put 4 bytes after the number, to align what follows.
        let skip = all.len().saturating_sub(count.saturating_mul(48)).min(8);
        for thread in all.get(skip..).unwrap_or(&[]).chunks_exact(48).take(count) {
            if out.threads.len() >= MAX_THREADS {
                out.crash.cut = true;
                break;
            }
            let Some(id) = number(thread, 0) else {
                break;
            };
            // The stack is memory too, in some files only here.
            if let (Some(at), Some(len), Some(offset)) =
                (word(thread, 24), number(thread, 32), number(thread, 36))
                && len > 0
            {
                out.memory.segments.push(Segment {
                    at,
                    len: len.into(),
                    offset: offset.into(),
                });
            }
            out.threads.push(Found {
                id: id.into(),
                name: name_of(id),
                registers: context(thread, 40),
            });
        }
        out.memory.segments.sort_by_key(|s| (s.at, s.len));
        if let Some(e) = find(EXCEPTION)
            && let (Some(id), Some(code)) = (number(e, 0), number(e, 8))
        {
            let first = number(e, 32).filter(|n| *n > 0).and_then(|_| word(e, 40));
            let name = match windows {
                true => exception(code, first),
                false => signal(code.into()),
            };
            let address = match (windows, code) {
                (true, 0xc000_0005 | 0xc000_0006) => word(e, 48),
                // One writer puts the place in the program here.
                (false, 7 | 11) if linux => word(e, 24).filter(|at| {
                    let pc = context(e, 160).and_then(|c| c.pc());
                    Some(*at) != pc
                }),
                _ => None,
            };
            out.crash.cause = Some(Cause { name, address });
            // What it was at that moment, before the system looked at it.
            if let Some(n) = out.threads.iter().position(|t| t.id == i64::from(id)) {
                let mut thread = out.threads.remove(n);
                thread.registers = context(e, 160).or(thread.registers);
                out.threads.insert(0, thread);
            }
        }
        if out.threads.is_empty() {
            return Err(cannot("This minidump names no thread."));
        }
        Ok(out)
    }

    fn add_modules(&mut self, file: File<'_, R>, all: &[u8], linux: bool) {
        let count = number(all, 0).unwrap_or(0) as usize;
        let skip = all.len().saturating_sub(count.saturating_mul(108)).min(8);
        let all = all.get(skip..).unwrap_or(&[]);
        for module in all.chunks_exact(108).take(count) {
            if self.crash.modules.len() >= MAX_MODULES {
                self.crash.cut = true;
                break;
            }
            let (Some(start), Some(len), Some(at)) =
                (word(module, 0), number(module, 8), number(module, 20))
            else {
                break;
            };
            let record = || {
                let (len, at) = number(module, 76).zip(number(module, 80))?;
                build(bytes(file, at.into(), len.min(MAX_NAME).into())?)
            };
            self.mappings.push(Mapping {
                start,
                end: start.saturating_add(len.into()),
                from: From::Loaded,
                module: self.crash.modules.len(),
            });
            self.crash.modules.push(Module {
                path: name(file, at.into()).unwrap_or_default(),
                build: record(),
                state: match linux {
                    true => State::NotNeeded,
                    false => State::OtherSystem,
                },
            });
        }
        self.mappings.sort_by_key(|m| m.start);
        // The first one is the program.
        if let Some(first) = self.crash.modules.first() {
            let name = first.path.rsplit(['/', '\\']).next();
            self.crash.program = name.unwrap_or_default().to_owned();
        }
    }

    /// Where each part of a file was. The list of modules has one range for
    /// each, which some writers cut short.
    fn maps(&mut self, text: &str) {
        let mut found = Vec::new();
        for line in text.lines() {
            // `55d0-55e0 r-xp 00001000 fd:00 4711   /srv/app`.
            let mut words = line.splitn(6, ' ');
            let (Some(range), _, Some(offset), _, _, Some(path)) = (
                words.next(),
                words.next(),
                words.next(),
                words.next(),
                words.next(),
                words.next(),
            ) else {
                continue;
            };
            let hex = |text| u64::from_str_radix(text, 16).ok();
            let range = (range.split_once('-')).and_then(|(a, b)| hex(a).zip(hex(b)));
            let all = &self.crash.modules;
            let module = all.iter().position(|m| m.path == path.trim_start());
            if let (Some((start, end)), Some(at), Some(module)) = (range, hex(offset), module) {
                found.push(Mapping {
                    start,
                    end,
                    from: From::File(at),
                    module,
                });
            }
        }
        let has = |m: &Mapping| found.iter().any(|f| f.module == m.module);
        self.mappings.retain(|m| !has(m));
        self.mappings.extend(found);
        self.mappings.sort_by_key(|m| m.start);
    }

    fn ranges(&mut self, some: Option<&[u8]>, all: Option<&[u8]>, len: u64) {
        let segments = &mut self.memory.segments;
        if let Some(some) = some {
            let count = number(some, 0).unwrap_or(0) as usize;
            let skip = some.len().saturating_sub(count.saturating_mul(16)).min(8);
            for range in some.get(skip..).unwrap_or(&[]).chunks_exact(16).take(count) {
                if let (Some(at), Some(len), Some(offset)) =
                    (word(range, 0), number(range, 8), number(range, 12))
                {
                    let (len, offset) = (len.into(), offset.into());
                    segments.push(Segment { at, len, offset });
                }
            }
        }
        if let Some(all) = all
            && let (Some(count), Some(mut offset)) = (word(all, 0), word(all, 8))
        {
            let ranges = all.get(16..).unwrap_or(&[]).chunks_exact(16);
            for range in ranges.take(count.min(MAX_RANGES) as usize) {
                if let (Some(at), Some(len)) = (word(range, 0), word(range, 8)) {
                    segments.push(Segment { at, len, offset });
                    offset = offset.saturating_add(len);
                }
            }
        }
        self.crash.cut |= segments
            .iter()
            .any(|s| s.offset.saturating_add(s.len) > len);
    }
}
