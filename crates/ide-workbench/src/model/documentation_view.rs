//! The Documentation tool window and its page tabs (Phase 3 034).
//!
//! The window lists the Markdown pages of the open folders, the pages
//! fetched from the web this session, and offers the documentation of the
//! symbol at the caret and a web page by address. A page opens in a tab
//! shown by the shared Markdown preview (an isolated preview host, as the
//! Markdown preview tab): the core renders every page to inert HTML,
//! follows links only inside the open folders, and fetches a web page
//! only when the person asks.
//!
//! This model keeps the lists, the open page tabs and what each one
//! shows; it reads after an `Invalidation::Documentation`, and only while
//! the window is shown.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::documentation::{
    DocFetch, DocFetchId, DocFetchState, DocLink, DocPage, DocPageEntry, DocSource,
};
use ide_core::documents::DocumentId;

/// Pages listed in the window at once (the filter finds the rest).
pub const MAX_LISTED: usize = 500;

/// How long the symbol's documentation is waited for.
pub const SYMBOL_WAIT: Duration = Duration::from_secs(10);

/// What a page tab shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    /// A Markdown page of the open folders (read again as it changes).
    File(PathBuf),
    /// A page fetched from the web this session.
    Fetch(DocFetchId),
    /// A page as it was when opened (a symbol's or a dependency's).
    Page(Arc<DocPage>),
}

/// One page tab.
#[derive(Debug, Clone)]
pub struct DocTab {
    pub opened: Opened,
    pub title: String,
}

/// What a tab's page is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// The page and a revision that changes when it does.
    Page(u64, Arc<DocPage>),
    /// Still on its way (a fetch).
    Waiting(String),
    /// Why there is nothing to show.
    Failed(String),
}

/// What a link in a page does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Follow {
    /// Open this page in a tab.
    Page(PathBuf),
    /// Open this file in the editor.
    Source(PathBuf),
    /// A web page: offered in the window, fetched only if asked.
    Web(String),
    /// Refused, with the reason.
    Refused(String),
}

/// The window's state, and the open page tabs.
#[derive(Debug, Default)]
pub struct DocumentationView {
    pub pages: Vec<DocPageEntry>,
    pub filter: String,
    /// Newest first.
    pub fetches: Vec<DocFetch>,
    /// The address field.
    pub address: String,
    /// A web link from a page, offered to fetch.
    pub offered: Option<String>,
    /// The hover asked for `documentation.showSymbol`: document, offset,
    /// since when.
    pub symbol_wait: Option<(DocumentId, usize, Instant)>,
    pub error: Option<String>,
    /// Open page tabs by key (see `TabKey::Documentation`).
    pub tabs: Vec<(u64, DocTab)>,
    /// Tabs opened since the host last took them (to show them).
    pub fresh: Vec<u64>,
    next_tab: u64,
    /// Fetches the person started here: their tab opens when they finish.
    pending_tabs: Vec<DocFetchId>,
    /// The open folders' file list is still being read.
    pub listing: bool,
    stale: bool,
    visible: bool,
    /// Reads, for tests: nothing is read while hidden.
    pub reads: u64,
}

impl DocumentationView {
    pub fn stale(&mut self) {
        self.stale = true;
    }

    pub fn follow(&mut self, ide: &mut Ide, shown: bool) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        // Fetches started here keep being followed while hidden: their
        // tabs open when they finish (one cheap read per invalidation).
        if self.stale && (shown || !self.pending_tabs.is_empty()) {
            self.stale = false;
            self.read(ide, shown);
        }
    }

    fn read(&mut self, ide: &mut Ide, shown: bool) {
        if shown {
            self.pages = ide.documentation_pages();
            // Asking started the file list: read again once it arrived.
            self.listing = !ide.file_list_ready();
            if self.listing {
                self.stale = true;
            }
        }
        let mut fetches = ide.documentation_fetches();
        fetches.reverse();
        self.fetches = fetches;
        let done: Vec<DocFetchId> = self
            .pending_tabs
            .iter()
            .copied()
            .filter(|id| {
                self.fetches
                    .iter()
                    .find(|f| f.id == *id)
                    .is_none_or(|f| f.state != DocFetchState::Fetching)
            })
            .collect();
        self.pending_tabs.retain(|id| !done.contains(id));
        for id in done {
            if let Some(f) = self.fetches.iter().find(|f| f.id == id) {
                match &f.state {
                    DocFetchState::Failed(why) => self.error = Some(why.clone()),
                    DocFetchState::Cancelled | DocFetchState::Fetching => {}
                    DocFetchState::Ready(_) => {
                        let url = f.url.clone();
                        self.open(Opened::Fetch(id), url);
                    }
                }
            }
        }
        self.reads += 1;
    }

    /// The pages the filter keeps, at most [`MAX_LISTED`], and how many
    /// it keeps in all.
    pub fn listed(&self) -> (Vec<&DocPageEntry>, usize) {
        let needle = self.filter.trim().to_lowercase();
        let all: Vec<&DocPageEntry> = self
            .pages
            .iter()
            .filter(|p| {
                needle.is_empty()
                    || p.title.to_lowercase().contains(&needle)
                    || p.path.to_string_lossy().to_lowercase().contains(&needle)
            })
            .collect();
        let total = all.len();
        (all.into_iter().take(MAX_LISTED).collect(), total)
    }

    /// Open (or find) the tab showing `opened`; its key.
    pub fn open(&mut self, opened: Opened, title: String) -> u64 {
        if !matches!(opened, Opened::Page(_))
            && let Some((key, _)) = self.tabs.iter().find(|(_, t)| t.opened == opened)
        {
            let key = *key;
            self.fresh.push(key);
            return key;
        }
        self.next_tab += 1;
        let key = self.next_tab;
        self.tabs.push((key, DocTab { opened, title }));
        self.fresh.push(key);
        key
    }

    /// The most recently opened tab, for the host to show.
    pub fn newest_tab(&self) -> Option<u64> {
        self.tabs.last().map(|(k, _)| *k)
    }

    pub fn tab(&self, key: u64) -> Option<&DocTab> {
        self.tabs.iter().find(|(k, _)| *k == key).map(|(_, t)| t)
    }

    pub fn close(&mut self, key: u64) {
        self.tabs.retain(|(k, _)| *k != key);
    }

    /// Fetch the address field's page (the person asked).
    pub fn fetch(&mut self, ide: &mut Ide, url: &str) {
        let url = url.trim();
        if url.is_empty() {
            self.error = Some("Enter the address of a page.".into());
            return;
        }
        match ide.fetch_documentation(url) {
            Ok(id) => {
                self.error = None;
                self.offered = None;
                self.pending_tabs.push(id);
            }
            Err(e) => self.error = Some(e),
        }
        self.stale = true;
    }

    pub fn cancel(&mut self, ide: &mut Ide, id: DocFetchId) {
        self.error = ide.cancel_documentation_fetch(id).err();
        self.pending_tabs.retain(|p| *p != id);
        self.stale = true;
    }

    /// Ask for the documentation of the symbol at `offset` of `doc`; the
    /// tab opens when the language server answers ([`Self::poll_symbol`]).
    pub fn ask_symbol(&mut self, ide: &mut Ide, doc: DocumentId, offset: usize, now: Instant) {
        match ide.request_hover(doc, offset) {
            Ok(()) => {
                self.error = None;
                self.symbol_wait = Some((doc, offset, now));
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// While a symbol's documentation is awaited: open its tab once the
    /// hover for that place arrived; give up after [`SYMBOL_WAIT`]. The
    /// new tab's key, when one opened.
    pub fn poll_symbol(&mut self, ide: &Ide, now: Instant) -> Option<u64> {
        let (doc, offset, since) = self.symbol_wait?;
        let answered = ide
            .hover()
            .is_some_and(|h| h.doc == doc && h.offset == offset);
        if answered && let Some(page) = ide.symbol_documentation() {
            self.symbol_wait = None;
            let title = page.title.clone();
            return Some(self.open(Opened::Page(Arc::new(page)), title));
        }
        if now.duration_since(since) >= SYMBOL_WAIT {
            self.symbol_wait = None;
            self.error = Some("No documentation came for the symbol at the caret.".into());
        }
        None
    }

    /// A number that changes when tab `key`'s page does; cheap (the page
    /// is rendered only when it changed, see [`Self::shown`]).
    pub fn revision(&self, ide: &Ide, key: u64) -> u64 {
        match self.tab(key).map(|t| &t.opened) {
            Some(Opened::File(path)) => ide
                .documents()
                .find(|d| d.path == *path)
                .map_or(0, |d| d.revision().0),
            Some(Opened::Fetch(id)) => match self.fetches.iter().find(|f| f.id == *id) {
                Some(f) if f.state == DocFetchState::Fetching => 0,
                _ => 1,
            },
            Some(Opened::Page(_)) | None => 0,
        }
    }

    /// What tab `key` shows now.
    pub fn shown(&self, ide: &Ide, key: u64) -> Shown {
        let Some(tab) = self.tab(key) else {
            return Shown::Failed("The page was closed.".into());
        };
        match &tab.opened {
            Opened::File(path) => {
                // An open document's text is shown: its revision is the
                // page's.
                let revision = ide
                    .documents()
                    .find(|d| d.path == *path)
                    .map_or(0, |d| d.revision().0);
                match ide.documentation_page(path) {
                    Ok(page) => Shown::Page(revision, Arc::new(page)),
                    Err(e) => Shown::Failed(e),
                }
            }
            Opened::Fetch(id) => match ide
                .documentation_fetches()
                .into_iter()
                .find(|f| f.id == *id)
                .map(|f| f.state)
            {
                Some(DocFetchState::Ready(page)) => Shown::Page(0, page),
                Some(DocFetchState::Fetching) => Shown::Waiting("Fetching the page…".into()),
                Some(DocFetchState::Failed(why)) => Shown::Failed(why),
                Some(DocFetchState::Cancelled) => Shown::Failed("The fetch was cancelled.".into()),
                None => Shown::Failed("The page is no longer kept.".into()),
            },
            Opened::Page(page) => Shown::Page(0, Arc::clone(page)),
        }
    }

    /// Where link `dest` on tab `key`'s page leads. Links on a page that
    /// is not a file of the open folders lead only to the web.
    pub fn follow_link(&self, ide: &Ide, key: u64, dest: &str) -> Follow {
        let from = match self.tab(key).map(|t| &t.opened) {
            Some(Opened::File(path)) => Some(path.clone()),
            Some(Opened::Page(page)) => match &page.source {
                DocSource::File(path) => Some(path.clone()),
                _ => None,
            },
            _ => None,
        };
        let link = match from {
            Some(from) => ide.documentation_link(&from, dest),
            None => web_only(dest),
        };
        match link {
            Ok(DocLink::Page { path, .. }) => Follow::Page(path),
            Ok(DocLink::Source { path }) => Follow::Source(path),
            Ok(DocLink::Web { url }) => Follow::Web(url),
            // A heading is revealed by the page itself.
            Ok(DocLink::Anchor(_)) => Follow::Refused(String::new()),
            Err(e) => Follow::Refused(e),
        }
    }
}

/// A link on a page with no folder of its own: only web links lead
/// anywhere.
fn web_only(dest: &str) -> Result<DocLink, String> {
    let d = dest.trim();
    let lower = d.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        Ok(DocLink::Web { url: d.to_owned() })
    } else {
        Err(format!("`{d}` is not followed from this page"))
    }
}

/// A page's place as shown under its title: the path relative to its
/// folder when one is given.
pub fn page_place(path: &Path, roots: &[PathBuf]) -> String {
    for root in roots {
        if let Ok(rel) = path.strip_prefix(root) {
            return rel.to_string_lossy().into_owned();
        }
    }
    path.to_string_lossy().into_owned()
}

/// A fetch in one line.
pub fn fetch_text(f: &DocFetch) -> String {
    let state = match &f.state {
        DocFetchState::Fetching => "fetching…".to_owned(),
        DocFetchState::Ready(page) => page.title.clone(),
        DocFetchState::Failed(why) => format!("failed: {why}"),
        DocFetchState::Cancelled => "cancelled".to_owned(),
    };
    format!("{}: {state}", f.url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, title: &str) -> DocPageEntry {
        DocPageEntry {
            path: PathBuf::from(path),
            title: title.into(),
        }
    }

    #[test]
    fn the_filter_matches_titles_and_places_and_the_list_is_bounded() {
        let mut v = DocumentationView {
            pages: (0..MAX_LISTED + 10)
                .map(|i| entry(&format!("/w/docs/p{i}.md"), &format!("p{i}")))
                .collect(),
            ..Default::default()
        };
        v.pages.push(entry("/w/README.md", "w"));
        let (shown, total) = v.listed();
        assert_eq!(shown.len(), MAX_LISTED);
        assert_eq!(total, MAX_LISTED + 11);
        v.filter = "readme".into();
        let (shown, total) = v.listed();
        assert_eq!((shown.len(), total), (1, 1));
        v.filter = "P12".into();
        assert!(v.listed().0.iter().all(|p| p.title.contains("p12")));
    }

    #[test]
    fn a_page_opens_once_and_a_snapshot_each_time() {
        let mut v = DocumentationView::default();
        let a = v.open(Opened::File("/w/a.md".into()), "a".into());
        assert_eq!(v.open(Opened::File("/w/a.md".into()), "a".into()), a);
        let page = Arc::new(DocPage {
            source: DocSource::Web {
                url: "https://example.com/".into(),
            },
            title: "t".into(),
            html: String::new(),
            headings: Vec::new(),
            truncated: false,
        });
        let b = v.open(Opened::Page(Arc::clone(&page)), "t".into());
        let c = v.open(Opened::Page(page), "t".into());
        assert_ne!(b, c);
        assert_eq!(v.newest_tab(), Some(c));
        v.close(b);
        assert!(v.tab(b).is_none() && v.tab(a).is_some());
    }

    #[test]
    fn a_page_without_a_folder_follows_only_web_links() {
        assert_eq!(
            web_only("https://example.com/x"),
            Ok(DocLink::Web {
                url: "https://example.com/x".into()
            })
        );
        assert!(web_only("../secret.md").is_err());
        assert!(web_only("javascript:alert(1)").is_err());
    }

    #[test]
    fn places_are_relative_to_their_folder() {
        let roots = vec![PathBuf::from("/w")];
        assert_eq!(page_place(Path::new("/w/docs/a.md"), &roots), "docs/a.md");
        assert_eq!(page_place(Path::new("/x/a.md"), &roots), "/x/a.md");
    }
}
