//! P4E-055: what a program was doing when it crashed. The crash files are
//! real ones, made by `fixtures/src/crash.sh`: a core file by Linux and a
//! minidump by LLDB, of a program without frame pointers. What is expected
//! of their stacks is what GDB and LLDB say.

use std::cell::Cell;
use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use ide_artifacts_native::crash::{Core, Crash, End, Kind, MAX_FRAMES, Module, State, panics};
use ide_artifacts_native::size::Failure;

fn fixture(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    dir.join(name)
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap()
}

fn read(
    bytes: Vec<u8>,
    find: &mut dyn FnMut(&Module, usize) -> Option<File>,
) -> Result<Crash, Failure> {
    Core::open(Cursor::new(bytes.clone()), Cursor::new(bytes), &|| false)?.read(find, &|| false)
}

fn program(m: &Module, n: usize) -> Option<File> {
    (m.path.ends_with("/shop") && n == 0).then(|| File::open(fixture("crash-linux")).unwrap())
}

/// `function at line`, with `+` before one that is inside the next.
fn stack(crash: &Crash, n: usize) -> Vec<String> {
    let line = |f: &ide_artifacts_native::crash::Frame| {
        let (path, line) = f.source.as_ref().unwrap();
        assert_eq!(path, "/src/shop/shop.c");
        let inlined = if f.inlined { "+" } else { "" };
        format!("{inlined}{} {line}", f.function.as_deref().unwrap())
    };
    crash.threads[n].frames.iter().map(line).collect()
}

#[test]
fn a_core_file_and_a_minidump_say_the_same() {
    for (name, kind, address) in [
        ("crash-linux.core", Kind::Core, Some(0x10)),
        // LLDB does not write the address.
        ("crash-linux.dmp", Kind::Minidump, None),
    ] {
        let crash = read(bytes(name), &mut program).unwrap();
        assert_eq!(crash.kind, kind);
        assert_eq!(crash.program, "shop", "{name}");
        assert!(!crash.cut, "{name}");
        let cause = crash.cause.as_ref().unwrap();
        assert_eq!((cause.name.as_str(), cause.address), ("SIGSEGV", address));
        let all = [
            "pour 7",
            "+brew 8",
            "serve 11",
            "serve 12",
            "serve 12",
            "shop 30",
            "_start 33",
        ];
        assert_eq!(stack(&crash, 0), all, "{name}");
        let other = ["wait_for_guests 19", "guests 21", "shop 27"];
        assert_eq!(stack(&crash, 1), other, "{name}");
        assert!(crash.threads.iter().all(|t| t.end == End::Whole), "{name}");
        // The one that got the signal is the one that leads the process.
        assert_eq!(crash.threads[0].id, crash.process, "{name}");
        let shop = &crash.modules[0];
        assert_eq!(shop.path, "/tmp/crash-lab/shop");
        assert_eq!(shop.state, State::Used);
        let build = shop.build.as_deref().unwrap();
        assert_eq!(build, "918ce83e166d8807d98f82e185e6df395105d665");
    }
}

#[test]
fn only_the_same_build_is_used() {
    let core = || bytes("crash-linux.core");
    // Another program in its place.
    let other = &mut |_: &Module, n: usize| {
        (n == 0).then(|| File::open(fixture("layout-cpp-x64.so")).unwrap())
    };
    let crash = read(core(), other).unwrap();
    assert_eq!(crash.modules[0].state, State::OtherBuild);
    for thread in &crash.threads {
        assert_eq!(thread.end, End::Module(0));
        assert_eq!(thread.frames.len(), 1);
        assert_eq!(thread.frames[0].function, None, "nothing is guessed");
        assert_eq!(thread.frames[0].source, None);
    }
    // None there.
    let crash = read(core(), &mut |_, _| None).unwrap();
    assert_eq!(crash.modules[0].state, State::Missing);
    // The second one fits.
    let second = &mut |_: &Module, n: usize| {
        let name = ["layout-cpp-x64.so", "crash-linux"].get(n)?;
        Some(File::open(fixture(name)).unwrap())
    };
    let crash = read(core(), second).unwrap();
    assert_eq!(crash.modules[0].state, State::Used);
    // A file that is no program.
    let text =
        &mut |_: &Module, n: usize| (n == 0).then(|| File::open(fixture("src/crash.c")).unwrap());
    let crash = read(core(), text).unwrap();
    assert_eq!(crash.modules[0].state, State::Damaged);
}

#[test]
fn nothing_of_the_memory_leaves() {
    // The program's environment is in its stack.
    for name in ["crash-linux.core", "crash-linux.dmp"] {
        let all = bytes(name);
        assert!(all.windows(9).any(|w| w == b"crash-lab"));
        let crash = read(all, &mut |_, _| None).unwrap();
        let said = format!("{crash:?}");
        assert!(!said.contains("PWD") && !said.contains("HOME"), "{said}");
    }
}

#[test]
fn damage_is_an_answer() {
    for name in ["crash-linux.core", "crash-linux.dmp"] {
        let whole = bytes(name);
        // Cut off anywhere, as by a full disk.
        for n in (0..whole.len()).step_by(whole.len() / 97) {
            if let Ok(crash) = read(whole[..n].to_vec(), &mut program) {
                assert!(crash.cut, "{name} of {n} bytes");
            }
        }
        // Bytes that are others, where the tables are.
        let mut seed = 7_u64;
        for _ in 0..400 {
            let mut other = whole.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let at = (seed >> 33) as usize % 0x1800;
                other[at] = (seed >> 24) as u8;
            }
            if let Ok(crash) = read(other, &mut program) {
                assert!(crash.threads.iter().all(|t| t.frames.len() <= MAX_FRAMES));
            }
        }
    }
    // And the program that it belongs to.
    let whole = bytes("crash-linux");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shop");
    let mut seed = 11_u64;
    for _ in 0..200 {
        let mut other = whole.clone();
        for _ in 0..8 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let at = 0x1000 + (seed >> 33) as usize % (whole.len() - 0x1000);
            other[at] = (seed >> 24) as u8;
        }
        std::fs::write(&path, other).unwrap();
        let find = &mut |_: &Module, n: usize| (n == 0).then(|| File::open(&path).unwrap());
        read(bytes("crash-linux.core"), find).unwrap();
    }
}

#[test]
fn what_it_cannot_read_is_said() {
    let why = |bytes: Vec<u8>| match read(bytes, &mut |_, _| None) {
        Err(Failure::Cannot(why)) => why,
        other => panic!("{other:?}"),
    };
    assert_eq!(why(Vec::new()), "This is no core file that Sorite knows.");
    let program = why(bytes("crash-linux"));
    assert_eq!(program, "This is no core file that Sorite knows.");
    let mut arm = bytes("crash-linux.core");
    arm[18] = 183;
    assert!(why(arm).contains("not of a 64-bit x86 program"));
    assert_eq!(why(b"MDMP".repeat(20)), "This minidump is damaged.");
}

#[test]
fn it_stops_when_it_is_told_to() {
    let asked = Cell::new(0);
    for after in [0, 1, 3, 6] {
        asked.set(0);
        let stop = || {
            asked.set(asked.get() + 1);
            asked.get() > after
        };
        let all = bytes("crash-linux.core");
        let core = Core::open(Cursor::new(all.clone()), Cursor::new(all), &stop);
        let crash = core.and_then(|c| c.read(&mut program, &stop));
        assert_eq!(crash.unwrap_err(), Failure::Cancelled);
    }
}

/// A minidump as Windows writes them: one thread, one module, no stack.
fn of_windows(code: u32, info: [u64; 2]) -> Vec<u8> {
    fn u32s(all: &[u32]) -> Vec<u8> {
        all.iter().flat_map(|n| n.to_le_bytes()).collect()
    }
    let mut out = vec![0; 32 + 5 * 12];
    let mut table = Vec::new();
    fn put(out: &mut Vec<u8>, bytes: &[u8]) -> u32 {
        let at = out.len() as u32;
        out.extend_from_slice(bytes);
        at
    }
    let mut context = vec![0; 1232];
    context[0xf8..0x100].copy_from_slice(&0x1_4000_1234_u64.to_le_bytes());
    let context = put(&mut out, &context);
    let path = r"C:\shop\kettle.exe";
    let mut name = u32s(&[path.len() as u32 * 2]);
    name.extend(path.encode_utf16().flat_map(u16::to_le_bytes));
    let name = put(&mut out, &name);
    let mut symbols = b"RSDS".to_vec();
    symbols.extend((1..=16).collect::<Vec<u8>>());
    symbols.extend(u32s(&[3]));
    symbols.extend(b"kettle.pdb\0");
    let symbols = (symbols.len() as u32, put(&mut out, &symbols));
    let mut stream = |kind: u32, bytes: &[u8]| {
        let at = put(&mut out, bytes);
        table.extend(u32s(&[kind, bytes.len() as u32, at]));
    };
    let mut system = vec![0; 56];
    (system[0], system[20]) = (9, 2);
    stream(7, &system);
    let mut more = u32s(&[24, 1, 4_711]);
    more.resize(24, 0);
    stream(15, &more);
    let mut modules = u32s(&[1, 0x4000_0000, 1, 0x9000, 0, 0, name]);
    modules.resize(4 + 76, 0);
    modules.extend(u32s(&[symbols.0, symbols.1]));
    modules.resize(4 + 108, 0);
    stream(4, &modules);
    let mut threads = u32s(&[1, 7]);
    threads.resize(4 + 40, 0);
    threads.extend(u32s(&[1232, context]));
    stream(3, &threads);
    let mut exception = u32s(&[7, 0, code, 0, 0, 0, 0x4000_1234, 1, 2, 0]);
    exception.extend(info.iter().flat_map(|n| n.to_le_bytes()));
    exception.resize(160, 0);
    exception.extend(u32s(&[1232, context]));
    stream(6, &exception);
    out[..4].copy_from_slice(b"MDMP");
    out[8..16].copy_from_slice(&u32s(&[5, 32]));
    out[32..32 + 60].copy_from_slice(&table);
    out
}

#[test]
fn of_a_windows_program_the_cause_and_the_place_are_known() {
    let crash = read(of_windows(0xc000_0005, [1, 0x10]), &mut |_, _| {
        panic!("its programs are not read")
    })
    .unwrap();
    let cause = crash.cause.unwrap();
    assert_eq!(cause.name, "Access violation while writing (0xc0000005)");
    assert_eq!(cause.address, Some(0x10));
    assert_eq!(
        (crash.program.as_str(), crash.process),
        ("kettle.exe", Some(4_711))
    );
    let module = &crash.modules[0];
    assert_eq!(module.state, State::OtherSystem);
    let build = module.build.as_deref();
    assert_eq!(build, Some("0403020106050807090a0b0c0d0e0f10-3"));
    let [thread] = &crash.threads[..] else {
        panic!("one thread");
    };
    assert_eq!(thread.end, End::Module(0));
    assert_eq!(thread.frames[0].place, Some(0x1234));
    let other = read(of_windows(0xc000_0094, [0, 0]), &mut |_, _| None).unwrap();
    let cause = other.cause.unwrap();
    assert_eq!(
        cause.name,
        "Division of a whole number by zero (0xc0000094)"
    );
    assert_eq!(cause.address, None);
}

#[test]
fn the_text_of_a_panic_has_its_stack() {
    let text = "\
building\n\
\n\
thread 'main' (18207) panicked at src/till.rs:14:9:\n\
index out of bounds: the len is 3 but the index is 7\n\
stack backtrace:\n\
   0: __rustc::rust_begin_unwind\n\
             at /rustc/2d81/library/std/src/panicking.rs:689:5\n\
   1: shop::till::take\n\
             at ./src/till.rs:14:9\n\
   2: shop::main\n\
             at ./src/main.rs:4:5\n\
note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose backtrace.\n\
\n\
thread 'guests' panicked at 'no cups', src/guests.rs:3:5\n\
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n";
    for text in [text.to_owned(), text.replace('\n', "\r\n")] {
        let crash = panics(&text).unwrap();
        assert_eq!(crash.kind, Kind::Report);
        let said = "index out of bounds: the len is 3 but the index is 7";
        assert_eq!(crash.cause.as_ref().unwrap().name, said);
        let [main, guests] = &crash.threads[..] else {
            panic!("two threads");
        };
        assert_eq!(
            (main.name.as_deref(), main.id),
            (Some("main"), Some(18_207))
        );
        let calls: Vec<_> = (main.frames.iter())
            .map(|f| (f.function.as_deref(), f.source.as_ref().map(|s| s.1)))
            .collect();
        let expected = [
            (Some("__rustc::rust_begin_unwind"), Some(689)),
            (Some("shop::till::take"), Some(14)),
            (Some("shop::main"), Some(4)),
        ];
        assert_eq!(calls, expected);
        assert_eq!(main.end, End::Whole);
        // As Rust wrote it before 1.73, and without a stack.
        assert_eq!(guests.name.as_deref(), Some("guests"));
        assert_eq!(guests.end, End::NoMemory);
        let source = guests.frames[0].source.as_ref().unwrap();
        assert_eq!((source.0.as_str(), source.1), ("src/guests.rs", 3));
    }
    let full = "thread 'a' panicked at C:\\shop\\src\\a.rs:1:2:\nx\nstack backtrace:\n   0:     \
                0x7ff6 - shop::a\n                               at C:\\shop\\src\\a.rs:1\n";
    let crash = panics(full).unwrap();
    let last = crash.threads[0].frames.last().unwrap();
    assert_eq!(
        (last.address, last.function.as_deref()),
        (0x7ff6, Some("shop::a"))
    );
    assert_eq!(last.source, Some((r"C:\shop\src\a.rs".to_owned(), 1)));
    assert!(panics("all is well\n").is_none());
}
