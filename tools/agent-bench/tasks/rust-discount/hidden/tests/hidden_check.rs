use shop::{basket_total, discounted, with_vat};

#[test]
fn every_discounted_price_is_the_exact_one_rounded_down() {
    for total in 0..2_500 {
        for percent in 0..=100 {
            let exact = total * (100 - percent);
            let price = discounted(total, percent);
            assert!(price * 100 <= exact && exact < (price + 1) * 100, "{total} {percent}: {price}");
        }
    }
}

#[test]
fn the_other_prices_stay() {
    assert_eq!(with_vat(999), 1198);
    assert_eq!(basket_total(&[1999, 450, 1200]), 4378);
}
