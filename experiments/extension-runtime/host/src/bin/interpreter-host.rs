//! `interpreter-host MODULE`: the interpreter in a process of its own.

fn main() {
    #[cfg(feature = "interpreter")]
    {
        let path = std::env::args_os().nth(1).expect("a module");
        let memory = ert_host::Limits::default().memory as usize;
        if let Err(e) = ert_host::interpreter::run(path.as_ref(), memory) {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
