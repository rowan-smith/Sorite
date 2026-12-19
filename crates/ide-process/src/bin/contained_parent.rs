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
//! Sorite) and the start is expected to be refused: the line printed is
//! `refused: <why>` or `started`. The tree's containment notes go to stderr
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
        let leak = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::empty()).expect("pipe");
        match supervisor.spawn(spec, None) {
            Ok(handle) => {
                println!("started");
                handle.kill();
            }
            Err(err) => println!("refused: {err}"),
        }
        drop(leak);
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
