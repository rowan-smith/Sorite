// Multi-caret typing vectors from the WebView editor's behaviour (NF-013).
//
// The core applies its typing rules to one selection (ide_text); with
// several carets the WebView editor (CodeMirror) is the reference. This
// script runs every case through the WebView's own code and writes the
// outcomes to apps/desktop-web/tests/typing-vectors-multicaret.json, one
// case per line. Both frontends check the core against that file once the
// core types at every caret (request NF-R12).
//
// What runs, exactly as the WebView editor wires it (src/editor/
// conveniences.ts `conveniences()` and CodeMirror's default key map):
//  - a typed character: when the convenience (`smart`) applies to the main
//    selection, every range gets its convenience or a plain insertion;
//    otherwise CodeMirror replaces every range with the character;
//  - Enter: every range gets its convenience or `plainNewline`;
//  - Backspace: when the convenience applies to the main selection, every
//    range gets its convenience or a plain deletion of one character
//    (grapheme) or of the selection; otherwise CodeMirror's
//    `deleteCharBackward` runs.
// The orchestration (`runAll` and the fallbacks) is not exported by
// conveniences.ts; it is mirrored here, and checked: single-caret cases
// must give what tests/typing-vectors.json (the core) gives wherever the
// WebView's ordinary behaviour is the core's.
//
// Usage (Node 22 or later):
//   node --experimental-strip-types tools/native-frontend/multicaret_vectors.mjs [--check]

import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const web = join(root, "apps", "desktop-web");
const mod = (pkg) => join(web, "node_modules", "@codemirror", pkg, "dist", "index.js");
const { EditorSelection, EditorState } = await import(mod("state"));
const { deleteCharBackward } = await import(mod("commands"));
const { smart, plainNewline } = await import(join(web, "src", "editor", "conveniences.ts"));

const OPTIONS = {
  default: { autoIndent: true, autoClose: true },
  plain: { autoIndent: false, autoClose: false },
  closeOnly: { autoIndent: false, autoClose: true },
  tabs: { autoIndent: true, autoClose: true, indentUnit: "\t" },
};
const COMMANDS = ["(", ")", "[", "]", "{", "}", '"', "a", " ", "newline", "backspace"];

/** `|` marks a caret, `«`…`»` a selection (anchor at `«`); `^` before a
 * marker makes that range the main one (the first otherwise). */
function parse(marked) {
  let text = "";
  const ranges = [];
  let main = 0;
  let anchor = null;
  let nextMain = false;
  for (const ch of marked) {
    const at = text.length;
    if (ch === "^") nextMain = true;
    else if (ch === "|") {
      if (nextMain) main = ranges.length;
      nextMain = false;
      ranges.push([at, at]);
    } else if (ch === "«") {
      if (nextMain) main = ranges.length;
      nextMain = false;
      anchor = at;
    } else if (ch === "»") {
      ranges.push([anchor, at]);
      anchor = null;
    } else text += ch;
  }
  return { text, ranges, main };
}

function prevCluster(text, pos) {
  const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });
  let last = 0;
  for (const s of segmenter.segment(text.slice(0, pos))) last = s.index;
  return last;
}

function fallback(state, range, command) {
  if (command === "newline") return plainNewline(state.doc, range.anchor, range.head);
  if (command === "backspace") {
    if (!range.empty) return { changes: { from: range.from, to: range.to, insert: "" }, anchor: range.from, head: range.from };
    if (range.head === 0) return null;
    const line = state.doc.lineAt(range.head);
    const before = range.head === line.from ? range.head - 1 : line.from + prevCluster(line.text, range.head - line.from);
    return { changes: { from: before, to: range.head, insert: "" }, anchor: before, head: before };
  }
  const insert = command;
  return { changes: { from: range.from, to: range.to, insert }, anchor: range.from + insert.length, head: range.from + insert.length };
}

/** The state after `command` in the WebView editor. */
function run(state, command, opts) {
  const cmd = command === "newline" || command === "backspace" ? command : { type: command };
  const main = state.selection.main;
  const applies = command === "newline" || smart(state.doc, main.anchor, main.head, cmd, opts) !== null;
  if (applies) {
    const spec = state.changeByRange((range) => {
      const o = smart(state.doc, range.anchor, range.head, cmd, opts) ?? fallback(state, range, command);
      return o ? { changes: o.changes, range: EditorSelection.range(o.anchor, o.head) } : { range };
    });
    return state.update(spec).state;
  }
  if (command === "backspace") {
    let out = state;
    deleteCharBackward({ state, dispatch: (tr) => (out = tr.state) });
    return out;
  }
  return state.update(state.replaceSelection(command)).state;
}

function stateOf(text, ranges, main) {
  return EditorState.create({
    doc: text,
    selection: EditorSelection.create(ranges.map(([a, h]) => EditorSelection.range(a, h)), main),
    extensions: [EditorState.allowMultipleSelections.of(true)],
  });
}

// One-caret texts of the core's vectors that pair up into two-caret cases
// (each on its own line), and texts with several carets on one line.
const SINGLE = ["|", "a|", "(|)", "\"|\"", "    if x {|}", "  |", "«abc»"];
const SAME_LINE = [
  "a|b|c",
  "(|)(|)",
  "f(|) g(|)",
  "x |y |z",
  "«ab» «cd»",
  "|\"\"|",
  "{|} {|}",
  "\t{|}\n\t{|}",
  "  |\n  |",
  "a|\n^(|)",
  "^a|\n(|)",
  "(|)\n^a|",
  "«a»|(|)",
];

function cases() {
  const out = [];
  const add = (marked, optionNames) => {
    const { text, ranges, main } = parse(marked);
    for (const command of COMMANDS) {
      for (const name of optionNames) {
        const after = run(stateOf(text, ranges, main), command, OPTIONS[name]);
        out.push({
          text,
          selections: ranges,
          main,
          command,
          options: name,
          result: after.doc.toString(),
          after: after.selection.ranges.map((r) => [r.anchor, r.head]),
          mainAfter: after.selection.mainIndex,
        });
      }
    }
  };
  for (const a of SINGLE) {
    for (const b of SINGLE) {
      add(`${a}\n${b}`, ["default"]);
      // The second caret as the main one ("^" applies to the next marker).
      add(`${a}\n^${b}`, ["default"]);
    }
  }
  for (const marked of SAME_LINE) add(marked, Object.keys(OPTIONS));
  return out;
}

/** Single-caret cases against the core's vectors, where the WebView's
 * ordinary behaviour is the core's: every case a convenience decides, and
 * typing and Enter everywhere. Backspace outside a convenience is
 * CodeMirror's own (it deletes to the previous indentation column in
 * leading blanks), a known difference that is listed, not checked. */
function checkSingle() {
  const core = JSON.parse(readFileSync(join(web, "tests", "typing-vectors.json"), "utf8"));
  let checked = 0;
  const wrong = [];
  for (const c of core) {
    const opts = OPTIONS[c.options];
    const state = stateOf(c.text, [c.selection], 0);
    const cmd = c.command === "newline" || c.command === "backspace" ? c.command : { type: c.command };
    const main = state.selection.main;
    if (c.command === "backspace" && smart(state.doc, main.anchor, main.head, cmd, opts) === null) continue;
    const after = run(state, c.command, opts);
    const got = { result: after.doc.toString(), after: [after.selection.main.anchor, after.selection.main.head] };
    checked++;
    if (got.result !== c.result || got.after[0] !== c.after[0] || got.after[1] !== c.after[1]) wrong.push({ case: c, got });
  }
  return { checked, wrong };
}

const { checked, wrong } = checkSingle();
if (wrong.length > 0) {
  console.error(`${wrong.length} of ${checked} single-caret cases differ from the core's vectors:`);
  for (const w of wrong.slice(0, 20)) console.error(JSON.stringify(w));
  process.exit(1);
}
const list = cases();
const body = `[\n${list.map((c) => JSON.stringify(c)).join(",\n")}\n]\n`;
const path = join(web, "tests", "typing-vectors-multicaret.json");
if (process.argv.includes("--check")) {
  const committed = readFileSync(path, "utf8").replaceAll("\r\n", "\n");
  if (committed !== body) {
    console.error(`${path} is out of date: run without --check`);
    process.exit(1);
  }
  console.log(`${list.length} multi-caret cases up to date; ${checked} single-caret cases agree with the core`);
} else {
  writeFileSync(path, body);
  console.log(`wrote ${list.length} multi-caret cases; ${checked} single-caret cases agree with the core`);
}
