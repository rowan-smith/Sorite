//! Deterministic child process for supervisor tests.
//!
//! Modes (first argument):
//! - `sleep`: sleep until killed.
//! - `tree`: start a grandchild (`sleep`), print `pids <self> <grandchild>`,
//!   then sleep until killed.
//! - `noisy <bytes>`: write `<bytes>` to stdout and stderr (stderr without
//!   newlines), then exit 0.
//! - `ignore-stdin`: never read stdin; sleep until killed.
//! - `exit <code>`: exit with `<code>`.
//! - `env`: print the names of all environment variables, one per line.
//! - `args <a>...`: print `cwd:<dir>` and then `arg:<a>` for each argument,
//!   exactly as received.
//! - `getenv <NAME>...`: print `<NAME>=<value>` (or `<NAME> unset`).
//! - `script <step>...`: steps `out:<line>`, `err:<line>`, `sleep:<ms>`,
//!   `exit:<code>`, `copy:<from>=><to>` and `cat:<file>` (the file to
//!   stdout), in order.
//! - `flood <bytes>`: write `<bytes>` of 80-byte lines to stdout and stderr.

use std::io::Write;
use std::time::Duration;

fn sleep_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map_or("sleep", String::as_str);
    match mode {
        "sleep" | "ignore-stdin" => sleep_forever(),
        "tree" => {
            let exe = std::env::current_exe().expect("own path");
            // Deliberately never waited on: the supervisor must clean it up.
            #[allow(clippy::zombie_processes)]
            let child = std::process::Command::new(exe)
                .arg("sleep")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn grandchild");
            println!("pids {} {}", std::process::id(), child.id());
            std::io::stdout().flush().expect("flush");
            sleep_forever()
        }
        "noisy" => {
            let bytes: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(1 << 20);
            let chunk = vec![b'x'; 8192];
            let mut out = std::io::stdout().lock();
            let mut err = std::io::stderr().lock();
            let mut left = bytes;
            while left > 0 {
                let n = left.min(chunk.len());
                if out.write_all(&chunk[..n]).is_err() || err.write_all(&chunk[..n]).is_err() {
                    break;
                }
                left -= n;
            }
            let _ = writeln!(err, "\ndone token=hunter2");
        }
        "exit" => {
            let code: i32 = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(0);
            std::process::exit(code);
        }
        "env" => {
            for (name, _) in std::env::vars_os() {
                println!("{}", name.to_string_lossy());
            }
        }
        "args" => {
            let cwd = std::env::current_dir().expect("cwd");
            println!("cwd:{}", cwd.display());
            for arg in &args[1..] {
                println!("arg:{arg}");
            }
        }
        "getenv" => {
            for name in &args[1..] {
                match std::env::var(name) {
                    Ok(value) => println!("{name}={value}"),
                    Err(_) => println!("{name} unset"),
                }
            }
        }
        "script" => {
            for step in &args[1..] {
                let (kind, rest) = step.split_once(':').unwrap_or((step.as_str(), ""));
                match kind {
                    "out" => {
                        println!("{rest}");
                        let _ = std::io::stdout().flush();
                    }
                    "err" => eprintln!("{rest}"),
                    "sleep" => std::thread::sleep(Duration::from_millis(rest.parse().unwrap_or(0))),
                    "exit" => std::process::exit(rest.parse().unwrap_or(0)),
                    // `copy:FROM=>TO`: a tool writing a report file.
                    "copy" => {
                        if let Some((from, to)) = rest.split_once("=>") {
                            // Read and write, so the copy is new (a
                            // platform copy may keep the source's times).
                            if let Ok(bytes) = std::fs::read(from) {
                                let _ = std::fs::write(to, bytes);
                            }
                        }
                    }
                    // `cat:FILE`: a converter writing its result to stdout.
                    "cat" => {
                        if let Ok(bytes) = std::fs::read(rest) {
                            std::io::stdout().write_all(&bytes).expect("write");
                            std::io::stdout().flush().expect("flush");
                        }
                    }
                    _ => {}
                }
            }
        }
        "flood" => {
            let bytes: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(1 << 20);
            let line = format!("{}\n", "y".repeat(79));
            let mut out = std::io::stdout().lock();
            let mut err = std::io::stderr().lock();
            let mut left = bytes;
            while left > 0 {
                if out.write_all(line.as_bytes()).is_err()
                    || err.write_all(line.as_bytes()).is_err()
                {
                    break;
                }
                left = left.saturating_sub(line.len());
            }
        }
        other => {
            eprintln!("unknown mode {other}");
            std::process::exit(2);
        }
    }
}
