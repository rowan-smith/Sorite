//! The system an extension sees. Extensions are built for `wasm32-wasip1`,
//! and of that interface they get standard input and output, the time,
//! numbers for hash tables, and a way to wait. Everything else says that
//! it does not exist: no files, no variables, no arguments, no network.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{BufReader, Read, Stdin, Write};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use wasmi::errors::LinkerError;
use wasmi::{
    Caller, Config, Engine, Error, Extern, Linker, Memory, Module, ResourceLimiter, Store, Val,
};

use crate::End;

const GOOD: i32 = 0;
const BAD_FILE: i32 = 8;
const FAULT: i32 = 21;
const INVALID: i32 = 28;
const IO: i32 = 29;
const NOT_THERE: i32 = 52;
/// Bytes moved for one call; the extension asks again for more.
pub const PIECE: usize = 64 * 1024;
/// Entries of the tables of an extension.
const MAX_TABLE: usize = 1_000_000;
const WASI: &str = "wasi_snapshot_preview1";

struct State {
    input: BufReader<Stdin>,
    piece: Vec<u8>,
    begun: Instant,
    room: Room,
}

/// What it may use, and whether it wanted more.
struct Room {
    memory: usize,
    refused: bool,
}

impl ResourceLimiter for Room {
    fn instances(&self) -> usize {
        1
    }

    fn memories(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        16
    }

    fn memory_growing(
        &mut self,
        _: usize,
        wanted: usize,
        _: Option<usize>,
    ) -> Result<bool, wasmi::errors::LimiterError> {
        if wanted <= self.memory {
            return Ok(true);
        }
        self.refused = true;
        Err(wasmi::errors::LimiterError::ResourceLimiterDeniedAllocation)
    }

    fn table_growing(
        &mut self,
        _: usize,
        wanted: usize,
        _: Option<usize>,
    ) -> Result<bool, wasmi::errors::LimiterError> {
        if wanted <= MAX_TABLE {
            return Ok(true);
        }
        self.refused = true;
        Err(wasmi::errors::LimiterError::ResourceLimiterDeniedAllocation)
    }
}

type Seen<'a> = Caller<'a, State>;

fn memory(caller: &Seen<'_>) -> Option<Memory> {
    caller.get_export("memory").and_then(Extern::into_memory)
}

fn number(memory: &Memory, caller: &Seen<'_>, at: u32) -> Option<u32> {
    let mut four = [0; 4];
    memory.read(caller, at as usize, &mut four).ok()?;
    Some(u32::from_le_bytes(four))
}

/// The first place of a list that is not empty: address and length.
fn place(memory: &Memory, caller: &Seen<'_>, list: u32, count: u32) -> Option<(u32, u32)> {
    for i in 0..count.min(1024) {
        let at = list.checked_add(i.checked_mul(8)?)?;
        let length = number(memory, caller, at.checked_add(4)?)?;
        if length > 0 {
            return Some((number(memory, caller, at)?, length));
        }
    }
    Some((0, 0))
}

/// Write what an extension asked for, one place after the other.
fn give(caller: &mut Seen<'_>, places: &[(u32, &[u8])]) -> i32 {
    let Some(memory) = memory(caller) else {
        return FAULT;
    };
    let all = places
        .iter()
        .all(|(at, bytes)| memory.write(&mut *caller, *at as usize, bytes).is_ok());
    if all { GOOD } else { FAULT }
}

fn read(mut caller: Seen<'_>, file: i32, list: u32, count: u32, done: u32) -> i32 {
    if file != 0 {
        return BAD_FILE;
    }
    let Some((to, length)) = memory(&caller).and_then(|m| place(&m, &caller, list, count)) else {
        return FAULT;
    };
    let mut piece = std::mem::take(&mut caller.data_mut().piece);
    let wanted = (length as usize).min(piece.len());
    let end = match caller.data_mut().input.read(&mut piece[..wanted]) {
        Err(_) => IO,
        Ok(n) => {
            let told = u32::try_from(n).unwrap_or(0).to_le_bytes();
            give(&mut caller, &[(to, &piece[..n]), (done, &told)])
        }
    };
    caller.data_mut().piece = piece;
    end
}

fn write(mut caller: Seen<'_>, file: i32, list: u32, count: u32, done: u32) -> i32 {
    if file != 1 && file != 2 {
        return BAD_FILE;
    }
    let Some(memory) = memory(&caller) else {
        return FAULT;
    };
    let Some((from, length)) = place(&memory, &caller, list, count) else {
        return FAULT;
    };
    let mut piece = std::mem::take(&mut caller.data_mut().piece);
    let n = (length as usize).min(piece.len());
    let end = if memory
        .read(&caller, from as usize, &mut piece[..n])
        .is_err()
    {
        FAULT
    } else {
        let out = if file == 1 {
            let mut out = std::io::stdout().lock();
            out.write_all(&piece[..n]).and_then(|()| out.flush())
        } else {
            // About its faults. Sorite keeps the latest of it.
            std::io::stderr().write_all(&piece[..n])
        };
        match out {
            Err(_) => IO,
            Ok(()) => {
                let told = u32::try_from(n).unwrap_or(0).to_le_bytes();
                give(&mut caller, &[(done, &told)])
            }
        }
    };
    caller.data_mut().piece = piece;
    end
}

/// Two numbers that say that a list is empty.
fn none(mut caller: Seen<'_>, count: u32, size: u32) -> i32 {
    give(&mut caller, &[(count, &[0; 4]), (size, &[0; 4])])
}

/// The date, or the time since the extension began.
fn time(mut caller: Seen<'_>, clock: i32, _: i64, to: u32) -> i32 {
    let since = match clock {
        0 => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default(),
        1 => caller.data().begun.elapsed(),
        _ => return INVALID,
    };
    let told = u64::try_from(since.as_nanos()).unwrap_or(u64::MAX);
    give(&mut caller, &[(to, &told.to_le_bytes())])
}

/// Numbers for hash tables, which cannot do without. Not for keys: an
/// extension has nothing to keep secret here.
fn chance(mut caller: Seen<'_>, to: u32, length: u32) -> i32 {
    if length as usize > PIECE {
        return INVALID;
    }
    let mut bytes = Vec::with_capacity(length as usize + 8);
    while bytes.len() < length as usize {
        let one = RandomState::new().build_hasher().finish();
        bytes.extend_from_slice(&one.to_le_bytes());
    }
    bytes.truncate(length as usize);
    give(&mut caller, &[(to, &bytes)])
}

/// Wait for one moment that is so long from now, which is how a program
/// sleeps. Nothing else can be waited for.
fn wait(mut caller: Seen<'_>, what: u32, end: u32, count: u32, done: u32) -> i32 {
    let mut asked = [0; 48];
    let read = memory(&caller).map(|m| m.read(&caller, what as usize, &mut asked));
    if !matches!(read, Some(Ok(()))) {
        return FAULT;
    }
    // The kind is at 8, how long at 24, and at 40 whether that is a date.
    if count != 1 || asked[8] != 0 || asked[40] & 1 != 0 {
        return NOT_THERE;
    }
    let mut long = [0; 8];
    long.copy_from_slice(&asked[24..32]);
    std::thread::sleep(Duration::from_nanos(u64::from_le_bytes(long)));
    let mut event = [0; 32];
    event[..8].copy_from_slice(&asked[..8]);
    give(&mut caller, &[(end, &event), (done, &1_u32.to_le_bytes())])
}

fn link(linker: &mut Linker<State>, module: &Module) -> Result<(), LinkerError> {
    linker.func_wrap(WASI, "fd_read", read)?;
    linker.func_wrap(WASI, "fd_write", write)?;
    linker.func_wrap(WASI, "args_sizes_get", none)?;
    linker.func_wrap(WASI, "environ_sizes_get", none)?;
    linker.func_wrap(WASI, "fd_prestat_get", |_: i32, _: i32| BAD_FILE)?;
    linker.func_wrap(WASI, "clock_time_get", time)?;
    linker.func_wrap(WASI, "random_get", chance)?;
    linker.func_wrap(WASI, "poll_oneoff", wait)?;
    linker.func_wrap(WASI, "proc_exit", |code: i32| -> Result<(), Error> {
        Err(Error::i32_exit(code))
    })?;
    // The rest of the interface exists by name only.
    for import in module.imports().filter(|i| i.module() == WASI) {
        let Some(ty) = import.ty().func() else {
            continue;
        };
        let results = ty.results().to_vec();
        let answer = move |_: Seen<'_>, _: &[Val], out: &mut [Val]| {
            for (one, ty) in out.iter_mut().zip(&results) {
                *one = Val::default_for_ty(*ty);
                if let Val::I32(code) = one {
                    *code = NOT_THERE;
                }
            }
            Ok(())
        };
        match linker.func_new(WASI, import.name(), ty.clone(), answer) {
            Ok(_) | Err(LinkerError::DuplicateDefinition { .. }) => {}
            Err(other) => return Err(other),
        }
    }
    Ok(())
}

/// An extension that was read and understood, and has not run.
pub struct Ready {
    engine: Engine,
    module: Module,
    linker: Linker<State>,
    memory: usize,
}

pub fn prepare(bytes: &[u8], memory: usize) -> Result<Ready, String> {
    let engine = Engine::new(&Config::default());
    let module =
        Module::new(&engine, bytes).map_err(|e| format!("not a WebAssembly module: {e}"))?;
    if let Some(other) = module
        .imports()
        .find(|i| i.module() != WASI || i.ty().func().is_none())
    {
        return Err(format!(
            "it needs {}.{}, which extensions do not have",
            other.module(),
            other.name()
        ));
    }
    if module.get_export("_start").is_none() || module.get_export("memory").is_none() {
        return Err("it is no program built for wasm32-wasip1".into());
    }
    let mut linker = Linker::new(&engine);
    link(&mut linker, &module).map_err(|e| e.to_string())?;
    Ok(Ready {
        engine,
        module,
        linker,
        memory,
    })
}

/// Run it until it ends or breaks a limit. An endless loop is ended by
/// Sorite, with this process.
pub fn run(ready: Ready, input: BufReader<Stdin>) -> End {
    let state = State {
        input,
        piece: vec![0; PIECE],
        begun: Instant::now(),
        room: Room {
            memory: ready.memory,
            refused: false,
        },
    };
    let mut store = Store::new(&ready.engine, state);
    store.limiter(|s| &mut s.room);
    let end = ready
        .linker
        .instantiate_and_start(&mut store, &ready.module)
        .and_then(|i| i.get_typed_func::<(), ()>(&store, "_start"))
        .and_then(|start| start.call(&mut store, ()));
    match end {
        _ if store.data().room.refused => End::Memory,
        Ok(()) => End::Ended,
        Err(e) if e.i32_exit_status().is_some() => End::Ended,
        Err(e) => End::Fault(e.to_string()),
    }
}
