// --selftest: bridge correctness scenarios run inside the real WebView
// against the real Rust core through the real Tauri IPC. The harness
// (scripts/selftest.sh) prepares the folder, runs the app and checks the
// files on disk afterwards. Each case records ok/detail; the report's "ok"
// sets the exit status.
import { defaultKeymap } from "@codemirror/commands";
import { EditorSelection, EditorState, type Extension } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import type { Host } from "../bridge/host";
import type { DocumentTransport, OpenedDocument, WireUpdate } from "../bridge/protocol";
import { isBridgeError } from "../bridge/protocol";
import { providerDecorations, providerField } from "../editor/decorations";
import { createFollower, leaderMirror } from "../editor/split";
import { applyAppearance, toggledTheme } from "../workbench/theme";
import { DocumentSync, MAX_UNCONFIRMED, type JournalStore } from "../editor/sync";
import { nextFrame } from "./stats";

interface Case {
  name: string;
  ok: boolean;
  detail: string;
}

const PHASE_KEY = "sorite.selftest.phase";
const RESULTS_KEY = "sorite.selftest.results";

/** A transport that can hold replies, to simulate slow acknowledgements. */
class GatedTransport implements DocumentTransport {
  private held: (() => void)[] = [];
  gate = false;
  delayMs = 0;
  calls = 0;
  constructor(private readonly host: Host) {}
  private async pass<T>(f: () => Promise<T>): Promise<T> {
    this.calls++;
    if (this.gate) await new Promise<void>((r) => this.held.push(r));
    if (this.delayMs) await new Promise((r) => setTimeout(r, Math.random() * this.delayMs));
    return f();
  }
  release(): void {
    this.gate = false;
    for (const r of this.held.splice(0)) r();
  }
  /** Drop the next N replies after the core has processed the request. */
  loseReplies = 0;
  private async lossy<T>(f: () => Promise<T>): Promise<T> {
    const result = await f();
    if (this.loseReplies > 0) {
      this.loseReplies--;
      throw new Error("reply lost (test)");
    }
    return result;
  }
  sync = (d: string, b: string, u: WireUpdate[], t?: string) => this.pass(() => this.lossy(() => this.host.sync(d, b, u, t)));
  undo = (d: string, b: string, t?: string) => this.pass(() => this.lossy(() => this.host.undo(d, b, t)));
  redo = (d: string, b: string, t?: string) => this.pass(() => this.lossy(() => this.host.redo(d, b, t)));
  save = (d: string, b: string, t?: string) => this.pass(() => this.lossy(() => this.host.save(d, b, t)));
  saveAs = (d: string, b: string, p: string, t?: string) => this.pass(() => this.lossy(() => this.host.saveAs(d, b, p, t)));
  spans = (d: string, f: number, t: number) => this.host.spans(d, f, t);
  snapshot = (d: string) => this.host.snapshot(d);
  probe = (d: string, t: string) => this.host.probe(d, t);
  digest = (d: string) => this.host.digest(d);
}

const memoryJournal = (): JournalStore => {
  const m = new Map<string, string>();
  return { get: (k) => m.get(k) ?? null, set: (k, v) => void m.set(k, v), remove: (k) => void m.delete(k) };
};

const sessionJournal: JournalStore = {
  get: (k) => sessionStorage.getItem(k),
  set: (k, v) => sessionStorage.setItem(k, v),
  remove: (k) => sessionStorage.removeItem(k),
};

interface Mounted {
  view: EditorView;
  sync: DocumentSync;
  transport: GatedTransport;
  opened: OpenedDocument;
  destroy(): void;
}

async function mount(host: Host, path: string, journal: JournalStore = memoryJournal(), extra: Extension = []): Promise<Mounted> {
  const opened = await host.open(path);
  const transport = new GatedTransport(host);
  const sync = new DocumentSync(opened.doc, transport, opened.state, {}, { store: journal, key: `st.${host.generation}.${path}` });
  const parent = document.createElement("div");
  parent.style.height = "200px";
  document.body.appendChild(parent);
  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: opened.text,
      extensions: [sync.extensions(), keymap.of(defaultKeymap), EditorView.updateListener.of((u) => sync.observe(u.transactions)), extra],
    }),
  });
  sync.attach(view);
  return {
    view,
    sync,
    transport,
    opened,
    destroy() {
      sync.close();
      view.destroy();
      parent.remove();
    },
  };
}

function type(view: EditorView, text: string, at = view.state.selection.main.head): void {
  let pos = at;
  for (const ch of text) {
    view.dispatch({ changes: { from: pos, insert: ch }, selection: { anchor: pos + ch.length }, userEvent: "input.type" });
    pos += ch.length;
  }
}

async function coreText(host: Host, doc: string): Promise<string> {
  return (await host.snapshot(doc)).text;
}

async function expectError(p: Promise<unknown>, kind: string): Promise<string | null> {
  try {
    await p;
    return `expected ${kind}, got success`;
  } catch (err) {
    if (isBridgeError(err) && err.kind === kind) return null;
    return `expected ${kind}, got ${JSON.stringify(err)}`;
  }
}

/** Why the session store cannot be used here, or null if it can (an engine
 * may refuse storage, e.g. for an opaque origin). */
function storageProblem(): string | null {
  try {
    sessionStorage.getItem(PHASE_KEY);
    return null;
  } catch (err) {
    return `sessionStorage unavailable: ${err instanceof Error ? `${err.name}: ${err.message}` : String(err)}`;
  }
}

export async function runSelftest(host: Host): Promise<void> {
  const noStorage = storageProblem();
  const phase = noStorage ? null : sessionStorage.getItem(PHASE_KEY);
  const results: Case[] = noStorage ? [] : (JSON.parse(sessionStorage.getItem(RESULTS_KEY) ?? "[]") as Case[]);
  const check = async (name: string, f: () => Promise<string | null>) => {
    await host.perfMark(name.slice(0, 60));
    try {
      const problem = await f();
      results.push({ name, ok: problem === null, detail: problem ?? "" });
    } catch (err) {
      results.push({ name, ok: false, detail: err instanceof Error ? `${err.message}` : JSON.stringify(err) });
    }
  };

  if (phase === "after-reload") {
    await afterReload(host, check);
    sessionStorage.removeItem(PHASE_KEY);
    sessionStorage.removeItem(RESULTS_KEY);
    await host.report({ metric: "selftest", ok: results.every((r) => r.ok), results });
    return;
  }

  await check("workbench controls are accessible (names, dialogs, tabs, ids)", async () => {
    const { auditAccessibility } = await import("./a11y");
    const problems = auditAccessibility(document);
    return problems.length ? problems.slice(0, 5).join("; ") : null;
  });

  await check("workspace is restricted and paths stay inside it", async () => {
    if (host.hello.workspace?.trusted !== false) return "new folder should be restricted";
    return (
      (await expectError(host.open("../outside.txt"), "invalid")) ??
      (await expectError(host.open("/etc/passwd"), "invalid"))
    );
  });

  await check("malformed and stale requests are refused", async () => {
    const opened = await host.open("plain.txt");
    const bad = [
      await expectError(host.sync(opened.doc, "abc", []), "invalid"),
      await expectError(host.sync(opened.doc, "-1", []), "invalid"),
      await expectError(host.sync(opened.doc, "999999999999999999999999", []), "invalid"),
      await expectError(host.sync("424242", opened.state.revision, []), "notFound"),
      await expectError(host.sync(opened.doc, "18446744073709551615", []), "invalid"),
      await expectError(host.raw("sync_document", { generation: "0000000000000000", doc: opened.doc, base: "0", updates: [] }), "staleSession"),
      await expectError(
        host.sync(opened.doc, opened.state.revision, [{ changes: [{ from: 0, to: 1_000_000, insert: "" }], hint: "standalone", seal: false, selection: null, secondary: null }]),
        "invalid",
      ),
      await expectError(
        host.sync(opened.doc, opened.state.revision, Array.from({ length: 1025 }, () => ({ changes: [], hint: "standalone" as const, seal: false, selection: null, secondary: null }))),
        "invalid",
      ),
      // Argument objects are closed (deny_unknown_fields): an extra or
      // misspelt field is refused by the IPC layer before the handler runs.
      await expectError(host.raw("document_state", { generation: host.generation, doc: opened.doc, extra: 1 }), "transport"),
      await expectError(host.raw("document_state", { generation: host.generation }), "transport"),
    ].filter((x) => x !== null);
    const after = await host.snapshot(opened.doc);
    if (after.text !== opened.text) bad.push("text changed by refused requests");
    return bad.length ? bad.join("; ") : null;
  });

  await check("commands outside the capability are refused", async () => {
    // No plugin and no core permission is granted: each of these must fail
    // in the IPC layer, before any handler runs.
    const outside: [string, Record<string, unknown>][] = [
      ["plugin:fs|read_text_file", { path: "/etc/passwd" }],
      ["plugin:shell|execute", { program: "sh", args: ["-c", "true"] }],
      ["plugin:app|version", {}],
      ["plugin:window|close", { label: "main" }],
      ["plugin:event|emit", { event: "x", payload: null }],
      ["not_a_command", {}],
    ];
    const allowed: string[] = [];
    for (const [command, args] of outside) {
      try {
        await host.raw(command, args);
        allowed.push(command);
      } catch {
        // refused, as required
      }
    }
    return allowed.length ? `allowed: ${allowed.join(", ")}` : null;
  });

  await check("unicode: astral, combining, RTL and surrogate-split refusal", async () => {
    const m = await mount(host, "unicode.txt");
    try {
      type(m.view, "😀éאב", 0);
      m.view.dispatch({ changes: { from: 2, to: 4, insert: "🚀" } }); // replace "e"+U+0301
      await m.sync.settled();
      const core = await coreText(host, m.opened.doc);
      if (core !== m.view.state.doc.toString()) return `diverged: ${JSON.stringify(core)} vs ${JSON.stringify(m.view.state.doc.toString())}`;
      const split = await expectError(
        host.sync(m.opened.doc, m.sync.confirmedRevision, [{ changes: [{ from: 1, to: 1, insert: "x" }], hint: "standalone", seal: false, selection: null, secondary: null }]),
        "invalid",
      );
      if (split) return `surrogate split: ${split}`;
      return (await coreText(host, m.opened.doc)) === core ? null : "refused split changed the text";
    } finally {
      m.destroy();
    }
  });

  await check("lone CR stays one character, CRLF file shows LF", async () => {
    const cr = await host.open("lone-cr.txt");
    const crlf = await host.open("crlf.txt");
    const st = EditorState.create({ doc: cr.text, extensions: [EditorState.lineSeparator.of("\n")] });
    if (st.doc.length !== cr.state.lenUtf16) return `lone CR length ${st.doc.length} vs core ${cr.state.lenUtf16}`;
    if (st.doc.lines !== 2) return `expected 2 lines, got ${st.doc.lines}`;
    return crlf.text.includes("\r") ? "CRLF leaked into the replica" : null;
  });

  await check("rapid typing (2000 keystrokes, no waiting) converges", async () => {
    const m = await mount(host, "rapid.txt");
    try {
      for (let i = 0; i < 2000; i++) {
        const pos = (i * 7919) % (m.view.state.doc.length + 1);
        // Never between the halves of a surrogate pair.
        const before = pos > 0 ? m.view.state.doc.sliceString(pos - 1, pos).charCodeAt(0) : 0;
        const at = before >= 0xd800 && before <= 0xdbff ? pos + 1 : pos;
        m.view.dispatch({ changes: { from: at, insert: i % 50 === 0 ? "😀" : "k" }, userEvent: "input.type" });
      }
      await m.sync.settled();
      const core = await coreText(host, m.opened.doc);
      return core === m.view.state.doc.toString() ? null : "diverged after rapid typing";
    } finally {
      m.destroy();
    }
  });

  await check("delayed acknowledgements (random 0-40 ms) converge", async () => {
    const m = await mount(host, "delayed.txt");
    try {
      m.transport.delayMs = 40;
      for (let i = 0; i < 200; i++) {
        type(m.view, i % 2 ? "ab" : "c", m.view.state.doc.length);
        if (i % 10 === 0) await nextFrame();
        if (i % 37 === 0) m.view.dispatch({ changes: { from: 0, to: Math.min(2, m.view.state.doc.length) }, userEvent: "delete.backward" });
      }
      await m.sync.settled();
      const core = await coreText(host, m.opened.doc);
      return core === m.view.state.doc.toString() ? null : "diverged with delays";
    } finally {
      m.destroy();
    }
  });

  await check("backend edit while local edits are unconfirmed: both kept, no loss", async () => {
    const m = await mount(host, "conflict.txt");
    try {
      // Confirmed state "base\n". Hold the editor's next request.
      m.transport.gate = true;
      type(m.view, "LOCAL", m.view.state.doc.length);
      await new Promise((r) => setTimeout(r, 20));
      // Another writer (stands in for an AI edit, rename or second view)
      // changes the core at the confirmed revision.
      const other = await host.sync(m.opened.doc, m.opened.state.revision, [
        { changes: [{ from: 0, to: 0, insert: "REMOTE " }], hint: "standalone", seal: false, selection: null, secondary: null },
      ]);
      if (other.status !== "applied") return `remote write not applied: ${other.status}`;
      m.transport.release();
      await m.sync.settled();
      const core = await coreText(host, m.opened.doc);
      const local = m.view.state.doc.toString();
      if (core !== local) return `diverged: ${JSON.stringify(core)} vs ${JSON.stringify(local)}`;
      return core === "REMOTE base\nLOCAL" ? null : `unexpected merge ${JSON.stringify(core)}`;
    } finally {
      m.destroy();
    }
  });

  await check("undo and redo run in the core after pending edits", async () => {
    const m = await mount(host, "undo.txt");
    try {
      type(m.view, "hello", 0);
      m.sync.undo(); // queued behind the unconfirmed typing
      await m.sync.settled();
      const afterUndo = m.view.state.doc.toString();
      if (afterUndo !== (await coreText(host, m.opened.doc))) return "diverged after undo";
      if (afterUndo !== "") return `typing should undo as one step, got ${JSON.stringify(afterUndo)}`;
      m.sync.redo();
      await m.sync.settled();
      if (m.view.state.doc.toString() !== "hello") return "redo did not restore";
      // Undo while the core is ahead: typing held, undo after it.
      m.transport.gate = true;
      m.view.dispatch({ selection: { anchor: 5 } });
      type(m.view, " world", 5);
      m.sync.undo();
      m.transport.release();
      await m.sync.settled();
      // The core groups typing by word: " world" is undone as "world",
      // then " " (the same steps the egui editor gives).
      const t = m.view.state.doc.toString();
      if (t !== (await coreText(host, m.opened.doc)) || t !== "hello ") return `after gated undo: ${JSON.stringify(t)}`;
      m.sync.undo();
      await m.sync.settled();
      const t2 = m.view.state.doc.toString();
      return t2 === "hello" && t2 === (await coreText(host, m.opened.doc)) ? null : `second undo: ${JSON.stringify(t2)}`;
    } finally {
      m.destroy();
    }
  });

  await check("find and replace run in the core; the editor follows", async () => {
    const m = await mount(host, "find.txt");
    try {
      const q = { pattern: "cat", regex: false, caseSensitive: false, wholeWord: false };
      const found = await host.find(m.opened.doc, q);
      if (JSON.stringify(found.matches) !== "[[0,3],[4,7]]") return `matches ${JSON.stringify(found.matches)}`;
      const one = await host.replace(m.opened.doc, q, "dog", found.revision, [4, 7]);
      if (one.status !== "replaced") return `replace one: ${one.status}`;
      const stale = await host.replace(m.opened.doc, q, "dog", found.revision, null);
      if (stale.status !== "stale") return "an old revision must be refused";
      const now = await host.find(m.opened.doc, q);
      m.sync.backendChanged(now.revision);
      const all = await host.replace(m.opened.doc, q, "dog", now.revision, null);
      if (all.status !== "replaced" || all.count !== 1) return `replace all: ${JSON.stringify(all)}`;
      m.sync.backendChanged(String(BigInt(now.revision) + 1n));
      await m.sync.settled();
      const text = m.view.state.doc.toString();
      return text === "dog dog\n" && text === (await coreText(host, m.opened.doc)) ? null : `editor shows ${JSON.stringify(text)}`;
    } finally {
      m.destroy();
    }
  });

  await check("multi-cursor typing is one core undo step; every caret restored", async () => {
    const m = await mount(host, "multi.txt", memoryJournal(), EditorState.allowMultipleSelections.of(true));
    try {
      const carets = [1, 3, 5].map((p) => EditorSelection.cursor(p));
      m.view.dispatch({ selection: EditorSelection.create(carets, 0) });
      for (const ch of "xyz") m.view.dispatch(m.view.state.update(m.view.state.replaceSelection(ch), { userEvent: "input.type" }));
      await m.sync.settled();
      const typed = await coreText(host, m.opened.doc);
      if (typed !== "axyz\nbxyz\ncxyz\n") return `typed: ${JSON.stringify(typed)}`;
      const state = await host.state(m.opened.doc);
      if (state.secondary.length !== 2) return `core keeps ${state.secondary.length + 1} carets, expected 3`;
      m.sync.undo();
      await m.sync.settled();
      const undone = m.view.state.doc.toString();
      if (undone !== "a\nb\nc\n" || undone !== (await coreText(host, m.opened.doc))) return `one undo: ${JSON.stringify(undone)}`;
      const heads = m.view.state.selection.ranges.map((r) => r.head).sort((x, y) => x - y);
      return JSON.stringify(heads) === "[1,3,5]" ? null : `carets after undo: ${JSON.stringify(heads)}`;
    } finally {
      m.destroy();
    }
  });

  await check("two views of one document converge; closing one keeps the other working", async () => {
    const a = await mount(host, "views.txt");
    const b = await mount(host, "views.txt", memoryJournal());
    try {
      if (a.opened.doc !== b.opened.doc) return "two core documents for one file";
      type(a.view, "one ", 0);
      await a.sync.settled();
      b.sync.backendChanged(a.sync.confirmedRevision);
      type(b.view, "two ", 0);
      await b.sync.settled();
      a.sync.backendChanged(b.sync.confirmedRevision);
      await Promise.all([a.sync.settled(), b.sync.settled()]);
      const core = await coreText(host, a.opened.doc);
      if (a.view.state.doc.toString() !== core || b.view.state.doc.toString() !== core) return "views diverged";
      if (!core.includes("one ") || !core.includes("two ")) return `lost an edit: ${JSON.stringify(core)}`;
      // Close view a on the host: b's document stays open and editable.
      await host.close(a.opened.doc, false);
      type(b.view, "!", b.view.state.doc.length);
      await b.sync.settled();
      if ((await coreText(host, b.opened.doc)) !== b.view.state.doc.toString()) return "b diverged after a closed";
      await host.close(b.opened.doc, true);
      const gone = await expectError(host.state(b.opened.doc), "notFound");
      return gone ? `after the last view: ${gone}` : null;
    } finally {
      a.destroy();
      b.destroy();
    }
  });

  await check("a split shares one replica: edits in either view reach the core once", async () => {
    const m = await mount(host, "split.txt", memoryJournal(), leaderMirror);
    const parent = document.createElement("div");
    document.body.appendChild(parent);
    const follower = createFollower(parent, m, m.transport, () => ({ autoIndent: false, autoClose: false }), false);
    const views = () => [m.view.state.doc.toString(), follower.view.state.doc.toString()];
    try {
      type(follower.view, "A", 0);
      type(m.view, "B", m.view.state.doc.length);
      type(follower.view, "C", 1);
      await m.sync.settled();
      const core = await coreText(host, m.opened.doc);
      if (core !== "ACsplit\nB") return `core has ${JSON.stringify(core)}`;
      if (views().some((v) => v !== core)) return `views show ${JSON.stringify(views())}`;
      // Undo from the follower runs in the core and both views follow.
      m.sync.undo();
      await m.sync.settled();
      const undone = await coreText(host, m.opened.doc);
      if (views().some((v) => v !== undone)) return `after undo: ${JSON.stringify(views())} vs ${JSON.stringify(undone)}`;
      // A backend change reaches both views through the one replica.
      const q = { pattern: "split", regex: false, caseSensitive: true, wholeWord: false };
      const found = await host.find(m.opened.doc, q);
      await host.replace(m.opened.doc, q, "SPLIT", found.revision, null);
      m.sync.backendChanged(String(BigInt(found.revision) + 1n));
      await m.sync.settled();
      const after = await coreText(host, m.opened.doc);
      return after.includes("SPLIT") && views().every((v) => v === after) ? null : `after replace: ${JSON.stringify(views())}`;
    } finally {
      follower.destroy();
      parent.remove();
      m.destroy();
    }
  });

  await check("themes repaint through CSS variables; provider decorations carry the revision", async () => {
    if (!host.has("appearance") || !host.has("decorations")) return "host lacks appearance or decorations";
    const m = await mount(host, "deco.txt", memoryJournal(), providerField);
    const before = await host.appearance();
    const rgb = (hex: string) => {
      const n = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
      return `rgb(${n.join(", ")})`;
    };
    const editorBg = () => getComputedStyle(m.view.dom).backgroundColor;
    try {
      applyAppearance(before);
      if (editorBg() !== rgb(before.editor.background)) return `editor ${editorBg()} vs theme ${before.editor.background}`;
      const other = toggledTheme(before);
      if (!other) return "no theme to switch to";
      const after = await host.setTheme(other);
      applyAppearance(after);
      // Same view, no reopen: only the variables changed.
      if (editorBg() !== rgb(after.editor.background)) return `after switch: ${editorBg()} vs ${after.editor.background}`;
      if (after.editor.background === before.editor.background) return "themes share a background";
      const reply = await host.decorations(m.opened.doc, 0, 1);
      if (reply.revision !== m.sync.confirmedRevision) return `revision ${reply.revision} vs ${m.sync.confirmedRevision}`;
      const set = providerDecorations(m.view.state, reply.items, m.sync.confirmedLen);
      let shown = "";
      set?.between(0, m.view.state.doc.length, (a, b) => void (shown += m.view.state.sliceDoc(a, b)));
      return shown === "TODO" ? null : `decorated ${JSON.stringify(shown)} from ${JSON.stringify(reply.items)}`;
    } finally {
      await host.setTheme(before.theme.id).then(applyAppearance, () => undefined);
      m.destroy();
    }
  });

  await check("save waits for pending edits; CRLF and BOM kept", async () => {
    const m = await mount(host, "crlf.txt");
    try {
      type(m.view, "zero\n", 0);
      m.sync.save(); // before the typing is confirmed
      await m.sync.settled();
      for (let i = 0; i < 100; i++) {
        const s = await host.state(m.opened.doc);
        if (!s.dirty) return null;
        await new Promise((r) => setTimeout(r, 20));
      }
      return "document still dirty after save";
    } finally {
      m.destroy();
    }
  });

  await check("save as, reload and close with unsaved changes", async () => {
    const m = await mount(host, "life.txt");
    const doc = m.opened.doc;
    try {
      type(m.view, "edited ", 0);
      // Queued behind the typing; refusals come back once, nothing retried.
      if ((await m.sync.saveAs("crlf.txt")).ok) return "save as overwrote an existing file";
      if ((await m.sync.saveAs("../escape.txt")).ok) return "save as left the workspace";
      const saved = await m.sync.saveAs("sub/life-copy.txt");
      if (!saved.ok || saved.path !== "sub/life-copy.txt") return `save as: ${JSON.stringify(saved)}`;
      if ((await host.state(doc)).dirty) return "still dirty after save as";
      type(m.view, "more ", 0);
      await m.sync.settled();
      const close = await expectError(host.close(doc, false), "refused");
      if (close) return `close with unsaved changes: ${close}`;
      const reload = await expectError(host.reload(doc, false), "refused");
      if (reload) return `reload with unsaved changes: ${reload}`;
      // Discard and reload: the file at its new place, as saved.
      await host.reload(doc, true);
      for (let i = 0; i < 100 && (await host.state(doc)).dirty; i++) await new Promise((r) => setTimeout(r, 20));
      m.sync.backendChanged((await host.state(doc)).revision);
      await m.sync.settled();
      if (m.view.state.doc.toString() !== "edited life\n") return `after reload: ${JSON.stringify(m.view.state.doc.toString())}`;
      await host.close(doc, false);
      const gone = await expectError(host.state(doc), "notFound");
      return gone ? `clean close: ${gone}` : null;
    } finally {
      m.destroy();
    }
  });

  await check("recovery: nothing from earlier sessions; unknown snapshots refused", async () => {
    const list = await host.listRecoverable();
    if (list.length !== 0) return `fresh config offers ${JSON.stringify(list)}`;
    const unknown = await expectError(host.recover("no-such-snapshot"), "refused");
    if (unknown) return `unknown key: ${unknown}`;
    const empty = await expectError(host.recover(""), "invalid");
    return empty ? `empty key: ${empty}` : null;
  });

  await check("trust and sharing grants need native confirmation; revoking does not", async () => {
    const before = host.hello.workspace;
    if (!before || before.trusted || !before.sharing) return `unexpected defaults ${JSON.stringify(before)}`;
    // Unattended: no dialog can be shown, so the page alone cannot grant.
    const trust = await expectError(host.setPermission("trust", true), "refused");
    if (trust) return `trust grant: ${trust}`;
    const revoked = await host.setPermission("sharing", false);
    if (revoked.status !== "changed" || revoked.workspace.sharing) return `revoke: ${JSON.stringify(revoked)}`;
    const regrant = await expectError(host.setPermission("sharing", true), "refused");
    if (regrant) return `sharing grant: ${regrant}`;
    const bad = await expectError(host.raw("set_workspace_permission", { generation: host.generation, permission: "everything", granted: true }), "transport");
    return bad ? `unknown permission: ${bad}` : null;
  });

  await check("another folder opens only through the native chooser", async () => {
    // Unattended runs never show a dialog, so the page alone cannot switch,
    // not even when it asks to discard unsaved changes (`force`).
    const m = await mount(host, "views.txt");
    try {
      type(m.view, "unsaved ", 0);
      await m.sync.settled();
      const first = await host.switchWorkspace(false);
      if (first.status !== "unsaved") return `unsaved documents not reported: ${JSON.stringify(first)}`;
      const refused = await expectError(host.switchWorkspace(true), "refused");
      if (refused) return refused;
      if (!(await host.state(m.opened.doc)).dirty) return "unsaved changes were discarded";
      return (await host.listFiles()).includes("views.txt") ? null : "the workspace changed";
    } finally {
      m.destroy();
    }
  });

  await check("unconfirmed edits are bounded: typing pauses, nothing is lost", async () => {
    const m = await mount(host, "bounded.txt");
    try {
      m.transport.gate = true;
      // Each dispatch is its own unconfirmed update.
      for (let i = 0; i <= MAX_UNCONFIRMED; i++) m.view.dispatch({ changes: { from: 0, insert: "b" }, userEvent: "input.paste" });
      await new Promise((r) => setTimeout(r, 30));
      const frozen = m.view.state.readOnly;
      m.transport.release();
      await m.sync.settled();
      await nextFrame();
      const core = await coreText(host, m.opened.doc);
      if (!frozen) return "editor did not pause at the limit";
      if (m.view.state.readOnly) return "editor stayed read-only after draining";
      return core.length === MAX_UNCONFIRMED + 1 ? null : `lost edits: core has ${core.length}`;
    } finally {
      m.destroy();
    }
  });

  await check("lost acknowledgements: edits and undo are not repeated", async () => {
    const m = await mount(host, "lost.txt");
    try {
      m.transport.loseReplies = 1; // the core applies it, the reply is dropped
      type(m.view, "once", 0);
      await m.sync.settled();
      let core = await coreText(host, m.opened.doc);
      if (core !== "once" || m.view.state.doc.toString() !== core) return `after lost edit reply: ${JSON.stringify(core)}`;
      type(m.view, " twice", 4);
      await m.sync.settled();
      m.transport.loseReplies = 1;
      m.sync.undo();
      await m.sync.settled();
      core = await coreText(host, m.opened.doc);
      if (core !== m.view.state.doc.toString()) return "diverged after lost undo reply";
      if (core !== "once ") return `undo ran ${core === "once" ? "twice" : "wrongly"}: ${JSON.stringify(core)}`;
      return null;
    } finally {
      m.destroy();
    }
  });

  await check("content digest agrees with the core; a stale journal probe is refused later", async () => {
    const m = await mount(host, "digest.txt");
    try {
      type(m.view, "\u{1F600}e\u0301", 0);
      await m.sync.settled();
      if (!(await m.sync.verify())) return "digest differs from the core after syncing";
      const probe = await host.probe(m.opened.doc, "selftest:never-sent");
      if (probe.status !== "notApplied") return `probe: ${JSON.stringify(probe)}`;
      const state = await host.state(m.opened.doc);
      return await expectError(
        host.sync(m.opened.doc, state.revision, [{ changes: [{ from: 0, to: 0, insert: "late" }], hint: "standalone", seal: false, selection: null, secondary: null }], "selftest:never-sent"),
        "invalid",
      );
    } finally {
      m.destroy();
    }
  });

  await check("syntax spans are tagged with the core revision", async () => {
    const opened = await host.open("main.rs");
    for (let i = 0; i < 50; i++) {
      const reply = await host.spans(opened.doc, 0, 10);
      if (reply.spans.length > 0) {
        if (reply.revision !== opened.state.revision) return "revision mismatch";
        return reply.spans.some(([, , k]) => k === "keyword") ? null : "no keyword span";
      }
      await new Promise((r) => setTimeout(r, 20));
    }
    return "no spans from the core within 1 s";
  });

  // Reload phase: leave an unconfirmed edit in the session journal, then
  // reload the WebView. The next page load replays it.
  if (noStorage) {
    // Without a session store there is no journal to replay: report both
    // reload cases as failed instead of reloading into an unknown state.
    results.push({ name: "prepare reload with an unconfirmed edit", ok: false, detail: noStorage });
    results.push({ name: "frontend reload: same session, journaled edit replayed", ok: false, detail: noStorage });
    await host.report({ metric: "selftest", ok: false, results });
    return;
  }
  await check("prepare reload with an unconfirmed edit", async () => {
    const m = await mount(host, "reload.txt", sessionJournal);
    m.transport.gate = true;
    type(m.view, "kept across reload ", 0);
    await new Promise((r) => setTimeout(r, 20)); // journal written in a microtask
    return sessionStorage.getItem(`st.${host.generation}.reload.txt`) ? null : "journal not written";
  });
  sessionStorage.setItem(RESULTS_KEY, JSON.stringify(results));
  sessionStorage.setItem(PHASE_KEY, "after-reload");
  location.reload();
}

async function afterReload(host: Host, check: (name: string, f: () => Promise<string | null>) => Promise<void>) {
  await check("frontend reload: same session, journaled edit replayed", async () => {
    const m = await mount(host, "reload.txt", sessionJournal);
    try {
      await m.sync.settled();
      const core = await coreText(host, m.opened.doc);
      if (core !== m.view.state.doc.toString()) return "diverged after reload";
      return core.startsWith("kept across reload ") ? null : `edit lost: ${JSON.stringify(core)}`;
    } finally {
      m.destroy();
    }
  });
}

