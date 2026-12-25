//! The one command path of the native workbench. Palette, menus, context
//! menus, toolbar and keys all list commands from the core's registry
//! (PF-007) and run them through [`run`]; the core checks workspace, trust
//! and editor itself and carries out what it owns. A port of the WebView
//! workbench's `commandModel.ts` and the palette filter.

use ide_core::commands::{
    CommandContext, CommandDescriptor, CommandRegistry, CommandState, MenuLocation,
};
use ide_core::documents::DocumentId;
use ide_core::{CommandOutcome, Ide};

/// The frontend name the native workbench registers its own commands
/// under (`CommandSource::Frontend`).
pub const FRONTEND: &str = "native";

/// What the workbench knows about where a command is invoked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scene {
    pub workspace: bool,
    pub editor: bool,
    pub selection: bool,
    pub explorer_file: bool,
    pub explorer_folder: bool,
}

/// The contexts the workbench can judge. Trust is the core's: a command
/// that needs it stays enabled here and the core refuses it with a reason.
pub fn holds(context: CommandContext, scene: &Scene) -> bool {
    match context {
        CommandContext::Workspace => scene.workspace,
        CommandContext::Trusted => true,
        CommandContext::Editor => scene.editor,
        CommandContext::Selection => scene.selection,
        CommandContext::ExplorerFile => scene.explorer_file,
        CommandContext::ExplorerFolder => scene.explorer_folder,
    }
}

pub fn enabled_in(command: &CommandDescriptor, scene: &Scene) -> bool {
    command.meta.when.iter().all(|c| holds(*c, scene))
}

/// Commands a surface lists, in registry order.
pub fn listed_in<'a>(
    commands: impl IntoIterator<Item = &'a CommandDescriptor>,
    menu: MenuLocation,
) -> Vec<&'a CommandDescriptor> {
    commands
        .into_iter()
        .filter(|c| c.meta.menus.contains(&menu))
        .collect()
}

/// The palette's filter: every word, in any order, in the title or id.
pub fn filter<'a>(
    commands: impl IntoIterator<Item = &'a CommandDescriptor>,
    query: &str,
) -> Vec<&'a CommandDescriptor> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    commands
        .into_iter()
        .filter(|c| {
            let text = format!("{} {}", c.title, c.id).to_lowercase();
            words.iter().all(|w| text.contains(w))
        })
        .collect()
}

/// What the core is told about the invocation: only where it came from.
/// Workspace, trust and the active editor are the core's own facts.
pub fn invocation_of(scene: &Scene) -> CommandState {
    CommandState {
        selection: scene.selection,
        explorer_file: scene.explorer_file,
        explorer_folder: scene.explorer_folder,
        ..CommandState::default()
    }
}

/// Where a run came from, for counters and focus return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Palette,
    MainMenu,
    ContextMenu,
    Toolbar,
    Key,
}

/// The outcome of [`run`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    /// The core did it.
    Done,
    /// A frontend command: the workbench carries it out (views, dialogs).
    Frontend(String),
    /// Refused, with the core's reason for a notice.
    Refused(String),
}

/// The one run path every surface uses.
pub fn run(ide: &mut Ide, id: &str, active: Option<DocumentId>, scene: &Scene) -> Ran {
    match ide.execute_command_in(id, active, invocation_of(scene)) {
        Ok(CommandOutcome::Done) => Ran::Done,
        Ok(CommandOutcome::NotHandledByCore) => Ran::Frontend(id.into()),
        Err(reason) => Ran::Refused(reason),
    }
}

/// Labelled entries of one surface, with enablement, for a menu.
pub fn entries(registry: &CommandRegistry, menu: MenuLocation, scene: &Scene) -> Vec<Entry> {
    listed_in(registry.iter(), menu)
        .into_iter()
        .map(|c| Entry {
            id: c.id.clone(),
            label: c.title.clone(),
            shortcut: c.shortcut.clone(),
            enabled: enabled_in(c, scene),
        })
        .collect()
}

/// Commands a manifest names that neither the core nor this window has
/// (`sorite --check-extension`): the rows and items still show, without
/// them.
pub fn unknown_commands(m: &ide_core::extensions::Manifest) -> Vec<String> {
    let core = CommandRegistry::with_builtins();
    let shell = super::shell::SHELL_COMMANDS;
    ide_core::extension_surfaces::named_commands(m)
        .into_iter()
        .filter(|(_, id)| core.get(id).is_none() && !shell.iter().any(|(s, ..)| s == id))
        .map(|(what, id)| format!("{what}: there is no command `{id}`, so it is not offered"))
        .collect()
}

/// Commands extensions contribute to `menu` (the toolbar, the Explorer's
/// and a tab's context menus), as the WebView workbench adds them after
/// its own entries; enabled by the surface's `scene` (NF-022).
pub fn contributed<'a>(
    commands: impl IntoIterator<Item = &'a CommandDescriptor>,
    menu: MenuLocation,
    scene: &Scene,
) -> Vec<Entry> {
    listed_in(commands, menu)
        .into_iter()
        .filter(|c| matches!(c.source, ide_core::commands::CommandSource::Extension(_)))
        .map(|c| Entry {
            id: c.id.clone(),
            label: c.title.clone(),
            shortcut: c.shortcut.clone(),
            enabled: enabled_in(c, scene),
        })
        .collect()
}

/// A context menu the core's registry lists at `location` (Phase 3 035:
/// tabs, Explorer entries, recent projects): its commands, extensions'
/// among them, in the core's groups and group order, without `skip` (the
/// entries a surface draws itself); enabled by the surface's `scene`.
pub fn registry_entries(
    ide: &Ide,
    location: MenuLocation,
    scene: &Scene,
    skip: &[&str],
) -> Vec<Vec<Entry>> {
    // Every context holds: the order and groups, not availability (the
    // scene judges that, as for every other menu).
    let every = CommandState {
        workspace: true,
        trusted: true,
        editor: true,
        selection: true,
        explorer_file: true,
        explorer_folder: true,
    };
    let mut out: Vec<Vec<Entry>> = Vec::new();
    let mut group: Option<String> = None;
    for item in ide.commands().context_menu(location, &every) {
        if skip.contains(&item.id.as_str()) {
            continue;
        }
        let Some(command) = ide.commands().get(&item.id) else {
            continue;
        };
        if group.as_deref() != Some(item.group.as_str()) || out.is_empty() {
            out.push(Vec::new());
            group = Some(item.group.clone());
        }
        if let Some(last) = out.last_mut() {
            last.push(Entry {
                id: item.id,
                label: item.title,
                shortcut: item.shortcut,
                enabled: enabled_in(command, scene),
            });
        }
    }
    out
}

/// Whether an extension registered `id` (its menu entries run through
/// the contributed path, not the native shell's own).
pub fn is_extension(ide: &Ide, id: &str) -> bool {
    ide.commands()
        .get(id)
        .is_some_and(|c| matches!(c.source, ide_core::commands::CommandSource::Extension(_)))
}

/// One listed command, as a menu shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub label: String,
    pub shortcut: Option<String>,
    pub enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::commands::{CommandHandler, CommandMeta, CommandPermission, CommandSource};

    fn command(
        id: &str,
        title: &str,
        when: &[CommandContext],
        menus: &[MenuLocation],
    ) -> CommandDescriptor {
        CommandDescriptor {
            id: id.into(),
            title: title.into(),
            shortcut: None,
            source: CommandSource::Extension("acme".into()),
            handler: CommandHandler::Frontend,
            meta: CommandMeta {
                when: when.to_vec(),
                menus: menus.to_vec(),
                ..CommandMeta::default()
            },
        }
    }

    fn scene() -> Scene {
        Scene {
            workspace: true,
            editor: true,
            ..Scene::default()
        }
    }

    fn ids(list: Vec<&CommandDescriptor>) -> Vec<&str> {
        list.iter().map(|c| c.id.as_str()).collect()
    }

    fn pair() -> [CommandDescriptor; 2] {
        let wrap = command(
            "ext.wrap",
            "Wrap Selection",
            &[CommandContext::Editor, CommandContext::Selection],
            &[MenuLocation::Palette, MenuLocation::EditorContext],
        );
        let mut stat = command(
            "ext.stat",
            "Show Size",
            &[CommandContext::ExplorerFile, CommandContext::Trusted],
            &[MenuLocation::ExplorerContext],
        );
        stat.meta.permission = CommandPermission::Trusted;
        [wrap, stat]
    }

    #[test]
    fn surfaces_add_only_extensions_commands_enabled_by_their_scene() {
        let [wrap, stat] = pair();
        let mut own = command(
            "file.reveal",
            "Reveal",
            &[],
            &[MenuLocation::ExplorerContext],
        );
        own.source = CommandSource::BuiltIn;
        let all = [wrap, stat, own];
        let folder = Scene {
            explorer_folder: true,
            ..scene()
        };
        let got = contributed(&all, MenuLocation::ExplorerContext, &folder);
        assert_eq!(got.len(), 1, "built-in entries are the surface's own");
        assert_eq!((got[0].id.as_str(), got[0].enabled), ("ext.stat", false));
        let file = Scene {
            explorer_file: true,
            ..scene()
        };
        assert!(contributed(&all, MenuLocation::ExplorerContext, &file)[0].enabled);
        assert!(contributed(&all, MenuLocation::TabContext, &file).is_empty());
    }

    #[test]
    fn lists_a_command_only_where_its_manifest_places_it() {
        let c = pair();
        assert_eq!(
            ids(listed_in(&c, MenuLocation::EditorContext)),
            ["ext.wrap"]
        );
        assert_eq!(ids(listed_in(&c, MenuLocation::Palette)), ["ext.wrap"]);
        assert_eq!(
            ids(listed_in(&c, MenuLocation::ExplorerContext)),
            ["ext.stat"]
        );
        assert!(listed_in(&c, MenuLocation::TabContext).is_empty());
    }

    #[test]
    fn needs_every_context_it_declares() {
        let [wrap, stat] = pair();
        assert!(!enabled_in(&wrap, &scene()));
        let selected = Scene {
            selection: true,
            ..scene()
        };
        assert!(enabled_in(&wrap, &selected));
        assert!(!enabled_in(
            &wrap,
            &Scene {
                editor: false,
                ..selected
            }
        ));
        assert!(!enabled_in(
            &stat,
            &Scene {
                explorer_folder: true,
                ..scene()
            }
        ));
    }

    #[test]
    fn leaves_trust_to_the_core_which_refuses_with_a_reason() {
        let [_, stat] = pair();
        assert!(enabled_in(
            &stat,
            &Scene {
                explorer_file: true,
                ..scene()
            }
        ));
    }

    #[test]
    fn tells_the_core_only_where_it_was_invoked_from() {
        let state = invocation_of(&Scene {
            selection: true,
            explorer_file: true,
            ..scene()
        });
        assert_eq!(
            state,
            CommandState {
                selection: true,
                explorer_file: true,
                ..CommandState::default()
            }
        );
    }

    #[test]
    fn the_palette_needs_every_word_in_any_order_in_the_title_or_id() {
        let c = [
            command("file.save", "Save", &[], &[]),
            command("file.saveAs", "Save As…", &[], &[]),
            command(
                "language.restartServers",
                "Restart Language Servers",
                &[],
                &[],
            ),
        ];
        assert_eq!(filter(&c, "  ").len(), 3);
        assert_eq!(ids(filter(&c, "save")), ["file.save", "file.saveAs"]);
        assert_eq!(ids(filter(&c, "as save")), ["file.saveAs"]);
        assert_eq!(
            ids(filter(&c, "servers LANGUAGE")),
            ["language.restartServers"]
        );
        assert_eq!(ids(filter(&c, "file.saveas")), ["file.saveAs"]);
        assert!(filter(&c, "save language").is_empty());
    }

    #[test]
    fn built_in_entries_come_from_the_core_registry() {
        let registry = CommandRegistry::with_builtins();
        let palette = entries(&registry, MenuLocation::Palette, &Scene::default());
        assert!(!palette.is_empty());
        let save = palette.iter().find(|e| e.id == "file.save");
        assert!(save.is_some_and(|e| !e.enabled), "no editor, so no save");
    }
}
