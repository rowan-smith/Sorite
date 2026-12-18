//! Prices for the shop.

/// Adds 20% VAT to a net price in cents.
pub fn with_vat(net: i64) -> i64 {
    net * 12 / 10
}

/// The total of a basket, VAT included.
pub fn basket_total(prices: &[i64]) -> i64 {
    let net: i64 = prices.iter().sum();
    with_vat(net)
}

/// A discount in percent, applied to a total.
pub fn discounted(total: i64, percent: i64) -> i64 {
    let rounding = 50;
    total - total * percent / 100
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_vat() {
        assert_eq!(with_vat(1000), 1200);
    }

    #[test]
    fn totals_a_basket() {
        assert_eq!(basket_total(&[500, 250]), 900);
    }

    #[test]
    fn a_discount_rounds_down() {
        assert_eq!(discounted(999, 10), 899);
    }
}
