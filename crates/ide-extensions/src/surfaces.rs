//! What an extension adds to the window (format 6, P4-035): views, editor
//! tabs and status items.
//!
//! All of it is data. A surface shows either content written in the
//! manifest (text, a list, a tree or a table) or the answer of a query the
//! host already offers, asked with the extension's own permissions. The
//! host draws it with its own components: there is no markup, no drawing
//! code and no place for the extension to receive what a person does,
//! apart from running a command they pick.

use serde::Deserialize;

use crate::manifest::{COMMAND_ICONS, Contributes, Manifest, plain, valid_local_id};

/// Most rows of one list, tree or table written in a manifest.
pub const MAX_SURFACE_ROWS: usize = 500;
/// Most columns of a table, the label's included.
pub const MAX_SURFACE_COLUMNS: usize = 9;
/// Deepest nesting of a tree (the top level is depth 1).
pub const MAX_SURFACE_DEPTH: usize = 8;
/// Most commands one row offers.
pub const MAX_ROW_COMMANDS: usize = 4;
/// Longest text content, in bytes.
pub const MAX_SURFACE_TEXT: usize = 64 * 1024;
/// Longest title, label, cell or tooltip, in characters.
pub const MAX_LABEL: usize = 256;
/// Longest text of a status item, in characters.
pub const MAX_STATUS_TEXT: usize = 48;
/// Longest menu group name, in characters.
pub const MAX_MENU_GROUP: usize = 32;
/// Changes after which a shown query is asked again.
pub const REFRESH_KINDS: &[&str] = &[
    "diagnostics",
    "explorer",
    "roots",
    "tasks",
    "debug",
    "terminals",
    "search",
    "history",
    "vcs",
    "ai",
    "extensions",
    "tests",
    "dependencies",
];

/// The side of the window a view opens on until the person moves it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewDock {
    Left,
    #[default]
    Right,
    Bottom,
}

/// When a view is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewWhen {
    /// A folder is open.
    Workspace,
}

/// A view: a tool window the person opens, moves and closes like the
/// built-in ones. It starts off the activity bar; the person puts it there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewContribution {
    pub id: String,
    pub title: String,
    /// One of [`COMMAND_ICONS`].
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub dock: ViewDock,
    #[serde(default)]
    pub when: Vec<ViewWhen>,
    pub content: SurfaceContent,
    /// A query answering `{count, level}`, shown on the view's entry.
    #[serde(default)]
    pub badge: Option<String>,
    /// Changes after which the content's query and the badge are asked
    /// again while shown ([`REFRESH_KINDS`]).
    #[serde(default)]
    pub refresh_on: Vec<String>,
}

/// A tab in the editor area, opened by a command with the `open_tab`
/// action. One instance is open at a time.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabContribution {
    pub id: String,
    pub title: String,
    /// One of [`COMMAND_ICONS`].
    #[serde(default)]
    pub icon: Option<String>,
    pub content: SurfaceContent,
    /// Open it again with the workspace.
    #[serde(default)]
    pub restore: bool,
}

/// What a view or tab shows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SurfaceContent {
    /// Plain text; line breaks are kept.
    Text(String),
    List(Vec<SurfaceRow>),
    /// Rows naming their `parent`, which comes before them.
    Tree(Vec<SurfaceRow>),
    Table {
        /// Headings, the label's column first.
        columns: Vec<String>,
        rows: Vec<SurfaceRow>,
    },
    /// The answer of a query the host offers, such as
    /// `sorite.toolchain_snapshot`, asked with this extension's
    /// permissions and shown as text.
    Query(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceRow {
    pub id: String,
    pub label: String,
    /// The row it is under (trees only).
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub cells: Vec<String>,
    /// Commands the row offers, by id: this extension's own by local id,
    /// others by full id. The host shows each command's own title, so a
    /// row cannot call a command something else.
    #[serde(default)]
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusSide {
    Left,
    #[default]
    Right,
}

/// An item of the status bar. The person can hide it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusItemContribution {
    pub id: String,
    #[serde(default)]
    pub side: StatusSide,
    /// Order on its side, among extensions' items (0 to 100; lower comes
    /// first). Built-in items come first.
    #[serde(default)]
    pub order: u8,
    /// What it says; with a `query`, what comes before the answer.
    #[serde(default)]
    pub text: Option<String>,
    /// A query answering text or a count.
    #[serde(default)]
    pub query: Option<String>,
    /// Changes after which the query is asked again ([`REFRESH_KINDS`]).
    #[serde(default)]
    pub refresh_on: Vec<String>,
    /// Run when it is clicked, named as in a row's `commands`.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub tooltip: Option<String>,
}

/// `sorite.area` or `sorite.area.name`.
fn valid_query(id: &str) -> bool {
    id.len() <= 128
        && id.starts_with("sorite.")
        && id.split('.').all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// Text that may span lines: no other control characters.
fn plain_lines(text: &str) -> bool {
    text.len() <= MAX_SURFACE_TEXT
        && text
            .lines()
            .all(|l| !l.chars().any(|c| c.is_control() && c != '\t') && !hides_direction(l))
}

fn hides_direction(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}

struct Checker<'a> {
    c: &'a Contributes,
    out: Vec<(String, &'static str, String, String)>,
    kind: &'static str,
    id: String,
}

impl Checker<'_> {
    fn bad(&mut self, path: String, message: impl Into<String>) {
        self.out
            .push((path, self.kind, self.id.clone(), message.into()));
    }

    /// A command by local id (declared here) or full id (checked by the
    /// host, which knows what is registered).
    fn command(&mut self, path: String, id: &str) {
        let declared = self.c.commands.iter().any(|c| c.id == id);
        if id.len() > 256 || !(declared || id.contains(['.', '/'])) {
            self.bad(path, format!("this extension has no command `{id}`"));
        }
    }

    fn icon(&mut self, path: &str, icon: Option<&str>) {
        if let Some(icon) = icon
            && !COMMAND_ICONS.contains(&icon)
        {
            self.bad(format!("{path}.icon"), format!("unknown icon `{icon}`"));
        }
    }

    fn label(&mut self, path: String, text: &str) {
        if !plain(text, MAX_LABEL) {
            self.bad(
                path,
                format!("this is one line of at most {MAX_LABEL} characters"),
            );
        }
    }

    fn query(&mut self, path: String, id: &str) {
        if !valid_query(id) {
            self.bad(path, format!("`{id}` is not a query of the host"));
        }
    }

    fn refresh(&mut self, path: &str, kinds: &[String], asked: bool) {
        let path = format!("{path}.refresh_on");
        if kinds.len() > REFRESH_KINDS.len() {
            self.bad(path, "too many entries");
        } else if let Some(k) = kinds.iter().find(|k| !REFRESH_KINDS.contains(&k.as_str())) {
            self.bad(
                path,
                format!("unknown change `{k}`; use {}", REFRESH_KINDS.join(", ")),
            );
        } else if !kinds.is_empty() && !asked {
            self.bad(path, "there is no query to ask again");
        }
    }

    fn content(&mut self, path: &str, content: &SurfaceContent) {
        match content {
            SurfaceContent::Text(text) => {
                if text.trim().is_empty() || !plain_lines(text) {
                    self.bad(
                        format!("{path}.content.text"),
                        format!(
                            "text is plain text of 1 byte to {} KiB",
                            MAX_SURFACE_TEXT / 1024
                        ),
                    );
                }
            }
            SurfaceContent::List(rows) => {
                self.rows(&format!("{path}.content.list"), rows, false, 9)
            }
            SurfaceContent::Tree(rows) => self.rows(&format!("{path}.content.tree"), rows, true, 9),
            SurfaceContent::Table { columns, rows } => {
                let at = format!("{path}.content.table");
                if columns.is_empty() || columns.len() > MAX_SURFACE_COLUMNS {
                    self.bad(
                        format!("{at}.columns"),
                        format!("a table has 1 to {MAX_SURFACE_COLUMNS} columns"),
                    );
                }
                for (i, c) in columns.iter().take(MAX_SURFACE_COLUMNS).enumerate() {
                    self.label(format!("{at}.columns.{i}"), c);
                }
                self.rows(&format!("{at}.rows"), rows, false, columns.len());
            }
            SurfaceContent::Query(query) => {
                self.query(format!("{path}.content.query"), query);
            }
        }
    }

    fn rows(&mut self, path: &str, rows: &[SurfaceRow], tree: bool, columns: usize) {
        if rows.len() > MAX_SURFACE_ROWS {
            self.bad(path.into(), format!("at most {MAX_SURFACE_ROWS} rows"));
            return;
        }
        // Depth of each row seen so far; a parent must come first, so
        // there can be no cycle.
        let mut depths = std::collections::HashMap::new();
        for (i, row) in rows.iter().enumerate() {
            let at = format!("{path}.{i}");
            let depth = match &row.parent {
                None => 1,
                Some(_) if !tree => {
                    self.bad(format!("{at}.parent"), "only rows of a tree have a parent");
                    1
                }
                Some(parent) => match depths.get(parent.as_str()) {
                    Some(d) => d + 1,
                    None => {
                        self.bad(
                            format!("{at}.parent"),
                            format!("no row `{parent}` comes before this one"),
                        );
                        1
                    }
                },
            };
            if depth > MAX_SURFACE_DEPTH {
                self.bad(
                    format!("{at}.parent"),
                    format!("a tree is at most {MAX_SURFACE_DEPTH} levels deep"),
                );
            }
            if !valid_local_id(&row.id) {
                self.bad(
                    format!("{at}.id"),
                    "ids use lowercase letters, digits, `-` and `_`",
                );
            } else if depths.insert(row.id.as_str(), depth).is_some() {
                self.bad(format!("{at}.id"), format!("`{}` is used twice", row.id));
            }
            self.label(format!("{at}.label"), &row.label);
            if row.cells.len() + 1 > columns.max(1) {
                self.bad(format!("{at}.cells"), "more cells than columns");
            }
            for (j, cell) in row.cells.iter().enumerate() {
                if !cell.is_empty() {
                    self.label(format!("{at}.cells.{j}"), cell);
                }
            }
            if row.commands.len() > MAX_ROW_COMMANDS {
                self.bad(
                    format!("{at}.commands"),
                    format!("at most {MAX_ROW_COMMANDS} commands"),
                );
            }
            for (j, command) in row.commands.iter().take(MAX_ROW_COMMANDS).enumerate() {
                self.command(format!("{at}.commands.{j}"), command);
            }
        }
    }
}

/// Problems of the views, tabs and status items: key path, kind, id and
/// message. Ids and duplicates are checked with every other kind's.
pub(crate) fn problems(m: &Manifest) -> Vec<(String, &'static str, String, String)> {
    let c = &m.contributes;
    let mut k = Checker {
        c,
        out: Vec::new(),
        kind: "view",
        id: String::new(),
    };
    for (i, v) in c.views.iter().enumerate() {
        let path = format!("contributes.views.{i}");
        k.id.clone_from(&v.id);
        k.label(format!("{path}.title"), &v.title);
        k.icon(&path, v.icon.as_deref());
        if v.when.len() > 1 {
            k.bad(format!("{path}.when"), "a condition is listed twice");
        }
        k.content(&path, &v.content);
        if let Some(badge) = &v.badge {
            k.query(format!("{path}.badge"), badge);
        }
        let asked = v.badge.is_some() || matches!(v.content, SurfaceContent::Query(_));
        k.refresh(&path, &v.refresh_on, asked);
    }
    k.kind = "tab";
    for (i, t) in c.tabs.iter().enumerate() {
        let path = format!("contributes.tabs.{i}");
        k.id.clone_from(&t.id);
        k.label(format!("{path}.title"), &t.title);
        k.icon(&path, t.icon.as_deref());
        k.content(&path, &t.content);
    }
    k.kind = "status item";
    for (i, s) in c.status_items.iter().enumerate() {
        let path = format!("contributes.status_items.{i}");
        k.id.clone_from(&s.id);
        if s.text.is_none() && s.query.is_none() {
            k.bad(path.clone(), "it needs `text` or `query`");
        }
        if let Some(text) = &s.text
            && !plain(text, MAX_STATUS_TEXT)
        {
            k.bad(
                format!("{path}.text"),
                format!("this is one line of at most {MAX_STATUS_TEXT} characters"),
            );
        }
        if s.order > 100 {
            k.bad(format!("{path}.order"), "`order` is 0 to 100");
        }
        if let Some(query) = &s.query {
            k.query(format!("{path}.query"), query);
        }
        k.refresh(&path, &s.refresh_on, s.query.is_some());
        if let Some(command) = &s.command {
            k.command(format!("{path}.command"), command);
        }
        if let Some(tooltip) = &s.tooltip {
            k.label(format!("{path}.tooltip"), tooltip);
        }
    }
    // One namespace in the window: a view, a tab and a status item cannot
    // share an id.
    let mut seen = std::collections::BTreeMap::new();
    let all = (c.views.iter().map(|v| (&v.id, "views")).enumerate())
        .chain(c.tabs.iter().map(|t| (&t.id, "tabs")).enumerate())
        .chain(
            c.status_items
                .iter()
                .map(|s| (&s.id, "status_items"))
                .enumerate(),
        );
    let mut shared = Vec::new();
    for (i, (id, field)) in all {
        if *seen.entry(id.as_str()).or_insert(field) != field {
            shared.push((format!("contributes.{field}.{i}.id"), id.clone()));
        }
    }
    for (path, id) in shared {
        k.id = id;
        k.bad(path, "another view, tab or status item has this id");
    }
    k.out
}
