//! Only for its size (M-6): the least a program needs to run extensions as
//! processes, or, with the feature `wasm`, as components in itself too.

use ert_host::{Extension, Grants, Limits};

fn main() {
    let path = std::path::PathBuf::from(std::env::args_os().nth(1).unwrap_or_default());
    #[cfg(feature = "wasm")]
    let carrier: Box<dyn ert_host::Carrier> = Box::new(ert_host::wasm::Wasm {
        path,
        memory: Limits::default().memory as usize,
        cache: None,
        loaded: None,
    });
    #[cfg(not(feature = "wasm"))]
    let carrier: Box<dyn ert_host::Carrier> = Box::new(ert_host::process::Process {
        supervisor: ide_process::Supervisor::new(),
        program: path,
        args: Vec::new(),
        confined: None,
    });
    let limits = Limits::default();
    let mut extension = Extension::new(carrier, limits.clone(), Grants::default(), limits.start);
    println!(
        "{:?}",
        extension.call(ert_contract::Call::Contract, limits.start)
    );
}
