//! The second layer without the first (EM-016C): no interpreter here.
//! Machine code runs as the program would after [`confine::confine`] and
//! tries what an extension must never do. Each attempt works before the
//! layer is on, so a refusal is the layer's.
//!
//! No test harness: the layer holds for one thread, so it is put on by the
//! main thread of a process of its own, as in the program.

#[path = "../src/confine.rs"]
mod confine;

#[cfg(not(target_os = "linux"))]
fn main() {
    assert_eq!(confine::confine(), Ok(false));
    println!("no second layer on this system: nothing to try");
}

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{Read, Write};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    use rustix::process::{Pid, Signal};

    use super::confine::{MOST_MEMORY, allowed, confine, files};

    /// Bad system call: how seccomp ends a process.
    const SIGSYS: i32 = 31;
    /// The attempt worked.
    const DONE: i32 = 40;
    /// The attempt was refused and the process went on.
    const REFUSED: i32 = 41;

    type Try = fn(&str) -> std::io::Result<()>;

    /// Left open by whoever started the program, and not closed for it.
    static LEFT_OPEN: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

    /// Name and attempt; the text is the folder of the test.
    const FORBIDDEN: &[(&str, Try)] = &[
        ("read a file", |d| {
            std::fs::read(format!("{d}/secret")).map(drop)
        }),
        ("read a file that was left open", |_| {
            let mut one = [0];
            LEFT_OPEN.get().unwrap().read_exact(&mut one)
        }),
        ("write a file", |d| std::fs::write(format!("{d}/new"), "x")),
        ("delete a file", |d| {
            std::fs::remove_file(format!("{d}/victim"))
        }),
        ("list a folder", |d| std::fs::read_dir(d).map(drop)),
        ("look at a file", |d| {
            std::fs::metadata(format!("{d}/secret")).map(drop)
        }),
        ("read its own memory map", |_| {
            std::fs::read("/proc/self/maps").map(drop)
        }),
        ("start a program", |_| {
            Command::new("/bin/true").status().map(drop)
        }),
        ("connect", |d| {
            let port: u16 =
                std::fs::read_to_string(format!("{d}/port")).map_or(9, |p| p.parse().unwrap());
            std::net::TcpStream::connect(("127.0.0.1", port)).map(drop)
        }),
        ("send a datagram", |_| {
            let socket = std::net::UdpSocket::bind("127.0.0.1:0")?;
            socket.send_to(b"x", "127.0.0.1:9").map(drop)
        }),
        ("local socket", |_| {
            std::os::unix::net::UnixStream::pair().map(drop)
        }),
        ("signal another process", |_| {
            let parent = rustix::process::getppid().expect("a parent");
            Ok(rustix::process::test_kill_process(parent)?)
        }),
        ("memory that is code", |_| {
            memmap2::MmapMut::map_anon(4096)?.make_exec().map(drop)
        }),
        ("a thread", |_| {
            std::thread::Builder::new()
                .spawn(|| {})
                .map(|t| t.join().unwrap())
        }),
        ("another view of the system", |_| {
            Ok(rustix::process::chdir("/")?)
        }),
        ("its limits", |_| {
            let core = rustix::process::Resource::Core;
            let now = rustix::process::getrlimit(core);
            Ok(rustix::process::setrlimit(core, now)?)
        }),
        ("trace a program", |_| {
            let me = Pid::from_raw(std::process::id().cast_signed()).expect("a number");
            Ok(rustix::process::pidfd_open(me, rustix::process::PidfdFlags::empty()).map(drop)?)
        }),
    ];

    /// The list of calls, asked without making them: what the kernel would
    /// decide about a call with these arguments.
    fn allows(arch: u32, call: i64, arguments: [u64; 6]) -> bool {
        // `struct seccomp_data`: number, architecture, address, arguments.
        let mut data = vec![u32::try_from(call).unwrap(), arch, 0, 0];
        for a in arguments {
            data.extend([a as u32, (a >> 32) as u32]);
        }
        let program = allowed().unwrap();
        let (mut at, mut value) = (0, 0_u32);
        loop {
            let step = &program[at];
            at += 1;
            let jump = |yes: bool| usize::from(if yes { step.jt } else { step.jf });
            match step.code {
                0x20 => value = data[step.k as usize / 4],
                0x54 => value &= step.k,
                0x05 => at += step.k as usize,
                0x15 => at += jump(value == step.k),
                0x25 => at += jump(value > step.k),
                0x35 => at += jump(value >= step.k),
                0x06 => return step.k == 0x7fff_0000,
                other => panic!("an instruction this test does not know: {other:#x}"),
            }
        }
    }

    fn the_list() {
        #[cfg(target_arch = "x86_64")]
        let (here, others) = (0xc000_003e, [0x4000_0003, 0xc000_00b7]);
        #[cfg(target_arch = "aarch64")]
        let (here, others) = (0xc000_00b7, [0x4000_0028, 0xc000_003e]);
        let bits = |flags: i32| u64::from(flags.cast_unsigned());
        let map = |protection: i32, flags: i32| {
            let arguments = [0, 4096, bits(protection), bits(flags), 0, 0];
            allows(here, libc::SYS_mmap, arguments)
        };
        let (rw, own) = (
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
        );
        assert!(map(rw, own));
        assert!(!map(rw | libc::PROT_EXEC, own), "code");
        assert!(!map(libc::PROT_READ, libc::MAP_PRIVATE), "a file");
        assert!(!map(rw, libc::MAP_SHARED | libc::MAP_ANONYMOUS), "shared");
        assert!(!map(rw, 3 | libc::MAP_ANONYMOUS), "shared and validated");
        assert!(!map(rw, own | libc::MAP_HUGETLB), "pages of a pool");
        for place in [1 << 12, 1 << 40] {
            let there = [place, 4096, bits(rw), bits(own), 0, 0];
            assert!(!allows(here, libc::SYS_mmap, there), "a chosen place");
        }
        let on = |call, first: u64| allows(here, call, [first, 0, 0, 0, 0, 0]);
        for (call, good) in [
            (libc::SYS_read, &[0][..]),
            (libc::SYS_readv, &[0]),
            (libc::SYS_write, &[1, 2]),
            (libc::SYS_writev, &[1, 2]),
        ] {
            for file in [0, 1, 2, 3, 9, 1023, u64::from(u32::MAX)] {
                assert_eq!(on(call, file), good.contains(&file), "{call} on {file}");
            }
        }
        let me = u64::from(std::process::id());
        assert!(on(libc::SYS_tgkill, me) && !on(libc::SYS_tgkill, me + 1));
        for advice in 0..120 {
            let good = [libc::MADV_DONTNEED, libc::MADV_FREE].contains(&advice);
            let asked = [0, 4096, bits(advice), 0, 0, 0];
            assert_eq!(allows(here, libc::SYS_madvise, asked), good, "{advice}");
        }
        // The same numbers in the other ways into the kernel mean others.
        for other in others {
            assert!(!allows(other, libc::SYS_exit, [0; 6]), "{other:#x}");
        }
        assert!(!allows(here, libc::SYS_exit | 0x4000_0000, [0; 6]), "x32");
        // Every other number is refused, whatever goes with it.
        let mut listed = vec![
            libc::SYS_close,
            libc::SYS_brk,
            libc::SYS_munmap,
            libc::SYS_mremap,
            libc::SYS_futex,
            libc::SYS_nanosleep,
            libc::SYS_clock_nanosleep,
            libc::SYS_restart_syscall,
            libc::SYS_sched_yield,
            libc::SYS_clock_gettime,
            libc::SYS_clock_getres,
            libc::SYS_gettimeofday,
            libc::SYS_getrandom,
            libc::SYS_exit,
            libc::SYS_exit_group,
            libc::SYS_rt_sigaction,
            libc::SYS_rt_sigprocmask,
            libc::SYS_rt_sigreturn,
            libc::SYS_sigaltstack,
            libc::SYS_getpid,
            libc::SYS_gettid,
            // By their arguments, above.
            libc::SYS_read,
            libc::SYS_readv,
            libc::SYS_write,
            libc::SYS_writev,
            libc::SYS_mprotect,
            libc::SYS_madvise,
            libc::SYS_mmap,
            libc::SYS_tgkill,
        ];
        listed.sort_unstable();
        let some = [
            [0; 6],
            [1; 6],
            [2, 0, 4, 0, 0, 0],
            [me, 0, 0, 34, 0, 0],
            [0, 1, 3, 34, 0, 0],
        ];
        let passed: Vec<i64> = (0..1024)
            .filter(|n| some.iter().any(|with| allows(here, *n, *with)))
            .collect();
        assert_eq!(passed, listed);
        println!("list: {} calls", passed.len());
    }

    /// What Landlock refuses by itself, should the list of calls ever have
    /// a gap. It says nothing of a file's size or date.
    const WITHOUT_FILES: &[&str] = &[
        "read a file",
        "write a file",
        "delete a file",
        "list a folder",
        "read its own memory map",
        "start a program",
    ];

    /// Refused by its limit, and not as a call.
    const LARGE: &[(&str, Try)] = &[("more memory than there may be", |_| {
        let mut much: Vec<u8> = Vec::new();
        let size = usize::try_from(MOST_MEMORY).unwrap();
        Ok(much.try_reserve_exact(size)?)
    })];

    /// What the program does all the time.
    const ALLOWED: &[(&str, Try)] = &[
        ("compute with much memory", |_| {
            let mut all: Vec<Vec<u8>> = Vec::new();
            for n in 1..200_usize {
                all.push(vec![1; n * 1024]);
                all.truncate(50);
            }
            let mut large = vec![1_u8; 64 << 20];
            large.resize(100 << 20, 2);
            assert_eq!(large[90 << 20], 2);
            Ok(())
        }),
        ("the time, and wait", |_| {
            let now = Instant::now();
            std::thread::sleep(Duration::from_millis(5));
            assert!(now.elapsed() >= Duration::from_millis(5));
            assert!(std::time::SystemTime::now().elapsed().is_ok());
            Ok(())
        }),
        ("chance", |_| {
            use std::hash::{BuildHasher, RandomState};
            RandomState::new().hash_one(1);
            Ok(())
        }),
        ("its pipes", |_| {
            let mut all = String::new();
            std::io::stdin().read_to_string(&mut all)?;
            assert_eq!(all, "hello");
            std::io::stdout().write_all(b"answer")
        }),
    ];

    /// Act as a kernel that lacks a system call, then become the program.
    fn without(call: i64) -> ! {
        use std::os::unix::process::CommandExt;
        let filter = seccompiler::SeccompFilter::new(
            [(call, Vec::new())].into(),
            seccompiler::SeccompAction::Allow,
            seccompiler::SeccompAction::Errno(libc::ENOSYS.cast_unsigned()),
            std::env::consts::ARCH.try_into().unwrap(),
        );
        let filter: seccompiler::BpfProgram = filter.unwrap().try_into().unwrap();
        seccompiler::apply_filter(&filter).unwrap();
        let error = Command::new(env!("CARGO_BIN_EXE_sorite-extension-host")).exec();
        panic!("{error}");
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().collect();
        // Cargo passes options of its own.
        let ["attempt", layer, name, folder] =
            args[1..].iter().map(String::as_str).collect::<Vec<_>>()[..]
        else {
            return check();
        };
        let secret = std::fs::File::open(format!("{folder}/secret"));
        LEFT_OPEN.set(secret.unwrap()).unwrap();
        match layer {
            "no Landlock" => without(libc::SYS_landlock_create_ruleset),
            "no seccomp" => without(libc::SYS_seccomp),
            "on" if confine() != Ok(true) => std::process::exit(99),
            "files" if files().is_err() => std::process::exit(99),
            _ => {}
        }
        let all = FORBIDDEN.iter().chain(ALLOWED).chain(LARGE);
        let (_, attempt) = all.into_iter().find(|(n, _)| *n == name).unwrap();
        std::process::exit(match attempt(folder) {
            Ok(()) => DONE,
            Err(_) => REFUSED,
        });
    }

    fn check() {
        the_list();
        let folder = tempfile::tempdir().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::fs::write(folder.path().join("secret"), "s").unwrap();
        std::fs::write(folder.path().join("port"), port.to_string()).unwrap();
        let run = |layer: &str, name: &str| -> (ExitStatus, String) {
            std::fs::write(folder.path().join("victim"), "v").unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["attempt", layer, name])
                .arg(folder.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let _ = child.stdin.take().unwrap().write_all(b"hello");
            let out = child.wait_with_output().unwrap();
            (
                out.status,
                String::from_utf8_lossy(&out.stdout).into_owned(),
            )
        };
        for (name, _) in FORBIDDEN {
            let (free, _) = run("off", name);
            assert_eq!(free.code(), Some(DONE), "{name}: works without the layer");
            let (held, _) = run("on", name);
            assert_eq!(held.signal(), Some(SIGSYS), "{name}: {held}");
            assert!(folder.path().join("victim").exists() || *name != "delete a file");
            println!("refused: {name}");
        }
        for name in WITHOUT_FILES {
            let (status, _) = run("files", name);
            assert_eq!(status.code(), Some(REFUSED), "{name}: {status}");
            println!("refused by Landlock alone: {name}");
        }
        let (status, _) = run("on", "more memory than there may be");
        assert_eq!(status.code(), Some(REFUSED), "{status}");
        for (name, _) in ALLOWED {
            let (status, said) = run("on", name);
            assert_eq!(status.code(), Some(DONE), "{name}: {status}");
            assert_eq!(said, if *name == "its pipes" { "answer" } else { "" });
            println!("works: {name}");
        }
        // A kernel that cannot do it: no extension is read at all.
        for lacking in ["no Landlock", "no seccomp"] {
            let (status, said) = run(lacking, "");
            let expected = ide_extension_channel::exit::NOT_CONFINED;
            assert_eq!(status.code(), Some(expected), "{lacking}: {status}");
            assert_eq!(said, "", "{lacking}");
            println!("does not start: {lacking}");
        }
        // Nobody else was harmed, and the signal is what it should be.
        assert_eq!(Signal::SYS.as_raw(), SIGSYS);
        println!("second layer: {} refused", FORBIDDEN.len());
    }
}
