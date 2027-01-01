//! How far a line is indented.

/// The display column after the leading blanks of a line, with a tab going
/// to the next multiple of `tab_size`, and how many characters the blanks
/// are. `None` for a line of blanks only.
pub fn indentation(line: impl IntoIterator<Item = char>, tab_size: u32) -> Option<(u32, usize)> {
    let tab = tab_size.max(1);
    let mut column = 0u32;
    for (n, c) in line.into_iter().enumerate() {
        match c {
            ' ' => column = column.saturating_add(1),
            '\t' => column = (column / tab).saturating_add(1).saturating_mul(tab),
            '\n' | '\r' => return None,
            _ => return Some((column, n)),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::indentation;

    #[test]
    fn tabs_go_to_the_next_stop() {
        let of = |line: &str| indentation(line.chars(), 4);
        assert_eq!(of("x"), Some((0, 0)));
        assert_eq!(of("  x"), Some((2, 2)));
        assert_eq!(of("\tx"), Some((4, 1)));
        assert_eq!(of("  \tx"), Some((4, 3)));
        assert_eq!(of("\t  x\n"), Some((6, 3)));
        assert_eq!(of(""), None);
        assert_eq!(of("  \t\r\n"), None);
        assert_eq!(indentation("\tx".chars(), 0), Some((1, 1)));
    }
}
