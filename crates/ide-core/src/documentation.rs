//! The documentation viewer (Phase 3 034).
//!
//! Shows, as safe HTML from the shared Markdown preview
//! ([`ide_languages::structured::markdown::render_preview`]: escaped raw
//! HTML, links as `data-href`, images never loaded, no scripts):
//!
//! - the Markdown files of the open folders, with links followed only
//!   to files inside them ([`Ide::documentation_link`]);
//! - the documentation of the symbol under the caret (the language
//!   server's hover, which carries its signature);
//! - what the dependency graph knows of a package (description, licence,
//!   links) and the README in its files when they are on this machine;
//! - a page from the web, only when the person asks for that URL
//!   ([`Ide::fetch_documentation`]): HTTPS only, through the outbound
//!   client, bounded, HTML reduced to text (scripts, styles and frames
//!   dropped, nothing rendered as HTML).
//!
//! Nothing here runs, loads or fetches anything by itself.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use ide_http::send::Cancel;
use ide_languages::structured::markdown::{
    Heading, LinkBase, anchors_of_file, local_destination, render_preview,
};
use ide_process::outbound::{self, Purpose, Timeouts};

use crate::Ide;
use crate::documents::DocumentId;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};

/// Pages listed.
pub const MAX_PAGES: usize = 2000;
/// Largest local page read, in bytes.
pub const MAX_PAGE_BYTES: u64 = 4 * 1024 * 1024;
/// Largest README of a package read, in bytes.
pub const MAX_README_BYTES: u64 = 1024 * 1024;
/// Largest page fetched from the web, in bytes.
pub const MAX_FETCH_BYTES: usize = 2 * 1024 * 1024;
/// Fetched pages kept for the session.
pub const MAX_FETCHES: usize = 8;

/// Extensions of documentation pages.
const PAGE_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd"];

pub(crate) fn is_page(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PAGE_EXTENSIONS.iter().any(|p| e.eq_ignore_ascii_case(p)))
}

/// A page as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocPageEntry {
    pub path: PathBuf,
    /// The file name without extension; for a README, its folder's name.
    pub title: String,
}

/// What a page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocSource {
    File(PathBuf),
    Symbol { document: DocumentId, offset: usize },
    Package { project: String, package: usize },
    Web { url: String },
}

/// A rendered page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocPage {
    pub source: DocSource,
    pub title: String,
    /// Safe HTML (see the module docs).
    pub html: String,
    /// For a file: its headings, for an outline.
    pub headings: Vec<Heading>,
    /// Only the start was shown.
    pub truncated: bool,
}

/// Where a link in a page leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocLink {
    /// A heading of the same page.
    Anchor(String),
    /// Another page inside the open folders.
    Page {
        path: PathBuf,
        anchor: Option<String>,
    },
    /// Another file inside the open folders, to open in the editor.
    Source { path: PathBuf },
    /// A web page: shown to the person, fetched or opened only if they
    /// ask.
    Web { url: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocFetchId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocFetchState {
    Fetching,
    Ready(Arc<DocPage>),
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocFetch {
    pub id: DocFetchId,
    pub url: String,
    pub state: DocFetchState,
}

struct Fetch {
    view: DocFetch,
    running: Option<(Cancel, Receiver<DocFetchState>)>,
}

/// The subsystem: pages fetched from the web this session.
pub(crate) struct DocumentationState {
    fetches: VecDeque<Fetch>,
    next: u64,
}

impl DocumentationState {
    pub(crate) fn new() -> Self {
        Self {
            fetches: VecDeque::new(),
            next: 1,
        }
    }
}

impl Subsystem for DocumentationState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let mut changed = false;
        for fetch in &mut self.fetches {
            let Some((_, rx)) = &fetch.running else {
                continue;
            };
            let state = match rx.try_recv() {
                Ok(state) => state,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => {
                    DocFetchState::Failed("the fetch stopped unexpectedly".into())
                }
            };
            fetch.running = None;
            fetch.view.state = state;
            changed = true;
        }
        if changed {
            cx.mark(Invalidation::Documentation);
        }
    }

    fn shutdown(&mut self) {
        for fetch in &mut self.fetches {
            if let Some((cancel, _)) = fetch.running.take() {
                cancel.cancel();
            }
        }
    }
}

/// Text of an HTML page: elements that hold no readable text (scripts,
/// styles, frames, templates, SVG) are dropped with their content, tags
/// are removed, block elements become line breaks and common entities
/// are decoded. The result is plain text, shown escaped.
pub fn html_to_text(html: &str) -> String {
    const DROPPED: &[&str] = &[
        "script", "style", "noscript", "iframe", "frame", "frameset", "object", "embed",
        "template", "svg", "math", "head", "canvas",
    ];
    const BLOCKS: &[&str] = &[
        "p",
        "div",
        "br",
        "li",
        "tr",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "pre",
        "section",
        "article",
        "header",
        "footer",
        "table",
        "ul",
        "ol",
        "dd",
        "dt",
        "blockquote",
    ];
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() / 2);
    let mut i = 0;
    while i < html.len() {
        let rest = &html[i..];
        if !rest.starts_with('<') {
            let next = rest.find('<').map_or(html.len(), |n| i + n);
            out.push_str(&html[i..next]);
            i = next;
            continue;
        }
        if lower[i..].starts_with("<!--") {
            i = lower[i..].find("-->").map_or(html.len(), |n| i + n + 3);
            continue;
        }
        let end = rest.find('>').map_or(html.len(), |n| i + n + 1);
        let tag = lower[i + 1..end.min(lower.len())]
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .next()
            .unwrap_or("")
            .to_owned();
        let closing = lower[i..].starts_with("</");
        if !closing && DROPPED.contains(&tag.as_str()) {
            let close = format!("</{tag}");
            i = lower[end..].find(&close).map_or(html.len(), |n| {
                let at = end + n;
                lower[at..].find('>').map_or(html.len(), |m| at + m + 1)
            });
            continue;
        }
        if BLOCKS.contains(&tag.as_str()) {
            out.push('\n');
        }
        i = end;
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    // Collapse runs of blank lines and trailing spaces.
    let mut text = String::with_capacity(decoded.len());
    let mut blank = 0;
    for line in decoded.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        text.push_str(line);
        text.push('\n');
    }
    text.trim().to_owned()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A Markdown value written into generated Markdown: characters that
/// would start markup are escaped.
fn md(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\`*_{}[]()<>#+-.!|".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Render a fetched body by its content type.
fn render_fetched(url: &str, content_type: &str, bytes: &[u8], truncated: bool) -> DocFetchState {
    let text = String::from_utf8_lossy(bytes);
    let kind = content_type.to_ascii_lowercase();
    let html = if kind.contains("markdown") || url.ends_with(".md") {
        render_preview(&text).html
    } else if kind.contains("html") {
        format!(
            "<pre class=\"doc-text\">{}</pre>",
            escape(&html_to_text(&text))
        )
    } else if kind.starts_with("text/") {
        format!("<pre class=\"doc-text\">{}</pre>", escape(&text))
    } else {
        return DocFetchState::Failed(format!(
            "{} is not a documentation page ({content_type})",
            outbound::host_of(url)
        ));
    };
    DocFetchState::Ready(Arc::new(DocPage {
        source: DocSource::Web {
            url: url.to_owned(),
        },
        title: url.to_owned(),
        html,
        headings: Vec::new(),
        truncated,
    }))
}

fn fetch(url: &str, cancel: &Cancel) -> DocFetchState {
    use std::io::Read;
    let request = outbound::Request::get(Purpose::Documentation, "sorite.documentation", url)
        .timeouts(Timeouts {
            connect: Some(Duration::from_secs(10)),
            response: Some(Duration::from_secs(30)),
            per_read: Some(Duration::from_secs(30)),
            body: None,
            global: Some(Duration::from_secs(120)),
        })
        // Documentation is public: names that resolve to private or local
        // addresses are refused.
        .public_only(true)
        .header("accept", "text/markdown, text/plain, text/html;q=0.8");
    let call = match outbound::prepare(request) {
        Ok(call) => call,
        Err(e) => return DocFetchState::Failed(e.to_string()),
    };
    if !cancel.arm(call.canceller()) {
        return DocFetchState::Cancelled;
    }
    let response = match call.send(None) {
        Ok(r) => r,
        Err(_) if cancel.is_cancelled() => return DocFetchState::Cancelled,
        Err(e) => return DocFetchState::Failed(e.to_string()),
    };
    let status = response.status();
    if let Some(location) = response.location().filter(|_| (300..400).contains(&status)) {
        return DocFetchState::Failed(format!(
            "the page moved to {}; ask for that address to fetch it",
            outbound::join(url, location)
        ));
    }
    if status != 200 {
        return DocFetchState::Failed(format!("HTTP {status}"));
    }
    let content_type = response
        .headers()
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let mut reader = response.into_reader();
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut truncated = false;
    loop {
        if cancel.is_cancelled() {
            return DocFetchState::Cancelled;
        }
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let room = MAX_FETCH_BYTES - bytes.len();
                bytes.extend_from_slice(&chunk[..n.min(room)]);
                if n > room {
                    truncated = true;
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) if cancel.is_cancelled() => return DocFetchState::Cancelled,
            Err(e) => return DocFetchState::Failed(format!("reading the page failed: {e}")),
        }
    }
    render_fetched(url, &content_type, &bytes, truncated)
}

impl Ide {
    /// The Markdown pages of the open folders (from the quick-open file
    /// list, which honours exclusions), at most [`MAX_PAGES`]. Empty
    /// until that list has arrived; asking starts it.
    pub fn documentation_pages(&mut self) -> Vec<DocPageEntry> {
        if !self.file_list_ready() {
            let _ = self.request_file_list();
            return Vec::new();
        }
        let mut pages: Vec<DocPageEntry> = self
            .listed_files()
            .iter()
            .filter(|p| is_page(p))
            .take(MAX_PAGES)
            .map(|p| {
                let stem = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_owned();
                let title = if stem.eq_ignore_ascii_case("readme") {
                    p.parent()
                        .and_then(|d| d.file_name())
                        .and_then(|n| n.to_str())
                        .map_or(stem.clone(), str::to_owned)
                } else {
                    stem
                };
                DocPageEntry {
                    path: p.clone(),
                    title,
                }
            })
            .collect();
        pages.sort_by(|a, b| a.path.cmp(&b.path));
        pages
    }

    /// Render the Markdown page `path`, which must be inside the open
    /// folders. An open document's current text is shown.
    pub fn documentation_page(&self, path: &Path) -> Result<DocPage, String> {
        if !is_page(path) {
            return Err(format!("{} is not a Markdown page", path.display()));
        }
        let (_, path) = self
            .owner_root_respelled(path)
            .ok_or_else(|| format!("{} is outside the open folders", path.display()))?;
        let open = self.documents.values().find(|d| d.path == path);
        let text = match open {
            Some(doc) => doc.text.text().to_string(),
            None => {
                let meta =
                    std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                if meta.len() > MAX_PAGE_BYTES {
                    return Err(format!(
                        "{} is larger than {} MiB",
                        path.display(),
                        MAX_PAGE_BYTES / (1024 * 1024)
                    ));
                }
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?
            }
        };
        let preview = render_preview(&text);
        let headings = anchors_of_file(&path).unwrap_or_default();
        Ok(DocPage {
            title: headings
                .first()
                .map(|h| h.text.clone())
                .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
                .unwrap_or_default(),
            source: DocSource::File(path),
            html: preview.html,
            headings,
            truncated: preview.truncated,
        })
    }

    /// Where link `dest` on the page `from` leads. Local links must stay
    /// inside the open folders; web links are returned, not fetched;
    /// anything else (`javascript:`, `data:`, `file:`) is refused.
    pub fn documentation_link(&self, from: &Path, dest: &str) -> Result<DocLink, String> {
        let dest = dest.trim();
        if let Some(anchor) = dest.strip_prefix('#') {
            return Ok(DocLink::Anchor(anchor.to_lowercase()));
        }
        let Some((path, fragment)) = local_destination(dest) else {
            let lower = dest.to_ascii_lowercase();
            if lower.starts_with("https://") || lower.starts_with("http://") {
                return Ok(DocLink::Web {
                    url: dest.to_owned(),
                });
            }
            return Err(format!(
                "`{}` links are not followed",
                dest.split(':').next().unwrap_or(dest)
            ));
        };
        let root = self
            .owner_root(from)
            .ok_or("the page is outside the open folders")?
            .root()
            .to_path_buf();
        let base = LinkBase {
            dir: from.parent().unwrap_or(&root).to_path_buf(),
            root,
        };
        let target = base
            .resolve(&path)
            .ok_or("the link leads outside the open folder")?;
        if is_page(&target) {
            Ok(DocLink::Page {
                path: target,
                anchor: fragment.map(|f| f.to_lowercase()),
            })
        } else if target.is_file() {
            Ok(DocLink::Source { path: target })
        } else {
            Err(format!("{} does not exist", target.display()))
        }
    }

    /// The documentation of the symbol the last hover was asked for (its
    /// signature and comments, from the language server), as a page.
    pub fn symbol_documentation(&self) -> Option<DocPage> {
        let hover = self.hover()?;
        let preview = render_preview(&hover.text);
        Some(DocPage {
            source: DocSource::Symbol {
                document: hover.doc,
                offset: hover.offset,
            },
            title: hover
                .text
                .lines()
                .find(|l| !l.trim().is_empty() && !l.starts_with("```"))
                .unwrap_or("Symbol")
                .chars()
                .take(80)
                .collect(),
            html: preview.html,
            headings: Vec::new(),
            truncated: preview.truncated,
        })
    }

    /// What the dependency graph of `project` knows of `package`, and the
    /// README in its files when they are a folder on this machine.
    pub fn dependency_documentation(
        &self,
        project: &str,
        package: usize,
    ) -> Result<DocPage, String> {
        let graph = self
            .dependency_graph(project)
            .ok_or("the project has no dependency graph yet")?;
        let p = graph
            .graph
            .packages
            .get(package)
            .ok_or("the package is not in the graph")?;
        let details = self
            .dependency_package(project, package)
            .ok_or("the package is not in the graph")?;
        let info = &details.info;
        let title = match &p.version {
            Some(v) => format!("{} {v}", p.name),
            None => p.name.clone(),
        };
        let mut text = format!("# {}\n\n", md(&title));
        if let Some(d) = &info.description {
            text.push_str(&format!("{}\n\n", md(d)));
        }
        for (label, value) in [
            ("Licence", &info.license),
            ("Homepage", &info.homepage),
            ("Repository", &info.repository),
            ("Documentation", &info.documentation),
        ] {
            if let Some(value) = value {
                let shown = if value.starts_with("https://") || value.starts_with("http://") {
                    format!("<{value}>")
                } else {
                    md(value)
                };
                text.push_str(&format!("- {label}: {shown}\n"));
            }
        }
        let mut truncated = false;
        if let Some(files) = details.files.as_ref().filter(|f| !f.archive) {
            let readme = [
                "README.md",
                "readme.md",
                "Readme.md",
                "README.markdown",
                "README",
            ]
            .iter()
            .map(|n| files.path.join(n))
            .find(|p| p.is_file());
            if let Some(readme) = readme {
                match std::fs::metadata(&readme) {
                    Ok(meta) if meta.len() <= MAX_README_BYTES => {
                        if let Ok(body) = std::fs::read_to_string(&readme) {
                            text.push_str("\n---\n\n");
                            text.push_str(&body);
                        }
                    }
                    _ => truncated = true,
                }
            }
        }
        let preview = render_preview(&text);
        Ok(DocPage {
            source: DocSource::Package {
                project: project.to_owned(),
                package,
            },
            title,
            html: preview.html,
            headings: Vec::new(),
            truncated: truncated || preview.truncated,
        })
    }

    /// Fetch `url` (the person asked for it): HTTPS only, public
    /// addresses only, at most [`MAX_FETCH_BYTES`], redirects shown not
    /// followed. Markdown is rendered by the shared preview; HTML is
    /// reduced to text; other types are refused.
    pub fn fetch_documentation(&mut self, url: &str) -> Result<DocFetchId, String> {
        outbound::check_destination(url, false).map_err(|e| e.to_string())?;
        let id = DocFetchId(self.documentation.next);
        self.documentation.next += 1;
        let cancel = Cancel::default();
        let worker_cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let target = url.to_owned();
        std::thread::Builder::new()
            .name("documentation-fetch".into())
            .spawn(move || {
                let _ = tx.send(fetch(&target, &worker_cancel));
                waker();
            })
            .map_err(|e| format!("could not start the fetch: {e}"))?;
        let fetches = &mut self.documentation.fetches;
        fetches.push_back(Fetch {
            view: DocFetch {
                id,
                url: url.to_owned(),
                state: DocFetchState::Fetching,
            },
            running: Some((cancel, rx)),
        });
        while fetches.len() > MAX_FETCHES {
            match fetches.iter().position(|f| f.running.is_none()) {
                Some(i) => {
                    fetches.remove(i);
                }
                None => break,
            }
        }
        self.mark(Invalidation::Documentation);
        Ok(id)
    }

    /// Pages fetched this session, oldest first.
    pub fn documentation_fetches(&self) -> Vec<DocFetch> {
        self.documentation
            .fetches
            .iter()
            .map(|f| f.view.clone())
            .collect()
    }

    pub fn cancel_documentation_fetch(&mut self, id: DocFetchId) -> Result<(), String> {
        let fetch = self
            .documentation
            .fetches
            .iter()
            .find(|f| f.view.id == id)
            .ok_or("no such fetch")?;
        let (cancel, _) = fetch.running.as_ref().ok_or("the fetch has finished")?;
        cancel.cancel();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_is_reduced_to_text_without_active_content() {
        let html = r#"<html><head><title>T</title><script>alert(1)</script></head>
<body><h1>Title &amp; more</h1><p onclick="x()">Para<br>two</p>
<!-- <script>no</script> --><iframe src="https://evil.test"></iframe>
<style>p{}</style><SCRIPT type="x">bad()</SCRIPT><svg><script>x</script></svg>
<a href="javascript:alert(1)">link</a> &lt;b&gt;</body></html>"#;
        let text = html_to_text(html);
        for bad in [
            "alert",
            "script",
            "evil",
            "bad()",
            "p{}",
            "onclick",
            "javascript",
        ] {
            assert!(!text.contains(bad), "{bad} in {text:?}");
        }
        assert!(text.contains("Title & more"));
        assert!(text.contains("Para\ntwo"));
        assert!(text.contains("link <b>"));
        let shown = render_fetched("https://x.test/a", "text/html", html.as_bytes(), false);
        let DocFetchState::Ready(page) = shown else {
            panic!()
        };
        assert!(!page.html.contains("<b>"), "escaped: {}", page.html);
        assert!(matches!(
            render_fetched("https://x.test/a", "application/octet-stream", b"x", false),
            DocFetchState::Failed(_)
        ));
    }

    #[test]
    fn generated_markdown_escapes_values() {
        assert_eq!(md("a [b](javascript:x)"), "a \\[b\\]\\(javascript:x\\)");
    }
}
