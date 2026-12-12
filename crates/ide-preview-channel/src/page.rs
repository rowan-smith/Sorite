//! The preview page a host serves: its content policy, its theme and the
//! first-party script that reports clicks, links and Escape.
//!
//! The page body comes from the core and is inert: every source character
//! is escaped, links carry `data-href` instead of `href`, images are
//! placeholders and nothing is fetched. The page adds no remote resource:
//! the content policy refuses every fetch, form, frame and script, and the
//! script below is installed by the host as the engine's user script, not
//! as part of the page.

use serde::{Deserialize, Serialize};

use crate::{Limits, Violation};

/// The custom scheme the host serves the page from. Navigation to
/// anything else is refused.
pub const SCHEME: &str = "sorite-preview";

/// The one address the page is served at.
pub const PAGE_URL: &str = "sorite-preview://page/index.html";

/// The page's content policy, sent as a response header and repeated in
/// the document. No script, no fetch, no frame, no form, no base, no
/// plugin; inline styles only (the theme).
pub const CONTENT_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src 'none'; \
     script-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; \
     form-action 'none'; base-uri 'none'";

/// The theme the workbench gives the page, so previews follow light and
/// dark. Colours are `#rrggbb`; fonts are generic families, never a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub background: String,
    pub foreground: String,
    pub muted: String,
    pub link: String,
    pub code_background: String,
    pub border: String,
    /// The background of the caret's block.
    pub current: String,
    /// Points; 8 to 48.
    pub font_size: f32,
    pub dark: bool,
}

impl Theme {
    pub(crate) fn check(&self) -> Result<(), Violation> {
        let colours = [
            &self.background,
            &self.foreground,
            &self.muted,
            &self.link,
            &self.code_background,
            &self.border,
            &self.current,
        ];
        if !colours.iter().all(|c| is_colour(c)) {
            return Err(Violation::OutOfBounds("a theme colour"));
        }
        if !(8.0..=48.0).contains(&self.font_size) {
            return Err(Violation::OutOfBounds("the font size"));
        }
        Ok(())
    }
}

/// `#rrggbb`, nothing else (a colour reaches a style sheet).
pub fn is_colour(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// The whole document for a page body and a theme. The theme was checked
/// on decode; it is checked again here, and a bad one gives plain colours.
pub fn document(body: &str, theme: &Theme) -> String {
    let fallback;
    let theme = if theme.check().is_ok() {
        theme
    } else {
        fallback = Theme::plain();
        &fallback
    };
    let Theme {
        background,
        foreground,
        muted,
        link,
        code_background,
        border,
        current,
        font_size,
        dark,
    } = theme;
    let scheme = if *dark { "dark" } else { "light" };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"{CONTENT_POLICY}\">\
<meta name=\"color-scheme\" content=\"{scheme}\">\
<style>\
:root{{color-scheme:{scheme}}}\
html,body{{background:{background};color:{foreground};margin:0}}\
body{{font:{font_size}pt/1.55 sans-serif;padding:16px 24px}}\
.md-body{{max-width:52rem}}\
a,[data-href]{{color:{link};text-decoration:underline;cursor:pointer}}\
code,pre{{font-family:monospace;background:{code_background}}}\
code{{padding:0 .25em;border-radius:3px}}\
pre{{padding:.75em 1em;overflow:auto;border-radius:4px}}\
pre code{{padding:0}}\
blockquote{{color:{muted};border-left:3px solid {border};margin-left:0;padding-left:1em}}\
table{{border-collapse:collapse}}td,th{{border:1px solid {border};padding:.25em .6em}}\
hr{{border:0;border-top:1px solid {border}}}\
[data-src]{{cursor:pointer}}\
.md-current{{background:{current};box-shadow:-3px 0 0 {link};border-radius:2px}}\
.md-left{{text-align:left}}.md-center{{text-align:center}}.md-right{{text-align:right}}\
.md-image{{color:{muted};font-style:italic}}\
.md-image::before{{content:\"[image: \"}}.md-image::after{{content:\" \u{2014} not loaded]\"}}\
.md-html{{color:{muted}}}\
:focus{{outline:none}}\
</style></head><body><main class=\"md-body\" aria-label=\"Markdown preview\">{body}</main></body></html>"
    )
}

impl Theme {
    /// Plain dark colours, for a theme that failed its check.
    pub fn plain() -> Self {
        Self {
            background: "#1e1e1e".into(),
            foreground: "#d4d4d4".into(),
            muted: "#9a9a9a".into(),
            link: "#6cb6ff".into(),
            code_background: "#2a2a2a".into(),
            border: "#444444".into(),
            current: "#2c3440".into(),
            font_size: 11.0,
            dark: true,
        }
    }
}

/// The host's user script. It never reads the document's text for the
/// workbench: it reports only a block's source offset, a link's
/// destination as written, a missing anchor, and Escape. `__sorite` lets
/// the host bring a block or heading into view.
pub const SCRIPT: &str = r#"(function () {
  "use strict";
  if (window.__sorite) return;
  var post = function (m) { try { window.ipc.postMessage(m); } catch (e) {} };
  var mark = function (el) {
    var old = document.querySelectorAll(".md-current");
    for (var i = 0; i < old.length; i++) old[i].classList.remove("md-current");
    if (el) { el.classList.add("md-current"); el.scrollIntoView({ block: "nearest" }); }
  };
  window.__sorite = {
    block: function (src) {
      var found = null, best = -1;
      var blocks = document.querySelectorAll("[data-src]");
      for (var i = 0; i < blocks.length; i++) {
        var n = Number(blocks[i].getAttribute("data-src"));
        if (Number.isInteger(n) && n <= src && n >= best) { best = n; found = blocks[i]; }
      }
      mark(found);
    },
    anchor: function (id) {
      var el = document.getElementById(id);
      if (el) el.scrollIntoView({ block: "start" }); else post("missing:" + id);
    }
  };
  document.addEventListener("click", function (event) {
    var t = event.target;
    if (!(t instanceof Element)) return;
    event.preventDefault();
    var link = t.closest("[data-href]");
    if (link) { post("link:" + (link.getAttribute("data-href") || "")); return; }
    var block = t.closest("[data-src]");
    if (block) post("click:" + block.getAttribute("data-src"));
  }, true);
  document.addEventListener("keydown", function (event) {
    if (event.key === "Escape") { event.preventDefault(); post("escape"); }
  }, true);
  document.addEventListener("submit", function (event) { event.preventDefault(); }, true);
})();"#;

/// What the page's script may say, read by the host before anything is
/// passed on. The page is untrusted: anything else is dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageEvent {
    Clicked(u64),
    Link(String),
    Missing(String),
    Escape,
}

/// Read a message from the page script. Bounded; drops anything else.
pub fn page_event(body: &str) -> Option<PageEvent> {
    if body.len() > Limits::MAX_LINK + 16 {
        return None;
    }
    let ok = |text: &str| !text.is_empty() && !text.chars().any(char::is_control);
    if body == "escape" {
        Some(PageEvent::Escape)
    } else if let Some(n) = body.strip_prefix("click:") {
        n.parse().ok().map(PageEvent::Clicked)
    } else if let Some(dest) = body.strip_prefix("link:") {
        (ok(dest) && dest.len() <= Limits::MAX_LINK).then(|| PageEvent::Link(dest.to_owned()))
    } else if let Some(id) = body.strip_prefix("missing:") {
        (ok(id) && id.len() <= Limits::MAX_LINK).then(|| PageEvent::Missing(id.to_owned()))
    } else {
        None
    }
}

/// Whether the host may let the engine navigate to `url`: only the page
/// itself. Links never navigate; the script reports them.
pub fn navigation_allowed(url: &str) -> bool {
    url == PAGE_URL || url == "about:blank"
}

/// A script call that brings a block into view.
pub fn reveal_block(src: u64) -> String {
    format!("window.__sorite&&window.__sorite.block({src})")
}

/// A script call that brings a heading into view. The anchor is passed as
/// a JSON string, so it cannot break out of the call.
pub fn reveal_anchor(id: &str) -> String {
    let quoted = serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into());
    format!("window.__sorite&&window.__sorite.anchor({quoted})")
}
