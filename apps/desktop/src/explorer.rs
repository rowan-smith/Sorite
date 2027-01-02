//! The Explorer drawn from `ide_workbench::model::explorer` (NF-012).
//!
//! The model owns expansion, focus and the flattened rows; this draws the
//! rows in view (virtualised), lays names out with the editor view's
//! layout, and forwards clicks and keys. Rows are a tree for assistive
//! technology: tree items with their level and expanded state, and one
//! focusable row (the focused one), as a roving tab stop.

use eframe::egui::{self, Color32, Key as EKey, Role, Sense, WidgetInfo};
use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_workbench::model::commands;
use ide_workbench::model::explorer::{Explorer, Key, Kind, Nav, Row, Run};

use crate::labels::Labels;
use crate::{icons, style};
use ide_workbench::model::icons::Icon;

pub enum ExplorerAction {
    Open(Key),
    NewFile(Key),
    /// New From Template (P4E-039), in this folder.
    NewFromTemplate(Key),
    NewFolder(Key),
    Rename(Key),
    Delete(Key),
    Duplicate(Key),
    Transfer(Key, bool),
    CopyPath(Key),
    /// A workspace folder's own menu (multi-root): trust, sharing, order,
    /// removal.
    Root(ide_workbench::model::roots::RootAction<ide_core::workspace::RootId>),
    /// Open Files: show, close, pin or split an open document (the tab
    /// menu's commands).
    OpenDocument(DocumentId),
    CloseDocument(DocumentId),
    PinDocument(DocumentId, bool),
    SplitDocument(DocumentId),
    /// Show a project's folder in All Files.
    ShowInFiles(Key),
    /// Inspect a file as an artifact (Phase 3 021).
    Inspect(Key),
    /// Show what makes a program or library large (P4E-012).
    ExploreBinary(Key),
    ShowLayouts(Key),
    ShowCrash(Key),
    OpenBuildReport(Key),
    /// Show a file as bytes (P4E-058).
    OpenBytes(Key),
    /// Show the version control history of a file or folder (NF-019).
    History(Key, bool),
    /// A version control ask about an entry (NF-019).
    Vcs(Key, bool, VcsAsk),
    /// Run a command of the core registry's Explorer menu on an entry, a
    /// file (false) or a folder (true): a built-in one (Phase 3 035) or
    /// one an extension adds (NF-022).
    Command(String, Key, bool),
}

/// What the explorer asks version control about an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VcsAsk {
    /// Open the file's changes in a comparison tab.
    Changes,
    /// Open a conflicted file with its merge pane.
    Merge,
    /// Say which rule decides whether it is ignored, and open the rule.
    WhyIgnored,
    /// Propose a rule that ignores it, through the review.
    Ignore,
}

/// The menu of a row that is not a file: an open document has the tab
/// menu's commands, a project those of its folder.
fn logical_menu(ui: &mut egui::Ui, ide: &Ide, row: &Row, actions: &mut Vec<ExplorerAction>) {
    if let Some(doc) = row.doc {
        if ui
            .button(if row.pinned { "Unpin" } else { "Pin" })
            .clicked()
        {
            actions.push(ExplorerAction::PinDocument(doc, !row.pinned));
            ui.close();
        }
        if ui.button("Split Right").clicked() {
            actions.push(ExplorerAction::SplitDocument(doc));
            ui.close();
        }
        if ui.button("Close").clicked() {
            actions.push(ExplorerAction::CloseDocument(doc));
            ui.close();
        }
        if let Some(place) = &row.place {
            ui.separator();
            if ui.button("Copy Path").clicked() {
                actions.push(ExplorerAction::CopyPath(place.clone()));
                ui.close();
            }
        }
        return;
    }
    let Some(place) = &row.place else {
        ui.weak("No actions");
        return;
    };
    if ui.button("New File…").clicked() {
        actions.push(ExplorerAction::NewFile(place.clone()));
        ui.close();
    }
    from_template(ui, ide, place, actions);
    if ui.button("New Folder…").clicked() {
        actions.push(ExplorerAction::NewFolder(place.clone()));
        ui.close();
    }
    ui.separator();
    if ui.button("Show in All Files").clicked() {
        actions.push(ExplorerAction::ShowInFiles(place.clone()));
        ui.close();
    }
    if ui.button("Copy Path").clicked() {
        actions.push(ExplorerAction::CopyPath(place.clone()));
        ui.close();
    }
}

/// New From Template, while the extension is on.
fn from_template(ui: &mut egui::Ui, ide: &Ide, dir: &Key, actions: &mut Vec<ExplorerAction>) {
    let on = ide.commands().get(ide_core::file_templates::NEW).is_some();
    if on && ui.button("New From Template…").clicked() {
        actions.push(ExplorerAction::NewFromTemplate(dir.clone()));
        ui.close();
    }
}

/// The menu of a row (`Explorer.tsx` entry menu): where new entries go is
/// the folder itself, or a file's folder.
fn row_menu(
    ui: &mut egui::Ui,
    ide: &Ide,
    row: &Row,
    editor: bool,
    actions: &mut Vec<ExplorerAction>,
) {
    let dir = if row.folder {
        row.key.clone()
    } else {
        row.key.parent().unwrap_or_else(|| row.key.clone())
    };
    if ui.button("New File…").clicked() {
        actions.push(ExplorerAction::NewFile(dir.clone()));
        ui.close();
    }
    from_template(ui, ide, &dir, actions);
    if ui.button("New Folder…").clicked() {
        actions.push(ExplorerAction::NewFolder(dir));
        ui.close();
    }
    if row.key.rel.is_empty() {
        // A folder of a multi-root workspace: its own state and order.
        let roots = ide_workbench::model::explorer::root_rows(ide);
        if let Some(me) = roots.iter().find(|r| r.id == row.key.root) {
            ui.separator();
            for (label, enabled, action) in ide_workbench::model::roots::root_menu(&roots, me) {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    actions.push(ExplorerAction::Root(action));
                    ui.close();
                }
            }
        }
        return;
    }
    ui.separator();
    if ui.button("Rename…").clicked() {
        actions.push(ExplorerAction::Rename(row.key.clone()));
        ui.close();
    }
    if ui.button("Duplicate").clicked() {
        actions.push(ExplorerAction::Duplicate(row.key.clone()));
        ui.close();
    }
    if ui.button("Move To…").clicked() {
        actions.push(ExplorerAction::Transfer(row.key.clone(), false));
        ui.close();
    }
    if ui.button("Copy To…").clicked() {
        actions.push(ExplorerAction::Transfer(row.key.clone(), true));
        ui.close();
    }
    if ui.button("Delete…").clicked() {
        actions.push(ExplorerAction::Delete(row.key.clone()));
        ui.close();
    }
    ui.separator();
    let history = ide
        .vcs_repositories()
        .iter()
        .any(|r| r.capabilities.contains(&"history"));
    if history && ui.button("Show History").clicked() {
        actions.push(ExplorerAction::History(row.key.clone(), row.folder));
        ui.close();
    }
    let vcs = |ask| ExplorerAction::Vcs(row.key.clone(), row.folder, ask);
    let change = row.vcs.as_ref().filter(|b| !b.inherited);
    if !row.folder && change.is_some() && ui.button("Show Changes").clicked() {
        actions.push(vcs(VcsAsk::Changes));
        ui.close();
    }
    if !row.folder
        && change.is_some_and(|b| b.change == "conflicted")
        && ui.button("Open in Merge Editor").clicked()
    {
        actions.push(vcs(VcsAsk::Merge));
        ui.close();
    }
    let ignore = row
        .key
        .to_local(ide)
        .is_some_and(|p| ide_workbench::model::vcs::can_ignore(ide, &p));
    if ignore {
        if ui.button("Why Is This Ignored?").clicked() {
            actions.push(vcs(VcsAsk::WhyIgnored));
            ui.close();
        }
        if ui
            .add_enabled(!row.ignored, egui::Button::new("Ignore in Version Control"))
            .clicked()
        {
            actions.push(vcs(VcsAsk::Ignore));
            ui.close();
        }
    }
    if row.kind == Kind::File && !row.folder && ui.button("Inspect Artifact").clicked() {
        actions.push(ExplorerAction::Inspect(row.key.clone()));
        ui.close();
    }
    if row.kind == Kind::File
        && !row.folder
        && ide.binary_explorer_on()
        && ui.button("Explore Binary Size").clicked()
    {
        actions.push(ExplorerAction::ExploreBinary(row.key.clone()));
        ui.close();
    }
    if row.kind == Kind::File
        && !row.folder
        && ide.memory_layout_on()
        && ui.button("Show Memory Layouts").clicked()
    {
        actions.push(ExplorerAction::ShowLayouts(row.key.clone()));
        ui.close();
    }
    if row.kind == Kind::File
        && !row.folder
        && ide.crash_lab_on()
        && ide_workbench::model::crash_lab::is_named_like_one(&row.name)
        && ui.button("Show Crash").clicked()
    {
        actions.push(ExplorerAction::ShowCrash(row.key.clone()));
        ui.close();
    }
    if row.kind == Kind::File
        && !row.folder
        && ide.build_detective_on()
        && ide_workbench::model::build_reports::is_named_like_one(&row.name)
        && ui.button("Open Build Report").clicked()
    {
        actions.push(ExplorerAction::OpenBuildReport(row.key.clone()));
        ui.close();
    }
    if row.kind == Kind::File
        && !row.folder
        && ide.hex_view_on()
        && ui.button("Open as Hex").clicked()
    {
        actions.push(ExplorerAction::OpenBytes(row.key.clone()));
        ui.close();
    }
    // The core registry's Explorer menu (Phase 3 035; extensions' entries
    // among them), after the Explorer's own entries.
    let scene = commands::Scene {
        workspace: true,
        editor,
        explorer_file: !row.folder,
        explorer_folder: row.folder,
        ..Default::default()
    };
    use ide_core::commands::ids;
    let drawn = [
        ids::NEW_FILE,
        ids::NEW_FOLDER,
        ids::RENAME_FILE,
        ids::DUPLICATE_FILE,
        ids::DELETE_FILE,
        ids::INSPECT_ARTIFACT,
    ];
    let mut groups = commands::registry_entries(
        ide,
        ide_core::commands::MenuLocation::ExplorerContext,
        &scene,
        &drawn,
    );
    // Moving with reference updates appears only where a running language
    // server can update the references (P4-014).
    let movable = row
        .key
        .to_local(ide)
        .is_some_and(|p| ide.file_move_availability(&p).is_ok());
    if !movable {
        for entries in &mut groups {
            entries.retain(|e| e.id != ids::MOVE_WITH_REFERENCES);
        }
        groups.retain(|g| !g.is_empty());
    }
    for entries in &groups {
        ui.separator();
        if let Some(id) = crate::components::contributed_entries(ui, entries) {
            actions.push(ExplorerAction::Command(id, row.key.clone(), row.folder));
        }
    }
}

fn row_id(key: &Key) -> egui::Id {
    egui::Id::unique(("sorite-explorer-row", key.root.0, &key.rel))
}

/// Draw the tree. The host has called `model.refresh` this frame.
pub fn show(
    ui: &mut egui::Ui,
    ide: &Ide,
    model: &mut Explorer,
    labels: &mut Labels,
    active: Option<DocumentId>,
    vcs_colors: &dyn Fn(&str) -> Color32,
) -> Vec<ExplorerAction> {
    let mut actions = Vec::new();
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    // A row is the token row height, taller when the text is.
    let row_h = t
        .sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round());
    let focus_index = model.focus_index(ide);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("explorer")
        .auto_shrink(false);
    // Keep a row that keys moved to in view.
    let scroll_id = ui.make_persistent_id(egui::IdSalt::new("explorer"));
    if (model.focus_requested || model.scroll_requested)
        && let Some(i) = focus_index
    {
        let state = egui::scroll_area::State::load(ui.ctx(), scroll_id);
        let height = ui.available_height().max(row_h);
        let top = i as f32 * row_h;
        let offset = state.map_or(0.0, |s| s.clamped_offset().y);
        if top < offset {
            scroll = scroll.vertical_scroll_offset(top);
        } else if top + row_h > offset + height {
            scroll = scroll.vertical_scroll_offset(top + row_h - height);
        }
    }
    let mut toggles = Vec::new();
    let mut focus_to = None;
    let want_focus = std::mem::take(&mut model.focus_requested);
    model.scroll_requested = false;
    let tree_rect = ui.available_rect_before_wrap();
    scroll.show_rows(ui, row_h, model.len(), |ui, range| {
        for i in range {
            let Some(row) = model.row(ide, i, active) else {
                continue;
            };
            // One row is a tab stop: the focused one, else the first.
            let tab_stop =
                row.focused || (focus_index.is_none() && i == 0) || Some(i) == focus_index;
            let sense = if tab_stop {
                Sense::click()
            } else {
                Sense::CLICK
            };
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::hover());
            let response = ui.interact(rect, row_id(&row.key), sense);
            if want_focus && row.focused {
                response.request_focus();
            }
            let visuals = ui.visuals();
            if row.active {
                ui.painter().rect_filled(rect, 0.0, c.selection);
            } else if response.hovered() {
                ui.painter().rect_filled(rect, 0.0, c.hover);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.shrink(t.shape.border),
                    0.0,
                    visuals.selection.stroke,
                    egui::StrokeKind::Inside,
                );
            }
            let text_color = if row.ignored { c.muted } else { c.text };
            let x0 = rect.left() + t.spacing.m + row.depth as f32 * t.sizes.indent;
            // Twisty: the chevron icon (no glyph needed).
            let icon = t.sizes.icon.min(row_h);
            if row.folder {
                let at = egui::Rect::from_min_size(
                    egui::pos2(x0, rect.center().y - icon / 2.0),
                    egui::vec2(icon, icon),
                );
                let glyph = if row.expanded {
                    Icon::Down
                } else {
                    Icon::Chevron
                };
                icons::paint(ui.painter(), at, glyph, c.muted);
            }
            let mut x = x0 + icon + t.spacing.s;
            if let Some(file) = &row.icon {
                let at = egui::Rect::from_min_size(
                    egui::pos2(x, rect.center().y - icon / 2.0),
                    egui::vec2(t.sizes.file_icon, icon),
                );
                icons::paint_file(ui.painter(), labels, at, file);
                x += t.sizes.file_icon + t.spacing.s;
            }
            let text_color = if row.kind == Kind::Note {
                c.muted
            } else {
                text_color
            };
            // An open document has a close button at the right edge.
            let close_side = if row.doc.is_some() {
                icons::button_side(ui)
            } else {
                0.0
            };
            let room = (rect.right() - x - t.sizes.badge - close_side).max(t.spacing.m);
            let name = labels.lay(ui.ctx(), &row.name, text_color, room);
            let size = Labels::size(ui.ctx(), &name);
            labels.paint(
                ui.painter(),
                egui::pos2(x, rect.center().y - size.y / 2.0),
                &name,
            );
            x += size.x + t.spacing.m;
            let mut note = |text: &str, color: Color32, x: &mut f32| {
                let room = (rect.right() - *x - t.spacing.s).max(0.0);
                if room < t.spacing.m {
                    return;
                }
                let l = labels.lay(ui.ctx(), text, color, room);
                let s = Labels::size(ui.ctx(), &l);
                labels.paint(
                    ui.painter(),
                    egui::pos2(*x, rect.center().y - s.y / 2.0),
                    &l,
                );
                *x += s.x + t.spacing.m;
            };
            let weak = c.muted;
            if !row.detail.is_empty() {
                note(&row.detail, weak, &mut x);
            }
            if row.pinned {
                let at = egui::Rect::from_min_size(
                    egui::pos2(x, rect.center().y - icon / 2.0),
                    egui::vec2(icon, icon),
                );
                icons::paint(ui.painter(), at, Icon::Pin, weak);
                x += icon + t.spacing.s;
            }
            if row.symlink {
                note("(link)", weak, &mut x);
            }
            if !row.root_badge.is_empty() {
                note(&format!("({})", row.root_badge), weak, &mut x);
            }
            if row.dirty {
                note("•", text_color, &mut x);
            }
            if row.loading {
                note("Loading…", weak, &mut x);
            } else if let Some(error) = &row.error {
                note(error, c.warning, &mut x);
            } else if row.expanded && row.omitted > 0 {
                note(&format!("{} more not shown", row.omitted), weak, &mut x);
            }
            if let Some(badge) = &row.vcs {
                let l = labels.lay(
                    ui.ctx(),
                    badge.mark,
                    vcs_colors(badge.change),
                    t.sizes.badge,
                );
                let s = Labels::size(ui.ctx(), &l);
                labels.paint(
                    ui.painter(),
                    egui::pos2(
                        rect.right() - s.x - t.spacing.m,
                        rect.center().y - s.y / 2.0,
                    ),
                    &l,
                );
            }
            let accessible = row.accessible_name();
            response.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, &accessible));
            ui.ctx().accesskit_node_builder(response.id, |b| {
                b.set_level(row.depth + 1);
                if row.folder {
                    b.set_expanded(row.expanded);
                }
                b.set_selected(row.active);
            });
            let label = ide
                .roots()
                .iter()
                .find(|r| r.id() == row.key.root)
                .filter(|_| ide.roots().len() > 1)
                .map(|r| r.label().to_string());
            let response = response.on_hover_ui(|ui| {
                labels.show(
                    ui,
                    &row.tooltip(label.as_deref()),
                    ui.visuals().text_color(),
                );
            });
            if let Some(doc) = row.doc {
                let at = egui::Rect::from_min_size(
                    egui::pos2(rect.right() - close_side, rect.top()),
                    egui::vec2(close_side, row_h),
                );
                let name = format!("Close {}", row.name);
                // A child placed on the row: the row keeps its height.
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
                let close = icons::button(&mut child, Icon::Close, &name);
                if close.clicked() {
                    actions.push(ExplorerAction::CloseDocument(doc));
                }
            }
            if response.clicked() {
                // A click puts keyboard focus on the row, as in the WebView.
                response.request_focus();
                focus_to = Some(i);
                if row.folder {
                    toggles.push(row.key.clone());
                } else if let Some(doc) = row.doc {
                    actions.push(ExplorerAction::OpenDocument(doc));
                } else if row.kind == Kind::File {
                    actions.push(ExplorerAction::Open(row.key.clone()));
                }
            }
            if row.kind == Kind::File {
                response.context_menu(|ui| row_menu(ui, ide, &row, active.is_some(), &mut actions));
            } else {
                response.context_menu(|ui| logical_menu(ui, ide, &row, &mut actions));
            }
            // Keys on the focused row.
            if response.has_focus() {
                // Arrows belong to the tree, not to egui's focus movement.
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        response.id,
                        egui::EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    )
                });
                let page = ((tree_rect.height() / row_h) as usize).max(1);
                let keys = [
                    (EKey::ArrowDown, Nav::Down),
                    (EKey::ArrowUp, Nav::Up),
                    (EKey::ArrowRight, Nav::Right),
                    (EKey::ArrowLeft, Nav::Left),
                    (EKey::Home, Nav::Home),
                    (EKey::End, Nav::End),
                    (EKey::PageDown, Nav::PageDown(page)),
                    (EKey::PageUp, Nav::PageUp(page)),
                    (EKey::Enter, Nav::Enter),
                ];
                let pressed = ui.input_mut(|input| {
                    keys.iter().find_map(|(k, nav)| {
                        input.consume_key(egui::Modifiers::NONE, *k).then_some(*nav)
                    })
                });
                let menu_key =
                    ui.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, EKey::F10));
                if let Some(nav) = pressed.or(menu_key.then_some(Nav::Menu)) {
                    model.focus_row(ide, i);
                    match model.nav(ide, nav) {
                        Run::Open(key) => actions.push(match model.document_of(&key) {
                            Some(doc) => ExplorerAction::OpenDocument(doc),
                            None => ExplorerAction::Open(key),
                        }),
                        Run::Menu(_) => {
                            egui::Popup::open_id(
                                ui.ctx(),
                                egui::Popup::default_response_id(&response),
                            );
                        }
                        Run::Moved | Run::Nothing => {}
                    }
                }
            }
        }
    });
    if let Some(i) = focus_to {
        model.focus_row(ide, i);
    }
    for key in toggles {
        model.toggle(&key, None);
    }
    actions
}
