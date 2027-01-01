//! Font Inspector (P4E-038): which files it opens, and its command.
//! Reading is the extension's (`ide-fonts`) and goes through
//! [`crate::artifacts`] like any other inspected file; drawing is the
//! frontend's.

use std::path::Path;
use std::sync::Arc;

use ide_artifacts::Registration;

use crate::Ide;
use crate::commands::{CommandContext, CommandDescriptor, CommandSource};
use crate::contracts::{ExtensionId, Origin};

pub const EXTENSION: &str = "sorite.font-inspector";
/// Show what is selected in the editor as the sample text of a font.
pub const SELECTION: &str = "sorite.font-inspector.show-selection";
const COMMAND_OWNER: &str = "font-inspector";

const OPENS: [&str; 6] = ["ttf", "otf", "ttc", "otc", "woff", "woff2"];

fn commands() -> [CommandDescriptor; 1] {
    [CommandDescriptor::frontend(
        COMMAND_OWNER,
        SELECTION,
        "Show Selection in Font",
        "View",
        &[CommandContext::Editor],
    )]
}

/// The inspector that the extension registers.
pub(crate) fn inspector() -> Option<Registration> {
    Some(Registration {
        provider: Arc::new(ide_fonts::FontProvider),
        origin: Origin::Extension {
            id: ExtensionId::parse(EXTENSION).ok()?,
        },
    })
}

impl Ide {
    /// Register the command while the extension is on.
    pub(crate) fn font_files_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.font_files {
            return;
        }
        if want {
            for err in self.register_commands(commands()) {
                debug_assert!(false, "Font Inspector command: {err}");
            }
        } else {
            for command in commands() {
                let owner = CommandSource::Frontend(COMMAND_OWNER.into());
                self.unregister_command(&command.id, &owner);
            }
        }
        self.font_files = want;
    }

    /// Whether opening `path` shows a font: the extension is on, the name is
    /// that of a font, and the file lies in an open folder.
    pub fn opens_as_font(&self, path: &Path) -> bool {
        self.font_files
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| OPENS.iter().any(|o| e.eq_ignore_ascii_case(o)))
            && self.owner_root_respelled(path).is_some()
    }
}
