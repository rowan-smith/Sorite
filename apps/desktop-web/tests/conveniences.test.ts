import { describe, expect, it } from "vitest";
import vectors from "./typing-vectors.json";
import { type Command, type ConvenienceOptions, plainNewline, smart } from "../src/editor/conveniences";

interface Case {
  text: string;
  selection: [number, number];
  command: string;
  options: "default" | "plain" | "closeOnly" | "tabs";
  result: string;
  after: [number, number];
}

// Generated from the core by src-tauri/tests/typing_vectors.rs.
const cases = vectors as Case[];
const OPTIONS: Record<Case["options"], ConvenienceOptions> = {
  default: { autoIndent: true, autoClose: true },
  plain: { autoIndent: false, autoClose: false },
  closeOnly: { autoIndent: false, autoClose: true },
  tabs: { autoIndent: true, autoClose: true, indentUnit: "\t" },
};
const doc = (s: string) => ({ length: s.length, sliceString: (from: number, to = s.length) => s.slice(from, to) });

/** The editor's ordinary behaviour where no convenience applies (the core's
 * plain commands; the vectors only hold single-unit characters). */
function plain(text: string, [anchor, head]: [number, number], command: Command) {
  const from = Math.min(anchor, head);
  const to = Math.max(anchor, head);
  if (command === "newline") return plainNewline(doc(text), anchor, head);
  if (command === "backspace") {
    if (from !== to) return { changes: { from, to, insert: "" }, anchor: from, head: from };
    if (head === 0) return { changes: { from: 0, to: 0, insert: "" }, anchor: 0, head: 0 };
    return { changes: { from: head - 1, to: head, insert: "" }, anchor: head - 1, head: head - 1 };
  }
  const end = from + command.type.length;
  return { changes: { from, to, insert: command.type }, anchor: end, head: end };
}

describe("typing conveniences match the core", () => {
  it("has the generated cases", () => expect(cases.length).toBeGreaterThan(500));
  it.each(cases.map((c) => [`${c.options} ${JSON.stringify(c.command)} on ${JSON.stringify(c.text)} at ${c.selection}`, c] as const))(
    "%s",
    (_, c) => {
      const command: Command = c.command === "newline" || c.command === "backspace" ? c.command : { type: c.command };
      const o = smart(doc(c.text), c.selection[0], c.selection[1], command, OPTIONS[c.options]) ?? plain(c.text, c.selection, command);
      const result = c.text.slice(0, o.changes.from) + o.changes.insert + c.text.slice(o.changes.to);
      expect([result, [o.anchor, o.head]]).toEqual([c.result, c.after]);
    },
  );
});
