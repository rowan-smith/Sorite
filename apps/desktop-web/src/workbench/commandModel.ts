// Registry metadata on the page: which commands a surface lists and whether
// they are available where they were invoked. The core keeps the last word
// (it checks workspace, trust and editor itself when a command runs); this
// only decides what to show and what to grey out, so every surface (palette,
// keys, toolbar, context menus) goes through the same list and one run path.
import type { CommandInfo, WireCommandContext, WireInvocation, WireMenu } from "../bridge/protocol";

/** What the page knows about where a command is being invoked. */
export interface CommandScene {
  workspace: boolean;
  editor: boolean;
  selection: boolean;
  explorerFile: boolean;
  explorerFolder: boolean;
}

/** A command of this workbench that the core's registry does not have. */
export function localCommand(id: string, title: string, category = "View", when: WireCommandContext[] = []): CommandInfo {
  return {
    id,
    title,
    chord: null,
    shortcut: null,
    extension: null,
    core: false,
    description: "",
    category,
    icon: null,
    defaultShortcut: null,
    when,
    menus: ["palette"],
    needsTrust: false,
    capabilities: [],
  };
}

/** The contexts the page can judge. Trust is the core's: a command that
 * needs it stays enabled here and the core refuses it with a reason. */
export function holds(context: WireCommandContext, scene: CommandScene): boolean {
  switch (context) {
    case "workspace":
      return scene.workspace;
    case "trusted":
      return true;
    case "editor":
      return scene.editor;
    case "selection":
      return scene.selection;
    case "explorerFile":
      return scene.explorerFile;
    case "explorerFolder":
      return scene.explorerFolder;
  }
}

export function enabledIn(command: CommandInfo, scene: CommandScene): boolean {
  return command.when.every((c) => holds(c, scene));
}

/** Commands a surface lists, in registry order. */
export function listedIn(commands: readonly CommandInfo[], menu: WireMenu): CommandInfo[] {
  return commands.filter((c) => c.menus.includes(menu));
}

/** What the core is told about the invocation. */
export function invocationOf(scene: CommandScene): WireInvocation {
  return { selection: scene.selection, explorerFile: scene.explorerFile, explorerFolder: scene.explorerFolder };
}
