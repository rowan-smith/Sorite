//! P4E-012: what a program spends its bytes on, and what grew between two
//! builds. The expected sizes are those that `nm -S` and `size -A` of GNU
//! binutils say of the fixtures. `native_real.rs` compares a larger program
//! with them.

use std::cell::Cell;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use ide_artifacts::{ArtifactInput, ArtifactProvider, Budget, CancelToken, Limits};
use ide_artifacts_native::NativeProvider;
use ide_artifacts_native::size::{Failure, Names, Sizes, Use, compare, sizes};

fn bytes(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::read(dir.join(name)).unwrap()
}

fn read(name: &str) -> Sizes {
    sizes(Cursor::new(bytes(name)), &|| false).unwrap()
}

fn refused(bytes: Vec<u8>) -> Option<String> {
    match sizes(Cursor::new(bytes), &|| false) {
        Err(Failure::Cannot(why)) => Some(why),
        Err(Failure::Cancelled) => panic!("nobody cancelled"),
        Ok(_) => None,
    }
}

#[test]
fn functions_sections_and_namespaces_have_the_sizes_that_nm_says() {
    let all = read("shapes-x64-release");
    assert_eq!(all.names, Names::Symbols);
    assert!(!all.inferred && !all.cut);
    assert_eq!(all.file, 3384);
    let size = |name: &str| {
        let item = all.items.iter().find(|i| i.name.starts_with(name));
        item.map(|i| i.size)
    };
    assert_eq!(size("shapes::sum"), Some(0xa0));
    assert_eq!(size("shapes::classify"), Some(0x20));
    assert_eq!(size("shapes::area"), Some(7));
    assert_eq!(size("main"), Some(6));
    // The inspector opens what a function is named here.
    let sum = all.items.iter().find(|i| i.name.starts_with("shapes::sum"));
    let key = all.disassembly(sum.unwrap()).unwrap();
    let input = ArtifactInput::new("app", Arc::<[u8]>::from(bytes("shapes-x64-release")));
    let budget = Budget::new(Limits::default(), CancelToken::new(), Instant::now());
    let doc = NativeProvider::new().document(&input, &key, &budget);
    assert!(doc.unwrap().title.starts_with("shapes::sum"));
    // Its bytes are where `objdump -d` shows them: `mov $0x11,%eax; ret`.
    let main = all.items.iter().find(|i| i.name == "main").unwrap();
    let at = all.place(main).unwrap() as usize;
    let file = bytes("shapes-x64-release");
    assert_eq!(file[at..at + 6], [0xb8, 0x11, 0, 0, 0, 0xc3]);
    // Largest first, and every one in the namespace its name says.
    assert!(all.items.is_sorted_by(|a, b| a.size >= b.size));
    let shapes = all.groups.iter().find(|g| g.name == "shapes").unwrap();
    assert_eq!((shapes.code, shapes.items), (0xa0 + 0x20 + 7, 3));
    // The sum of the parts is the whole.
    let sections: u64 = all.sections.iter().map(|s| s.file).sum();
    assert_eq!(sections + all.outside(), all.file);
    let grouped: u64 = all.groups.iter().map(|g| g.code + g.data).sum();
    let named: u64 = all.sections.iter().map(|s| s.named).sum();
    assert_eq!(grouped, named);
    let held = (all.sections.iter()).filter(|s| matches!(s.holds, Use::Code | Use::Data));
    assert_eq!(named + all.unnamed(), held.map(|s| s.file).sum::<u64>());
}

#[test]
fn every_format_is_read_and_says_how_its_sizes_were_found() {
    for (name, format, inferred) in [
        ("shapes-arm64-debug", "ELF", false),
        ("shapes-riscv64.o", "ELF", false),
        ("lib-x86_64-apple-darwin.o", "Mach-O", true),
        ("lib-x86_64-pc-windows-gnu.o", "COFF", true),
    ] {
        let all = read(name);
        assert!(all.format.contains(format), "{name}: {}", all.format);
        assert_eq!(all.inferred, inferred, "{name}");
        assert!(!all.items.is_empty(), "{name}");
        for item in &all.items {
            let section = &all.sections[item.section as usize];
            assert!(item.size <= section.file, "{name}: {item:?}");
            let at = all.place(item).unwrap();
            assert!(
                at >= section.offset && at + item.size <= all.file,
                "{name}: {item:?}"
            );
        }
        // The first bytes that `objdump -d` shows of it.
        let first: &[u8] = match name {
            "lib-x86_64-apple-darwin.o" => &[0x55, 0x48, 0x89, 0xe5, 0x89, 0xf8],
            "lib-x86_64-pc-windows-gnu.o" => &[0x89, 0xc8, 0x31, 0xc9],
            _ => continue,
        };
        let scale = (all.items.iter()).find(|i| i.name.contains("checked_scale"));
        let at = all.place(scale.unwrap()).unwrap() as usize;
        assert!(bytes(name)[at..].starts_with(first), "{name}");
    }
}

#[test]
fn a_file_without_names_still_has_its_sections() {
    let all = read("shapes-x64-stripped");
    assert_eq!(all.names, Names::None);
    assert!(all.items.is_empty() && all.groups.is_empty());
    assert!(
        all.sections
            .iter()
            .any(|s| s.holds == Use::Code && s.file > 0)
    );
}

#[test]
fn two_builds_are_compared_by_name() {
    let (debug, release) = (read("shapes-x64-debug"), read("shapes-x64-release"));
    let none = compare(&release, &release);
    assert_eq!(none.file, 0);
    assert!(none.items.is_empty() && none.groups.is_empty() && none.sections.is_empty());
    let there = compare(&debug, &release);
    let back = compare(&release, &debug);
    assert_eq!(there.file, 3384 - 3392);
    let all = |d: &ide_artifacts_native::size::Difference| -> i64 {
        d.items
            .iter()
            .map(ide_artifacts_native::size::Change::by)
            .sum()
    };
    assert_eq!(all(&there), -all(&back));
    let groups: i64 = there.groups.iter().map(|g| g.by()).sum();
    assert_eq!(all(&there), groups, "the parts make the whole");
}

#[test]
fn what_is_no_program_is_refused_and_damage_never_ends_sorite() {
    for bytes in [b"".to_vec(), b"hello".to_vec(), vec![0; 4096]] {
        assert!(refused(bytes).unwrap().ends_with('.'));
    }
    for name in [
        "shapes-x64-debug",
        "shapes-arm64-debug",
        "lib-x86_64-apple-darwin.o",
        "lib-x86_64-pc-windows-gnu.o",
    ] {
        let good = bytes(name);
        // Cut off anywhere, and with every byte of its tables in turn wrong:
        // an answer or a sentence, never a panic, and no size beyond the file.
        for end in (0..good.len()).step_by(7) {
            refused(good[..end].to_vec());
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] = !bad[at];
            if let Ok(all) = sizes(Cursor::new(bad), &|| false) {
                let sum: u64 = all.items.iter().map(|i| i.size).sum();
                assert!(sum <= all.file, "{name} at {at}: {sum} of {}", all.file);
            }
        }
    }
}

#[test]
fn reading_stops_when_it_is_told_to() {
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        true
    };
    let stopped = sizes(Cursor::new(bytes("shapes-x64-debug")), &stop);
    assert!(matches!(stopped, Err(Failure::Cancelled)));
    assert!(asked.get() > 0);
}
