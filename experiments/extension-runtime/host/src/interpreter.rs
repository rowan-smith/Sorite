//! An extension run by an interpreter: no machine code is made, kept or
//! loaded. The interpreter knows no component, so the extension is built
//! for `wasm32-wasip1`, and of that interface it gets its standard input
//! and output, and can wait. Everything else says that it does not exist.

use std::io::{Read, Write};
use std::path::Path;

use wasmi::errors::LinkerError;
use wasmi::{
    Caller, Config, Engine, Error, Extern, Linker, Memory, Module, Store, StoreLimits,
    StoreLimitsBuilder, Val,
};

const GOOD: i32 = 0;
const BAD_FILE: i32 = 8;
const FAULT: i32 = 21;
const IO: i32 = 29;
const NOT_THERE: i32 = 52;
/// Bytes moved for one call; the extension asks again for more.
const PIECE: usize = 64 * 1024;
const WASI: &str = "wasi_snapshot_preview1";

struct State {
    limits: StoreLimits,
    piece: Vec<u8>,
}

fn memory(caller: &Caller<'_, State>) -> Option<Memory> {
    caller.get_export("memory").and_then(Extern::into_memory)
}

fn number(memory: &Memory, caller: &Caller<'_, State>, at: u32) -> Option<u32> {
    let mut four = [0; 4];
    memory.read(caller, at as usize, &mut four).ok()?;
    Some(u32::from_le_bytes(four))
}

/// The first place of a list that is not empty: address and length.
fn place(memory: &Memory, caller: &Caller<'_, State>, list: u32, count: u32) -> Option<(u32, u32)> {
    for i in 0..count.min(1024) {
        let at = list.checked_add(i.checked_mul(8)?)?;
        let length = number(memory, caller, at.checked_add(4)?)?;
        if length > 0 {
            return Some((number(memory, caller, at)?, length));
        }
    }
    Some((0, 0))
}

fn read(mut caller: Caller<'_, State>, file: i32, list: u32, count: u32, done: u32) -> i32 {
    if file != 0 {
        return BAD_FILE;
    }
    let Some(memory) = memory(&caller) else {
        return FAULT;
    };
    let Some((to, length)) = place(&memory, &caller, list, count) else {
        return FAULT;
    };
    let mut piece = std::mem::take(&mut caller.data_mut().piece);
    let wanted = (length as usize).min(piece.len());
    let got = std::io::stdin().lock().read(&mut piece[..wanted]);
    let end = match got {
        Err(_) => IO,
        Ok(n) => {
            let told = u32::try_from(n).unwrap_or(0).to_le_bytes();
            let all = memory
                .write(&mut caller, to as usize, &piece[..n])
                .and_then(|()| memory.write(&mut caller, done as usize, &told));
            if all.is_ok() { GOOD } else { FAULT }
        }
    };
    caller.data_mut().piece = piece;
    end
}

fn write(mut caller: Caller<'_, State>, file: i32, list: u32, count: u32, done: u32) -> i32 {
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
        // What it says about its own faults goes nowhere.
        let out = if file == 1 {
            let mut out = std::io::stdout().lock();
            out.write_all(&piece[..n]).and_then(|()| out.flush())
        } else {
            Ok(())
        };
        let told = u32::try_from(n).unwrap_or(0).to_le_bytes();
        match out {
            Err(_) => IO,
            Ok(()) if memory.write(&mut caller, done as usize, &told).is_ok() => GOOD,
            Ok(()) => FAULT,
        }
    };
    caller.data_mut().piece = piece;
    end
}

/// Two numbers that say that a list is empty.
fn none(mut caller: Caller<'_, State>, count: u32, size: u32) -> i32 {
    let Some(memory) = memory(&caller) else {
        return FAULT;
    };
    let all = memory
        .write(&mut caller, count as usize, &[0; 4])
        .and_then(|()| memory.write(&mut caller, size as usize, &[0; 4]));
    if all.is_ok() { GOOD } else { FAULT }
}

/// Wait for one moment that is so long from now, which is how a program
/// sleeps. Nothing else can be waited for.
fn wait(mut caller: Caller<'_, State>, what: u32, end: u32, count: u32, done: u32) -> i32 {
    let Some(memory) = memory(&caller) else {
        return FAULT;
    };
    let mut asked = [0; 48];
    if memory.read(&caller, what as usize, &mut asked).is_err() {
        return FAULT;
    }
    // The kind is at 8, how long at 24, and at 40 whether that is a date.
    if count != 1 || asked[8] != 0 || asked[40] & 1 != 0 {
        return NOT_THERE;
    }
    let long = u64::from_le_bytes(asked[24..32].try_into().expect("eight bytes"));
    std::thread::sleep(std::time::Duration::from_nanos(long));
    let mut event = [0; 32];
    event[..8].copy_from_slice(&asked[..8]);
    let all = memory
        .write(&mut caller, end as usize, &event)
        .and_then(|()| memory.write(&mut caller, done as usize, &1_u32.to_le_bytes()));
    if all.is_ok() { GOOD } else { FAULT }
}

fn link(linker: &mut Linker<State>, module: &Module) -> Result<(), LinkerError> {
    linker.func_wrap(WASI, "fd_read", read)?;
    linker.func_wrap(WASI, "fd_write", write)?;
    linker.func_wrap(WASI, "args_sizes_get", none)?;
    linker.func_wrap(WASI, "environ_sizes_get", none)?;
    linker.func_wrap(WASI, "fd_prestat_get", |_: i32, _: i32| BAD_FILE)?;
    linker.func_wrap(WASI, "poll_oneoff", wait)?;
    linker.func_wrap(WASI, "proc_exit", |code: i32| -> Result<(), Error> {
        Err(Error::i32_exit(code))
    })?;
    // The rest exists by name only.
    for import in module.imports() {
        let Some(ty) = import.ty().func() else {
            continue;
        };
        let answer = |_: Caller<'_, State>, _: &[Val], out: &mut [Val]| {
            for one in out {
                *one = Val::I32(NOT_THERE);
            }
            Ok(())
        };
        match linker.func_new(import.module(), import.name(), ty.clone(), answer) {
            Ok(_) | Err(LinkerError::DuplicateDefinition { .. }) => {}
            Err(other) => return Err(other),
        }
    }
    Ok(())
}

/// Run it until it ends or breaks a limit. An endless loop is ended with
/// its process.
pub fn run(path: &Path, bytes: usize) -> Result<(), String> {
    let text = |e: Error| e.to_string();
    let engine = Engine::new(&Config::default());
    let wasm = std::fs::read(path).map_err(|e| e.to_string())?;
    let module = Module::new(&engine, &wasm).map_err(text)?;
    let mut linker = Linker::new(&engine);
    link(&mut linker, &module).map_err(|e| e.to_string())?;
    let mut store = Store::new(
        &engine,
        State {
            limits: StoreLimitsBuilder::new()
                .memory_size(bytes)
                .trap_on_grow_failure(true)
                .instances(1)
                .build(),
            piece: vec![0; PIECE],
        },
    );
    store.limiter(|s| &mut s.limits);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(text)?;
    let start = instance
        .get_typed_func::<(), ()>(&store, "_start")
        .map_err(text)?;
    match start.call(&mut store, ()) {
        Err(e) if e.i32_exit_status() == Some(0) => Ok(()),
        other => other.map_err(text),
    }
}
