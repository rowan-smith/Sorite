//! What the Binary Explorer window lists of a real program (P4E-012). No
//! window.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_core::binary_explorer::tools::{compare, sizes};
use ide_core::binary_explorer::{Compared, Read, Stamp};
use ide_workbench::model::binary_explorer::{
    BinaryExplorerModel, by_text, compared_text, method, summary,
};

fn read(name: &str) -> Read {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = dir
        .join("../ide-artifacts-native/tests/fixtures")
        .join(name);
    let sizes = sizes(File::open(&path).unwrap(), &|| false).unwrap();
    Read {
        path,
        stamp: Stamp {
            len: sizes.file,
            modified: None,
        },
        sizes: Arc::new(sizes),
    }
}

fn lines(m: &BinaryExplorerModel) -> Vec<String> {
    (m.rows().iter())
        .map(|r| format!("{}{}", "  ".repeat(r.level - 1), r.said()))
        .collect()
}

fn open(m: &mut BinaryExplorerModel, text: &str) {
    let row = m.rows().iter().find(|r| r.text == text).unwrap().clone();
    m.toggle(&row);
}

#[test]
fn a_program_is_listed_by_namespace_function_and_section() {
    let app = read("shapes-x64-release");
    assert_eq!(summary(&app), "3.3 KiB, ELF program for x86-64");
    assert_eq!(method(&app.sizes), "Sizes are from the symbol table.");
    let mut m = BinaryExplorerModel::default();
    m.view(&app, None);
    let all = lines(&m);
    assert_eq!(all[0], "By crate or namespace, 2");
    assert!(all[1].starts_with("  shapes, 199 bytes, "), "{all:#?}");
    assert!(all.contains(&"Largest functions and data, 4".to_owned()));

    // A namespace holds its functions, largest first.
    open(&mut m, "shapes");
    m.view(&app, None);
    let all = lines(&m);
    assert!(all[2].starts_with("    shapes::sum(int const*, int), 160 bytes, .text"));
    assert!(all[3].starts_with("    shapes::classify(int), 32 bytes"));
    // Where its bytes are, for the hex editor: `.text` begins at 0x120.
    let (from, len) = m.rows()[3].bytes.unwrap();
    assert!((0x120..0x1f6).contains(&from) && len == 32);
    let text = m.rows().iter().find(|r| r.text == ".text").unwrap();
    assert_eq!(text.bytes, Some((0x120, 0xd6)));

    // A filter finds a function whatever is open, and no heading is empty.
    m.filter = "CLASSIFY".into();
    m.view(&app, None);
    assert_eq!(
        lines(&m),
        [
            "Largest functions and data, 1",
            "  shapes::classify(int), 32 bytes, shapes, .text"
        ]
    );
    m.filter = "nothing of this name".into();
    m.view(&app, None);
    assert!(m.rows().is_empty());
}

#[test]
fn what_grew_comes_first_with_its_functions() {
    let (old, new) = (read("shapes-x64-debug"), read("shapes-x64-release"));
    let compared = Compared {
        with: PathBuf::from("out/app"),
        built: None,
        before: true,
        difference: Arc::new(compare(&old.sizes, &new.sizes)),
    };
    assert_eq!(
        compared_text(&compared),
        "8 bytes smaller than the build before"
    );
    let mut m = BinaryExplorerModel::default();
    m.view(&new, Some(&compared));
    assert_eq!(m.rows()[0].text, "What changed, by crate or namespace");
    let shapes = m.rows().iter().position(|r| r.text == "shapes").unwrap();
    assert!(m.rows()[shapes].grew.is_some());
    open(&mut m, "shapes");
    m.view(&new, Some(&compared));
    assert_eq!(m.rows()[shapes + 1].level, 3);
    assert!(m.rows()[shapes + 1].more.contains(" before, "));
    m.view(&new, None);
    assert_eq!(m.rows()[0].text, "By crate or namespace");
    assert_eq!(by_text(0), "same size");
    assert_eq!(by_text(2048), "+2.0 KiB");
    assert_eq!(by_text(-3), "\u{2212}3 bytes");
}

#[test]
fn a_file_without_names_says_so() {
    let app = read("shapes-x64-stripped");
    assert!(method(&app.sizes).starts_with("The file has no names"));
    let mut m = BinaryExplorerModel::default();
    m.view(&app, None);
    assert!(
        lines(&m)
            .iter()
            .any(|l| l.contains(".text") && l.contains("no names"))
    );
}

#[test]
fn the_arrows_move_through_the_rows() {
    let app = read("shapes-x64-release");
    let mut m = BinaryExplorerModel::default();
    m.view(&app, None);
    m.step(1);
    assert!(m.is_chosen(&m.rows()[0].clone()));
    m.step(1);
    assert!(m.is_chosen(&m.rows()[1].clone()));
    m.up();
    assert!(m.is_chosen(&m.rows()[0].clone()));
    m.step(-5);
    assert!(m.is_chosen(&m.rows()[0].clone()));
}
