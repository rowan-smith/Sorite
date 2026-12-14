//! The Markdown preview tab (NF-021), toolkit-free.
//!
//! The page is the core's inert HTML (`Ide::markdown_preview`), shown by an
//! isolated preview host over the preview channel
//! (`ide_preview_channel`). This model decides what to send and what the
//! host's messages mean; the view draws the frame around the page and
//! moves the bytes.
//!
//! Ported from the WebView workbench's `markdownPreviewModel.ts`.

use ide_core::theme::{Rgba, ThemeVariant};
use ide_preview_channel::{FromHost, Sandbox, Target, ToHost, page::Theme};

use super::tokens::{Tokens, over};

/// The source offsets of a preview's blocks, ascending, from their
/// `data-src` attributes.
pub fn block_offsets<'a>(values: impl IntoIterator<Item = Option<&'a str>>) -> Vec<u64> {
    let mut out: Vec<u64> = values
        .into_iter()
        .flatten()
        .filter_map(|v| v.parse().ok())
        .collect();
    out.sort_unstable();
    out
}

/// The block a caret is in: the last block starting at or before it.
pub fn block_at(offsets: &[u64], caret: u64) -> Option<u64> {
    let after = offsets.partition_point(|o| *o <= caret);
    after.checked_sub(1).map(|i| offsets[i])
}

/// The `data-src` values of the core's HTML, in order of appearance.
pub fn data_sources(html: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find(" data-src=\"") {
        rest = &rest[at + 11..];
        let end = rest.find('"').unwrap_or(rest.len());
        if let Ok(n) = rest[..end].parse() {
            out.push(n);
        }
        rest = &rest[end..];
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// What a click on a preview link does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// Scroll to a heading of the preview.
    Anchor(String),
    /// Open a local file through the core, which keeps it inside the
    /// workspace folder.
    File(String),
    /// A web link: never opened from the preview.
    External(String),
}

/// Classify a link destination as written in the document.
pub fn link_target(dest: &str) -> LinkTarget {
    if let Some(id) = dest.strip_prefix('#') {
        let decoded = percent_decode(id).unwrap_or_else(|| id.to_owned());
        return LinkTarget::Anchor(decoded.to_lowercase());
    }
    let scheme = dest.split_once(':').is_some_and(|(s, _)| {
        s.len() > 1
            && s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    if scheme || dest.starts_with("//") {
        LinkTarget::External(dest.to_owned())
    } else {
        LinkTarget::File(dest.to_owned())
    }
}

/// `%XX` decoding; `None` when it is not valid UTF-8 or a `%` is not
/// followed by two hex digits (then the text is kept as written).
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// UTF-16 offset of char offset `chars` in `text`.
pub fn chars_to_utf16(text: &str, chars: usize) -> usize {
    text.chars().take(chars).map(char::len_utf16).sum()
}

/// Char offset of UTF-16 offset `units` in `text`.
pub fn utf16_to_chars(text: &str, units: usize) -> usize {
    let mut at = 0;
    let mut chars = 0;
    for c in text.chars() {
        if at >= units {
            break;
        }
        at += c.len_utf16();
        chars += 1;
    }
    chars
}

fn hex(c: Rgba) -> String {
    let [r, g, b, _] = c.0;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The page's theme from the workbench's tokens, so a preview follows
/// light and dark and the editor's surface.
pub fn theme(tokens: &Tokens) -> Theme {
    let p = &tokens.palette;
    Theme {
        background: hex(p.editor),
        foreground: hex(p.text),
        muted: hex(p.text_muted),
        link: hex(p.accent),
        code_background: hex(over(p.hover, p.editor)),
        border: hex(over(p.border, p.editor)),
        current: hex(over(p.selection, p.editor)),
        // Interface points from pixels at 96 dpi.
        font_size: (tokens.text.ui * 0.75).clamp(8.0, 48.0), // not a size: px to pt
        dark: tokens.variant == ThemeVariant::Dark,
    }
}

/// Where a preview is in its life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// The host is starting (until its greeting).
    Starting,
    /// The page was sent and is loading.
    Loading,
    Shown,
    /// The document is not Markdown (any more), or was closed.
    NoDocument,
    /// The host could not establish the sandbox, or is not available on
    /// this system: why, and how to fix it. Nothing was loaded.
    Unavailable(String),
    /// The host crashed, hung or broke the channel's rules and was
    /// ended. Reload starts a new one.
    Failed(String),
}

/// What the view should do after a host message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Move the caret to this char offset in the document.
    MoveCaret(u64),
    /// Ask the core to open this link (a file inside the workspace).
    OpenLink(String),
    /// Tell the person something (a web link, a missing heading).
    Note(String),
    /// Give the keyboard focus back to the workbench.
    ReturnFocus,
}

/// One Markdown preview tab.
#[derive(Debug, Clone)]
pub struct Preview {
    pub stage: Stage,
    /// The page generation last sent; `Ready` for an older one is stale.
    generation: u64,
    /// The document revision and theme of the page last sent.
    sent: Option<(u64, Theme)>,
    /// The caret block last revealed.
    revealed: Option<u64>,
    /// Blocks of the page last sent.
    blocks: Vec<u64>,
    pub truncated: bool,
    /// Pages sent, for tests: nothing is sent while nothing changed.
    pub pages_sent: u64,
}

impl Default for Preview {
    fn default() -> Self {
        Self::new()
    }
}

impl Preview {
    pub fn new() -> Self {
        Self {
            stage: Stage::Starting,
            generation: 0,
            sent: None,
            revealed: None,
            blocks: Vec::new(),
            truncated: false,
            pages_sent: 0,
        }
    }

    /// The host greeted: with a refused sandbox the preview is
    /// unavailable and nothing is ever sent.
    pub fn greeted(&mut self, sandbox: &Sandbox) {
        self.stage = match sandbox {
            Sandbox::Enforced { .. } => Stage::Loading,
            Sandbox::Refused { reason } => Stage::Unavailable(reason.clone()),
        };
    }

    /// Whether pages may be sent: greeted, sandbox enforced, not failed.
    pub fn accepting(&self) -> bool {
        matches!(
            self.stage,
            Stage::Loading | Stage::Shown | Stage::NoDocument
        )
    }

    /// Whether this revision and theme need a new page.
    pub fn wants(&self, revision: u64, theme: &Theme) -> bool {
        self.accepting()
            && self
                .sent
                .as_ref()
                .is_none_or(|(r, t)| *r != revision || t != theme)
    }

    /// The page to send for this revision of the document, if it or the
    /// theme changed since the last one. `caret` is the caret's char
    /// offset, revealed once shown.
    pub fn page(
        &mut self,
        revision: u64,
        html: &str,
        truncated: bool,
        theme: &Theme,
        caret: Option<u64>,
    ) -> Option<ToHost> {
        if !self.accepting() {
            return None;
        }
        if self
            .sent
            .as_ref()
            .is_some_and(|(r, t)| *r == revision && t == theme)
        {
            return None;
        }
        self.generation += 1;
        self.sent = Some((revision, theme.clone()));
        self.blocks = data_sources(html);
        self.truncated = truncated;
        self.pages_sent += 1;
        if self.stage == Stage::NoDocument {
            self.stage = Stage::Loading;
        }
        let reveal = caret.and_then(|c| block_at(&self.blocks, c));
        self.revealed = reveal;
        Some(ToHost::Show {
            generation: self.generation,
            html: html.to_owned(),
            theme: theme.clone(),
            reveal,
        })
    }

    /// The document is gone or no longer Markdown.
    pub fn no_document(&mut self) {
        if self.accepting() {
            self.stage = Stage::NoDocument;
        }
    }

    /// Bring the caret's block into view, when it changed block.
    pub fn follow_caret(&mut self, caret: u64) -> Option<ToHost> {
        if self.stage != Stage::Shown {
            return None;
        }
        let block = block_at(&self.blocks, caret)?;
        if self.revealed == Some(block) {
            return None;
        }
        self.revealed = Some(block);
        Some(ToHost::Reveal {
            target: Target::Block { src: block },
        })
    }

    /// Read a message from the host (after its greeting).
    pub fn message(&mut self, message: &FromHost) -> (Option<Action>, Option<ToHost>) {
        match message {
            FromHost::Ready { generation } if *generation == self.generation => {
                if self.stage == Stage::Loading {
                    self.stage = Stage::Shown;
                }
                (None, None)
            }
            FromHost::Clicked { src } => (Some(Action::MoveCaret(*src)), None),
            FromHost::Link { dest } => match link_target(dest) {
                LinkTarget::Anchor(id) => (
                    None,
                    Some(ToHost::Reveal {
                        target: Target::Anchor { id },
                    }),
                ),
                LinkTarget::File(dest) => (Some(Action::OpenLink(dest)), None),
                LinkTarget::External(dest) => (
                    Some(Action::Note(format!(
                        "Web links are not opened from the preview: {dest}"
                    ))),
                    None,
                ),
            },
            FromHost::NoAnchor { id } => (Some(Action::Note(format!("No heading #{id}"))), None),
            FromHost::FocusReturn => (Some(Action::ReturnFocus), None),
            // A panel's message never comes from a preview host; ignored.
            FromHost::Ready { .. }
            | FromHost::Hello { .. }
            | FromHost::Pong { .. }
            | FromHost::PanelMessage { .. } => (None, None),
        }
    }

    /// The host ended unasked: crashed, hung or broke the rules.
    pub fn failed(&mut self, why: String) {
        if !matches!(self.stage, Stage::Unavailable(_)) {
            self.stage = Stage::Failed(why);
        }
    }

    /// Reload after a failure: a new host, the page sent again.
    pub fn reload(&mut self) {
        *self = Self {
            generation: self.generation,
            ..Self::new()
        };
    }

    /// One line for the frame's status, `None` when the page speaks for
    /// itself.
    pub fn status(&self) -> Option<String> {
        match &self.stage {
            Stage::Starting => Some("Starting the preview…".into()),
            Stage::Loading => Some("Loading…".into()),
            Stage::Shown if self.truncated => {
                Some("Only the start of this large file is shown.".into())
            }
            Stage::Shown => None,
            Stage::NoDocument => Some("Open a Markdown file to preview it.".into()),
            Stage::Unavailable(why) => Some(format!("The preview is not available.\n{why}")),
            Stage::Failed(why) => Some(format!("The preview stopped: {why}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // markdownPreviewModel.test.ts: "finds the caret's block".
    #[test]
    fn finds_the_carets_block() {
        let offsets = block_offsets([Some("40"), Some("0"), None, Some("x"), Some("12")]);
        assert_eq!(offsets, [0, 12, 40]);
        assert_eq!(block_at(&offsets, 0), Some(0));
        assert_eq!(block_at(&offsets, 11), Some(0));
        assert_eq!(block_at(&offsets, 12), Some(12));
        assert_eq!(block_at(&offsets, 99), Some(40));
        assert_eq!(block_at(&[5], 2), None);
    }

    // "classifies links: anchors, local files, web links".
    #[test]
    fn classifies_links_anchors_local_files_web_links() {
        assert_eq!(
            link_target("#Set%20Up"),
            LinkTarget::Anchor("set up".into())
        );
        assert_eq!(
            link_target("docs/a.md#x"),
            LinkTarget::File("docs/a.md#x".into())
        );
        assert_eq!(
            link_target("https://x.y"),
            LinkTarget::External("https://x.y".into())
        );
        assert!(matches!(
            link_target("javascript:alert(1)"),
            LinkTarget::External(_)
        ));
        assert!(matches!(link_target("//cdn/x"), LinkTarget::External(_)));
        // Kept as written when it does not decode.
        assert_eq!(link_target("#100%"), LinkTarget::Anchor("100%".into()));
        // A drive letter is not a scheme only when it is one letter.
        assert!(matches!(link_target("C:/x.md"), LinkTarget::File(_)));
    }

    // "converts char offsets to UTF-16 and back".
    #[test]
    fn converts_char_offsets_to_utf16_and_back() {
        let text = "a😀b";
        assert_eq!(chars_to_utf16(text, 2), 3);
        assert_eq!(utf16_to_chars(text, 3), 2);
        assert_eq!(chars_to_utf16(text, 0), 0);
    }

    #[test]
    fn the_page_theme_comes_from_the_tokens_in_both_variants() {
        for (tokens, dark) in [
            (super::super::tokens::sorite_dark(), true),
            (super::super::tokens::sorite_light(), false),
        ] {
            let t = super::theme(&tokens);
            assert_eq!(t.dark, dark);
            let line = ToHost::Show {
                generation: 1,
                html: String::new(),
                theme: t.clone(),
                reveal: None,
            };
            assert!(line.encode().is_ok(), "every colour is #rrggbb: {t:?}");
            assert_ne!(t.background, t.foreground);
        }
    }

    #[test]
    fn reads_the_blocks_of_the_cores_html() {
        let html = "<h1 data-src=\"0\">a</h1><p data-src=\"12\">b <code>data-src=\"9\"</code></p><p data-src=\"x\">";
        assert_eq!(data_sources(html), [0, 12]);
    }

    fn theme() -> Theme {
        Theme::plain()
    }

    #[test]
    fn pages_are_sent_once_per_revision_and_theme_and_only_with_a_sandbox() {
        let mut p = Preview::new();
        assert_eq!(
            p.page(1, "<p data-src=\"0\">a</p>", false, &theme(), Some(0)),
            None,
            "not greeted"
        );
        p.greeted(&Sandbox::Enforced { how: "x".into() });
        let Some(ToHost::Show {
            generation, reveal, ..
        }) = p.page(1, "<p data-src=\"0\">a</p>", false, &theme(), Some(3))
        else {
            panic!("a page")
        };
        assert_eq!((generation, reveal), (1, Some(0)));
        assert_eq!(
            p.page(1, "<p>a</p>", false, &theme(), None),
            None,
            "same revision and theme"
        );
        let mut light = theme();
        light.dark = false;
        assert!(
            p.page(1, "<p>a</p>", false, &light, None).is_some(),
            "a new theme"
        );
        assert!(
            p.page(2, "<p>b</p>", false, &light, None).is_some(),
            "a new revision"
        );
        assert_eq!(p.pages_sent, 3);
        // A stale Ready does not show the page.
        p.message(&FromHost::Ready { generation: 1 });
        assert_eq!(p.stage, Stage::Loading);
        p.message(&FromHost::Ready { generation: 3 });
        assert_eq!(p.stage, Stage::Shown);

        let mut refused = Preview::new();
        refused.greeted(&Sandbox::Refused {
            reason: "bubblewrap is not installed".into(),
        });
        assert_eq!(refused.page(1, "x", false, &theme(), None), None);
        assert!(
            refused
                .status()
                .unwrap()
                .contains("bubblewrap is not installed")
        );
        refused.failed("x".into());
        assert!(
            matches!(refused.stage, Stage::Unavailable(_)),
            "a refusal stays the reason"
        );
    }

    #[test]
    fn the_caret_is_followed_block_by_block() {
        let mut p = Preview::new();
        p.greeted(&Sandbox::Enforced { how: "x".into() });
        p.page(
            1,
            "<p data-src=\"0\">a</p><p data-src=\"10\">b</p>",
            false,
            &theme(),
            Some(0),
        );
        assert_eq!(p.follow_caret(12), None, "not shown yet");
        p.message(&FromHost::Ready { generation: 1 });
        assert_eq!(p.follow_caret(3), None, "already revealed");
        assert_eq!(
            p.follow_caret(12),
            Some(ToHost::Reveal {
                target: Target::Block { src: 10 }
            })
        );
        assert_eq!(p.follow_caret(15), None, "same block");
    }

    #[test]
    fn host_messages_become_actions() {
        let mut p = Preview::new();
        assert_eq!(
            p.message(&FromHost::Clicked { src: 40 }).0,
            Some(Action::MoveCaret(40))
        );
        assert_eq!(
            p.message(&FromHost::Link {
                dest: "docs/a.md".into()
            })
            .0,
            Some(Action::OpenLink("docs/a.md".into()))
        );
        assert_eq!(
            p.message(&FromHost::Link {
                dest: "#Set%20Up".into()
            })
            .1,
            Some(ToHost::Reveal {
                target: Target::Anchor {
                    id: "set up".into()
                }
            })
        );
        assert_eq!(
            p.message(&FromHost::Link {
                dest: "https://x.y".into()
            })
            .0,
            Some(Action::Note(
                "Web links are not opened from the preview: https://x.y".into()
            ))
        );
        assert_eq!(
            p.message(&FromHost::NoAnchor { id: "zzz".into() }).0,
            Some(Action::Note("No heading #zzz".into()))
        );
        assert_eq!(
            p.message(&FromHost::FocusReturn).0,
            Some(Action::ReturnFocus)
        );
    }

    #[test]
    fn a_failed_preview_reloads_into_a_new_generation() {
        let mut p = Preview::new();
        p.greeted(&Sandbox::Enforced { how: "x".into() });
        p.page(1, "<p>a</p>", false, &theme(), None);
        p.failed("the preview host stopped responding".into());
        assert_eq!(
            p.status().unwrap(),
            "The preview stopped: the preview host stopped responding"
        );
        assert_eq!(
            p.page(2, "<p>b</p>", false, &theme(), None),
            None,
            "nothing goes to a failed host"
        );
        p.reload();
        assert_eq!(p.stage, Stage::Starting);
        p.greeted(&Sandbox::Enforced { how: "x".into() });
        let Some(ToHost::Show { generation, .. }) = p.page(1, "<p>a</p>", false, &theme(), None)
        else {
            panic!()
        };
        assert_eq!(generation, 2, "a Ready from the old host cannot match");
    }

    #[test]
    fn closing_the_document_says_so_and_reopening_resends() {
        let mut p = Preview::new();
        p.greeted(&Sandbox::Enforced { how: "x".into() });
        p.page(1, "<p>a</p>", true, &theme(), None);
        p.message(&FromHost::Ready { generation: 1 });
        assert_eq!(
            p.status().unwrap(),
            "Only the start of this large file is shown."
        );
        p.no_document();
        assert_eq!(p.status().unwrap(), "Open a Markdown file to preview it.");
        assert!(p.page(2, "<p>b</p>", false, &theme(), None).is_some());
        assert_eq!(p.stage, Stage::Loading);
    }
}
