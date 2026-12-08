// Keyboard input for the terminal: which key events become terminal input
// (the core encodes them, xterm style) and which stay with the workbench.
// Text itself arrives through the input element (so IME composition
// works) and is not handled here.
import type { WireTermInput, WireTermKey } from "../bridge/protocol";

const NAMED: Record<string, WireTermKey> = {
  Enter: "enter",
  Backspace: "backspace",
  Tab: "tab",
  Escape: "escape",
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
  Home: "home",
  End: "end",
  PageUp: "pageUp",
  PageDown: "pageDown",
  Insert: "insert",
  Delete: "delete",
};

type KeyLike = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey" | "isComposing">;

/** The terminal input for a key event, or null to leave it alone (text,
 * composition, workbench chords such as Ctrl+Shift+P, copy and paste). */
export function terminalInput(e: KeyLike): WireTermInput | null {
  if (e.isComposing || e.metaKey) return null;
  // Ctrl+Shift chords belong to the workbench (palette, copy, paste).
  if (e.ctrlKey && e.shiftKey) return null;
  const named = NAMED[e.key];
  if (named) return { kind: "key", key: named, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey };
  const f = /^F([1-9]|1[0-2])$/.exec(e.key);
  if (f) return { kind: "function", n: Number(f[1]) };
  if ((e.ctrlKey || e.altKey) && e.key.length === 1) {
    // Ctrl+C is the letter with Ctrl, whatever the layout's shift state.
    const ch = /^Key[A-Z]$/.test(e.code) ? e.code.slice(3).toLowerCase() : e.key;
    if (ch === " " || /^[\x21-\x7e]$/.test(ch)) return { kind: "chord", ch, ctrl: e.ctrlKey, alt: e.altKey };
  }
  return null;
}

/** Rows and columns that fit `width` x `height` pixels of cells. */
export function fitCells(width: number, height: number, cell: { width: number; height: number }): [number, number] {
  const rows = Math.max(2, Math.min(500, Math.floor(height / cell.height)));
  const cols = Math.max(10, Math.min(1000, Math.floor(width / cell.width)));
  return [rows, cols];
}
