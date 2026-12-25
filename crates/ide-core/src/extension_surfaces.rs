//! Views, tabs and status items from extension manifests (P4-035): how the
//! manifest's tables become entries of the presentation registry, and the
//! content written in them.
//!
//! The registry stays the one list of what can be shown, with its own
//! checks; this module only keeps it in step with the enabled extensions.
//! An entry the registry refuses is reported and left out, and the
//! extension's other entries stay.

use ide_contracts::{ExtensionId, Origin};
use ide_extensions::surfaces::{
    StatusItemContribution, StatusSide, SurfaceContent, SurfaceRow, TabContribution,
    ViewContribution, ViewDock, ViewWhen,
};
use ide_extensions::{ActivationEvent, ActiveContributions, CommandAction, Manifest};

use crate::Ide;
use crate::capabilities::CallTicket;
use crate::commands::{CommandHandler, CommandRegistry};
use crate::presentation::{
    Cell, Dock, Presentation, RowAction, Side, StatusItemDescriptor, StatusText, TabInstances,
    TabTypeDescriptor, TreePage, TreeRow, ViewCondition, ViewContent, ViewDescriptor,
    ViewModelKind,
};

/// Extensions' status items come after the built-in ones on their side.
const FIRST_PRIORITY: i32 = 1000;

/// A surface a command opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opens {
    View(String),
    Tab(String),
}

/// The surface command `id` opens, when that is what it does: the window
/// asks after [`crate::CommandOutcome::NotHandledByCore`].
pub fn opens(commands: &CommandRegistry, id: &str) -> Option<Opens> {
    let command = commands.get(id)?;
    let (extension, _) = id.split_once('/')?;
    match &command.handler {
        CommandHandler::Declarative(CommandAction::OpenView(v)) => {
            Some(Opens::View(format!("{extension}/{v}")))
        }
        CommandHandler::Declarative(CommandAction::OpenTab(t)) => {
            Some(Opens::Tab(format!("{extension}/{t}")))
        }
        _ => None,
    }
}

/// A command named in `extension`'s manifest: its own by local id, any
/// other by full id.
fn full_command(extension: &str, id: &str) -> String {
    if id.contains(['.', '/']) {
        id.to_owned()
    } else {
        format!("{extension}/{id}")
    }
}

fn content_of(content: &SurfaceContent) -> ViewContent {
    let packaged = |model| ViewContent::Packaged { model };
    match content {
        SurfaceContent::Text(_) => packaged(ViewModelKind::Text),
        SurfaceContent::List(_) => packaged(ViewModelKind::List),
        SurfaceContent::Tree(_) => packaged(ViewModelKind::Tree),
        SurfaceContent::Table { .. } => packaged(ViewModelKind::Table),
        SurfaceContent::Query(source) => ViewContent::Declarative {
            model: ViewModelKind::Text,
            source: source.clone(),
        },
    }
}

fn view(extension: &str, origin: &Origin, v: &ViewContribution) -> Presentation {
    Presentation::View(ViewDescriptor {
        id: format!("{extension}/{}", v.id),
        title: v.title.clone(),
        icon: v.icon.clone(),
        default_dock: match v.dock {
            ViewDock::Left => Dock::Left,
            ViewDock::Right => Dock::Right,
            ViewDock::Bottom => Dock::Bottom,
        },
        when: v
            .when
            .iter()
            .map(|w| match w {
                ViewWhen::Workspace => ViewCondition::Workspace,
            })
            .collect(),
        content: content_of(&v.content),
        refresh_on: v.refresh_on.clone(),
        badge: v.badge.clone(),
        origin: origin.clone(),
    })
}

fn tab(extension: &str, origin: &Origin, t: &TabContribution) -> Presentation {
    Presentation::TabType(TabTypeDescriptor {
        id: format!("{extension}/{}", t.id),
        title: t.title.clone(),
        icon: t.icon.clone(),
        content: content_of(&t.content),
        instances: TabInstances::Single,
        describe: None,
        restore: t.restore,
        confirm_close: false,
        origin: origin.clone(),
    })
}

fn status_item(extension: &str, origin: &Origin, s: &StatusItemContribution) -> Presentation {
    Presentation::StatusItem(StatusItemDescriptor {
        id: format!("{extension}/{}", s.id),
        side: match s.side {
            StatusSide::Left => Side::Left,
            StatusSide::Right => Side::Right,
        },
        priority: FIRST_PRIORITY + i32::from(s.order),
        command: s.command.as_deref().map(|c| full_command(extension, c)),
        text: match &s.query {
            Some(query) => StatusText::Capability(query.clone()),
            None => StatusText::Fixed,
        },
        label: s.text.clone(),
        refresh_on: s.refresh_on.clone(),
        tooltip: s.tooltip.clone(),
        origin: origin.clone(),
    })
}

fn row(extension: &str, commands: &CommandRegistry, r: &SurfaceRow) -> TreeRow {
    TreeRow {
        id: r.id.clone(),
        label: r.label.clone(),
        cells: r.cells.iter().cloned().map(Cell::Text).collect(),
        // Each command under its own title, so a row cannot offer one
        // thing and run another. One that is not registered (its
        // extension is off) is left out.
        actions: r
            .commands
            .iter()
            .filter_map(|c| commands.get(&full_command(extension, c)))
            .map(|c| RowAction {
                title: c.title.clone(),
                command: c.id.clone(),
                args: serde_json::Value::Null,
            })
            .collect(),
        children: Vec::new(),
    }
}

/// Rows with each one under its parent, which comes before it.
fn nest(extension: &str, commands: &CommandRegistry, rows: &[SurfaceRow]) -> Vec<TreeRow> {
    // From the last row back: a row's children are complete by the time
    // it is reached.
    let mut under: std::collections::HashMap<&str, Vec<TreeRow>> = std::collections::HashMap::new();
    let mut top = Vec::new();
    for r in rows.iter().rev() {
        let mut node = row(extension, commands, r);
        node.children = under.remove(r.id.as_str()).unwrap_or_default();
        node.children.reverse();
        match &r.parent {
            Some(parent) => under.entry(parent).or_default().push(node),
            None => top.push(node),
        }
    }
    top.reverse();
    top
}

fn page(extension: &str, commands: &CommandRegistry, content: &SurfaceContent) -> TreePage {
    let mut page = TreePage {
        rows: Vec::new(),
        next: None,
        columns: Vec::new(),
        text: None,
        truncated: false,
        attribution: String::new(),
    };
    match content {
        SurfaceContent::Text(text) => page.text = Some(text.clone()),
        SurfaceContent::List(rows) | SurfaceContent::Tree(rows) => {
            page.rows = nest(extension, commands, rows);
        }
        SurfaceContent::Table { columns, rows } => {
            page.columns.clone_from(columns);
            page.rows = nest(extension, commands, rows);
        }
        SurfaceContent::Query(_) => {}
    }
    page
}

/// Queries a manifest names that do not exist or that need more than a
/// view can say (`sorite --check-extension`).
pub(crate) fn check(m: &Manifest) -> Vec<String> {
    let queries = crate::capabilities::CapabilityState::builtin();
    let c = &m.contributes;
    let asked = |content: &SurfaceContent| match content {
        SurfaceContent::Query(id) => Some(id.clone()),
        _ => None,
    };
    let views = c.views.iter().flat_map(|v| {
        let both = asked(&v.content).into_iter().chain(v.badge.clone());
        both.map(move |q| ("view", &v.id, q))
    });
    let tabs = c
        .tabs
        .iter()
        .filter_map(|t| Some(("tab", &t.id, asked(&t.content)?)));
    let items = c
        .status_items
        .iter()
        .filter_map(|s| Some(("status item", &s.id, s.query.clone()?)));
    views
        .chain(tabs)
        .chain(items)
        .filter_map(|(what, id, query)| {
            let why = queries.answers_without_arguments(&query).err()?;
            Some(format!("{what} `{id}`: `{query}`: {why}"))
        })
        .collect()
}

/// The dotted commands (Sorite's own) that `m`'s rows and status items
/// name, with who names them. Which of them exist depends on the window.
pub fn named_commands(m: &Manifest) -> Vec<(String, String)> {
    let c = &m.contributes;
    let contents = (c
        .views
        .iter()
        .map(|v| (format!("view `{}`", v.id), &v.content)))
    .chain(
        c.tabs
            .iter()
            .map(|t| (format!("tab `{}`", t.id), &t.content)),
    );
    let mut out = Vec::new();
    for (what, content) in contents {
        if let SurfaceContent::List(rows)
        | SurfaceContent::Tree(rows)
        | SurfaceContent::Table { rows, .. } = content
        {
            let named = rows.iter().flat_map(|r| &r.commands);
            out.extend(named.map(|n| (what.clone(), n.clone())));
        }
    }
    for s in &c.status_items {
        if let Some(named) = &s.command {
            out.push((format!("status item `{}`", s.id), named.clone()));
        }
    }
    out.retain(|(_, n)| n.contains('.') && !n.contains('/'));
    out
}

impl Ide {
    /// Bring the registry in step with the enabled extensions' manifests:
    /// entries that are the same stay untouched, so nothing on screen
    /// flickers when an unrelated extension changes. Disabled extensions
    /// were removed by their id already ([`Ide::unregister_presentation_of`]).
    pub(crate) fn sync_extension_surfaces(&mut self, c: &ActiveContributions) {
        let mut wanted: Vec<(String, Presentation)> = Vec::new();
        let origin = |id: &str| {
            ExtensionId::parse(id)
                .ok()
                .map(|id| Origin::Extension { id })
        };
        for v in &c.views {
            if let Some(o) = origin(&v.extension_id) {
                wanted.push((v.extension_id.clone(), view(&v.extension_id, &o, &v.item)));
            }
        }
        for t in &c.tabs {
            if let Some(o) = origin(&t.extension_id) {
                wanted.push((t.extension_id.clone(), tab(&t.extension_id, &o, &t.item)));
            }
        }
        for s in &c.status_items {
            if let Some(o) = origin(&s.extension_id) {
                let mut item = status_item(&s.extension_id, &o, &s.item);
                // Its command may come later (the window's own are
                // registered after the extensions load) or never; until
                // then the item only says something.
                if let Presentation::StatusItem(i) = &mut item
                    && let Some(command) = &i.command
                    && self.commands().get(command).is_none()
                {
                    i.command = None;
                }
                wanted.push((s.extension_id.clone(), item));
            }
        }
        // What an enabled extension no longer declares (a new version).
        let enabled: Vec<Origin> = self
            .extensions
            .records()
            .iter()
            .filter(|r| r.is_enabled())
            .filter_map(|r| origin(&r.id))
            .collect();
        for o in enabled {
            for id in self.presentation().ids_of(&o) {
                if !wanted.iter().any(|(_, w)| w.id() == id) {
                    let _ = self.unregister_presentation(&id, &o);
                }
            }
        }
        for (extension, entry) in wanted {
            let id = entry.id().to_owned();
            match self.presentation().entry(&id) {
                Some(now) if now == entry => continue,
                Some(_) => {
                    if let Some(o) = origin(&extension) {
                        let _ = self.unregister_presentation(&id, &o);
                    }
                }
                None => {}
            }
            if let Err(err) = self.register_presentation(entry) {
                self.extensions.note_error(&extension, &err.to_string());
                self.notices
                    .push(crate::Notice::Warning(format!("{extension}: {err}")));
            }
        }
    }

    /// The content written in the manifest for `surface` (a view or tab
    /// type), as an answered request. Showing it wakes the extensions
    /// waiting for it, as asking a query does.
    pub(crate) fn packaged_page(
        &mut self,
        surface: &str,
        origin: &Origin,
    ) -> Result<CallTicket, String> {
        self.activate_extensions(&ActivationEvent::View(surface.to_owned()), None);
        let Origin::Extension { id } = origin else {
            return Err(format!("`{surface}` has no manifest"));
        };
        let extension = id.as_str();
        let local = surface
            .strip_prefix(extension)
            .and_then(|s| s.strip_prefix('/'));
        let manifest = self
            .extensions
            .get(extension)
            .and_then(|r| r.manifest.as_ref());
        let content = local.zip(manifest).and_then(|(local, m)| {
            let c = &m.contributes;
            (c.views.iter().find(|v| v.id == local).map(|v| &v.content))
                .or_else(|| c.tabs.iter().find(|t| t.id == local).map(|t| &t.content))
        });
        let Some(content) = content else {
            return Err(format!("{extension} no longer has `{surface}`"));
        };
        let page = page(extension, self.commands(), content);
        let json = serde_json::to_string(&page).map_err(|e| e.to_string())?;
        Ok(self.capabilities.answered(json))
    }
}
