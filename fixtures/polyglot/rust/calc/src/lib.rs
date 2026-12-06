/// Adds 20% VAT to a net price in cents.
pub fn with_vat(net: i64) -> i64 {
    net * 12 / 10
}

/// Classifies two scores.
pub fn classify(a: i32, b: i32) -> i32 {
    let c = a * 2 - b;
    if c > 10 {
        return c / 3;
    }
    let d = c % 4;
    d
}

/// Divides; panics when `b` is zero.
pub fn divide(a: i32, b: i32) -> i32 {
    let q = a / b;
    q
}

/// Formats a value (not evaluated by the predictor).
pub fn label(n: i32) -> String {
    let text = format!("n={n}");
    text
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds_vat() {
        assert_eq!(super::with_vat(1000), 1200);
    }
}
