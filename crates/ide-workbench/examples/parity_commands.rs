//! Prints the core's built-in command table as Markdown rows for the native
//! frontend parity list (docs/docs/roadmap/native-frontend-validation.md).
//! Run by `tools/native-frontend/parity_list.py`; the WebView workbench
//! shows exactly these commands, so the list is generated, not typed.

use ide_core::commands::{CommandPermission, CommandRegistry};

fn main() {
    let registry = CommandRegistry::with_builtins();
    for c in registry.iter() {
        let when: Vec<String> = c.meta.when.iter().map(|w| format!("{w:?}")).collect();
        let menus: Vec<String> = c.meta.menus.iter().map(|m| format!("{m:?}")).collect();
        let trust = if c.meta.permission == CommandPermission::Trusted {
            "yes"
        } else {
            ""
        };
        println!(
            "| `{}` | {} | {} | {} | {} | {} | {} |",
            c.id,
            c.title.replace('|', "\\|"),
            c.meta.category,
            c.meta.default_shortcut.as_deref().unwrap_or(""),
            menus.join(", "),
            when.join(", "),
            trust,
        );
    }
}
