import { describe, expect, it } from "vitest";
import type { CommandInfo, WireChord } from "../src/bridge/generated/contract";
import { filterCommands } from "../src/workbench/CommandPalette";
import { chordLabel, keyName, matches } from "../src/workbench/keys";
import { enabledIn, invocationOf, listedIn, localCommand, type CommandScene } from "../src/workbench/commandModel";

const chord = (key: string, extra: Partial<WireChord> = {}): WireChord => ({ primary: true, shift: false, alt: false, key, ...extra });
const key = (code: string, mods: { ctrl?: boolean; meta?: boolean; shift?: boolean; alt?: boolean } = {}) => ({
  code,
  ctrlKey: !!mods.ctrl,
  metaKey: !!mods.meta,
  shiftKey: !!mods.shift,
  altKey: !!mods.alt,
});

describe("shortcuts", () => {
  it("names keys by physical code, as the core does", () => {
    expect(keyName({ code: "KeyP" })).toBe("P");
    expect(keyName({ code: "Digit7" })).toBe("7");
    expect(keyName({ code: "F5" })).toBe("F5");
    expect(keyName({ code: "Backquote" })).toBe("Backtick");
    expect(keyName({ code: "NumpadEnter" })).toBe("Enter");
    expect(keyName({ code: "F13" })).toBeNull();
    expect(keyName({ code: "ShiftLeft" })).toBeNull();
  });

  it("matches modifiers exactly, with Command as primary on macOS", () => {
    const palette = chord("P", { shift: true });
    expect(matches(palette, key("KeyP", { ctrl: true, shift: true }), false)).toBe(true);
    expect(matches(palette, key("KeyP", { ctrl: true }), false)).toBe(false);
    expect(matches(palette, key("KeyP", { ctrl: true, shift: true, alt: true }), false)).toBe(false);
    expect(matches(palette, key("KeyP", { ctrl: true, meta: true, shift: true }), false)).toBe(false);
    expect(matches(palette, key("KeyP", { meta: true, shift: true }), true)).toBe(true);
    expect(matches(palette, key("KeyP", { ctrl: true, shift: true }), true)).toBe(false);
  });

  it("labels chords per platform", () => {
    expect(chordLabel(chord("P", { shift: true }), false)).toBe("Ctrl+Shift+P");
    expect(chordLabel(chord("F5", { primary: false }), false)).toBe("F5");
    expect(chordLabel(chord("S", { alt: true }), true)).toBe("⌘⌥S");
  });
});

describe("command palette filter", () => {
  const commands: CommandInfo[] = [
    { ...localCommand("file.save", "Save"), chord: chord("S"), shortcut: "Ctrl+S" },
    localCommand("file.saveAs", "Save As…"),
    { ...localCommand("language.restartServers", "Restart Language Servers"), core: true },
  ];
  const ids = (q: string) => filterCommands(commands, q).map((c) => c.id);

  it("keeps everything for an empty query", () => expect(ids("  ")).toHaveLength(3));
  it("needs every word, in any order, in the title or id", () => {
    expect(ids("save")).toEqual(["file.save", "file.saveAs"]);
    expect(ids("as save")).toEqual(["file.saveAs"]);
    expect(ids("servers LANGUAGE")).toEqual(["language.restartServers"]);
    expect(ids("file.saveas")).toEqual(["file.saveAs"]);
    expect(ids("save language")).toEqual([]);
  });
});

describe("command surfaces", () => {
  const scene = (over: Partial<CommandScene> = {}): CommandScene => ({
    workspace: true,
    editor: true,
    selection: false,
    explorerFile: false,
    explorerFolder: false,
    ...over,
  });
  const contributed: CommandInfo = {
    ...localCommand("ext.wrap", "Wrap Selection", "Edit", ["editor", "selection"]),
    extension: "acme.wrap",
    core: true,
    menus: ["palette", "editorContext"],
  };
  const explorer: CommandInfo = {
    ...localCommand("ext.stat", "Show Size", "File", ["explorerFile", "trusted"]),
    extension: "acme.stat",
    core: true,
    menus: ["explorerContext"],
    needsTrust: true,
  };

  it("lists a command only where its manifest places it", () => {
    expect(listedIn([contributed, explorer], "editorContext").map((c) => c.id)).toEqual(["ext.wrap"]);
    expect(listedIn([contributed, explorer], "palette").map((c) => c.id)).toEqual(["ext.wrap"]);
    expect(listedIn([contributed, explorer], "explorerContext").map((c) => c.id)).toEqual(["ext.stat"]);
    expect(listedIn([contributed, explorer], "tabContext")).toEqual([]);
  });

  it("needs every context it declares", () => {
    expect(enabledIn(contributed, scene())).toBe(false);
    expect(enabledIn(contributed, scene({ selection: true }))).toBe(true);
    expect(enabledIn(contributed, scene({ selection: true, editor: false }))).toBe(false);
    expect(enabledIn(explorer, scene({ explorerFolder: true }))).toBe(false);
  });

  it("leaves trust to the core, which refuses with a reason", () => {
    expect(enabledIn(explorer, scene({ explorerFile: true }))).toBe(true);
  });

  it("tells the core only where it was invoked from", () => {
    expect(invocationOf(scene({ selection: true, explorerFile: true }))).toEqual({
      selection: true,
      explorerFile: true,
      explorerFolder: false,
    });
  });
});
