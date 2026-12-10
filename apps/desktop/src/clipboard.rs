//! Clipboard text as each system writes it (NF-006). The editor works with
//! `\n` line breaks; Windows programs expect `\r\n` on the clipboard, as
//! the WebView workbench writes there.

/// Text for the system clipboard.
pub fn to_system(text: &str) -> String {
    if cfg!(windows) {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}

/// Text from the system clipboard, with `\n` line breaks.
pub fn from_system(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_breaks_follow_the_system() {
        assert_eq!(from_system("a\r\nb\nc"), "a\nb\nc");
        let out = to_system("a\nb");
        if cfg!(windows) {
            assert_eq!(out, "a\r\nb");
        } else {
            assert_eq!(out, "a\nb");
        }
        assert_eq!(from_system(&to_system("x\ny\n")), "x\ny\n");
    }
}
