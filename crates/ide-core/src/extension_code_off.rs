//! What the rest of the core asks about extensions with code of their own,
//! in a build that has no way to run any: every product build. The same
//! names with code behind them are in `extension_modules.rs`.

use super::Ide;
use crate::extension_diagnostics::ExtensionCode;

impl Ide {
    pub(crate) fn end_outdated_modules(&mut self) {}

    /// Calls of `extension` that have no answer yet, with their names.
    pub(crate) fn module_calls(&self, _extension: &str) -> Vec<(u64, String)> {
        Vec::new()
    }

    /// Whether anything of its code is still there.
    pub(crate) fn module_live(&self, _extension: &str) -> bool {
        false
    }

    pub(crate) fn module_code(&self, _extension: &str) -> Option<ExtensionCode> {
        None
    }

    pub(crate) fn module_supervisor(&self) -> Option<ide_process::Supervisor> {
        None
    }

    pub(crate) fn call_module_command(
        &mut self,
        _extension: &str,
        _name: &str,
        _active: Option<crate::documents::DocumentId>,
    ) -> Result<(), String> {
        Err("This Sorite does not run code of extensions".into())
    }
}
