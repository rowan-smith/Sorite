//! Forgetting the controls that are gone (P4H-014).
//!
//! egui keeps the id and place of every control that could ever take the
//! keyboard, to find the next one when an arrow key moves the focus, and
//! drops the old ones only then. An editor and its tab have ids of their
//! own for each document, so every opened file left six entries behind for
//! as long as the program ran: about 5 MiB in a day of opening files.

use eframe::egui::{Context, Id, Ui, ViewportId, plugin::Plugin};

/// Tells egui, after each pass, which controls were not drawn any more.
#[derive(Default)]
struct ForgetGone {
    /// Gone, but still holding the keyboard. egui takes it away at the end
    /// of the pass, unless it was given in this very pass.
    focused: Vec<(ViewportId, Id)>,
}

pub fn install(ctx: &Context) {
    ctx.add_plugin(ForgetGone::default());
}

impl Plugin for ForgetGone {
    fn debug_name(&self) -> &'static str {
        "forget gone controls"
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let here = ctx.viewport_id();
        let mut gone: Vec<Id> = ctx.viewport(|v| {
            let now = &v.this_pass.widgets;
            v.prev_pass
                .widgets
                .layers()
                .flat_map(|(_, widgets)| widgets)
                .filter(|w| w.sense.is_focusable() && !now.contains(w.id))
                .map(|w| w.id)
                .collect()
        });
        if !self.focused.is_empty() {
            ctx.viewport(|v| {
                self.focused.retain(|&(viewport, id)| {
                    if viewport == here && !v.this_pass.widgets.contains(id) {
                        gone.push(id);
                    }
                    viewport != here
                });
            });
        }
        if gone.is_empty() {
            return;
        }
        ctx.memory_mut(|memory| {
            for id in gone {
                if memory.has_focus(id) {
                    self.focused.push((here, id));
                } else {
                    memory.ignore_focus(id);
                }
            }
        });
    }
}
