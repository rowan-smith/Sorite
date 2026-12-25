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
//!   stdout), `env:<NAME>` and `input:`, in order.
//! - `flood <bytes>`: write `<bytes>` of 80-byte lines to stdout and stderr.
//! - `escape` (Unix): start a grandchild that leaves the process group
//!   with `setsid`, print `pids <self> <grandchild>`, sleep.
//! - `double-fork` (Unix): start a child that starts a `setsid`
//!   grandchild and exits at once; the grandchild prints `orphan <pid>`.
//!   Print `pid <self>`, sleep.
//! - `fork-loop <n>` (Unix): start `n` children in groups of their own,
//!   print `forked <n>`, sleep.
//! - `fds` (Linux): print `fd:<n>:<target>` for every open descriptor.
//! - `setsid-sleep` (Unix): leave the session and group, print
//!   `orphan <pid>` when asked (`setsid-sleep say`), sleep.
//! - `alloc <mib>`: start a grandchild that allocates and touches `<mib>`
//!   MiB and then sleeps (`alloc-now <mib>`), print `pids <self>
//!   <grandchild>`, sleep. The root stays small, so a memory limit
//!   stops the grandchild while the tree lives on to be inspected.
//! - `spin <threads>`: busy-loop on `<threads>` threads, print `spinning`.

use std::io::Write;
use std::time::Duration;

fn sleep_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn spin_forever() -> ! {
    let mut x: u64 = 0;
    loop {
        x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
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
                    "env" => {
                        let value = std::env::var(rest).unwrap_or_else(|_| "unset".into());
                        println!("{rest}={value}");
                    }
                    // `input:`: how many bytes there were to read.
                    "input" => {
                        let mut read = Vec::new();
                        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut read);
                        println!("read {} bytes", read.len());
                    }
                    // `line:`: one line, as a program that asks does.
                    "line" => {
                        let mut line = String::new();
                        let _ = std::io::stdin().read_line(&mut line);
                        println!("line [{}]", line.trim_end());
                    }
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
        "alloc" => {
            let exe = std::env::current_exe().expect("own path");
            #[allow(clippy::zombie_processes)]
            let child = std::process::Command::new(exe)
                .args(["alloc-now", args.get(1).map_or("64", String::as_str)])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn grandchild");
            println!("pids {} {}", std::process::id(), child.id());
            std::io::stdout().flush().expect("flush");
            sleep_forever()
        }
        "alloc-now" => {
            let mib: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(64);
            let mut kept: Vec<Vec<u8>> = Vec::with_capacity(mib);
            for _ in 0..mib {
                // Non-zero bytes: every page is touched and resident.
                kept.push(vec![0x5a; 1 << 20]);
            }
            std::hint::black_box(&kept);
            sleep_forever()
        }
        "spin" => {
            let threads: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(2);
            for _ in 1..threads {
                std::thread::spawn(spin_forever);
            }
            println!("spinning");
            std::io::stdout().flush().expect("flush");
            spin_forever()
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
        #[cfg(unix)]
        "escape" | "double-fork" | "fork-loop" | "setsid-sleep" => unix_modes(mode, &args),
        // `fork-and-exit [wait]`: start a `setsid` grandchild and exit; with
        // `wait`, pass on its `orphan <pid>` line first.
        "fork-and-exit" => {
            let exe = std::env::current_exe().expect("own path");
            let wait = args.get(1).is_some_and(|a| a == "wait");
            let mut command = std::process::Command::new(exe);
            command
                .args(["setsid-sleep", "say"])
                .stdin(std::process::Stdio::null());
            if wait {
                command.stdout(std::process::Stdio::piped());
            }
            #[allow(clippy::zombie_processes)]
            if let Ok(mut child) = command.spawn()
                && wait
                && let Some(out) = child.stdout.take()
            {
                use std::io::BufRead;
                let mut line = String::new();
                let _ = std::io::BufReader::new(out).read_line(&mut line);
                print!("{line}");
                let _ = std::io::stdout().flush();
            }
        }
        "fds" => {
            if let Ok(dir) = std::fs::read_dir("/proc/self/fd") {
                for entry in dir.flatten() {
                    let target = std::fs::read_link(entry.path())
                        .map(|t| t.display().to_string())
                        .unwrap_or_default();
                    println!("fd:{}:{target}", entry.file_name().to_string_lossy());
                }
            }
        }
        other => {
            eprintln!("unknown mode {other}");
            std::process::exit(2);
        }
    }
}

#[cfg(unix)]
fn unix_modes(mode: &str, args: &[String]) {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe().expect("own path");
    match mode {
        "escape" => {
            #[allow(clippy::zombie_processes)]
            let child = Command::new(&exe)
                .arg("setsid-sleep")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn");
            println!("pids {} {}", std::process::id(), child.id());
            std::io::stdout().flush().expect("flush");
            sleep_forever()
        }
        "double-fork" => {
            println!("pid {}", std::process::id());
            std::io::stdout().flush().expect("flush");
            // The middle process exits at once; its child is an orphan.
            let mut middle = Command::new(&exe)
                .args(["fork-and-exit"])
                .stdin(Stdio::null())
                .spawn()
                .expect("spawn");
            let _ = middle.wait();
            sleep_forever()
        }
        "fork-loop" => {
            let n: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(8);
            let mut started = 0;
            for _ in 0..n {
                #[allow(clippy::zombie_processes)]
                let spawned = Command::new(&exe)
                    .arg("sleep")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .process_group(0)
                    .spawn();
                if spawned.is_ok() {
                    started += 1;
                }
            }
            println!("forked {started}");
            std::io::stdout().flush().expect("flush");
            sleep_forever()
        }
        "setsid-sleep" => {
            let _ = rustix::process::setsid();
            if args.get(1).is_some_and(|a| a == "say") {
                println!("orphan {}", std::process::id());
                std::io::stdout().flush().expect("flush");
            }
            sleep_forever()
        }
        _ => unreachable!(),
    }
}
