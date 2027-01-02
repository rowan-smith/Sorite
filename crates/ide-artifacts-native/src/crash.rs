//! What a program was doing when it ended (Crash Lab, P4E-055): the threads,
//! their stacks, what ended it and the files that were loaded. Read from a
//! core file of Linux or a minidump, both of 64-bit x86, or from the text
//! that a panic of Rust leaves.
//!
//! A core file is a picture of memory, so it can hold passwords. Only what
//! is named above leaves this module: no memory, no registers and no
//! arguments of the program. Nothing of the file is run, and no debugger.
//!
//! Stacks are followed by the unwind tables of the programs themselves. A
//! file is used only when its build id is the one in the core file. Where
//! that ends, the stack ends, and says why: nothing is guessed.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

use object::Endianness;
use object::elf;
use object::read::ReadCache;
use object::read::elf::{FileHeader as _, ProgramHeader as _};

use crate::size::{Blocks, Failure, MAX_FILE};

mod minidump;
mod report;
mod unwind;

pub use report::panics;
use unwind::{Image, Loaded, Registers, Step};

const MAX_THREADS: usize = 1_024;
const MAX_MODULES: usize = 4_096;
/// Frames of one thread.
pub const MAX_FRAMES: usize = 256;
/// Files that are tried for one module.
const MAX_TRIED: usize = 8;
/// Of all threads together.
const MAX_ALL: usize = 20_000;
/// Bytes of one note, and how many notes are looked at.
const MAX_NOTE: usize = 16 * 1024 * 1024;
const MAX_NOTES: usize = 100_000;

/// What was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Core,
    Minidump,
    /// The text of a panic.
    Report,
}

/// What ended the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cause {
    /// As its system calls it, or what a panic said.
    pub name: String,
    /// The memory that it used, where the cause is about memory.
    pub address: Option<u64>,
}

fn signal(number: i64) -> String {
    let name = match number {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        24 => "SIGXCPU",
        25 => "SIGXFSZ",
        31 => "SIGSYS",
        _ => return format!("signal {number}"),
    };
    name.to_owned()
}

/// What became of a file that the program had loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// No stack went through it, so nobody looked.
    #[default]
    NotNeeded,
    Used,
    /// It has no names of source files and lines.
    NoLines,
    /// It is no longer there, or may not be read.
    Missing,
    /// It was built again since.
    OtherBuild,
    /// The core file does not say which build it was.
    Unknown,
    Damaged,
    /// A program of Windows or macOS: how its stack goes on is not read yet.
    OtherSystem,
}

/// A program or library that was loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub path: String,
    /// The id of its build, in hexadecimal. On Windows it is the one of its
    /// symbols, with their age.
    pub build: Option<String>,
    pub state: State,
}

/// Why a stack ends where it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// This is where the thread began.
    Whole,
    /// The file with this number is needed to go on.
    Module(usize),
    /// The code is in no file, or has no table that says how to go on.
    NoTable,
    /// The memory that is needed is not in the core file.
    NoMemory,
    TooDeep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub address: u64,
    pub module: Option<usize>,
    /// Where it is in that file, as the file counts addresses.
    pub place: Option<u64>,
    pub function: Option<String>,
    pub source: Option<(String, u32)>,
    /// The compiler put this function into the one under it.
    pub inlined: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub frames: Vec<Frame>,
    pub end: End,
}

/// What is known of a crash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    pub kind: Kind,
    /// The program's name, or its beginning.
    pub program: String,
    pub process: Option<i64>,
    pub cause: Option<Cause>,
    /// The one that ended the program is the first, where that is known.
    pub threads: Vec<Thread>,
    pub modules: Vec<Module>,
    /// There is more than was read.
    pub cut: bool,
}

/// A part of a file that was in memory.
#[derive(Debug, Clone, Copy)]
struct Mapping {
    start: u64,
    end: u64,
    from: From,
    module: usize,
}

/// What a part of memory was.
#[derive(Debug, Clone, Copy)]
enum From {
    /// The file, from this place on.
    File(u64),
    /// The whole program, as it is in memory.
    Loaded,
}

/// A part of memory that is in the core file.
#[derive(Debug, Clone, Copy)]
struct Segment {
    at: u64,
    len: u64,
    offset: u64,
}

fn cannot(why: impl Into<String>) -> Failure {
    Failure::Cannot(why.into())
}

fn int<const N: usize>(from: &[u8], at: usize) -> Option<[u8; N]> {
    from.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn word(from: &[u8], at: usize) -> Option<u64> {
    int(from, at).map(u64::from_le_bytes)
}

fn small(from: &[u8], at: usize) -> Option<i32> {
    int(from, at).map(i32::from_le_bytes)
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// A thread of the file. Without registers it has no stack.
struct Found {
    id: i64,
    name: Option<String>,
    registers: Option<Registers>,
}

/// A core file or minidump whose tables were read.
pub struct Core<R> {
    memory: Memory<R>,
    mappings: Vec<Mapping>,
    threads: Vec<Found>,
    crash: Crash,
}

impl<R> std::fmt::Debug for Core<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // No memory and no registers.
        f.debug_struct("Core").finish_non_exhaustive()
    }
}

/// The memory of the program, as far as it is in the core file.
struct Memory<R> {
    file: Blocks<R>,
    segments: Vec<Segment>,
}

impl<R: Read + Seek> Memory<R> {
    fn read(&mut self, at: u64, into: &mut [u8]) -> Option<()> {
        let n = self.segments.partition_point(|s| s.at <= at);
        let s = self.segments.get(n.checked_sub(1)?)?;
        let from = at - s.at;
        if from.checked_add(into.len() as u64)? > s.len {
            return None;
        }
        let offset = s.offset.checked_add(from)?;
        self.file.seek(SeekFrom::Start(offset)).ok()?;
        self.file.read_exact(into).ok()
    }

    fn word(&mut self, at: u64) -> Option<u64> {
        let mut bytes = [0; 8];
        self.read(at, &mut bytes)?;
        Some(u64::from_le_bytes(bytes))
    }
}

impl<R: Read + Seek> Core<R> {
    /// Read the tables of a core file. `again` is the same file once more.
    ///
    /// # Errors
    ///
    /// Why it is not one that can be read, or that it was stopped.
    pub fn open(mut file: R, again: R, stop: &dyn Fn() -> bool) -> Result<Self, Failure> {
        let len = (file.seek(SeekFrom::End(0))).map_err(|e| cannot(e.to_string()))?;
        if len > MAX_FILE {
            return Err(cannot("The file is larger than 8 GiB."));
        }
        let cache = ReadCache::new(Blocks::new(file));
        let none = || cannot("This is no core file that Sorite knows.");
        let mut magic = [0; 4];
        let start = object::read::ReadRef::read_bytes_at(&cache, 0, 20).map_err(|()| none())?;
        magic.copy_from_slice(&start[..4]);
        if magic == *b"MDMP" {
            return Self::minidump(&cache, again, len, stop);
        }
        if magic != elf::ELFMAG || u16::from_le_bytes([start[16], start[17]]) != elf::ET_CORE.0 {
            return Err(none());
        }
        let machine = u16::from_le_bytes([start[18], start[19]]);
        if machine != elf::EM_X86_64.0 || start[4] != elf::ELFCLASS64.0 {
            return Err(cannot(
                "This core file is not of a 64-bit x86 program. Others are not read yet.",
            ));
        }
        let header = elf::FileHeader64::<Endianness>::parse(&cache).map_err(|_| none())?;
        let endian = header.endian().map_err(|_| none())?;
        let parts = (header.program_headers(endian, &cache)).map_err(|_| none())?;
        let mut out = Self::empty(Kind::Core, again);
        let mut missing = false;
        for part in parts {
            if part.p_type(endian) == elf::PT_LOAD {
                let (offset, filled) = (part.p_offset(endian), part.p_filesz(endian));
                missing |= offset.saturating_add(filled) > len;
                out.memory.segments.push(Segment {
                    at: part.p_vaddr(endian),
                    len: filled,
                    offset,
                });
            }
        }
        out.memory.segments.sort_by_key(|s| s.at);
        // Cut off when the disk was full, or by a limit.
        out.crash.cut = missing;
        for part in parts {
            let Ok(Some(mut notes)) = part.notes(endian, &cache) else {
                continue;
            };
            let mut seen = 0;
            while let Ok(Some(note)) = notes.next() {
                seen += 1;
                if stop() {
                    return Err(Failure::Cancelled);
                }
                if seen > MAX_NOTES {
                    out.crash.cut = true;
                    break;
                }
                if note.name() == b"CORE" && note.desc().len() <= MAX_NOTE {
                    out.note(note.n_type(endian), note.desc());
                }
            }
        }
        if out.threads.is_empty() {
            return Err(cannot("This core file names no thread."));
        }
        out.find_builds();
        Ok(out)
    }

    fn empty(kind: Kind, memory: R) -> Self {
        Self {
            memory: Memory {
                file: Blocks::new(memory),
                segments: Vec::new(),
            },
            mappings: Vec::new(),
            threads: Vec::new(),
            crash: Crash {
                kind,
                program: String::new(),
                process: None,
                cause: None,
                threads: Vec::new(),
                modules: Vec::new(),
                cut: false,
            },
        }
    }

    fn note(&mut self, kind: elf::NoteType, of: &[u8]) {
        match kind {
            elf::NT_PRSTATUS => {
                if self.threads.len() >= MAX_THREADS {
                    self.crash.cut = true;
                    return;
                }
                let Some(id) = small(of, 32) else {
                    return;
                };
                let number = int(of, 12).map_or(0, i16::from_le_bytes);
                if self.threads.is_empty() && number != 0 {
                    self.crash.cause = Some(Cause {
                        name: signal(number.into()),
                        address: None,
                    });
                }
                self.threads.push(Found {
                    id: id.into(),
                    name: None,
                    registers: Registers::of_status(of),
                });
            }
            elf::NT_PRPSINFO => {
                self.crash.process = small(of, 24).map(i64::from);
                // The arguments follow it. They can hold secrets.
                self.crash.program = text(of.get(40..56).unwrap_or(&[]));
            }
            elf::NT_SIGINFO => {
                // A code of 0 or less: another program sent it. 128: it is
                // one of the kernel, which does not know the address.
                if let (Some(cause), Some(1..=127)) = (&mut self.crash.cause, small(of, 8))
                    && let Some(number @ (7 | 11)) = small(of, 0)
                    && cause.name == signal(number.into())
                {
                    cause.address = word(of, 16);
                }
            }
            elf::NT_FILE => self.files(of),
            _ => {}
        }
    }

    /// The files that were in memory, and where.
    fn files(&mut self, of: &[u8]) {
        let Some((count, page)) = word(of, 0).zip(word(of, 8)) else {
            return;
        };
        let Ok(count) = usize::try_from(count) else {
            return;
        };
        let Some(names) = count
            .checked_mul(24)
            .and_then(|n| of.get(n.checked_add(16)?..))
        else {
            return;
        };
        let mut known: HashMap<&[u8], usize> = HashMap::new();
        for (n, name) in names.split(|b| *b == 0).take(count).enumerate() {
            let at = 16 + n * 24;
            let (Some(start), Some(end), Some(pages)) =
                (word(of, at), word(of, at + 8), word(of, at + 16))
            else {
                return;
            };
            if known.len() >= MAX_MODULES {
                self.crash.cut = true;
                return;
            }
            let all = &mut self.crash.modules;
            let module = *known.entry(name).or_insert_with(|| {
                all.push(Module {
                    path: String::from_utf8_lossy(name).into_owned(),
                    build: None,
                    state: State::NotNeeded,
                });
                all.len() - 1
            });
            self.mappings.push(Mapping {
                start,
                end,
                from: From::File(pages.saturating_mul(page)),
                module,
            });
        }
        self.mappings.sort_by_key(|m| m.start);
    }

    /// The id of each build: Linux keeps the first page of each program.
    fn find_builds(&mut self) {
        let first: Vec<(u64, usize)> = (self.mappings.iter())
            .filter(|m| matches!(m.from, From::File(0)))
            .map(|m| (m.start, m.module))
            .collect();
        for (at, module) in first {
            if self.crash.modules[module].build.is_none() {
                self.crash.modules[module].build = self.build_at(at);
            }
        }
    }

    fn build_at(&mut self, at: u64) -> Option<String> {
        let mut head = [0; 64];
        self.memory.read(at, &mut head)?;
        if head[..4] != elf::ELFMAG {
            return None;
        }
        let parts = word(&head, 32)?;
        let count = u16::from_le_bytes(int(&head, 56)?);
        for n in 0..u64::from(count.min(64)) {
            let mut part = [0; 56];
            let from = at.checked_add(parts)?.checked_add(n * 56)?;
            self.memory.read(from, &mut part)?;
            if u32::from_le_bytes(int(&part, 0)?) != elf::PT_NOTE.0 {
                continue;
            }
            let len = usize::try_from(word(&part, 32)?).ok()?.min(4_096);
            let mut notes = vec![0; len];
            let from = at.checked_add(word(&part, 8)?)?;
            if self.memory.read(from, &mut notes).is_none() {
                continue;
            }
            if let Some(id) = build_in(&notes) {
                return Some(id);
            }
        }
        None
    }

    pub fn modules(&self) -> &[Module] {
        &self.crash.modules
    }

    /// Follow the stacks. `find` gives a file that may be the one of a module,
    /// the first, the second and so on, until it knows no more. Whether it is
    /// the same build is checked here.
    ///
    /// # Errors
    ///
    /// That it was stopped.
    pub fn read<F: Read + Seek>(
        mut self,
        find: &mut dyn FnMut(&Module, usize) -> Option<F>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Crash, Failure> {
        let loaded: Vec<OnceCell<Loaded>> = (self.crash.modules.iter())
            .map(|_| OnceCell::new())
            .collect();
        let mut images: HashMap<usize, Option<Image<'_>>> = HashMap::new();
        let mut all = 0;
        for found in std::mem::take(&mut self.threads) {
            if stop() {
                return Err(Failure::Cancelled);
            }
            let (frames, end) = match found.registers {
                Some(registers) => self.stack(registers, &loaded, &mut images, find, stop)?,
                None => (Vec::new(), End::NoMemory),
            };
            all += frames.len();
            self.crash.threads.push(Thread {
                id: Some(found.id),
                name: found.name,
                frames,
                end,
            });
            if all >= MAX_ALL {
                self.crash.cut = true;
                break;
            }
        }
        Ok(self.crash)
    }

    fn mapping(&self, address: u64) -> Option<Mapping> {
        let n = self.mappings.partition_point(|m| m.start <= address);
        let m = self.mappings.get(n.checked_sub(1)?)?;
        (address < m.end).then_some(*m)
    }

    fn stack<'a, F: Read + Seek>(
        &mut self,
        mut now: Registers,
        loaded: &'a [OnceCell<Loaded>],
        images: &mut HashMap<usize, Option<Image<'a>>>,
        find: &mut dyn FnMut(&Module, usize) -> Option<F>,
        stop: &dyn Fn() -> bool,
    ) -> Result<(Vec<Frame>, End), Failure> {
        let mut frames: Vec<Frame> = Vec::new();
        // The address is that of an instruction, not of the one after a call.
        let mut exact = true;
        loop {
            if stop() {
                return Err(Failure::Cancelled);
            }
            let Some(pc) = now.pc().filter(|pc| *pc != 0) else {
                // A call of nothing: the caller is on top of the stack.
                if frames.is_empty()
                    && let Some(back) = now.returned(&mut self.memory)
                {
                    frames.push(bare(0, None));
                    (now, exact) = (back, false);
                    continue;
                }
                return Ok((frames, End::Whole));
            };
            let at = if exact { pc } else { pc - 1 };
            let Some(m) = self.mapping(at) else {
                frames.push(bare(pc, None));
                return Ok((frames, End::NoTable));
            };
            let image = images.entry(m.module).or_insert_with(|| {
                let module = &mut self.crash.modules[m.module];
                let (image, state) = open_image(module, &loaded[m.module], find);
                module.state = state;
                image
            });
            let Some(image) = image else {
                let place = matches!(m.from, From::Loaded).then(|| pc - m.start);
                frames.push(Frame {
                    place,
                    ..bare(pc, Some(m.module))
                });
                return Ok((frames, End::Module(m.module)));
            };
            let Some(place) = image.place(at - m.start, m.from) else {
                frames.push(bare(pc, Some(m.module)));
                return Ok((frames, End::NoTable));
            };
            for (function, source, inlined) in image.names(place) {
                frames.push(Frame {
                    address: pc,
                    module: Some(m.module),
                    place: Some(if exact { place } else { place + 1 }),
                    function,
                    source,
                    inlined,
                });
            }
            if frames.len() >= MAX_FRAMES {
                frames.truncate(MAX_FRAMES);
                return Ok((frames, End::TooDeep));
            }
            match image.step(place, &now, &mut self.memory, at.wrapping_sub(place)) {
                Step::To(next, is_exact) => {
                    // A stack grows down: one that does not is damaged.
                    if next.sp() <= now.sp() && !is_exact && !exact {
                        return Ok((frames, End::NoTable));
                    }
                    (now, exact) = (*next, is_exact);
                }
                Step::Whole => return Ok((frames, End::Whole)),
                Step::NoTable => return Ok((frames, End::NoTable)),
                Step::NoMemory => return Ok((frames, End::NoMemory)),
            }
        }
    }
}

fn bare(address: u64, module: Option<usize>) -> Frame {
    Frame {
        address,
        module,
        place: None,
        function: None,
        source: None,
        inlined: false,
    }
}

/// The id in the notes of a program.
fn build_in(notes: &[u8]) -> Option<String> {
    let mut at = 0_usize;
    loop {
        let len = |from: usize| {
            let n = u32::from_le_bytes(int(notes, at + from)?);
            usize::try_from(n).ok()
        };
        let (name, desc, kind) = (len(0)?, len(4)?, len(8)?);
        let whole = |n: usize| n.checked_next_multiple_of(4);
        let from = at.checked_add(12)?.checked_add(whole(name)?)?;
        let to = from.checked_add(desc)?;
        if kind == elf::NT_GNU_BUILD_ID.0 as usize && notes.get(at + 12..at + 16)? == b"GNU\0" {
            let id = notes.get(from..to)?;
            return Some(id.iter().map(|b| format!("{b:02x}")).collect());
        }
        at = from.checked_add(whole(desc)?)?;
    }
}

fn open_image<'a, F: Read + Seek>(
    module: &Module,
    into: &'a OnceCell<Loaded>,
    find: &mut dyn FnMut(&Module, usize) -> Option<F>,
) -> (Option<Image<'a>>, State) {
    if module.state == State::OtherSystem {
        return (None, State::OtherSystem);
    }
    let Some(build) = &module.build else {
        return (None, State::Unknown);
    };
    let mut state = State::Missing;
    for n in 0..MAX_TRIED {
        let Some(file) = find(module, n) else {
            break;
        };
        match Loaded::read(file, build) {
            Ok(Some(loaded)) => {
                let image = Image::new(into.get_or_init(|| loaded));
                let state = match image.has_lines() {
                    true => State::Used,
                    false => State::NoLines,
                };
                return (Some(image), state);
            }
            Ok(None) => state = State::OtherBuild,
            Err(()) if state == State::Missing => state = State::Damaged,
            Err(()) => {}
        }
    }
    (None, state)
}
