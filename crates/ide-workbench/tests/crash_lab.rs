//! What the Crash Lab window lists of a real crash (P4E-055). No window.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_core::crash_lab::tools::{self, Core, Crash};
use ide_core::crash_lab::{Read, Source};
use ide_workbench::model::crash_lab::{
    CrashLabModel, What, cause, is_named_like_one, notes, report, short, summary,
};

fn fixture(name: &str) -> File {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let all = dir.join("../ide-artifacts-native/tests/fixtures");
    File::open(all.join(name)).unwrap()
}

fn core(program: bool) -> Crash {
    let file = || fixture("crash-linux.core");
    let core = Core::open(file(), file(), &|| false).unwrap();
    let mut find = |_: &tools::Module, n| (program && n == 0).then(|| fixture("crash-linux"));
    core.read(&mut find, &|| false).unwrap()
}

fn read(crash: Crash, sources: &[(&str, Source)]) -> Read {
    let sources: HashMap<_, _> = (sources.iter())
        .map(|(name, s)| ((*name).to_owned(), s.clone()))
        .collect();
    Read {
        path: None,
        crash: Arc::new(crash),
        sources: Arc::new(sources),
        program: None,
    }
}

fn source(path: &str, newer: bool) -> Source {
    Source {
        path: PathBuf::from(path),
        newer,
        by_end: false,
    }
}

fn said(m: &CrashLabModel) -> Vec<String> {
    (m.lines().iter())
        .map(|l| format!("{}{}", "  ".repeat(l.level - 1), l.said()))
        .collect()
}

const PANIC: &str = "\
thread 'main' (7) panicked at src/till.rs:14:9:
the key of the till is 1234
stack backtrace:
   0: __rustc::rust_begin_unwind
             at /rustc/2d81/library/std/src/panicking.rs:689:5
   1: core::panicking::panic_fmt
             at /rustc/2d81/library/core/src/panicking.rs:80:14
   2: shop::till::take::<shop::Cup, fn(u8) -> u8>
             at ./src/till.rs:14:9
   3: core::ops::function::FnOnce::call_once
             at /rustc/2d81/library/core/src/ops/function.rs:250:5
";

#[test]
fn a_crash_is_its_cause_and_its_stacks() {
    let of = read(core(true), &[]);
    let n = of.crash.process.unwrap();
    assert_eq!(
        summary(&of),
        format!("Core file of shop (process {n}), 2 threads")
    );
    let why = "SIGSEGV: used memory that it may not use, at address 0x10";
    assert_eq!(cause(&of.crash), why);
    assert!(notes(&of).is_empty());
    let mut m = CrashLabModel::default();
    m.view(&of);
    let all = said(&m);
    assert_eq!(all[0], format!("Thread {n}, pour"));
    assert_eq!(all[1..3], ["  pour, shop.c:7", "  brew, shop.c:8, inlined"]);
    // The other thread is closed, and the programs are.
    let other = of.crash.threads[1].id.unwrap();
    let rest = [
        format!("Thread {other}, wait_for_guests"),
        "1 program or library".into(),
    ];
    assert_eq!(all[8..], rest);
    let (thread, modules) = (m.lines()[8].clone(), m.lines()[9].clone());
    m.toggle(&thread);
    m.toggle(&modules);
    m.view(&of);
    let all = said(&m);
    assert_eq!(all[10], "  guests, shop.c:21");
    assert!(
        all[13].ends_with("same build, with source lines"),
        "{}",
        all[13]
    );
}

#[test]
fn what_is_missing_is_said_in_the_stack() {
    let of = read(core(false), &[]);
    let mut m = CrashLabModel::default();
    m.view(&of);
    let all = said(&m);
    assert_eq!(all[1], "  a function without a name, shop");
    assert_eq!(all[2], "  The stack goes on. shop is needed and not found.");
    assert_eq!(m.lines()[2].what, What::End);
    let note = "The stack goes on. shop is needed and not found.";
    assert_eq!(notes(&of), [note], "it is also said first");
}

#[test]
fn calls_outside_the_open_folders_are_one_line() {
    let here = [("./src/till.rs", source("/home/me/shop/src/till.rs", true))];
    let of = read(tools::panics(PANIC).unwrap(), &here);
    let mut m = CrashLabModel::default();
    m.view(&of);
    let expected = [
        "main (7), shop::till::take",
        "  2 calls outside the open folders",
        "  shop::till::take::<shop::Cup, fn(u8) -> u8>, till.rs:14, changed since",
        "  1 call outside the open folders",
    ];
    assert_eq!(said(&m), expected);
    let frame = &m.lines()[2];
    assert_eq!(frame.name, "shop::till::take");
    let to = PathBuf::from("/home/me/shop/src/till.rs");
    assert_eq!(frame.go, Some((to, 14)));
    let note = "1 source file was changed after the text was written. Its lines may be others.";
    assert_eq!(notes(&of), [note]);
    assert_eq!(summary(&of), "Text with 1 panic");
    let line = m.lines()[1].clone();
    m.toggle(&line);
    m.view(&of);
    assert_eq!(
        said(&m)[2],
        "    __rustc::rust_begin_unwind, panicking.rs:689"
    );
    m.only_here = false;
    m.view(&of);
    assert_eq!(
        m.lines().iter().filter(|l| l.what == What::Frame).count(),
        4
    );
    // None is in an open folder: all are shown.
    let of = read(tools::panics(PANIC).unwrap(), &[]);
    let mut m = CrashLabModel::default();
    m.view(&of);
    assert_eq!(m.lines().len(), 5);
}

#[test]
fn a_report_has_nothing_private() {
    let here = [("./src/till.rs", source("/home/me/shop/src/till.rs", false))];
    let of = read(tools::panics(PANIC).unwrap(), &here);
    let text = report(&of, &[Path::new("/home/me/shop")]);
    assert!(text.contains("2: shop::till::take::<shop::Cup, fn(u8) -> u8>  src/till.rs:14"));
    for private in ["1234", "/home/me", "/rustc/"] {
        assert!(!text.contains(private), "{private} in {text}");
    }
    let of = read(core(true), &[]);
    let text = report(&of, &[]);
    assert!(
        text.starts_with("Crash: SIGSEGV\nProgram: shop\n"),
        "{text}"
    );
    assert!(text.contains("  1: brew (inlined)  shop.c:8\n"));
    assert!(text.contains("  shop  build 918ce83e166d8807d98f82e185e6df395105d665"));
    for private in ["/tmp", "/src", "0x"] {
        assert!(!text.contains(private), "{private} in {text}");
    }
}

#[test]
fn a_long_name_is_shown_without_its_arguments() {
    for (name, expected) in [
        ("shop::serve", "shop::serve"),
        (
            "shop::serve::<shop::Cup<u8>>::{closure#0}",
            "shop::serve::{closure#0}",
        ),
        (
            "<shop::Cup as core::fmt::Debug>::fmt",
            "<shop::Cup as core::fmt::Debug>::fmt",
        ),
        ("a::<fn(u8) -> u8>", "a"),
        ("operator<", "operator<"),
    ] {
        assert_eq!(short(name), expected);
    }
}

#[test]
fn files_named_like_a_crash_are_offered() {
    for name in ["core", "core.4711", "Shop.core", "shop.dmp", "shop.mdmp"] {
        assert!(is_named_like_one(name), "{name}");
    }
    for name in ["core.rs", "core.", "core.c", "score", "dmp", "shop.log"] {
        assert!(!is_named_like_one(name), "{name}");
    }
}
