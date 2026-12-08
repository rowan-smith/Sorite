import { describe, expect, it } from "vitest";
import { fitCells, terminalInput } from "../src/workbench/terminalKeys";

const key = (k: string, mods: Partial<{ ctrl: boolean; alt: boolean; shift: boolean; code: string; composing: boolean }> = {}) => ({
  key: k,
  code: mods.code ?? "",
  ctrlKey: !!mods.ctrl,
  altKey: !!mods.alt,
  shiftKey: !!mods.shift,
  metaKey: false,
  isComposing: !!mods.composing,
});

describe("terminal keys", () => {
  it("encodes named keys with their modifiers", () => {
    expect(terminalInput(key("ArrowUp"))).toEqual({ kind: "key", key: "up", ctrl: false, alt: false, shift: false });
    expect(terminalInput(key("Tab", { shift: true }))).toEqual({ kind: "key", key: "tab", ctrl: false, alt: false, shift: true });
    expect(terminalInput(key("F5"))).toEqual({ kind: "function", n: 5 });
  });
  it("sends Ctrl and Alt chords by physical letter", () => {
    expect(terminalInput(key("c", { ctrl: true, code: "KeyC" }))).toEqual({ kind: "chord", ch: "c", ctrl: true, alt: false });
    expect(terminalInput(key("C", { ctrl: true, code: "KeyC" }))?.kind).toBe("chord");
    expect(terminalInput(key("b", { alt: true, code: "KeyB" }))).toEqual({ kind: "chord", ch: "b", ctrl: false, alt: true });
  });
  it("leaves text, composition and workbench chords alone", () => {
    expect(terminalInput(key("a"))).toBeNull();
    expect(terminalInput(key("é"))).toBeNull();
    expect(terminalInput(key("Enter", { composing: true }))).toBeNull();
    expect(terminalInput(key("P", { ctrl: true, shift: true, code: "KeyP" }))).toBeNull();
  });
  it("fits cells to the panel", () => {
    expect(fitCells(800, 300, { width: 8, height: 15 })).toEqual([20, 100]);
    expect(fitCells(10, 10, { width: 8, height: 15 })).toEqual([2, 10]);
  });
});
