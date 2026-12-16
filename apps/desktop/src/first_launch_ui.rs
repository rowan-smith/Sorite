//! First launch (Phase 3 038, ADR 0097): shown once, after the workbench
//! accepts input, until the person finishes or skips it. It offers ordinary
//! settings (the theme, what opens on startup, the splash) through the
//! settings dialog's own model and fields, says when settings were copied
//! from an older folder, and looks for installed toolchains only when
//! asked. Nothing is downloaded or installed, and nothing is turned on that
//! reports anywhere.

use eframe::egui::{self, Key};
use ide_core::startup::FirstLaunch;
use ide_workbench::model::settings::Settings;

use super::settings_ui::{Act, field_row};
use super::{AxiomApp, Dialog};
use crate::style;

/// The first-launch dialog's state.
#[derive(Debug)]
pub(super) struct FirstLaunchUi {
    info: FirstLaunch,
    /// The offered settings, as drafts of the settings dialog's model.
    settings: Settings,
    /// Toolchain discovery was asked for.
    looked: bool,
}

/// How the dialog ended this frame.
enum End {
    Open,
    /// Not answered (Escape): shown again at the next start.
    Later,
    Done,
    Skipped,
}

impl AxiomApp {
    /// Once the workbench takes input: first launch, if it was never
    /// finished or skipped.
    pub(super) fn offer_first_launch(&mut self) {
        // Benchmarks and other unattended runs never see it.
        if self.unattended() || self.perf.workload.is_some() {
            return;
        }
        if let Some(info) = self.ide.first_launch() {
            let settings = Settings::open(&self.ide, None);
            self.offer_dialog(Dialog::FirstLaunch(Box::new(FirstLaunchUi {
                info,
                settings,
                looked: false,
            })));
        }
    }

    /// Draw first launch; false once it is closed.
    pub(super) fn first_launch_dialog(
        &mut self,
        ctx: &egui::Context,
        f: &mut FirstLaunchUi,
    ) -> bool {
        let sp = style::spacing(ctx);
        let width = style::sizes(ctx).dialog_wide;
        // In the core's order. The dialog's own fields (the theme) name
        // their key in camel case (`appearance.colorTheme`).
        let all = f.settings.fields(&self.ide);
        let fields: Vec<_> = f
            .info
            .settings
            .iter()
            .filter_map(|key| all.iter().find(|field| same_key(field.id, key)).cloned())
            .collect();
        let toolchains = f.looked.then(|| self.ide.first_launch_toolchains());
        let mut acts = Vec::new();
        let mut end = End::Open;
        let mut look = false;
        egui::Modal::new(egui::Id::unique("first-launch")).show(ctx, |ui| {
            ui.set_width(width);
            ui.vertical_centered(|ui| {
                let side = style::sizes(ui.ctx()).toolbar;
                let (mark, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
                crate::icons::paint_mark(ui.painter(), mark);
                ui.heading("Welcome to Sorite");
                ui.label(egui::RichText::new(ide_workbench::model::icons::TAGLINE).weak());
            });
            ui.add_space(sp.m);
            if let Some(m) = &f.info.migrated {
                let files = if m.files == 1 { "file" } else { "files" };
                ui.label(format!(
                    "Your settings were copied from {} ({} {files}). The old folder was left as it was.",
                    m.from.display(),
                    m.files
                ));
                ui.add_space(sp.s);
            }
            ui.label("A few choices to start with. They are ordinary settings: change them any time in Settings.");
            ui.add_space(sp.s);
            for field in &fields {
                field_row(ui, field, &mut acts);
            }
            for e in &f.settings.errors {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.add_space(sp.m);
            ui.label(egui::RichText::new("Toolchains").strong());
            match &toolchains {
                None => {
                    ui.label("Sorite can look for compilers, runtimes and build tools already installed. It only looks: nothing is downloaded or installed.");
                    if ui.button("Look for Installed Toolchains").clicked() {
                        look = true;
                    }
                }
                Some(t) if t.discovering && t.found.is_empty() => {
                    ui.weak("Looking…");
                }
                Some(t) => {
                    for (ecosystem, tools) in &t.found {
                        ui.label(format!("{ecosystem}: {}", tools.join(", ")));
                    }
                    if !t.missing.is_empty() {
                        ui.weak(format!("Not found: {}", t.missing.join(", ")));
                    }
                    if t.discovering {
                        ui.weak("Still looking…");
                    }
                    ui.weak("Settings → Languages and Frameworks shows each toolchain and lets you choose one.");
                }
            }
            ui.add_space(sp.m);
            ui.horizontal(|ui| {
                if ui.button("Done").clicked() {
                    end = End::Done;
                }
                if crate::components::safe_button(ui, "Skip").clicked() {
                    end = End::Skipped;
                }
            });
        });
        for act in acts {
            if let Act::Set(id, value) = act {
                f.settings.set(&mut self.ide, id, value);
            }
        }
        if look {
            self.ide.first_launch_detect_toolchains();
            f.looked = true;
        }
        if f.looked && self.ide.first_launch_toolchains().discovering {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        if matches!(end, End::Open) && ctx.input(|i| i.key_pressed(Key::Escape)) {
            end = End::Later;
        }
        let skipped = match end {
            End::Open => return true,
            End::Later => {
                f.settings.cancel(&mut self.ide);
                return false;
            }
            // A value the core refused stays in the dialog with its reason.
            End::Done if !f.settings.apply(&mut self.ide) => return true,
            End::Done => false,
            End::Skipped => {
                f.settings.cancel(&mut self.ide);
                true
            }
        };
        if let Err(err) = self.ide.finish_first_launch(skipped) {
            self.notify(ide_core::Notice::Warning(format!(
                "First launch could not be recorded, so it will show again: {err}"
            )));
        }
        false
    }
}

/// `appearance.colorTheme` and `appearance.color_theme` name one setting.
fn same_key(a: &str, b: &str) -> bool {
    let plain = |k: &str| k.replace('_', "").to_ascii_lowercase();
    plain(a) == plain(b)
}
