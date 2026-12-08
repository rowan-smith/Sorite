// Shortcuts from the core's command registry (`list_commands`): the same
// chords, with the user's overrides, as in the egui app. `primary` is
// Command on macOS and Control elsewhere.
import type { WireChord } from "../bridge/generated/contract";

const IS_MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

/** Named keys by `KeyboardEvent.code` (layout-independent, as egui's). */
const CODE_NAMES: Record<string, string> = {
  Tab: "Tab",
  Enter: "Enter",
  NumpadEnter: "Enter",
  Escape: "Escape",
  Space: "Space",
  Backspace: "Backspace",
  Delete: "Delete",
  Insert: "Insert",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowUp: "ArrowUp",
  ArrowDown: "ArrowDown",
  ArrowLeft: "ArrowLeft",
  ArrowRight: "ArrowRight",
  Minus: "Minus",
  NumpadSubtract: "Minus",
  NumpadAdd: "Plus",
  Equal: "Equals",
  Comma: "Comma",
  Period: "Period",
  Slash: "Slash",
  Backslash: "Backslash",
  Semicolon: "Semicolon",
  Backquote: "Backtick",
};

/** The core's key name for a key event, or null for keys it never binds. */
export function keyName(event: Pick<KeyboardEvent, "code">): string | null {
  const { code } = event;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(code)) return code;
  return CODE_NAMES[code] ?? null;
}

export function matches(
  chord: WireChord,
  event: Pick<KeyboardEvent, "code" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey">,
  mac = IS_MAC,
): boolean {
  const primary = mac ? event.metaKey : event.ctrlKey;
  const other = mac ? event.ctrlKey : event.metaKey;
  return (
    !other &&
    primary === chord.primary &&
    event.shiftKey === chord.shift &&
    event.altKey === chord.alt &&
    keyName(event) === chord.key
  );
}

/** How a chord reads on this platform (`Ctrl+Shift+P`, `⌘⇧P`). */
export function chordLabel(chord: WireChord, mac = IS_MAC): string {
  if (mac) return `${chord.primary ? "⌘" : ""}${chord.alt ? "⌥" : ""}${chord.shift ? "⇧" : ""}${chord.key}`;
  return [chord.primary && "Ctrl", chord.alt && "Alt", chord.shift && "Shift", chord.key].filter(Boolean).join("+");
}
