import { collab, receiveUpdates } from "@codemirror/collab";
import { ChangeSet, EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import type { Appearance, WireDecoration } from "../src/bridge/generated/contract";
import {
  breakpointMarkers,
  breakpointsField,
  foregroundDecorations,
  ghostField,
  MAX_GHOST,
  providerDecorations,
  setBreakpoints,
  setGhost,
} from "../src/editor/decorations";
import { guideLevels, indentColumns } from "../src/editor/guides";
import { applyAppearance, themeVariables, toggledTheme } from "../src/workbench/theme";

function appearance(over: Partial<Appearance["editor"]> = {}, dark = true): Appearance {
  const c = "#112233ff";
  return {
    theme: { id: dark ? "builtin.dark" : "builtin.light", label: dark ? "Dark" : "Light", dark },
    themes: [
      { id: "builtin.dark", label: "Dark", dark: true },
      { id: "builtin.light", label: "Light", dark: false },
      { id: "x.solarized/light", label: "Solarized Light", dark: false },
    ],
    app: {
      surface: c, panel: c, border: c, text: c, textMuted: c, accent: c, tabActive: c,
      tabInactive: c, statusBar: c, statusText: c, warningBanner: c, error: c,
    },
    editor: {
      background: "#000000ff", foreground: c, gutterBackground: c, gutterForeground: c, lineHighlight: c,
      selection: c, caret: c, info: c, warning: c, error: c, highlight: c,
      syntax: { keyword: "#cf8e6dff", "variable-builtin": "#aabbccff" },
      ...over,
    },
  };
}

describe("theme variables", () => {
  it("maps application and editor colours separately, with one variable per syntax class", () => {
    const vars = themeVariables(appearance());
    expect(vars.get("--bg")).toBe("#112233ff");
    expect(vars.get("--ed-bg")).toBe("#000000ff");
    expect(vars.get("--tok-keyword")).toBe("#cf8e6dff");
    expect(vars.get("--tok-variable-builtin")).toBe("#aabbccff");
  });

  it("writes only #rrggbbaa colours and known syntax names", () => {
    const vars = themeVariables(
      appearance({
        background: "red; background-image: url(x)",
        syntax: { keyword: "#cf8e6dff", "bad;key": "#000000ff", string: "var(--x)" },
      }),
    );
    expect(vars.has("--ed-bg")).toBe(false);
    expect([...vars.keys()].some((k) => k.includes(";"))).toBe(false);
    expect(vars.has("--tok-string")).toBe(false);
  });

  it("applies to the root and removes variables a new theme lacks", () => {
    const props = new Map<string, string>();
    const root = {
      style: { setProperty: (k: string, v: string) => props.set(k, v), removeProperty: (k: string) => props.delete(k) },
      dataset: {} as Record<string, string>,
    } as unknown as HTMLElement;
    applyAppearance(appearance(), root);
    expect(props.get("--tok-variable-builtin")).toBe("#aabbccff");
    expect(root.dataset.theme).toBe("dark");
    applyAppearance(appearance({ syntax: { keyword: "#010203ff" } }, false), root);
    expect(props.has("--tok-variable-builtin")).toBe(false);
    expect(props.get("--tok-keyword")).toBe("#010203ff");
    expect(root.dataset.theme).toBe("light");
  });

  it("toggles to the built-in theme of the other kind", () => {
    expect(toggledTheme(appearance())).toBe("builtin.light");
    expect(toggledTheme(appearance({}, false))).toBe("builtin.dark");
    const a = appearance();
    a.themes = a.themes.filter((t) => t.id !== "builtin.light");
    expect(toggledTheme(a)).toBe("x.solarized/light");
  });
});

function deco(from: number, to: number, layer = 10): WireDecoration {
  return { from, to, layer, background: true, style: "highlight", tooltip: null };
}

function ranges(state: EditorState, set: ReturnType<typeof providerDecorations>) {
  const out: [number, number, string][] = [];
  set?.between(0, state.doc.length, (a, b, d) => void out.push([a, b, (d.spec as { class: string }).class]));
  return out;
}

describe("provider decorations", () => {
  it("are mapped through unconfirmed edits and refused for other text", () => {
    let state = EditorState.create({ doc: "// TODO: x\n", extensions: [collab()] });
    // An unconfirmed local insert before the decorated range.
    state = state.update({ changes: { from: 0, insert: "ab" } }).state;
    const set = providerDecorations(state, [deco(3, 7)], 11);
    expect(ranges(state, set)).toEqual([[5, 9, "cm-deco cm-deco-bg-highlight cm-deco-layer-10"]]);
    expect(state.sliceDoc(5, 9)).toBe("TODO");
    expect(providerDecorations(state, [deco(3, 7)], 99)).toBeNull();
  });

  it("drops empty and out-of-range items", () => {
    const state = EditorState.create({ doc: "abc", extensions: [collab()] });
    expect(ranges(state, providerDecorations(state, [deco(1, 1), deco(2, 9)], 3))).toEqual([]);
  });

  it("are dropped once confirmed text arrives from elsewhere", () => {
    let state = EditorState.create({ doc: "abcdef", extensions: [collab()] });
    state = state.update(receiveUpdates(state, [{ changes: ChangeSet.of({ from: 0, insert: "zz" }, 6), clientID: "core" }])).state;
    expect(providerDecorations(state, [deco(0, 2)], 6)).toBeNull();
  });
});

describe("text colours from the core (Rainbow Brackets, NF-028)", () => {
  const colours = (state: EditorState, set: ReturnType<typeof foregroundDecorations>) => {
    const out: [number, number, string][] = [];
    set?.between(0, state.doc.length, (a, b, d) =>
      void out.push([a, b, (d.spec as { attributes: { style: string } }).attributes.style]),
    );
    return out;
  };

  it("draw the core's colours mapped through unconfirmed edits", () => {
    let state = EditorState.create({ doc: "f(a[b])", extensions: [collab()] });
    state = state.update({ changes: { from: 0, insert: "x" } }).state;
    const got = colours(state, foregroundDecorations(state, [
      { from: 1, to: 2, colour: "#e5c07bff" },
      { from: 3, to: 4, colour: "#c678ddff" },
    ], 7));
    expect(got).toEqual([[2, 3, "color: #e5c07bff"], [4, 5, "color: #c678ddff"]]);
    expect(state.sliceDoc(2, 3)).toBe("(");
  });

  it("ignore anything that is not a host-formatted colour", () => {
    const state = EditorState.create({ doc: "()", extensions: [collab()] });
    const got = colours(state, foregroundDecorations(state, [
      { from: 0, to: 1, colour: "red; background: url(x)" },
      { from: 1, to: 2, colour: "#00000" },
    ], 2));
    expect(got).toEqual([]);
  });

  it("are refused for other text", () => {
    const state = EditorState.create({ doc: "()", extensions: [collab()] });
    expect(foregroundDecorations(state, [{ from: 0, to: 1, colour: "#000000ff" }], 9)).toBeNull();
  });
});

describe("breakpoints", () => {
  it("are drawn by line number, inside the document only", () => {
    let state = EditorState.create({ doc: "a\nb\nc", extensions: [breakpointsField] });
    state = state.update({ effects: setBreakpoints.of([2, 9, 0]) }).state;
    const at: number[] = [];
    breakpointMarkers(state).between(0, state.doc.length, (from) => void at.push(from));
    expect(at).toEqual([2]);
    // Lines in the core do not move with edits: neither does the marker.
    state = state.update({ changes: { from: 0, insert: "x\n" } }).state;
    const after: number[] = [];
    breakpointMarkers(state).between(0, state.doc.length, (from) => void after.push(from));
    expect(after).toEqual([state.doc.line(2).from]);
  });
});

describe("ghost text", () => {
  it("is cleared by an edit or a caret move and bounded in length", () => {
    let state = EditorState.create({ doc: "let x", extensions: [ghostField] });
    state = state.update({ effects: setGhost.of({ pos: 5, text: " = 1;" }) }).state;
    expect(state.field(ghostField)).toEqual({ pos: 5, text: " = 1;" });
    expect(state.update({ selection: { anchor: 1 } }).state.field(ghostField)).toBeNull();
    expect(state.update({ changes: { from: 5, insert: " " } }).state.field(ghostField)).toBeNull();
    state = state.update({ effects: setGhost.of({ pos: 9, text: "x" }) }).state;
    expect(state.field(ghostField)).toBeNull();
    state = state.update({ effects: setGhost.of({ pos: 0, text: "y".repeat(MAX_GHOST + 10) }) }).state;
    expect(state.field(ghostField)?.text.length).toBe(MAX_GHOST);
  });
});

describe("indentation guides", () => {
  it("count columns with tabs and run through blank lines", () => {
    expect(indentColumns("\t  x", 4)).toBe(6);
    expect(indentColumns("   ", 4)).toBeNull();
    const lines = ["fn f() {", "    if x {", "        a();", "", "        b();", "    }", "", "}"];
    expect(guideLevels(lines, 4, 4)).toEqual([0, 1, 2, 2, 2, 1, 0, 0]);
  });
});

