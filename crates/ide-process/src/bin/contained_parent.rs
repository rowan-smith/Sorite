//! A stand-in for Sorite in containment tests: starts one agent-held tree
//! under the supervisor named by `IDE_TEST_SUPERVISOR`, prints the tree's
//! first output line and `ready`, then either hands the tree to the person
//! (`release` as the first argument) or not, and sleeps until killed. The
//! test kills this process to see what happens to the tree.
//!
//! Arguments: `[release] <program> <args>...`, or `idle <program>
//! <args>...`: run the tree to its end, then report whether the
//! supervisor spawner thread ended (printing `spawner gone` or
//! `spawner stayed`) and exit. With `IDE_TEST_RECORDS`
//! set, residual records are kept in that folder. `IDE_TEST_LIMITS`
//! (`processes=N,memory_mib=M,cpu_millicores=C,sample_ms=S`, any subset)
//! configures the agent pool. With `IDE_TEST_LEAK` set, a pipe is opened
//! without close-on-exec first (as if inherited from whatever started
//! Sorite): a pipe, socket pair, eventfd, memfd and directory, plus copies
//! of the pipe at 1023, 4095 and the raised descriptor limit minus one.
//! The lines printed are `leaked <numbers>`, then `started` and the tree's
//! output, or `refused: <why>`. The tree's containment notes go to stderr
//! as one `notes: a | b` line.

fn main() {
    #[cfg(unix)]
    unix_main();
}

#[cfg(unix)]
fn unix_main() {
    use ide_process::contained::{SupervisorProgram, set_supervisor_program};
    use ide_process::{Holder, OutputMode, Owner, ProcessSpec, Supervisor};
    use std::io::{BufRead, BufReader, Write};

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let release = args.first().is_some_and(|a| a == "release");
    if release {
        args.remove(0);
    }
    let idle = args.first().is_some_and(|a| a == "idle");
    if idle {
        args.remove(0);
        ide_process::contained::set_spawner_idle(std::time::Duration::from_millis(200));
    }
    set_supervisor_program(Some(SupervisorProgram {
        program: std::env::var_os("IDE_TEST_SUPERVISOR")
            .expect("IDE_TEST_SUPERVISOR")
            .into(),
        args: Vec::new(),
    }));
    let owner = Owner {
        workspace: std::env::temp_dir(),
        provider: "test".into(),
        operation: 1,
    };
    let mut spec = ProcessSpec::new(&args[0], std::env::temp_dir(), owner)
        .args(&args[1..])
        .held_by(Holder::AgentSession(1));
    spec.stdout = OutputMode::Piped;
    let mut supervisor = Supervisor::new();
    if let Ok(limits) = std::env::var("IDE_TEST_LIMITS") {
        let mut configured = ide_process::budget::Configured::default();
        for pair in limits.split(',') {
            let (key, value) = pair.split_once('=').expect("key=value");
            let value: u64 = value.parse().expect("number");
            match key {
                "processes" => configured.processes = Some(value),
                "memory_mib" => configured.memory_bytes = Some(value << 20),
                "cpu_millicores" => configured.cpu_millicores = Some(value),
                "sample_ms" => configured.sample_ms = Some(value),
                other => panic!("unknown limit {other}"),
            }
        }
        let pool = ide_process::budget::Pool::new(1);
        pool.configure(configured);
        supervisor = supervisor.with_agent_pool(pool);
    }
    if let Some(dir) = std::env::var_os("IDE_TEST_RECORDS") {
        supervisor = supervisor.with_record_dir(dir.into());
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("IDE_TEST_LEAK").is_some() {
        // Descriptors without close-on-exec, as if inherited from whatever
        // started Sorite: a pipe, a socket pair, an eventfd, a memfd and a
        // directory at their natural numbers, and copies of the pipe at
        // 1023, 4095 and the last number the raised limit allows.
        use rustix::fd::{AsRawFd, OwnedFd};
        let leak = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::empty()).expect("pipe");
        let mut kept: Vec<OwnedFd> = Vec::new();
        let (a, b) = rustix::net::socketpair(
            rustix::net::AddressFamily::UNIX,
            rustix::net::SocketType::STREAM,
            rustix::net::SocketFlags::empty(),
            None,
        )
        .expect("socketpair");
        kept.extend([a, b]);
        kept.push(
            rustix::event::eventfd(0, rustix::event::EventfdFlags::empty()).expect("eventfd"),
        );
        kept.push(rustix::fs::memfd_create("e07", rustix::fs::MemfdFlags::empty()).expect("memfd"));
        kept.push(
            rustix::fs::open(
                ".",
                rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::RDONLY,
                rustix::fs::Mode::empty(),
            )
            .expect("directory"),
        );
        let mut numbers = vec![leak.0.as_raw_fd()];
        numbers.extend(kept.iter().map(AsRawFd::as_raw_fd));
        let nofile = rustix::process::getrlimit(rustix::process::Resource::Nofile);
        let hard = nofile.maximum.unwrap_or(1 << 20).min(1 << 20);
        let _ = rustix::process::setrlimit(
            rustix::process::Resource::Nofile,
            rustix::process::Rlimit {
                current: Some(hard),
                maximum: nofile.maximum,
            },
        );
        let last = rustix::process::getrlimit(rustix::process::Resource::Nofile)
            .current
            .unwrap_or(4096)
            .saturating_sub(1);
        let mut high = Vec::new();
        for want in [1023, 4095, last] {
            let Ok(want) = i32::try_from(want) else {
                continue;
            };
            if numbers.contains(&want) {
                continue;
            }
            if let Ok(fd) = rustix::io::fcntl_dupfd_cloexec(&leak.0, want) {
                // fcntl_dupfd_cloexec sets the flag; clear it on the copy.
                let _ = rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::empty());
                numbers.push(fd.as_raw_fd());
                high.push(fd);
            }
        }
        println!(
            "leaked {}",
            numbers
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        );
        match supervisor.spawn(spec, None) {
            Ok(mut handle) => {
                println!("started");
                let mut out = String::new();
                let _ = std::io::Read::read_to_string(
                    &mut handle.take_stdout().expect("stdout"),
                    &mut out,
                );
                print!("{out}");
                let _ = handle.wait_timeout(std::time::Duration::from_secs(10));
            }
            Err(err) => println!("refused: {err}"),
        }
        drop((leak, kept, high));
        return;
    }
    let mut handle = supervisor.spawn(spec, None).expect("start");
    eprintln!("notes: {}", handle.containment_notes().join(" | "));
    let mut lines = BufReader::new(handle.take_stdout().expect("stdout")).lines();
    let first = lines.next().and_then(Result::ok).unwrap_or_default();
    if idle {
        let before = ide_process::contained::spawner_running();
        handle.wait_timeout(std::time::Duration::from_secs(10));
        drop(handle);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ide_process::contained::spawner_running() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let after = ide_process::contained::spawner_running();
        println!(
            "{}",
            if before && !after {
                "spawner gone"
            } else {
                "spawner stayed"
            }
        );
        return;
    }
    if release {
        handle.hand_over_to_person().expect("hand over");
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "{first}").unwrap();
    writeln!(out, "supervisor {}", handle.supervisor_pid().unwrap_or(0)).unwrap();
    writeln!(out, "ready").unwrap();
    out.flush().unwrap();
    std::mem::forget(handle);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
