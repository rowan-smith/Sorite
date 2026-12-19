use super::*;

#[test]
fn limits_bound_the_work() {
    let source = "fn a() {}\nfn b() {}\nfn c() {}\n";
    let limits = DeclarationLimits {
        max_declarations: 2,
        ..DeclarationLimits::default()
    };
    let found = declarations(GrammarId::Rust, source, &limits).unwrap();
    assert_eq!(found.items.len(), 2);
    assert!(found.truncated);

    let small = DeclarationLimits {
        max_bytes: 4,
        ..DeclarationLimits::default()
    };
    assert_eq!(
        declarations(GrammarId::Rust, source, &small),
        Err(DeclarationError::TooLarge)
    );
    assert_eq!(
        declarations(GrammarId::Json, "{}", &DeclarationLimits::default()),
        Err(DeclarationError::NoQuery)
    );
}

#[test]
fn long_names_are_cut_at_a_character_boundary() {
    let name = format!("f{}", "é".repeat(200));
    let source = format!("fn {name}() {{}}\n");
    let found = declarations(GrammarId::Rust, &source, &DeclarationLimits::default()).unwrap();
    let kept = &found.items[0].name;
    assert!(kept.len() <= 256 && name.starts_with(kept.as_str()));
}

#[test]
fn columns_count_utf16_units() {
    let source = "/* 😀 */ fn f() {}\n";
    let found = declarations(GrammarId::Rust, source, &DeclarationLimits::default()).unwrap();
    // `/* ` (3) + 😀 (2 units) + ` */ fn ` (7)
    assert_eq!(found.items[0].character, 12);
}

#[test]
fn broken_source_still_yields_what_parses() {
    let source = "struct Ok;\nfn broken( {\nstruct AlsoOk;\n";
    let found = declarations(GrammarId::Rust, source, &DeclarationLimits::default()).unwrap();
    assert!(found.items.iter().any(|d| d.name == "Ok"));
}

#[test]
fn codes_round_trip() {
    for k in DeclarationKind::ALL {
        assert_eq!(DeclarationKind::from_code(k.code()), Some(k));
        assert_eq!(DeclarationKind::from_label(k.label()), Some(k));
    }
    for v in [
        Visibility::Public,
        Visibility::Restricted,
        Visibility::Private,
    ] {
        assert_eq!(Visibility::from_code(v.code()), Some(v));
    }
}
