//! Adding, changing and allowing connections to services (DS-004, ADR
//! 0068): the form, the permission question and a connection's own page.
//! The question is Sorite's own (reserved chrome): what an extension wrote
//! is quoted in it. Nothing is chosen beforehand but looking, or what was
//! allowed before.

use std::collections::BTreeSet;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::contracts::{ConnectionFieldKind, ServiceClass, ServiceConnectionId};
use ide_core::services::{AccessAsk, AccessRequest, ConnectionState, ConnectionView};
use ide_workbench::model::service_connections::{
    self as model, ConnectionForm, SignInForm, class_words, request_facts,
};

use super::SoriteApp;
use super::services_ui::said;
use crate::components;
use crate::labels::Labels;
use crate::style;

/// What is open about connections.
#[derive(Default)]
pub(crate) struct ConnectionsUi {
    pub(crate) form: Option<ConnectionForm>,
    /// The request shown and what is ticked in it.
    pub(crate) ticked: Option<(u64, BTreeSet<ServiceClass>)>,
    /// The connection to be removed, by id and name.
    pub(crate) removing: Option<(ServiceConnectionId, String)>,
    pub(crate) signing_in: Option<SignInForm>,
}

/// What the page of a connection asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum About {
    Access,
    Withdraw,
    Connect,
    Disconnect,
    Test,
    Edit,
    Remove,
    /// To a new place, or in another way to this one.
    SignIn(Option<String>),
    SignOut(String),
}

fn field_name(ui: &mut egui::Ui, title: &str, required: bool) {
    let words = if required {
        title.to_owned()
    } else {
        format!("{title} (optional)")
    };
    ui.weak(words);
}

/// Pairs of a name and a value, one under the other.
fn facts(ui: &mut egui::Ui, labels: &mut Labels, rows: &[(String, String)]) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    for (key, value) in rows {
        ui.horizontal(|ui| {
            let from = ui.cursor().left();
            labels.show_within(ui, key, c.muted, t.sizes.field_narrow);
            let used = ui.cursor().left() - from;
            ui.add_space((t.sizes.field_narrow - used).max(0.0));
            // Where something leads is never cut.
            let r = ui.add(egui::Label::new(egui::RichText::new(value).color(c.text)).wrap());
            r.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{key}: {value}")));
        });
    }
}

/// The places the service goes to and as whom, if it needs that.
fn sign_ins(ui: &mut egui::Ui, labels: &mut Labels, c: &ConnectionView) -> Option<About> {
    let words = c.kind.sign_ins.as_ref()?;
    let t = style::tokens(ui.ctx());
    let color = style::colors(ui.ctx());
    let mut act = None;
    ui.add_space(t.spacing.m);
    labels
        .show(ui, &words.title, color.strong)
        .widget_info(|| WidgetInfo::labeled(Role::Heading, true, &words.title));
    for (place, user) in &*c.sign_ins {
        ui.horizontal_wrapped(|ui| {
            let text = format!("{place}: signed in as {user}");
            ui.add(egui::Label::new(egui::RichText::new(&text).color(color.text)).wrap());
            for (button, name, what) in [
                (
                    "Change…",
                    format!("Change the sign-in to {place}"),
                    About::SignIn(Some(place.clone())),
                ),
                (
                    "Sign Out",
                    format!("Sign out of {place}"),
                    About::SignOut(place.clone()),
                ),
            ] {
                let r = ui.button(button);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if r.clicked() {
                    act = Some(what);
                }
            }
        });
    }
    if c.sign_ins.is_empty() {
        ui.weak("Not signed in anywhere.");
    }
    if ui.button("Sign In…").clicked() {
        act = Some(About::SignIn(None));
    }
    act
}

/// The page of a connection beside the tree. Returns what was pressed.
pub(super) fn page(ui: &mut egui::Ui, labels: &mut Labels, c: &ConnectionView) -> Option<About> {
    let t = style::tokens(ui.ctx());
    let color = style::colors(ui.ctx());
    let mut act = None;
    egui::ScrollArea::vertical()
        .id_salt(("services-connection", c.id))
        .auto_shrink(false)
        .show(ui, |ui| {
            labels
                .show(ui, &c.name, color.strong)
                .widget_info(|| WidgetInfo::labeled(Role::Heading, true, &c.name));
            ui.add_space(t.spacing.s);
            let connected = matches!(
                c.state,
                ConnectionState::Connected(_) | ConnectionState::Connecting
            );
            ui.horizontal_wrapped(|ui| {
                let mut offer = |ui: &mut egui::Ui, words: &str, what| {
                    if ui.button(words).clicked() {
                        act = Some(what);
                    }
                };
                if c.access.is_none() {
                    offer(ui, "Allow Access…", About::Access);
                } else if connected {
                    offer(ui, "Disconnect", About::Disconnect);
                    offer(ui, "Test", About::Test);
                } else {
                    offer(ui, "Connect", About::Connect);
                }
                offer(ui, "Edit…", About::Edit);
                offer(ui, "Remove…", About::Remove);
            });
            ui.add_space(t.spacing.s);
            facts(ui, labels, &model::facts(c));
            if let Some(what) = sign_ins(ui, labels, c) {
                act = Some(what);
            }
            let Some(access) = &c.access else {
                return;
            };
            ui.add_space(t.spacing.m);
            labels
                .show(ui, "What Sorite may do", color.strong)
                .widget_info(|| WidgetInfo::labeled(Role::Heading, true, "What Sorite may do"));
            for class in ServiceClass::ALL {
                let (name, what) = class_words(class);
                let (held, how) = if access.classes.contains(&class) {
                    ("Allowed", color.text)
                } else {
                    ("Not allowed", color.muted)
                };
                let words = format!("{name}: {held}");
                labels
                    .show(ui, &words, how)
                    .on_hover_text(what)
                    .widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
            }
            ui.add_space(t.spacing.s);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Change…").clicked() {
                    act = Some(About::Access);
                }
                if ui.button("Take Back").clicked() {
                    act = Some(About::Withdraw);
                }
            });
        });
    act
}

impl SoriteApp {
    pub(super) fn services_about(&mut self, id: ServiceConnectionId, what: About) {
        let Some(c) = self
            .ide
            .service_connections()
            .into_iter()
            .find(|c| c.id == id)
        else {
            return;
        };
        match what {
            About::Access => self.ide.service_ask_access(id),
            About::Withdraw => self.ide.service_withdraw_access(id),
            About::Connect => self.ide.service_connect(id),
            About::Disconnect => self.ide.service_disconnect(id),
            About::Test => self.ide.service_test(id),
            About::Edit => {
                self.services.connections.form = ConnectionForm::edit(&self.ide, &c);
            }
            About::Remove => self.services.connections.removing = Some((id, c.name)),
            About::SignIn(place) => {
                self.services.connections.signing_in = SignInForm::new(&c, place.as_deref());
            }
            About::SignOut(place) => {
                self.services.view.message = self.ide.service_sign_out(id, &place).err();
                self.services.view.stale();
            }
        }
    }

    /// The dialogs about connections. One at a time.
    pub(super) fn services_connection_dialogs(&mut self, ctx: &egui::Context) {
        if self.services.connections.form.is_some() {
            self.service_form(ctx);
        } else if self.services.connections.removing.is_some() {
            self.service_removal(ctx);
        } else if self.services.connections.signing_in.is_some() {
            self.service_signing_in(ctx);
        } else if let Some(ask) = self.ide.service_access_request().cloned() {
            self.service_access(ctx, &ask);
        }
    }

    fn service_form(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.services.connections.form.take() else {
            return;
        };
        let title = if form.editing.is_some() {
            "Edit Service"
        } else {
            "Add Service"
        };
        let (mut save, mut close) = (false, false);
        let shown = components::dialog(
            ctx,
            egui::Id::unique("services-form"),
            title,
            |ui| {
                let t = style::tokens(ui.ctx());
                let c = style::colors(ui.ctx());
                if form.ways.len() > 1 {
                    ui.weak("Service");
                    let mut chosen = form.way;
                    egui::ComboBox::from_id_salt("services-form-way")
                        .selected_text(form.ways[form.way].title())
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for (i, way) in form.ways.iter().enumerate() {
                                let r = ui.add_enabled(
                                    way.refused.is_none(),
                                    egui::Button::selectable(i == form.way, way.title()),
                                );
                                if r.clicked() {
                                    chosen = i;
                                }
                                if let Some(why) = &way.refused {
                                    r.on_disabled_hover_text(why);
                                }
                            }
                        })
                        .response
                        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Service"));
                    form.choose(chosen);
                    ui.add_space(t.spacing.s);
                }
                field_name(ui, "Name", true);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut form.name)
                        .char_limit(ide_core::contracts::MAX_FILTER_TEXT)
                        .desired_width(f32::INFINITY),
                );
                r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Name"));
                if ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                for f in form.fields().to_vec() {
                    ui.add_space(t.spacing.s);
                    field_name(ui, &f.title, f.required);
                    let hint = f.hint.clone().unwrap_or_default();
                    match f.kind {
                        ConnectionFieldKind::Text => {
                            let value = form.values.entry(f.id.clone()).or_default();
                            ui.add(
                                egui::TextEdit::singleline(value)
                                    .hint_text(hint)
                                    .desired_width(f32::INFINITY),
                            )
                            .widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &f.title));
                        }
                        ConnectionFieldKind::Choice => {
                            let now = form.values.get(&f.id).cloned().unwrap_or_default();
                            let shown = f
                                .values
                                .iter()
                                .find(|v| v.id == now)
                                .map_or("Not set", |v| v.title.as_str());
                            egui::ComboBox::from_id_salt(("services-form", &f.id))
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    if !f.required
                                        && ui.selectable_label(now.is_empty(), "Not set").clicked()
                                    {
                                        form.values.remove(&f.id);
                                    }
                                    for v in &f.values {
                                        if ui.selectable_label(v.id == now, &v.title).clicked() {
                                            form.values.insert(f.id.clone(), v.id.clone());
                                        }
                                    }
                                })
                                .response
                                .widget_info(|| {
                                    WidgetInfo::labeled(Role::ComboBox, true, &f.title)
                                });
                        }
                        ConnectionFieldKind::Secret => {
                            let kept = form.kept.contains(&f.id);
                            let mut forget = form.forget.contains(&f.id);
                            let typed = form.secrets.entry(f.id.clone()).or_default();
                            ui.add_enabled(
                                !forget,
                                egui::TextEdit::singleline(typed)
                                    .password(true)
                                    .hint_text(if kept { "Unchanged" } else { hint.as_str() })
                                    .desired_width(f32::INFINITY),
                            )
                            .widget_info(|| {
                                WidgetInfo::labeled(Role::PasswordInput, !forget, &f.title)
                            });
                            if kept {
                                let words = format!("Forget the saved {}", f.title);
                                if ui.checkbox(&mut forget, words).changed() {
                                    if forget {
                                        form.forget.insert(f.id.clone());
                                        form.secrets.remove(&f.id);
                                    } else {
                                        form.forget.remove(&f.id);
                                    }
                                }
                            }
                            ui.weak("Kept in the system's credential store.");
                        }
                    }
                }
                ui.add_space(t.spacing.s);
                ui.weak("Nothing is contacted until you allow it.");
                if let Some(why) = &form.error {
                    said(ui, why, c.error);
                }
            },
            |ui| {
                if ui.button("Save").clicked() {
                    save = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            },
        );
        if save {
            let new = form.editing.is_none();
            if let Some(id) = form.save(&mut self.ide) {
                self.services.view.stale();
                if new {
                    self.services.view.choose_connection(id);
                    // The next question, while the person is at it.
                    self.ide.service_ask_access(id);
                }
                close = true;
            }
            ctx.request_repaint();
        }
        if !(close || shown.escape) {
            self.services.connections.form = Some(form);
        }
    }

    fn service_signing_in(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.services.connections.signing_in.take() else {
            return;
        };
        let (mut save, mut close) = (false, false);
        let title = format!("{}: Sign In", form.words.title);
        let shown = components::dialog(
            ctx,
            egui::Id::unique("services-sign-in"),
            &title,
            |ui| {
                let t = style::tokens(ui.ctx());
                let c = style::colors(ui.ctx());
                let words = form.words.clone();
                let mut first = None;
                field_name(ui, &words.place, true);
                let r = ui.add_enabled(
                    !form.changes,
                    egui::TextEdit::singleline(&mut form.place)
                        .hint_text(words.hint.as_deref().unwrap_or_default())
                        .desired_width(f32::INFINITY),
                );
                r.widget_info(|| WidgetInfo::labeled(Role::TextInput, !form.changes, &words.place));
                if !form.changes {
                    first = Some(r);
                }
                ui.add_space(t.spacing.s);
                field_name(ui, &words.user, true);
                let r =
                    ui.add(egui::TextEdit::singleline(&mut form.user).desired_width(f32::INFINITY));
                r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &words.user));
                let first = first.unwrap_or(r);
                if ui.memory(|m| m.focused().is_none()) {
                    first.request_focus();
                }
                ui.add_space(t.spacing.s);
                field_name(ui, &words.secret, true);
                ui.add(
                    egui::TextEdit::singleline(&mut form.secret)
                        .password(true)
                        .desired_width(f32::INFINITY),
                )
                .widget_info(|| WidgetInfo::labeled(Role::PasswordInput, true, &words.secret));
                ui.weak(
                    "Kept in the system's credential store. Nothing is contacted now: it is used \
                     when an action you agree to needs it.",
                );
                if let Some(why) = &form.error {
                    ui.add_space(t.spacing.s);
                    said(ui, why, c.error);
                }
            },
            |ui| {
                if ui.button("Save").clicked() {
                    save = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            },
        );
        if save {
            close = form.save(&mut self.ide);
            self.services.view.stale();
            ctx.request_repaint();
        }
        if !(close || shown.escape) {
            self.services.connections.signing_in = Some(form);
        }
    }

    fn service_removal(&mut self, ctx: &egui::Context) {
        let Some((id, name)) = self.services.connections.removing.clone() else {
            return;
        };
        let mut answer = None;
        let shown = components::dialog(
            ctx,
            egui::Id::unique("services-remove"),
            &format!("Remove {name} from Sorite?"),
            |ui| {
                ui.label(
                    "Its settings, saved secrets and permission are forgotten. \
                     Nothing in the service itself is touched.",
                );
            },
            |ui| {
                if ui.button("Remove").clicked() {
                    answer = Some(true);
                }
                if components::safe_button(ui, "Cancel").clicked() {
                    answer = Some(false);
                }
            },
        );
        if shown.escape {
            answer = Some(false);
        }
        if let Some(yes) = answer {
            self.services.connections.removing = None;
            if yes {
                self.ide.remove_service_connection(id);
                self.services.view.stale();
            }
            ctx.request_repaint();
        }
    }

    fn service_access(&mut self, ctx: &egui::Context, ask: &AccessAsk) {
        match ask {
            AccessAsk::Ready(request) => self.service_consent(ctx, request),
            AccessAsk::Finding {
                connection_name, ..
            } => {
                self.service_access_wait(
                    ctx,
                    connection_name,
                    "Finding out where it leads…",
                    "Cancel",
                );
            }
            AccessAsk::Failed {
                connection_name,
                reason,
            } => self.service_access_wait(ctx, connection_name, reason, "Close"),
        }
    }

    fn service_access_wait(&mut self, ctx: &egui::Context, name: &str, words: &str, close: &str) {
        let mut done = false;
        let shown = components::dialog(
            ctx,
            egui::Id::unique("services-access"),
            &format!("Allow access to {name}?"),
            |ui| {
                let c = style::colors(ui.ctx());
                said(ui, words, c.text);
            },
            |ui| done = components::safe_button(ui, close).clicked(),
        );
        if done || shown.escape {
            self.ide.service_access_decline();
            ctx.request_repaint();
        }
    }

    fn service_consent(&mut self, ctx: &egui::Context, r: &AccessRequest) {
        let ui_state = &mut self.services.connections;
        if ui_state.ticked.as_ref().is_none_or(|(id, _)| *id != r.id) {
            let mut before = r.held.clone();
            before.insert(ServiceClass::Inspect);
            before.retain(|k| r.offered.contains(k));
            ui_state.ticked = Some((r.id, before));
        }
        let Some((_, ticked)) = &mut ui_state.ticked else {
            return;
        };
        let labels = &mut self.labels;
        let mut answer = None;
        let shown = components::dialog(
            ctx,
            egui::Id::unique("services-access"),
            &format!("Allow access to {}?", r.connection_name),
            |ui| {
                let t = style::tokens(ui.ctx());
                let c = style::colors(ui.ctx());
                if let Some(why) = &r.withdrawn {
                    said(ui, why, c.warning);
                    ui.add_space(t.spacing.s);
                }
                let rows: Vec<(String, String)> = request_facts(r)
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v))
                    .collect();
                facts(ui, labels, &rows);
                ui.add_space(t.spacing.m);
                ui.label("Sorite may:");
                for class in &r.offered {
                    let (name, what) = class_words(*class);
                    let mut on = ticked.contains(class);
                    // Everything else needs looking.
                    let fixed = *class == ServiceClass::Inspect;
                    if ui
                        .add_enabled(!fixed, egui::Checkbox::new(&mut on, name))
                        .changed()
                    {
                        if on {
                            ticked.insert(*class);
                        } else {
                            ticked.remove(class);
                        }
                    }
                    ui.indent(name, |ui| ui.weak(what));
                }
                if r.endpoint.is_none() {
                    ui.add_space(t.spacing.s);
                    ui.weak(
                        "Only looking can be allowed, because Sorite cannot check \
                         that it keeps leading to the same place.",
                    );
                }
                if let Some(note) = &r.note {
                    ui.add_space(t.spacing.s);
                    ui.weak(format!("{} says:", r.service));
                    ui.add(egui::Label::new(egui::RichText::new(note).color(c.muted)).wrap());
                }
                ui.add_space(t.spacing.s);
                ui.weak("You are asked again when it leads somewhere else.");
            },
            |ui| {
                if components::granting_button(ui, "Allow", true).1 {
                    answer = Some(true);
                }
                if components::safe_button(ui, "Cancel").clicked() {
                    answer = Some(false);
                }
            },
        );
        if shown.escape {
            answer = Some(false);
        }
        let Some(yes) = answer else {
            return;
        };
        let classes = self.services.connections.ticked.take().map(|(_, c)| c);
        if yes {
            self.services.view.message = self
                .ide
                .service_allow(r.id, &classes.unwrap_or_default())
                .err();
        } else {
            self.ide.service_access_decline();
        }
        self.services.view.stale();
        ctx.request_repaint();
    }
}
