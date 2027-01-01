//! PF-007: the command handler registry. The full command list (ids,
//! titles, metadata, who carries each out) is a snapshot taken before the
//! registry replaced the session's `match`; a synthetic second registrant
//! registers, runs, is denied and is removed through the public path.

use std::fs;
use std::path::Path;

use ide_core::config::ConfigPaths;
use ide_core::{CommandOutcome, Ide, IdeOptions};

fn ide() -> (tempfile::TempDir, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    (dir, ide)
}

/// What the core does with `id` for the user with no document: done, a
/// frontend's job, or refused with a reason.
fn probe(ide: &mut Ide, id: &str) -> String {
    match ide.execute_command(id, None) {
        Ok(CommandOutcome::Done) => "core".into(),
        Ok(CommandOutcome::NotHandledByCore) => "frontend".into(),
        Err(why) => format!("refused({why})"),
    }
}

/// One line per command: everything a palette, menu or key binding shows,
/// and what the core does with it with no folder open and then in a
/// restricted folder.
fn snapshot() -> String {
    let (dir, mut bare) = ide();
    let root = dir.path().join("ws");
    fs::create_dir_all(&root).unwrap();
    let (dir2, mut opened) = ide();
    opened.open_workspace(&root).unwrap();
    let ids: Vec<String> = bare.commands().iter().map(|c| c.id.clone()).collect();
    let mut out = String::new();
    for id in ids {
        let c = bare.commands().get(&id).unwrap().clone();
        // Reasons may name the configuration folder: not part of the
        // snapshot (nor its separators).
        let tmp = |text: String, dir: &Path| {
            text.replace(&dir.display().to_string(), "<tmp>")
                .replace('\\', "/")
        };
        let without = tmp(probe(&mut bare, &id), dir.path());
        // Trust is the command that changes the probe's own state.
        let within = if id.starts_with("workspace.") {
            "-".into()
        } else {
            tmp(probe(&mut opened, &id), dir2.path())
        };
        out.push_str(&format!(
            "{id} | {} | {} | {} | {:?} | {:?} | {:?} | {:?} | {:?} | {:?} | {without} | {within}\n",
            c.title,
            c.meta.category,
            c.meta.group,
            c.meta.icon,
            c.meta.default_shortcut,
            c.meta.when,
            c.meta.menus,
            c.meta.permission,
            c.meta.capabilities,
        ));
    }
    out
}

#[test]
fn the_command_list_is_unchanged() {
    let got = snapshot();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/commands.txt");
    if std::env::var_os("UPDATE_COMMANDS").is_some() {
        fs::write(&path, &got).unwrap();
    }
    let want = fs::read_to_string(&path).unwrap();
    assert_eq!(
        got, want,
        "rerun with UPDATE_COMMANDS=1 only for an intended change"
    );
}

// ---- registration and dispatch ----------------------------------------------

use ide_core::access::{CallContext, Caller, CancelToken, Deadline};
use ide_core::commands::{
    CommandAction, CommandContext, CommandDescriptor, CommandHandler, CommandMeta,
    CommandPermission, CommandSource, CommandState, MenuLocation, RegisterError, ids,
};
use ide_core::invalidations::{Invalidation, RegistryKind};

const SYNTHETIC: &str = "test.synthetic";

fn opened() -> (tempfile::TempDir, Ide, ide_core::documents::DocumentId) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("a.txt"), "abc\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    let doc = ide.open_file(&root.join("a.txt")).unwrap();
    (dir, ide, doc)
}

fn declarative(id: &str, text: &str) -> CommandDescriptor {
    CommandDescriptor {
        id: format!("{SYNTHETIC}/{id}"),
        title: format!("Synthetic {id}"),
        shortcut: None,
        source: CommandSource::Extension(SYNTHETIC.into()),
        handler: CommandHandler::Declarative(CommandAction::InsertText(text.into())),
        meta: CommandMeta {
            category: "Test".into(),
            when: vec![CommandContext::Editor],
            menus: vec![MenuLocation::Palette],
            ..CommandMeta::default()
        },
    }
}

fn cx(caller: Caller) -> CallContext {
    CallContext::new(caller, CancelToken::new(), Deadline::NONE)
}

fn agent() -> Caller {
    Caller::Agent {
        run: 1,
        provider: "p".into(),
        model: "m".into(),
    }
}

fn commands_marked(ide: &mut Ide) -> bool {
    ide.take_invalidations().contains(&Invalidation::Registry {
        registry: RegistryKind::Commands,
    })
}

/// A second registrant, through the public path: registered, listed,
/// dispatched, denied (caller, enablement) and removed.
#[test]
fn a_synthetic_registrant_registers_runs_is_denied_and_is_removed() {
    let (_dir, mut ide, doc) = opened();
    ide.take_invalidations();
    let before = ide.commands().len();
    let refused = ide.register_commands([declarative("hello", "hi "), {
        CommandDescriptor::frontend(SYNTHETIC, "synthetic.panel", "Synthetic Panel", "View", &[])
    }]);
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(ide.commands().len(), before + 2);
    assert!(commands_marked(&mut ide));
    // Listed after the built-ins, frontend commands last.
    let order: Vec<&str> = ide.commands().iter().map(|c| c.id.as_str()).collect();
    assert_eq!(order[order.len() - 1], "synthetic.panel");
    assert!(
        order
            .iter()
            .position(|i| *i == "test.synthetic/hello")
            .unwrap()
            > order
                .iter()
                .position(|i| *i == ids::MANAGE_EXTENSIONS)
                .unwrap()
    );

    // Dispatched: a declarative action runs in the core.
    let id = "test.synthetic/hello";
    assert_eq!(ide.execute_command(id, Some(doc)), Ok(CommandOutcome::Done));
    assert_eq!(ide.document(doc).unwrap().text.text(), "hi abc\n");
    // A frontend command is the frontend's to carry out.
    assert_eq!(
        ide.execute_command("synthetic.panel", None),
        Ok(CommandOutcome::NotHandledByCore)
    );
    // Denied: an agent, an extension, and an agent through a first-party
    // handler (delegation only narrows).
    let ext = Caller::Extension(ide_core::access::InstallId::new(
        "local-1",
        ide_core::access::ExtensionId::parse("acme.tool").unwrap(),
    ));
    let through = cx(agent())
        .delegate(Caller::FirstParty("x"), Deadline::NONE)
        .unwrap();
    for caller in [cx(agent()), cx(ext), through] {
        let err = ide.execute_command_as(&caller, id, Some(doc)).unwrap_err();
        assert!(
            err.contains("cannot") || err.contains("holds no grant"),
            "{err}"
        );
    }
    assert_eq!(ide.document(doc).unwrap().text.text(), "hi abc\n");
    // Denied by enablement: no editor.
    let err = ide
        .execute_command_in(id, None, CommandState::default())
        .unwrap_err();
    assert!(err.contains("open an editor"), "{err}");
    let counted = ide.commands().counters()["extension test.synthetic"];
    assert_eq!(counted.registrations, 1);
    assert_eq!(counted.invocations, 5);
    assert_eq!(counted.denials, 4);
    assert_eq!(counted.failures, 0);

    // Removed: only by its origin, then unknown and marked.
    assert!(!ide.unregister_command(id, &CommandSource::Frontend(SYNTHETIC.into())));
    assert!(!ide.unregister_command(ids::SAVE, &CommandSource::BuiltIn));
    ide.take_invalidations();
    assert!(ide.unregister_command(id, &CommandSource::Extension(SYNTHETIC.into())));
    assert!(commands_marked(&mut ide));
    assert!(ide.commands().get(id).is_none());
    assert!(ide.commands().get("synthetic.panel").is_some());
    let err = ide.execute_command(id, Some(doc)).unwrap_err();
    assert!(err.contains("unknown command"), "{err}");
    assert_eq!(ide.commands().len(), before + 1);
}

/// Nothing replaces, wraps or shadows a registered command; every origin
/// may use only its own handler kinds; endpoints are reserved.
#[test]
fn duplicates_shadowing_and_foreign_handler_kinds_are_refused() {
    let (_dir, mut ide, _doc) = opened();
    let save_before = ide.commands().get(ids::SAVE).unwrap().clone();
    // An extension naming a built-in id (or outside its namespace).
    let mut shadow = declarative("x", "");
    shadow.id = ids::SAVE.into();
    let mut foreign = declarative("x", "");
    foreign.id = "other.ext/x".into();
    // A frontend registering a built-in id.
    let frontend_shadow = CommandDescriptor::frontend("web", ids::SAVE, "Save", "File", &[]);
    // An extension asking for a native or frontend handler, an endpoint.
    let mut ext_frontend = declarative("frontend", "");
    ext_frontend.handler = CommandHandler::Frontend;
    let mut endpoint = declarative("endpoint", "");
    endpoint.handler = CommandHandler::Endpoint;
    let mut privileged = CommandDescriptor::frontend("web", "web.run", "Run", "Run", &[]);
    privileged.meta.permission = CommandPermission::Trusted;
    let mut builtin_endpoint = declarative("e", "");
    builtin_endpoint.source = CommandSource::BuiltIn;
    builtin_endpoint.handler = CommandHandler::Endpoint;
    let refused = ide.register_commands([
        shadow,
        foreign,
        frontend_shadow,
        ext_frontend,
        endpoint,
        privileged,
        builtin_endpoint,
        declarative("ok", "1"),
        declarative("ok", "2"),
    ]);
    assert_eq!(refused.len(), 8, "{refused:?}");
    assert!(
        matches!(&refused[0], RegisterError::InvalidId { .. }),
        "{:?}",
        refused[0]
    );
    assert!(matches!(&refused[1], RegisterError::InvalidId { .. }));
    assert!(matches!(
        &refused[2],
        RegisterError::Duplicate { existing, new, .. }
            if existing == "built-in" && new == "frontend web"
    ));
    assert!(matches!(
        &refused[3],
        RegisterError::HandlerNotAllowed {
            kind: "frontend",
            ..
        }
    ));
    assert!(matches!(
        &refused[4],
        RegisterError::HandlerNotAllowed {
            kind: "endpoint",
            ..
        }
    ));
    assert!(matches!(
        &refused[5],
        RegisterError::PrivilegedFrontend { .. }
    ));
    assert!(matches!(
        &refused[6],
        RegisterError::HandlerNotAllowed {
            kind: "endpoint",
            ..
        }
    ));
    // The repeated id names both origins and keeps the first.
    assert!(
        refused[7].to_string().contains("extension test.synthetic"),
        "{}",
        refused[7]
    );
    assert_eq!(ide.commands().get(ids::SAVE).unwrap(), &save_before);
    assert_eq!(
        ide.commands().get("test.synthetic/ok").unwrap().handler,
        CommandHandler::Declarative(CommandAction::InsertText("1".into()))
    );
}

/// Each kind dispatches the way it says, and a command started by
/// another keeps the originator's restrictions.
#[test]
fn every_handler_kind_dispatches_and_keeps_the_callers_restrictions() {
    let (_dir, mut ide, doc) = opened();
    let kinds: Vec<(String, &'static str)> = ide
        .commands()
        .iter()
        .map(|c| (c.id.clone(), c.handler.kind()))
        .collect();
    assert!(kinds.iter().any(|(_, k)| *k == "native"));
    assert!(kinds.iter().any(|(_, k)| *k == "frontend"));
    assert!(
        kinds.iter().any(|(_, k)| *k == "declarative"),
        "bundled extension"
    );
    assert!(!kinds.iter().any(|(_, k)| *k == "endpoint"));
    // Native: runs in the core.
    ide.edit(doc, ide_core::text::EditCommand::Insert("x".into()));
    assert_eq!(
        ide.execute_command(ids::UNDO, Some(doc)),
        Ok(CommandOutcome::Done)
    );
    assert_eq!(ide.document(doc).unwrap().text.text(), "abc\n");
    // A trusted frontend command is never privileged; its trusted folder
    // stays a precondition.
    assert_eq!(
        ide.command_class(ids::BUILD_TASK),
        Some(ide_core::access::AccessClass::Command)
    );
    let err = ide.execute_command(ids::BUILD_TASK, Some(doc)).unwrap_err();
    assert!(err.contains("restricted"), "{err}");
    ide.set_workspace_trust(true).unwrap();
    assert_eq!(
        ide.execute_command(ids::BUILD_TASK, Some(doc)),
        Ok(CommandOutcome::NotHandledByCore)
    );
    // Every kind, for an agent through a first-party handler: refused.
    for (id, kind) in &kinds {
        let chain = cx(agent())
            .delegate(Caller::FirstParty("commands"), Deadline::NONE)
            .unwrap();
        let err = ide.execute_command_as(&chain, id, Some(doc)).unwrap_err();
        assert!(err.contains("cannot run commands"), "{id} ({kind}): {err}");
    }
    // A handler that fails is counted as a failure, not a denial.
    let err = ide.execute_command(ids::SAVE, None).unwrap_err();
    assert!(err.contains("open a document"), "{err}");
    let builtin = ide.commands().counters()["built-in"];
    assert!(builtin.registrations > 80);
    // Each origin counts its own.
    let own = ide.commands().iter();
    let own = own.filter(|c| c.source == CommandSource::BuiltIn).count();
    assert!(own > 80 && builtin.denials >= own as u64);
    assert_eq!(builtin.failures, 1);
}

// ---- key bindings (NF-R6) -----------------------------------------------------

fn chord(text: &str) -> String {
    ide_core::keybindings::KeyChord::parse(text)
        .unwrap()
        .to_string()
}

fn key_of(ide: &Ide, command: &str) -> Option<String> {
    ide.keymap().chord_for(command).map(ToString::to_string)
}

#[test]
fn frontend_defaults_give_way_to_built_ins_and_the_persons_keys_persist() {
    let (dir, mut ide, _doc) = opened();
    let refused = ide.register_commands([
        CommandDescriptor::frontend("native", "native.run", "Run", "Run", &[])
            .with_default_shortcut("Ctrl+F7"),
        // Clashes with the built-in Save: the built-in keeps it.
        CommandDescriptor::frontend("native", "native.clash", "Clash", "View", &[])
            .with_default_shortcut("Ctrl+S"),
    ]);
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(key_of(&ide, "native.run"), Some(chord("Ctrl+F7")));
    assert_eq!(
        ide.commands().get("native.run").unwrap().shortcut,
        Some(chord("Ctrl+F7")),
        "the palette shows the effective key"
    );
    assert_eq!(key_of(&ide, "native.clash"), None);
    assert_eq!(key_of(&ide, ids::SAVE), Some(chord("Ctrl+S")));

    // The person's key: validated, saved, marked.
    ide.take_invalidations();
    assert!(
        ide.set_keybinding("native.run", Some("Ctrl+Nope+"))
            .is_err()
    );
    assert!(
        ide.set_keybinding("no.such.command", Some("Alt+1"))
            .is_err()
    );
    assert!(
        ide.set_keybinding("native.run", Some(&"x".repeat(100)))
            .is_err()
    );
    ide.set_keybinding("native.run", Some("alt+1")).unwrap();
    assert!(commands_marked(&mut ide));
    assert_eq!(key_of(&ide, "native.run"), Some(chord("Alt+1")));
    // Taking a built-in's chord moves it; an empty key removes a default.
    ide.set_keybinding("native.clash", Some("Ctrl+S")).unwrap();
    assert_eq!(key_of(&ide, "native.clash"), Some(chord("Ctrl+S")));
    assert_eq!(key_of(&ide, ids::SAVE), None);
    ide.set_keybinding(ids::SAVE, Some("")).unwrap();
    assert_eq!(key_of(&ide, ids::SAVE), None);

    // Saved in the settings: a new session reads them back.
    let config = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("config");
    let mut again = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    again.register_commands([
        CommandDescriptor::frontend("native", "native.run", "Run", "Run", &[])
            .with_default_shortcut("Ctrl+F7"),
        CommandDescriptor::frontend("native", "native.clash", "Clash", "View", &[]),
    ]);
    assert_eq!(key_of(&again, "native.run"), Some(chord("Alt+1")));
    assert_eq!(key_of(&again, "native.clash"), Some(chord("Ctrl+S")));

    // Dropping the overrides brings the defaults back.
    ide.set_keybinding("native.clash", None).unwrap();
    ide.set_keybinding(ids::SAVE, None).unwrap();
    ide.set_keybinding("native.run", None).unwrap();
    assert_eq!(key_of(&ide, ids::SAVE), Some(chord("Ctrl+S")));
    assert_eq!(key_of(&ide, "native.run"), Some(chord("Ctrl+F7")));
    assert_eq!(key_of(&ide, "native.clash"), None);
    // Nothing to drop: no change.
    ide.take_invalidations();
    ide.set_keybinding("native.run", None).unwrap();
    assert!(!commands_marked(&mut ide));
}

#[test]
fn keys_of_frontend_commands_are_not_unknown_before_registration() {
    let (dir, mut ide, _doc) = opened();
    ide.register_commands([CommandDescriptor::frontend(
        "native",
        "native.run",
        "Run",
        "Run",
        &[],
    )]);
    ide.set_keybinding("native.run", Some("Alt+1")).unwrap();
    // A typo in settings.toml.
    let config = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("config");
    let settings = config.join("settings.toml");
    let text = std::fs::read_to_string(&settings).unwrap();
    std::fs::write(
        &settings,
        text.replace("[keybindings]", "[keybindings]\n\"no.such\" = \"Alt+2\""),
    )
    .unwrap();

    let unknown = |ide: &mut Ide| {
        ide.take_notices()
            .into_iter()
            .filter(|n| format!("{n:?}").contains("unknown command"))
            .count()
    };
    let mut again = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    assert_eq!(
        unknown(&mut again),
        0,
        "no warning before the frontend registers"
    );
    again.register_commands([CommandDescriptor::frontend(
        "native",
        "native.run",
        "Run",
        "Run",
        &[],
    )]);
    again.check_keybindings();
    assert_eq!(unknown(&mut again), 1, "only the typo");
    assert_eq!(key_of(&again, "native.run"), Some(chord("Alt+1")));
}

// ---- base keymaps (IntelliJ keymap, EM-010 brought forward) -------------------

const INTELLIJ: &str = "sorite.keymap-intellij/intellij";

#[test]
fn the_intellij_keymap_replaces_defaults_and_the_persons_keys_still_win() {
    let (dir, mut ide, _doc) = opened();
    assert!(
        ide.keymaps()
            .iter()
            .any(|k| k.id == INTELLIJ && k.label == "IntelliJ")
    );
    assert_eq!(ide.selected_keymap(), None);
    assert_eq!(key_of(&ide, ids::GOTO_DEFINITION), Some(chord("F12")));

    assert!(ide.set_keymap(Some("sorite.nope/none")).is_err());
    ide.take_invalidations();
    ide.set_keymap(Some(INTELLIJ)).unwrap();
    assert!(commands_marked(&mut ide));
    assert_eq!(key_of(&ide, ids::GOTO_DEFINITION), Some(chord("Ctrl+B")));
    assert_eq!(key_of(&ide, ids::RENAME_SYMBOL), Some(chord("Shift+F6")));
    assert_eq!(key_of(&ide, ids::QUICK_FIX), Some(chord("Alt+Enter")));
    // Ctrl+S saves all; the plain Save default is removed.
    assert_eq!(key_of(&ide, ids::SAVE_ALL), Some(chord("Ctrl+S")));
    assert_eq!(key_of(&ide, ids::SAVE), None);
    // F9 is Resume; the default F9 (toggle breakpoint) moved to Ctrl+F8.
    assert_eq!(key_of(&ide, ids::TOGGLE_BREAKPOINT), Some(chord("Ctrl+F8")));
    assert_eq!(
        ide.keymap()
            .command_for(&ide_core::keybindings::KeyChord::parse("F9").unwrap()),
        Some(ids::DEBUG_START)
    );
    // A command the keymap does not list keeps its default.
    assert_eq!(key_of(&ide, ids::SELECT_ALL), Some(chord("Ctrl+A")));

    // The person's key wins over the base keymap.
    ide.set_keybinding(ids::GOTO_DEFINITION, Some("F12"))
        .unwrap();
    assert_eq!(key_of(&ide, ids::GOTO_DEFINITION), Some(chord("F12")));

    // A frontend command registered later picks up the base keymap.
    let refused = ide.register_commands([CommandDescriptor::frontend(
        "native",
        "editor.duplicateLine",
        "Duplicate Line",
        "Edit",
        &[],
    )
    .with_default_shortcut("Shift+Alt+ArrowDown")]);
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(key_of(&ide, "editor.duplicateLine"), Some(chord("Ctrl+D")));

    // Persisted, and read back by the next session.
    let text = fs::read_to_string(ide.config_paths().settings()).unwrap();
    assert!(text.contains(&format!("keymap = \"{INTELLIJ}\"")), "{text}");
    drop(ide);
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    assert_eq!(ide.selected_keymap(), Some(INTELLIJ));
    assert_eq!(key_of(&ide, ids::RENAME_SYMBOL), Some(chord("Shift+F6")));

    // Disabled: back to the default, still selected for re-enabling.
    ide.set_extension_enabled("sorite.keymap-intellij", false)
        .unwrap();
    assert!(ide.active_keymap().is_none());
    assert_eq!(ide.selected_keymap(), Some(INTELLIJ));
    assert_eq!(key_of(&ide, ids::RENAME_SYMBOL), Some(chord("F2")));
    ide.set_extension_enabled("sorite.keymap-intellij", true)
        .unwrap();
    assert_eq!(key_of(&ide, ids::RENAME_SYMBOL), Some(chord("Shift+F6")));

    // Back to Sorite's keys.
    ide.set_keymap(None).unwrap();
    assert_eq!(key_of(&ide, ids::RENAME_SYMBOL), Some(chord("F2")));
}

#[test]
fn every_intellij_binding_reads_and_names_a_command() {
    let (_dir, ide, _doc) = opened();
    let keymap = ide.keymaps().iter().find(|k| k.id == INTELLIJ).unwrap();
    // Commands only a frontend registers.
    let frontend = [
        "view.reopenClosedEditor",
        "vcs.branches",
        "app.settings",
        "go.workspaceSymbol",
        "editor.duplicateLine",
        "editor.deleteLine",
        "editor.moveLineUp",
        "editor.moveLineDown",
        "editor.copyLineUp",
        "editor.fold",
        "editor.unfold",
        "editor.foldAll",
        "editor.unfoldAll",
        "editor.surroundWith",
        "view.toggleProject",
        "view.toggleSearch",
        "view.toggleOutput",
        "view.outline",
        "view.toggleTerminal",
    ];
    let mut chords = std::collections::BTreeMap::new();
    for (command, chord) in &keymap.bindings {
        assert!(
            ide.commands().get(command).is_some() || frontend.contains(&command.as_str()),
            "unknown command {command}"
        );
        if chord.is_empty() {
            continue;
        }
        let parsed = ide_core::keybindings::KeyChord::parse(chord)
            .unwrap_or_else(|e| panic!("{command}: {e}"));
        if let Some(other) = chords.insert(parsed, command) {
            panic!("{command} and {other} share {chord}");
        }
    }
}

#[test]
fn context_menus_list_grouped_commands_with_the_palettes_availability_and_run_the_same_way() {
    use ide_core::commands::{Availability, CommandState, MENU_GROUPS, MenuLocation};
    let (_dir, mut ide, doc) = opened();
    ide.edit(doc, ide_core::text::EditCommand::Insert("x".into()));
    for location in [
        MenuLocation::EditorContext,
        MenuLocation::ExplorerContext,
        MenuLocation::TabContext,
        MenuLocation::RecentProjectContext,
    ] {
        for (reported, active) in [
            (CommandState::default(), Some(doc)),
            (
                CommandState {
                    selection: true,
                    explorer_file: true,
                    ..CommandState::default()
                },
                Some(doc),
            ),
            (CommandState::default(), None),
        ] {
            let menu = ide.context_menu(location, active, reported);
            assert!(!menu.is_empty(), "{location:?}");
            // Groups come in their order, each one together.
            let ranks: Vec<usize> = menu
                .iter()
                .map(|i| MENU_GROUPS.iter().position(|g| *g == i.group).unwrap())
                .collect();
            assert!(
                ranks.windows(2).all(|w| w[0] <= w[1]),
                "{location:?}: {menu:?}"
            );
            for item in &menu {
                let c = ide.commands().get(&item.id).unwrap();
                assert!(c.meta.menus.contains(&location));
                assert_eq!(item.title, c.title);
                // The palette's judgement, on the core's facts.
                let state = CommandState {
                    workspace: true,
                    trusted: false,
                    editor: active.is_some(),
                    selection: reported.selection && active.is_some(),
                    ..reported
                };
                assert_eq!(
                    item.availability,
                    ide.commands().availability(&item.id, &state),
                    "{}",
                    item.id
                );
            }
        }
    }
    // Every command a context menu lists is registered once, so choosing
    // it, the palette or a key all dispatch the same command.
    let editor = ide.context_menu(
        MenuLocation::EditorContext,
        Some(doc),
        CommandState::default(),
    );
    for id in [
        "edit.cut",
        "edit.copy",
        "edit.paste",
        "language.gotoDefinition",
    ] {
        assert!(editor.iter().any(|i| i.id == id), "{id}");
    }
    let tab = ide.context_menu(MenuLocation::TabContext, Some(doc), CommandState::default());
    for id in [
        "tabs.closeOthers",
        "tabs.closeSaved",
        "tabs.pin",
        "file.copyPath",
    ] {
        assert!(tab.iter().any(|i| i.id == id), "{id}");
    }
    // Opening a terminal in a restricted folder is unavailable, with why.
    let explorer = ide.context_menu(
        MenuLocation::ExplorerContext,
        None,
        CommandState {
            explorer_folder: true,
            ..CommandState::default()
        },
    );
    let terminal = explorer
        .iter()
        .find(|i| i.id == "file.openInTerminal")
        .unwrap();
    assert!(matches!(
        terminal.availability,
        Availability::Unavailable(_)
    ));
    assert!(ide.execute_command("file.openInTerminal", None).is_err());
    // Recent project entries are not in the palette, except clearing.
    let recent = ide.context_menu(
        MenuLocation::RecentProjectContext,
        None,
        CommandState::default(),
    );
    assert!(recent.iter().any(|i| i.id == "recent.remove"));
    assert!(
        !ide.commands()
            .get("recent.remove")
            .unwrap()
            .meta
            .menus
            .contains(&MenuLocation::Palette)
    );
    ide.execute_command("recent.clear", None).unwrap();
    assert!(ide.recent_projects().is_empty());
}

#[test]
fn status_items_click_through_registered_commands_and_line_endings_change_on_save() {
    let (_dir, mut ide, doc) = opened();
    let items = ide.presentation().status_items().to_vec();
    for (item, command) in [
        ("sorite.status.trust", "workspace.showTrust"),
        ("sorite.status.vcs", "vcs.switchBranch"),
        ("sorite.status.caret", "go.toLine"),
        ("sorite.status.language", "editor.changeLanguage"),
        ("sorite.status.indent", "editor.changeIndentation"),
        ("sorite.status.eol", "editor.changeLineEndings"),
        ("sorite.status.activity", "view.showActivity"),
        ("sorite.status.ai", "ai.toggleChat"),
    ] {
        let found = items.iter().find(|i| i.id == item).unwrap();
        assert_eq!(found.command.as_deref(), Some(command), "{item}");
    }
    for item in &items {
        if let Some(command) = &item.command {
            assert!(ide.commands().get(command).is_some(), "{command}");
        }
    }
    // Encoding is shown, not converted: no action.
    let encoding = items
        .iter()
        .find(|i| i.id == "sorite.status.encoding")
        .unwrap();
    assert!(encoding.command.is_none());

    let path = ide.document(doc).unwrap().path.clone();
    ide.set_document_line_ending(doc, ide_core::text::LineEnding::Crlf)
        .unwrap();
    assert!(ide.document(doc).unwrap().is_dirty());
    ide.save(doc).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abc\r\n");
}
