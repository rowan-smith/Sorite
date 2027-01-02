//! How types lie in memory (`ide_artifacts_native::layout`, P4E-056),
//! against programs whose sizes, alignments and places the compilers
//! themselves checked when `tests/fixtures/src/layout.sh` built them: see
//! the assertions in `layout.cpp` and `layout.rs` there.

use std::io::Cursor;

use ide_artifacts_native::layout::{self, Detail, Field, Kind, Layouts, Type};
use ide_artifacts_native::size::Failure;

const NEVER: &dyn Fn() -> bool = &|| false;

fn bytes(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(path).unwrap()
}

fn index(name: &str) -> Layouts {
    layout::index(Cursor::new(bytes(name)), NEVER).unwrap()
}

fn of<'a>(all: &'a Layouts, name: &str) -> &'a Type {
    let mut found = all.types.iter().filter(|t| t.name == name);
    let one = found.next().unwrap_or_else(|| panic!("no {name}"));
    assert!(found.next().is_none(), "{name} twice");
    one
}

fn detail(file: &str, all: &Layouts, name: &str) -> Detail {
    let places = [of(all, name).place];
    let mut out = layout::details(Cursor::new(bytes(file)), &places, NEVER).unwrap();
    out.remove(0)
}

/// Name, first bit and bits of each field.
fn places(fields: &[Field]) -> Vec<(&str, Option<u64>, Option<u64>)> {
    (fields.iter())
        .map(|f| (f.name.as_str(), f.at, f.size))
        .collect()
}

/// Name, first byte and bytes, of fields that have whole ones.
fn whole(fields: &[Field]) -> Vec<(&str, u64, u64)> {
    (places(fields).into_iter())
        .map(|(name, at, size)| (name, at.unwrap() / 8, size.unwrap() / 8))
        .collect()
}

#[test]
fn rust_types_lie_as_the_compiler_says() {
    const FILE: &str = "layout-rust-x64.so";
    let all = index(FILE);
    assert_eq!((all.pointer, all.damaged, all.cut), (8, 0, false));
    assert!(all.compilers[0].contains("rustc version"));
    let order = detail(FILE, &all, "layout::Order");
    // Not as they are written: as the compiler put them.
    let expected = [
        ("total", 0, 8),
        ("note", 8, 16),
        ("cups", 24, 2),
        ("paid", 26, 1),
    ];
    assert_eq!(whole(&order.fields), expected);
    assert_eq!((order.size, order.align), (32, Some(8)));
    assert_eq!(order.gaps, Some(vec![(27 * 8, 5 * 8)]));
    let wire = of(&all, "layout::Wire");
    assert_eq!(
        (wire.size, wire.unused, wire.align),
        (12, Some(48), Some(4))
    );
    let tight = detail(FILE, &all, "layout::Tight");
    assert_eq!(whole(&tight.fields), [("kind", 0, 1), ("len", 1, 4)]);
    assert_eq!((tight.size, tight.align), (5, Some(1)));
    let line = of(&all, "layout::Line");
    assert_eq!(
        (line.size, line.unused, line.align),
        (64, Some(480), Some(64))
    );
    let bits = detail(FILE, &all, "layout::Bits");
    assert_eq!((bits.kind, bits.size), (Kind::Union, 8));
    assert_eq!(whole(&bits.fields), [("f", 0, 4), ("b", 0, 8)]);
    assert_eq!(bits.fields[1].type_name, "[u8; 8]");
    // No value of it takes any room, and that is no gap.
    let empty = of(&all, "layout::Empty");
    assert_eq!((empty.size, empty.unused), (0, Some(0)));
    let pair = detail(
        FILE,
        &all,
        "layout::Pair<u8, layout::Pair<u64, layout::Empty>>",
    );
    assert_eq!(whole(&pair.fields), [("b", 0, 8), ("a", 8, 1)]);
    assert_eq!(whole(&pair.fields[0].inside), [("a", 0, 8), ("b", 8, 0)]);
    // Nothing that only the compiler made.
    let made = |t: &&Type| t.name.contains("vtable") || t.name.starts_with(['&', '*']);
    assert_eq!(all.types.iter().find(made), None);
}

#[test]
fn rust_enums_have_a_tag_and_their_variants() {
    const FILE: &str = "layout-rust-x64.so";
    let all = index(FILE);
    let shape = detail(FILE, &all, "layout::Shape");
    assert_eq!((shape.kind, shape.size), (Kind::Variants, 24));
    let tag = shape.tag.unwrap();
    assert_eq!((tag.at, tag.size), (Some(0), Some(32)));
    let names: Vec<_> = (shape.variants.iter())
        .map(|v| (v.name.as_str(), v.number))
        .collect();
    assert_eq!(
        names,
        [
            ("Dot", Some(0)),
            ("Circle", Some(1)),
            ("Rect", Some(2)),
            ("Id", Some(3))
        ]
    );
    assert_eq!(whole(&shape.variants[1].fields), [("r", 8, 8)]);
    assert_eq!(shape.variants[1].gaps, [(32, 32), (128, 64)]);
    // Every byte is used by at least one of them.
    assert_eq!(shape.gaps, Some(Vec::new()));
    let wire = &shape.variants[2].fields[2];
    assert_eq!(whole(&wire.inside)[1], ("len", 16, 4));
    assert_eq!(wire.gaps, [(13 * 8, 24), (21 * 8, 24)]);
    // The contents of variants are no types of their own.
    assert!(!all.types.iter().any(|t| t.name.ends_with("Shape::Circle")));
    // One without a tag of its own: a value that cannot occur stands for None.
    let option = "core::option::Option<core::num::nonzero::NonZero<u32>>";
    let option = detail(FILE, &all, option);
    assert_eq!(option.size, 4);
    let numbers: Vec<_> = (option.variants.iter())
        .map(|v| (v.name.as_str(), v.number))
        .collect();
    assert_eq!(numbers, [("None", Some(0)), ("Some", None)]);
    let small = detail(FILE, &all, "layout::Small");
    let expected = [("A", 0), ("B", 7), ("C", 8)].map(|(n, v)| (n.to_owned(), v));
    assert_eq!((small.kind, small.size), (Kind::Enum, 1));
    assert_eq!(small.numbers, expected);
}

/// The same source for five targets and two ways to write it down.
#[test]
fn types_of_cpp_lie_as_each_target_has_them() {
    // File, size of an address, offset of `l`, of `price`, size of `Tea`,
    // offset of `last`, size of `Flags`.
    let files = [
        ("layout-cpp-x64.so", 8, 8, 16, 32, 3, 4),
        ("layout-gcc-dwarf3.so", 8, 8, 16, 32, 3, 4),
        ("layout-cpp-macos.dwarf", 8, 8, 16, 32, 3, 4),
        ("layout-cpp-windows.dll", 8, 8, 16, 32, 4, 8),
        ("layout-cpp-x86.so", 4, 4, 12, 24, 3, 4),
    ];
    for (file, pointer, l, price, tea_size, last, flags_size) in files {
        let all = index(file);
        assert_eq!((all.pointer, all.damaged), (pointer, 0), "{file}");
        let base = detail(file, &all, "Base");
        let id = (base.fields.iter()).find(|f| f.name == "id").unwrap();
        assert_eq!(id.at, Some(u64::from(pointer) * 8), "{file}");

        let flags = detail(file, &all, "Flags");
        let expected = [
            ("open", Some(0), Some(1)),
            ("mode", Some(1), Some(3)),
            ("count", Some(8), Some(12)),
            ("last", Some(last * 8), Some(8)),
        ];
        assert_eq!(places(&flags.fields), expected, "{file}");
        assert_eq!(flags.size, flags_size, "{file}");
        assert!(flags.fields[0].bitfield && !flags.fields[3].bitfield);
        // The four bits without a name are not written down by compilers.
        assert_eq!(flags.gaps.unwrap()[0], (4, 4), "{file}");

        let tea = detail(file, &all, "shop::Tea");
        assert_eq!((tea.kind, tea.size), (Kind::Class, tea_size), "{file}");
        let bases: Vec<_> = tea.fields.iter().filter(|f| f.base).collect();
        assert_eq!(bases.len(), 2, "{file}");
        let at = (tea.fields.iter()).find(|f| f.name == "price").unwrap().at;
        assert_eq!(at, Some(price * 8), "{file}");
        // A static field lies elsewhere.
        assert!(!tea.fields.iter().any(|f| f.name == "made"), "{file}");
        let source = tea.source.unwrap();
        assert!(source.0.ends_with("/src/layout.cpp"), "{file} {source:?}");

        // Named only by its typedef; its last field has no size of its own.
        let message = detail(file, &all, "Message");
        assert_eq!(message.fields[1].type_name, "(unnamed union)", "{file}");
        let inside = whole(&message.fields[1].inside);
        assert_eq!(inside, [("s", l, 2), ("l", l, 8)], "{file}");
        let data = &message.fields[2];
        assert_eq!((data.at, data.size), (Some((l + 8) * 8), Some(0)), "{file}");

        let boxed = of(&all, "shop::Box<int, 3>");
        assert_eq!((boxed.size, boxed.unused), (16, Some(24)), "{file}");
        let packed = of(&all, "Packed");
        assert_eq!((packed.size, packed.unused), (9, Some(0)), "{file}");
        // Where a virtual base lies is only known at run time.
        let own = detail(file, &all, "Virtual");
        let base = own.fields.iter().find(|f| f.base).unwrap();
        assert_eq!((base.at, own.gaps), (None, None), "{file}");
        assert_eq!(of(&all, "Virtual").unused, None, "{file}");
        // Recorded only where the source asks for one.
        assert_eq!(packed.align, None, "{file}");
        let wide = of(&all, "Wide").align;
        let old = file.contains("dwarf3");
        assert_eq!(wide, (!old).then_some(32), "{file}");
        assert_eq!(
            detail(file, &all, "Size").numbers,
            [("Small".to_owned(), 1), ("Large".to_owned(), 9)]
        );
    }
}

#[test]
fn what_cannot_be_read_says_why() {
    let why = |name: &str| match layout::index(Cursor::new(bytes(name)), NEVER) {
        Err(Failure::Cannot(why)) => why,
        other => panic!("{other:?}"),
    };
    assert!(why("layout-cpp-gz.so").contains("compressed"));
    assert!(why("shapes-x64-stripped").contains("no debug information"));
    assert!(why("shapes-riscv64.o").contains("object file"));
    assert!(why("src/layout.cpp").contains("no program"));
    // The rest of a split program is known; what is elsewhere is counted.
    let split = index("layout-cpp-split.so");
    assert_eq!((split.types.len(), split.elsewhere), (0, 1));
}

#[test]
fn it_can_be_stopped() {
    let file = Cursor::new(bytes("layout-cpp-x64.so"));
    let stopped = layout::index(file, &|| true);
    assert_eq!(stopped.unwrap_err(), Failure::Cancelled);
}

#[test]
fn two_builds_are_compared_by_name() {
    let (old, new) = (index("layout-cpp-x86.so"), index("layout-cpp-x64.so"));
    assert_eq!(layout::compare(&new, &new), []);
    let changes = layout::compare(&old, &new);
    let names: Vec<_> = (changes.iter())
        .map(|c| (&*old.types[c.old.unwrap()].name, c.new.is_some()))
        .collect();
    let expected = ["Base", "Message", "Virtual", "Wide", "shop::Tea"];
    assert_eq!(names, expected.map(|n| (n, true)));
    // One that only one of them has.
    let rust = index("layout-rust-x64.so");
    let changes = layout::compare(&new, &rust);
    assert!(changes.iter().all(|c| c.old.is_none() != c.new.is_none()));
    assert_eq!(changes.len(), new.types.len() + rust.types.len());
}

/// Damaged files give an error or fewer types; they never end the program.
#[test]
fn damaged_files_do_no_harm() {
    let mut random = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |below: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        usize::try_from(random % below as u64).unwrap()
    };
    for name in [
        "layout-cpp-x64.so",
        "layout-gcc-dwarf3.so",
        "layout-rust-x64.so",
    ] {
        let good = bytes(name);
        for round in 0..300 {
            let mut bad = good.clone();
            for _ in 0..=round % 8 {
                let at = next(bad.len());
                bad[at] = u8::try_from(next(256)).unwrap();
            }
            if round % 10 == 0 {
                bad.truncate(next(good.len()));
            }
            let Ok(all) = layout::index(Cursor::new(&bad), NEVER) else {
                continue;
            };
            for t in &all.types {
                let _ = layout::details(Cursor::new(&bad), &[t.place], NEVER);
            }
        }
    }
}
