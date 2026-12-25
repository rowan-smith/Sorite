//! Contributed editor-area tabs (AW-002, ADR 0080): tabs of a type the
//! presentation registry lists. The tab strip, splits, pinning, dragging,
//! closing and Reopen Closed Editor are the shell's own; this file only
//! opens instances, draws their content and asks before closing when the
//! owning service gives a reason.
//!
//! Content is drawn by first-party code chosen by type id (built-in tab
//! types, [`BUILT_IN`]) or, for a declarative type, by the same tree
//! component contributed views use. Isolated (extension-drawn) content is
//! refused by the registry. An instance that is not ready draws a
//! placeholder with the reason.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::presentation::ViewContent;
use ide_workbench::model::contributed_tabs::{ContributedTab, TabState};
use ide_workbench::model::shell::TabKey;

use super::{Dialog, SoriteApp};
use crate::style;

/// A first-party renderer of a built-in tab type: draws instance `token`
/// in editor pane `pane` (whose text surface it may use).
type Renderer = fn(&mut SoriteApp, &mut egui::Ui, &str, usize);

/// Built-in tab types and their renderers, by type id: the AI
/// conversation tab (AW-008) and the AI management tabs (P4-035A).
const BUILT_IN: &[(&str, Renderer)] = &[
    (
        ide_core::ai_workbench::CONVERSATION_TAB,
        SoriteApp::conversation_tab,
    ),
    (
        ide_core::ai_workbench::GUIDANCE_TAB,
        SoriteApp::guidance_tab,
    ),
    (
        ide_core::ai_workbench::CAPABILITIES_TAB,
        SoriteApp::capabilities_tab,
    ),
    (
        ide_core::ai_workbench::CONNECTIONS_TAB,
        SoriteApp::connections_tab,
    ),
];

/// The key of a declarative tab's data panel.
fn panel_key(tab: ContributedTab) -> String {
    format!("tab:{}:{}", tab.kind.0, tab.instance)
}

impl SoriteApp {
    /// Open instance `token` of tab type `tab_type` in the active group
    /// (or show it where it is open). Only the type's owner is woken, when
    /// the tab is first drawn.
    pub(crate) fn open_contributed_tab(
        &mut self,
        tab_type: &str,
        token: &str,
    ) -> Result<ContributedTab, String> {
        let descriptor = self.ide.presentation().tab_type(tab_type).cloned();
        let tab = self
            .contributed_tabs
            .open(tab_type, token, descriptor.as_ref())
            .map_err(|e| e.to_string())?;
        self.shell.open(TabKey::Contributed(tab));
        self.contributed_tabs.resolve(&mut self.ide);
        Ok(tab)
    }

    /// The strip entry of `tab`: name, icon, unsaved state and hover.
    pub(super) fn contributed_tab_info(
        &self,
        tab: ContributedTab,
    ) -> Option<(
        String,
        ide_workbench::model::file_icons::FileIcon,
        bool,
        String,
    )> {
        let mut label = self.contributed_tabs.label(&self.ide, tab)?;
        if let Some(title) = self.conversation_strip_title(tab) {
            label.title = title;
        }
        let hover = if label.kind == label.title {
            label.title.clone()
        } else {
            format!("{}: {}", label.kind, label.title)
        };
        Some((
            label.title,
            ide_workbench::model::file_icons::FileIcon::file(),
            label.dirty,
            hover,
        ))
    }

    /// Close `tab` in `group`. Asks first only when its type confirms
    /// closing and the service gave a reason; closing never cancels the
    /// service's work.
    pub(super) fn close_contributed_tab(
        &mut self,
        group: usize,
        tab: ContributedTab,
        confirmed: bool,
    ) {
        let last = self
            .shell
            .groups
            .groups
            .iter()
            .enumerate()
            .all(|(i, g)| i == group || !g.tabs.contains(&TabKey::Contributed(tab)));
        if last
            && !confirmed
            && let Some(reason) = self.contributed_tabs.close_reason(&self.ide, tab)
        {
            self.dialog = Some(Dialog::ConfirmCloseTab { group, tab, reason });
            return;
        }
        let record = if last {
            self.contributed
                .release_hidden(&mut self.ide, &|k| k != panel_key(tab));
            self.conversation_tab_closed(tab);
            self.management_tab_closed(tab);
            self.contributed_tabs.close(&mut self.ide, tab)
        } else {
            None
        };
        self.shell.close_contributed(group, tab, record);
    }

    /// Once per frame: follow the registry and take the services' answers.
    pub(super) fn follow_contributed_tabs(&mut self, ctx: &egui::Context, presentation: bool) {
        if self.contributed_tabs.open_tabs().next().is_none() {
            return;
        }
        if presentation {
            self.contributed_tabs.registry_changed(&mut self.ide);
        }
        if self.contributed_tabs.poll(&mut self.ide) {
            ctx.request_repaint();
        }
        if self
            .contributed_tabs
            .open_tabs()
            .any(|t| self.contributed_tabs.state(t) == Some(&TabState::Resolving))
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Draw `tab`'s content in an editor pane.
    pub(super) fn contributed_pane(&mut self, ui: &mut egui::Ui, tab: ContributedTab, pane: usize) {
        let c = style::colors(ui.ctx());
        let t = style::tokens(ui.ctx());
        // A restored tab wakes up the first time it is shown.
        self.contributed_tabs.show(&mut self.ide, tab);
        if let Some(place) = self.contributed_tabs.placeholder(&self.ide, tab) {
            ui.add_space(t.spacing.l);
            ui.vertical_centered(|ui| {
                let heading = ui.heading(&place.title);
                heading.widget_info(|| WidgetInfo::labeled(Role::Label, true, &place.title));
                let reason = ui.label(egui::RichText::new(&place.reason).color(c.muted));
                reason.widget_info(|| WidgetInfo::labeled(Role::Status, true, &place.reason));
            });
            return;
        }
        let Some(tab_type) = self.contributed_tabs.type_of(tab).map(str::to_owned) else {
            return;
        };
        let token = self
            .contributed_tabs
            .token_of(tab)
            .unwrap_or_default()
            .to_owned();
        let Some(descriptor) = self.ide.presentation().tab_type(&tab_type).cloned() else {
            return;
        };
        match &descriptor.content {
            ViewContent::BuiltIn => match BUILT_IN.iter().find(|(id, _)| *id == tab_type) {
                Some((_, draw)) => draw(self, ui, &token, pane),
                None => {
                    ui.weak(format!("This build cannot show {}.", descriptor.title));
                }
            },
            ViewContent::Declarative { model, .. } | ViewContent::Packaged { model } => {
                if !ide_workbench::model::declarative::drawable(*model) {
                    ui.weak(ide_workbench::model::declarative::NOT_AVAILABLE);
                    return;
                }
                let key = panel_key(tab);
                self.contributed
                    .shown_tab(&mut self.ide, &key, &tab_type, &token);
                let origin = ide_core::capabilities::origin_label(&descriptor.origin);
                ui.colored_label(c.muted, format!("From {origin}"));
                self.declarative_rows(ui, &key, &descriptor.title);
            }
            ViewContent::Isolated => {
                ui.weak("Extension-drawn tabs are not available in this build.");
            }
        }
    }
}
