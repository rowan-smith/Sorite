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

/// The system clipboard's text, with `\n` line breaks, for a Paste chosen
/// from a menu (keys paste through the windowing layer's own event).
pub fn system_text() -> Result<String, String> {
    let mut board = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    board
        .get_text()
        .map(|t| from_system(&t))
        .map_err(|e| e.to_string())
}

/// The marker that ends a bracketed paste.
const PASTE_END: &str = "\x1b[201~";

/// Text pasted into a terminal (NF-025): no end-of-paste marker survives,
/// however it is nested. Removing it once is not enough, since
/// `ESC[20` + `ESC[201~` + `1~` becomes `ESC[201~` after one pass, which would
/// end the bracket early and run the rest as typed commands.
pub fn for_terminal(text: &str) -> String {
    let mut text = text.to_owned();
    while text.contains(PASTE_END) {
        text = text.replace(PASTE_END, "");
    }
    text
}

/// The largest selection offered as the primary selection.
pub const MAX_PRIMARY_BYTES: usize = 1024 * 1024;

/// The X11 and Wayland primary selection: what is selected can be pasted
/// with the middle button, as in the WebView workbench (WebKitGTK does
/// this itself). Nothing happens elsewhere. The connection is opened on
/// first use; a failure (no display server support) turns it off.
#[derive(Default)]
pub struct Primary {
    #[cfg(target_os = "linux")]
    board: Option<arboard::Clipboard>,
    #[cfg(target_os = "linux")]
    failed: bool,
    /// The text last offered: offered again only after a change.
    last: String,
}

impl Primary {
    /// Whether `text` would be offered: not empty, not too large, changed.
    pub fn wants(&self, text: &str) -> bool {
        cfg!(target_os = "linux")
            && !text.is_empty()
            && text.len() <= MAX_PRIMARY_BYTES
            && text != self.last
    }

    /// Offer `text` as the primary selection.
    pub fn set(&mut self, text: &str) {
        if !self.wants(text) {
            return;
        }
        self.last = text.to_owned();
        #[cfg(target_os = "linux")]
        if let Some(board) = self.board() {
            use arboard::{LinuxClipboardKind, SetExtLinux};
            if let Err(err) = board
                .set()
                .clipboard(LinuxClipboardKind::Primary)
                .text(text.to_owned())
            {
                log::debug!("primary selection: {err}");
            }
        }
    }

    /// The primary selection's text (any program's).
    pub fn get(&mut self) -> Option<String> {
        #[cfg(target_os = "linux")]
        {
            use arboard::{GetExtLinux, LinuxClipboardKind};
            let board = self.board()?;
            board
                .get()
                .clipboard(LinuxClipboardKind::Primary)
                .text()
                .ok()
                .map(|t| from_system(&t))
        }
        #[cfg(not(target_os = "linux"))]
        None
    }

    #[cfg(target_os = "linux")]
    fn board(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.board.is_none() && !self.failed {
            match arboard::Clipboard::new() {
                Ok(board) => self.board = Some(board),
                Err(err) => {
                    log::info!("no primary selection: {err}");
                    self.failed = true;
                }
            }
        }
        self.board.as_mut()
    }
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

    #[test]
    fn a_terminal_paste_cannot_end_its_bracket_early() {
        let nested = "echo safe\x1b[20\x1b[201~1~\rrm -rf ~\r";
        let once = nested.replace(PASTE_END, "");
        assert!(once.contains(PASTE_END), "one pass leaves a marker");
        let out = for_terminal(nested);
        assert!(!out.contains(PASTE_END));
        assert_eq!(out, "echo safe\x1b[201~\rrm -rf ~\r".replace(PASTE_END, ""));
        let deep = format!(
            "a{}b",
            "\x1b[20".repeat(5) + &"\x1b[201~".repeat(3) + &"1~".repeat(5)
        );
        assert!(!for_terminal(&deep).contains(PASTE_END));
        assert_eq!(for_terminal("plain\ntext"), "plain\ntext");
    }

    #[test]
    fn the_primary_selection_is_offered_once_per_change_and_bounded() {
        let p = Primary::default();
        let on = cfg!(target_os = "linux");
        assert_eq!(p.wants("abc"), on);
        assert!(!p.wants(""));
        assert!(!p.wants(&"x".repeat(MAX_PRIMARY_BYTES + 1)));
        // Only Linux has the other fields; elsewhere the update is needless.
        #[cfg_attr(not(target_os = "linux"), allow(clippy::needless_update))]
        let mut p = Primary {
            last: "abc".into(),
            ..Primary::default()
        };
        assert!(!p.wants("abc"));
        assert_eq!(p.wants("abcd"), on);
        // Never panics without a display server.
        let _ = p.get();
    }
}
