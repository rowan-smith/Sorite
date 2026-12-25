//! `wasm-host COMPONENT [CACHE]`: a component in a process of its own. What it
//! says goes straight to this process's standard output, so to the host
//! it looks like any other extension process.

fn main() {
    #[cfg(feature = "wasm")]
    {
        use ert_host::wasm;
        let path = std::env::args_os().nth(1).expect("a component");
        let cache = std::env::args_os().nth(2);
        let end = wasm::engine(cache.as_deref().map(AsRef::as_ref)).and_then(|engine| {
            let component = wasm::load(&engine, path.as_ref())?;
            let wasi = wasmtime_wasi::WasiCtxBuilder::new()
                .inherit_stdin()
                .inherit_stdout()
                .build();
            wasm::run(
                &engine,
                &component,
                wasi,
                ert_host::Limits::default().memory as usize,
                &std::sync::Arc::default(),
            )
        });
        if let Err(e) = end {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
