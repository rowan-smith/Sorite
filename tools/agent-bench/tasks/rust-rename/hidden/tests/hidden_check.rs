#[test]
fn renamed_with_a_rate_and_callers_unchanged() {
    assert_eq!(shop::add_vat(1000, 20), 1200);
    assert_eq!(shop::add_vat(1000, 5), 1050);
    assert_eq!(shop::add_vat(0, 20), 0);
    assert_eq!(shop::basket_total(&[500, 250]), 900);
    let source = std::fs::read_to_string("src/lib.rs").unwrap();
    assert!(!source.contains("with_vat"), "the old name is gone");
}
