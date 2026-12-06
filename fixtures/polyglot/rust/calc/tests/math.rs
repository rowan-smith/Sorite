#[test]
fn classifies() {
    assert_eq!(calc::classify(9, 2), 5);
    assert_eq!(calc::classify(3, 1), 1);
}
