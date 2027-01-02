//! What the Memory Layout window lists of real programs (P4E-056). No
//! window.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_core::binary_explorer::Stamp;
use ide_core::memory_layout::tools::{self, Detail};
use ide_core::memory_layout::{Compared, Read};
use ide_workbench::model::memory_layout::{
    Line, MemoryLayoutModel, Order, compared_text, detail_text, method, name_at, summary,
};

fn path(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    dir.join("../ide-artifacts-native/tests/fixtures")
        .join(name)
}

fn read(name: &str) -> Read {
    let path = path(name);
    let layouts = tools::index(File::open(&path).unwrap(), &|| false).unwrap();
    let stamp = Stamp {
        len: 0,
        modified: None,
    };
    Read {
        from: path.clone(),
        path,
        stamp,
        from_stamp: stamp,
        layouts: Arc::new(layouts),
    }
}

fn detail(of: &Read, name: &str) -> Detail {
    let t = of.layouts.types.iter().find(|t| t.name == name).unwrap();
    let file = File::open(&of.path).unwrap();
    tools::details(file, &[t.place], &|| false)
        .unwrap()
        .remove(0)
}

fn said(lines: &[Line]) -> Vec<String> {
    (lines.iter())
        .map(|l| format!("{}{}", "  ".repeat(l.level - 1), l.said()))
        .collect()
}

/// The runs of a map: first byte, bytes, name.
fn runs(m: &MemoryLayoutModel, d: &Detail) -> Vec<(u64, f32, String)> {
    (m.map(d).lines.iter().flat_map(|l| &l.runs))
        .map(|r| {
            let name = if r.field.is_some() { &*r.name } else { "-" };
            (r.at / 8, r.len as f32 / 8.0, name.to_owned())
        })
        .collect()
}

#[test]
fn types_are_listed_with_what_nothing_uses_first() {
    let app = read("layout-cpp-x64.so");
    assert_eq!(summary(&app), "10 types, ELF for x86-64, 64-bit");
    assert!(method(&app)[0].starts_with("As recorded by Ubuntu clang"));
    let mut m = MemoryLayoutModel::default();
    m.view(&app, None);
    let first = m.rows()[0].said();
    assert_eq!(first, "Wide, 32 bytes, 16 bytes unused");
    let own = m.rows().iter().find(|r| r.name == "Virtual").unwrap();
    assert!(own.said().ends_with("unused bytes not known"));
    m.order = Order::Name;
    m.filter = "SHOP".into();
    m.view(&app, None);
    let names: Vec<_> = m.rows().iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["shop::Box<int, 3>", "shop::Tea"]);
    m.filter = "nothing of this name".into();
    m.view(&app, None);
    assert!(m.rows().is_empty());
}

#[test]
fn a_type_is_a_list_of_fields_and_a_map_of_bytes() {
    let app = read("layout-cpp-x64.so");
    let mut m = MemoryLayoutModel::default();
    let tea = detail(&app, "shop::Tea");
    let text = detail_text(&tea);
    assert_eq!(
        text,
        "class, 32 bytes, alignment not recorded, 4 bytes unused"
    );
    let lines = m.lines(&tea);
    assert_eq!(
        said(&lines),
        [
            "base Base, at 0, 16 bytes",
            "base Empty, at 0, 1 byte",
            "kind, at 12, 1 byte, char",
            "price, at 16, 8 bytes, double",
            "flags, at 24, 4 bytes, Flags",
            "(unused), at 28, 4 bytes",
        ]
    );
    let flags = lines.iter().find(|l| l.name == "flags").unwrap();
    m.toggle(flags);
    let inside = said(&m.lines(&tea));
    assert_eq!(inside[6], "  mode, at 24 bit 1, 3 bits, unsigned int");
    assert_eq!(inside[7], "  (unused), at 24 bit 4, 4 bits");
    let found = runs(&m, &tea);
    assert!(found.contains(&(16, 8.0, "price".into())), "{found:?}");
    assert!(found.contains(&(28, 4.0, "-".into())), "{found:?}");
    assert!(m.map(&tea).said.contains("price at 16, 8 bytes"));

    // The parts of a union begin at one place: each has a line of its own.
    let rust = read("layout-rust-x64.so");
    let bits = detail(&rust, "layout::Bits");
    let map = m.map(&bits);
    let titles: Vec<_> = map.lines.iter().map(|l| l.title.as_str()).collect();
    assert_eq!(titles, ["f", "b"]);
    // A long field goes on in the next line.
    let order = detail(&rust, "layout::Order");
    let note: Vec<_> = (m.map(&order).lines.iter().flat_map(|l| l.runs.clone()))
        .filter(|r| r.name == "note")
        .map(|r| (r.at / 8, r.from_above, r.goes_on))
        .collect();
    assert_eq!(note, [(8, false, true), (16, true, false)]);
}

#[test]
fn the_variant_that_is_chosen_is_on_the_map() {
    let rust = read("layout-rust-x64.so");
    let mut m = MemoryLayoutModel::default();
    let shape = detail(&rust, "layout::Shape");
    assert_eq!(
        detail_text(&shape),
        "enum, 24 bytes, alignment 8, every byte used by a variant"
    );
    let lines = m.lines(&shape);
    assert_eq!(
        said(&lines),
        [
            "(tag), at 0, 4 bytes, u32",
            "Dot, tag 0, 20 bytes unused",
            "Circle, tag 1, 12 bytes unused",
            "Rect, tag 2",
            "Id, tag 3, 16 bytes unused",
        ]
    );
    m.toggle(&lines[2]);
    assert_eq!(
        runs(&m, &shape),
        [
            (0, 4.0, "(tag)".into()),
            (4, 4.0, "-".into()),
            (8, 8.0, "r".into()),
            (16, 8.0, "-".into()),
        ]
    );
    assert!(said(&m.lines(&shape)).contains(&"  r, at 8, 8 bytes, f64".to_owned()));
    let small = detail(&rust, "layout::Small");
    assert_eq!(said(&m.lines(&small)), ["A, = 0", "B, = 7", "C, = 8"]);
    assert!(m.map(&small).lines.is_empty());
}

#[test]
fn a_comparison_lists_only_what_differs() {
    let (old, new) = (read("layout-cpp-x86.so"), read("layout-cpp-x64.so"));
    let compared = Compared {
        changes: Arc::new(tools::compare(&old.layouts, &new.layouts)),
        with: old,
        before: false,
    };
    let text = compared_text(&compared);
    assert_eq!(text, "5 types differ from layout-cpp-x86.so (x86)");
    let mut m = MemoryLayoutModel::default();
    m.view(&new, Some(&compared));
    m.order = Order::Name;
    m.view(&new, Some(&compared));
    let rows: Vec<_> = m.rows().iter().map(|r| (r.said(), r.grew)).collect();
    assert_eq!(rows.len(), 5);
    let tea = "shop::Tea, 32 bytes, was 24 bytes, 4 bytes unused, was 3 bytes unused";
    assert_eq!(rows[4], (tea.to_owned(), Some(true)));
    assert!(
        rows[3].0.contains("same size, its parts changed"),
        "{rows:?}"
    );
}

#[test]
fn the_name_at_the_caret_is_a_whole_one() {
    let line = "fn pay(o: &Order_2, n: u64) 12";
    assert_eq!(name_at(line, 13).as_deref(), Some("Order_2"));
    assert_eq!(name_at(line, 18).as_deref(), Some("Order_2"));
    assert_eq!(name_at(line, 11).as_deref(), Some("Order_2"));
    assert_eq!(name_at(line, 9), None);
    assert_eq!(name_at(line, 29), None, "a number");
    assert_eq!(name_at("", 5), None);
}
