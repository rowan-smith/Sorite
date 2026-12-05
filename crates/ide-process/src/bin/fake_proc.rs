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
        other => {
            eprintln!("unknown mode {other}");
            std::process::exit(2);
        }
    }
}
