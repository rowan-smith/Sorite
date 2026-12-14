//! An extension's web panel (NF-022): the preview host's second use.
//!
//! A panel host is the same program started with `--panel <extension>`.
//! It serves one document, the extension's own, at one address of the
//! extension's own origin, under a
//! content policy that lets the page run its own inline script and style
//! and nothing else: no fetch, socket, frame, worker, form, plugin or
//! remote image. The page talks only through `window.sorite.post(text)`,
//! bounded and rate limited by the host, and hears the workbench through
//! `message` events. Each extension gets its own host process, with its
//! own data store that is never kept; no page is shared with the
//! workbench, a first-party preview or another extension.
//!
//! No extension can declare a panel yet: the manifest has no field for
//! one until the Tier 3 page contract (owner decision, NF-022). The
//! boundary is built and tested with hostile pages first.

use crate::Limits;

/// The custom scheme a panel is served from. Navigation to anything else
/// is refused. It differs from the preview's, and a panel host does not
/// register the preview's scheme at all.
pub const SCHEME: &str = "sorite-panel";

/// The one address an extension's panel is served at: its own origin
/// (`sorite-panel://<extension id>`), so no two extensions' pages share
/// one even in name. The id was checked by [`valid_extension`].
pub fn page_url(extension: &str) -> String {
    format!("{SCHEME}://{extension}/index.html")
}

/// A panel's content policy, sent as a response header and repeated at
/// the top of the document (a page can add policies, which only narrow
/// it, never widen it).
pub const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; \
     style-src 'unsafe-inline'; img-src data:; font-src data:; media-src 'none'; \
     connect-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; \
     manifest-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'; \
     frame-ancestors 'none'";

/// The longest extension id a panel host accepts on its command line.
pub const MAX_EXTENSION_ID: usize = 128;

/// Whether `id` may name a panel host's extension: `publisher.name` in
/// the extension id grammar's characters, starting with a letter or digit
/// (never taken for an option), bounded (it reaches a window title).
pub fn valid_extension(id: &str) -> bool {
    id.len() <= MAX_EXTENSION_ID
        && id.contains('.')
        && id
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
}

/// The document a panel host serves: the policy first, then the
/// extension's document as it is.
pub fn document(html: &str) -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">{html}"
    )
}

/// The panel host's user script: `window.sorite.post(text)`, a frozen
/// object the page cannot replace. Text only; the host bounds the rest.
pub const SCRIPT: &str = r#"(function () {
  "use strict";
  if (window.sorite) return;
  var ipc = window.ipc;
  var post = function (text) {
    if (typeof text !== "string") throw new TypeError("sorite.post takes text");
    ipc.postMessage(text);
  };
  Object.defineProperty(window, "sorite", {
    value: Object.freeze({ post: post }),
    writable: false,
    configurable: false
  });
})();"#;

/// A script call that hands `data` to the page's `message` listeners. The
/// text is passed as a JSON string, so it cannot break out of the call.
pub fn deliver(data: &str) -> String {
    let quoted = serde_json::to_string(data).unwrap_or_else(|_| "\"\"".into());
    format!("window.dispatchEvent(new MessageEvent(\"message\",{{data:{quoted}}}))")
}

/// Read a message from a panel's page: passed on only within
/// [`Limits::MAX_FROM_PANEL`]; anything longer is dropped by the host.
pub fn from_page(body: &str) -> Option<String> {
    (body.len() <= Limits::MAX_FROM_PANEL).then(|| body.to_owned())
}

/// Whether `extension`'s panel host may let the engine navigate to
/// `url`: only its panel itself.
pub fn navigation_allowed(url: &str, extension: &str) -> bool {
    url == page_url(extension) || url == "about:blank"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FromHost, ToHost, Violation};

    #[test]
    fn the_policy_comes_first_and_refuses_every_fetch() {
        let doc = document(
            "<html><head><meta http-equiv=\"Content-Security-Policy\" content=\"default-src *\"></head></html>",
        );
        let ours = doc.find(POLICY).unwrap();
        let theirs = doc.find("default-src *").unwrap();
        assert!(
            ours < theirs,
            "ours is the first policy; a second only narrows"
        );
        for refused in [
            "connect-src 'none'",
            "frame-src 'none'",
            "worker-src 'none'",
            "form-action 'none'",
            "object-src 'none'",
            "base-uri 'none'",
        ] {
            assert!(POLICY.contains(refused), "{refused}");
        }
        assert!(!POLICY.contains("http"), "nothing remote");
    }

    #[test]
    fn only_the_panel_is_navigable_and_ids_are_plain() {
        assert_eq!(page_url("acme.one"), "sorite-panel://acme.one/index.html");
        assert!(navigation_allowed(&page_url("acme.one"), "acme.one"));
        for url in [
            "sorite-preview://page/index.html",
            "file:///etc/passwd",
            "http://127.0.0.1/",
            "sorite-panel://acme.one/other.html",
            "sorite-panel://acme.two/index.html",
            "javascript:alert(1)",
        ] {
            assert!(!navigation_allowed(url, "acme.one"), "{url}");
        }
        assert!(valid_extension("acme.panels"));
        for bad in [
            "",
            "Acme",
            "a b",
            "a/b",
            "a\u{0}",
            "--panel",
            "-a.b",
            "acme",
            &"a".repeat(129),
        ] {
            assert!(!valid_extension(bad), "{bad:?}");
        }
    }

    #[test]
    fn messages_are_bounded_both_ways_and_delivered_as_strings() {
        assert!(from_page(&"x".repeat(Limits::MAX_FROM_PANEL)).is_some());
        assert!(from_page(&"x".repeat(Limits::MAX_FROM_PANEL + 1)).is_none());
        let big = FromHost::PanelMessage {
            data: "x".repeat(Limits::MAX_FROM_PANEL + 1),
        };
        assert!(matches!(
            FromHost::decode(&big.encode()),
            Err(Violation::TooLong { .. })
        ));
        let fits = FromHost::PanelMessage {
            data: "\"\n\u{2028}</script>".repeat(Limits::MAX_FROM_PANEL / 16),
        };
        assert!(fits.encode().len() <= Limits::MAX_FROM_HOST_LINE);
        assert_eq!(FromHost::decode(&fits.encode()).unwrap(), fits);
        assert!(
            ToHost::PanelMessage {
                data: "x".repeat(Limits::MAX_TO_PANEL + 1)
            }
            .encode()
            .is_err()
        );
        let call = deliver("\");alert(1);(\"");
        assert!(call.contains("\\\");alert(1);(\\\""), "{call}");
    }
}
