//! An extension as a WebAssembly component in this process. It gets a
//! standard input, a standard output, a clock and random numbers. It has
//! no folder, no socket, no variable and no argument.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use tokio::io::DuplexStream;
use tokio_util::io::SyncIoBridge;
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{
    Cache, CacheConfig, Config, Engine, Store, StoreLimits, StoreLimitsBuilder, UpdateDeadline,
};
use wasmtime_wasi::cli::{AsyncStdinStream, AsyncStdoutStream};
use wasmtime_wasi::p2::bindings::sync::Command;
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

use crate::{Carrier, Running};

/// Bytes between the two ends of a pipe.
const PIPE: usize = 64 * 1024;

/// With a folder, compiled components are kept there and found again.
/// Loading them oneself (`Component::deserialize`) is `unsafe`, because
/// the file is machine code: whoever can write it runs in this process.
pub fn engine(cache: Option<&Path>) -> Result<Engine, String> {
    let mut config = Config::new();
    config.epoch_interruption(true);
    if let Some(folder) = cache {
        let mut settings = CacheConfig::new();
        settings.with_directory(folder);
        config.cache(Some(Cache::new(settings).map_err(|e| e.to_string())?));
    }
    Engine::new(&config).map_err(|e| e.to_string())
}

pub fn load(engine: &Engine, path: &Path) -> Result<Component, String> {
    Component::from_file(engine, path).map_err(|e| format!("{e:#}"))
}

/// The runtime and the compiled extension, made with the first start.
pub struct Wasm {
    pub path: std::path::PathBuf,
    pub memory: usize,
    pub cache: Option<std::path::PathBuf>,
    pub loaded: Option<(Engine, Component)>,
}

pub struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Run a component until it ends, stops being wanted or breaks a limit.
pub fn run(
    engine: &Engine,
    component: &Component,
    wasi: WasiCtx,
    memory: usize,
    stop: &Arc<AtomicBool>,
) -> Result<(), String> {
    let mut linker: Linker<State> = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| e.to_string())?;
    let mut store = Store::new(
        engine,
        State {
            wasi,
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new()
                .memory_size(memory)
                .trap_on_grow_failure(true)
                .instances(16)
                .build(),
        },
    );
    store.limiter(|s| &mut s.limits);
    let wanted = Arc::clone(stop);
    store.epoch_deadline_callback(move |_| {
        Ok(if wanted.load(Ordering::SeqCst) {
            UpdateDeadline::Interrupt
        } else {
            UpdateDeadline::Continue(1)
        })
    });
    store.set_epoch_deadline(1);
    let command =
        Command::instantiate(&mut store, component, &linker).map_err(|e| format!("{e:#}"))?;
    command
        .wasi_cli_run()
        .call_run(&mut store)
        .map_err(|e| format!("{e:#}"))?
        .map_err(|()| "it ended with an error".to_owned())
}

impl Carrier for Wasm {
    fn start(&mut self) -> Result<Box<dyn Running>, String> {
        if self.loaded.is_none() {
            let engine = engine(self.cache.as_deref())?;
            let component = load(&engine, &self.path)?;
            self.loaded = Some((engine, component));
        }
        let (engine, component) = self.loaded.clone().expect("loaded");
        // The bridges need a runtime to wait in; it has no thread.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|e| e.to_string())?;
        let (to, stdin) = tokio::io::duplex(PIPE);
        let (stdout, from) = tokio::io::duplex(PIPE);
        let stop = Arc::new(AtomicBool::new(false));
        let ending = Arc::new(Mutex::new(None));
        let thread = {
            let (engine, stop, ending) = (engine.clone(), Arc::clone(&stop), Arc::clone(&ending));
            let memory = self.memory;
            std::thread::Builder::new()
                .name("extension-wasm".into())
                .spawn(move || {
                    let mut wasi = WasiCtxBuilder::new();
                    wasi.stdin(AsyncStdinStream::new(stdin))
                        .stdout(AsyncStdoutStream::new(PIPE, stdout));
                    let end = run(&engine, &component, wasi.build(), memory, &stop);
                    *ending.lock().unwrap_or_else(|p| p.into_inner()) = Some(match end {
                        Ok(()) => "it ended".to_owned(),
                        Err(e) => e,
                    });
                })
                .map_err(|e| e.to_string())?
        };
        Ok(Box::new(Started {
            engine,
            stop,
            ending,
            thread: Some(thread),
            link: Some((to, from)),
            runtime,
        }))
    }
}

struct Started {
    engine: Engine,
    stop: Arc<AtomicBool>,
    ending: Arc<Mutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
    link: Option<(DuplexStream, DuplexStream)>,
    runtime: tokio::runtime::Runtime,
}

impl Running for Started {
    fn link(&mut self) -> (Box<dyn Write + Send>, Box<dyn Read + Send>) {
        let (to, from) = self.link.take().expect("taken once");
        let wait = self.runtime.handle();
        (
            Box::new(SyncIoBridge::new_with_handle(to, wait.clone())),
            Box::new(SyncIoBridge::new_with_handle(from, wait.clone())),
        )
    }

    /// The runtime refuses to grow it instead.
    fn memory(&mut self) -> Option<u64> {
        None
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.engine.increment_epoch();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    fn ending(&mut self) -> String {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.ending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .unwrap_or_default()
    }
}
