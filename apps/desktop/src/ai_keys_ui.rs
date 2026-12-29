//! Settings, AI Assistance: where the key of each model provider is. A key
//! is typed and never shown, and can move from an environment variable into
//! the credential store (P4H-013).

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Ide;
use ide_core::ai_models::{AiKey, AiKeyPlace};

use super::settings_ui::Act;
use crate::style;

/// What a button of this section asks for.
pub(super) enum KeyAct {
    Move(String),
    Type(String),
    Save(String),
    Remove(String),
    Leave,
}

/// The provider whose key is being typed, and the key. It is gone when the
/// dialog closes.
#[derive(Default)]
pub(super) struct Typed {
    provider: Option<String>,
    key: String,
}

impl Typed {
    /// Do what `act` asks; what the core refuses is returned.
    pub(super) fn act(&mut self, ide: &mut Ide, act: KeyAct) -> Result<(), String> {
        match act {
            KeyAct::Move(provider) => ide.move_ai_key_to_store(&provider),
            KeyAct::Remove(provider) => ide.set_ai_key(&provider, None),
            KeyAct::Type(provider) => {
                *self = Self {
                    provider: Some(provider),
                    key: String::new(),
                };
                Ok(())
            }
            KeyAct::Save(provider) => {
                let key = std::mem::take(self).key;
                ide.set_ai_key(&provider, Some(key.trim().to_owned()))
            }
            KeyAct::Leave => {
                *self = Self::default();
                Ok(())
            }
        }
    }
}

/// What is said about a provider's key.
fn place_text(place: &AiKeyPlace) -> String {
    match place {
        AiKeyPlace::None => "Needs no key.".into(),
        AiKeyPlace::Store { saved: true } => "Its key is in the credential store.".into(),
        AiKeyPlace::Store { saved: false } => {
            "Its key belongs in the credential store. None is saved.".into()
        }
        AiKeyPlace::Variable {
            name, moving: true, ..
        } => {
            format!("Its key is being copied from {name} into the credential store.")
        }
        AiKeyPlace::Variable {
            name, set: true, ..
        } => {
            format!("Its key is in the environment variable {name}.")
        }
        AiKeyPlace::Variable { name, .. } => {
            format!("Its key belongs in the environment variable {name}, which is not set.")
        }
    }
}

pub(super) fn section(
    ui: &mut egui::Ui,
    keys: &[AiKey],
    problem: Option<&str>,
    typed: &mut Typed,
    acts: &mut Vec<Act>,
) {
    if keys.is_empty() {
        return;
    }
    let spacing = style::spacing(ui.ctx());
    ui.add_space(spacing.m);
    ui.strong("API keys");
    ui.weak(
        "Sorite sends a key only to its provider. No task, tool or debugger gets it from Sorite.",
    );
    if let Some(problem) = problem {
        ui.colored_label(style::colors(ui.ctx()).error, problem);
    }
    for AiKey { provider, place } in keys {
        ui.push_id(provider, |ui| {
            ui.add_space(spacing.s);
            ui.label(provider);
            ui.weak(place_text(place));
            if typed.provider.as_ref() == Some(provider) {
                field(ui, provider, typed, acts);
                return;
            }
            ui.horizontal(|ui| {
                let mut button = |text: &str, act: KeyAct| {
                    let r = ui.button(text);
                    let name = format!("{text} {provider}");
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                    if r.clicked() {
                        acts.push(Act::Key(act));
                    }
                };
                match place {
                    AiKeyPlace::Store { saved } => {
                        button("Set Key…", KeyAct::Type(provider.clone()));
                        if *saved {
                            button("Remove Key", KeyAct::Remove(provider.clone()));
                        }
                    }
                    AiKeyPlace::Variable {
                        set: true,
                        moving: false,
                        ..
                    } => button("Move to Credential Store", KeyAct::Move(provider.clone())),
                    AiKeyPlace::Variable { .. } | AiKeyPlace::None => {}
                }
            });
            if let AiKeyPlace::Variable { name, set: true, .. } = place {
                ui.weak(format!(
                    "Other programs you start can read {name}. After moving the key, take it out of your environment yourself."
                ));
            }
        });
    }
}

/// The key of `provider`, being typed.
fn field(ui: &mut egui::Ui, provider: &str, typed: &mut Typed, acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut typed.key)
                .id_salt("key")
                .password(true)
                .desired_width(style::sizes(ui.ctx()).field),
        );
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "API key"));
        if typed.key.is_empty() && !r.has_focus() {
            r.request_focus();
        }
        let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ready = !typed.key.trim().is_empty();
        let save = ui.add_enabled(ready, egui::Button::new("Save Key"));
        if ready && (entered || save.clicked()) {
            acts.push(Act::Key(KeyAct::Save(provider.to_owned())));
        }
        if ui.button("Don't Save").clicked() {
            acts.push(Act::Key(KeyAct::Leave));
        }
    });
}
