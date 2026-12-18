// --perf-workload NAME (task 013): one workload of the frontend comparison,
// driven by scripts/workloads.py, which generates the folder, samples
// process-tree memory and CPU at each "progress" mark and answers native
// dialogs. The egui app runs the same workloads (apps/desktop/src/
// perf_workloads.rs).
//
// A step's time runs from the action to the second animation frame after
// its result is in the view (the result's frame has been produced): the
// same rule as the `ready` mark. It is not input-to-photon latency.
import { EditorSelection } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { Host } from "../bridge/host";
import type { EditorHandle } from "../editor/Editor";
import { diagnosticsField } from "../editor/diagnostics";
import { breakpointsField } from "../editor/decorations";
import { foldedRanges, foldEffect } from "@codemirror/language";
import { arrivalAfter, meter, resetMeter } from "../bridge/metering";
import { nextFrame, stats, type Stats } from "./stats";

/** What the workbench exposes to the workloads. */
export interface WorkloadDriver {
  host: Host;
  /** Open a workspace file in a tab; resolves when its editor exists. */
  open(path: string): Promise<EditorHandle>;
  /** Run a command as the palette would. */
  command(id: string): Promise<void>;
  active(): EditorHandle | null;
  toggleSplit(doc: string): void;
  /** The follower view of a split document, once mounted. */
  splitView(doc: string): EditorView | null;
  closeActive(): Promise<void>;
  /** Make an open document the active tab. */
  activate(doc: string): void;
  /** Open the n-th recent folder (as File > Open Recent does). */
  openRecent(index: number): Promise<void>;
  workspaceName(): string | null;
}

const TIMEOUT_MS = 120_000;

async function painted(): Promise<void> {
  await nextFrame();
  await nextFrame();
}

async function until(what: string, ok: () => boolean, timeout = TIMEOUT_MS): Promise<void> {
  const start = performance.now();
  while (!ok()) {
    const now = performance.now();
    if (now - start > timeout) throw new Error(`timed out waiting for ${what}`);
    // Fine-grained at first (step timing), then gentler for long waits.
    await new Promise((r) => setTimeout(r, now - start < 200 ? 2 : 10));
  }
}

class Steps {
  readonly samples: Record<string, number[]> = {};
  async time(label: string, step: () => Promise<void>): Promise<number> {
    const t0 = performance.now();
    await step();
    await painted();
    const ms = performance.now() - t0;
    (this.samples[label] ??= []).push(ms);
    return ms;
  }
  async timeAndGet<T>(label: string, step: () => Promise<T>): Promise<T> {
    let out: T | undefined;
    await this.time(label, async () => {
      out = await step();
    });
    return out as T;
  }
  add(label: string, ms: number): void {
    (this.samples[label] ??= []).push(ms);
  }
  report(): Record<string, Stats | null> {
    return Object.fromEntries(Object.entries(this.samples).map(([k, v]) => [k, stats(v)]));
  }
}

/** Frame intervals while `during` runs (long frames show jank). */
async function frameIntervals<T>(during: () => Promise<T>): Promise<{ result: T; frames: Stats | null }> {
  const intervals: number[] = [];
  let running = true;
  let last = performance.now();
  const tick = (t: number) => {
    intervals.push(t - last);
    last = t;
    if (running) requestAnimationFrame(tick);
  };
  requestAnimationFrame((t) => {
    last = t;
    requestAnimationFrame(tick);
  });
  try {
    return { result: await during(), frames: stats(intervals) };
  } finally {
    running = false;
  }
}

function type(view: EditorView, text: string) {
  const at = view.state.selection.main.head;
  view.dispatch({
    changes: { from: at, insert: text },
    selection: { anchor: at + text.length },
    userEvent: "input.type",
    scrollIntoView: true,
  });
}

function caretTo(view: EditorView, pos: number) {
  view.dispatch({ selection: { anchor: pos }, effects: EditorView.scrollIntoView(pos, { y: "center" }) });
}

function chars(n: number): string[] {
  return Array.from({ length: n }, (_, i) => (i % 6 === 5 ? " " : "x"));
}

type Workload = (d: WorkloadDriver, steps: Steps, extra: Record<string, unknown>) => Promise<void>;

const MANY_ALL = Array.from({ length: 100 }, (_, i) => `many/f${String(i).padStart(2, "0")}.rs`);
const MANY = MANY_ALL.slice(0, 50);

/** The `files` workload (H04), as in apps/desktop/src/perf_workloads.rs. */
const FILES: [string, string][] = [
  ["files/min.js", "minjs"],
  ["files/data.min.json", "minjson"],
  ["files/Cargo.lock", "lock"],
  ["files/app.log", "log"],
  ["files/unicode.txt", "unicode"],
  ["files/f50m.txt", "f50m"],
];

/** Type `text` and time both the frame and the core's acknowledgement. */
async function typeAndAck(steps: Steps, handle: EditorHandle, text: string, frameLabel: string, ackLabel = "core_ack"): Promise<void> {
  const t0 = performance.now();
  await steps.time(frameLabel, async () => {
    // The synchronous part: CodeMirror's update, the extensions' update
    // listeners and the DOM update (layout and paint follow in the frame).
    const d0 = performance.now();
    type(handle.view, text);
    steps.add(`${frameLabel}_dispatch`, performance.now() - d0);
  });
  await until("core acknowledgement", () => handle.sync.unconfirmed() === 0, 30_000);
  steps.add(ackLabel, performance.now() - t0);
}

/** Deterministic pseudo-random sequence (xorshift32). */
function random(seed: number): () => number {
  let x = seed >>> 0 || 1;
  return () => {
    x ^= x << 13;
    x >>>= 0;
    x ^= x >>> 17;
    x ^= x << 5;
    x >>>= 0;
    return x / 0x1_0000_0000;
  };
}

const WORKLOADS: Record<string, Workload> = {
  // 50 documents opened one after another.
  async open50(d, steps) {
    await mark(d, "start");
    for (const path of MANY) await steps.time("open", async () => void (await d.open(path)));
    await mark(d, "end");
  },

  // Tab switching across 50 open documents.
  async tabs(d, steps, extra) {
    for (const path of MANY) await d.open(path);
    await painted();
    await mark(d, "start");
    for (let i = 0; i < 100; i++) {
      const before = d.active()?.sync.doc;
      const t0 = performance.now();
      const committed = shownSlotHidden();
      await steps.time("switch", async () => {
        await d.command("app.nextTab");
        await until("next tab", () => d.active()?.sync.doc !== before);
      });
      steps.add("switch_commit", (await committed) - t0);
      // The measurement's own floor: two frames with nothing to do; and
      // the cost of repainting the shown editor with no script or layout
      // work (a background change), to separate painting from the rest.
      await steps.time("frame_floor", async () => undefined);
      await steps.time("repaint_editor", async () => {
        document.body.classList.toggle("perf-repaint");
      });
    }
    extra.live_views = document.querySelectorAll(".editor-slot .cm-editor").length;
    await mark(d, "end");
  },

  // Scrolling a 900 KB Rust file with indent guides (and the core's
  // Rainbow Brackets colours when that extension is enabled).
  async scroll(d, steps) {
    const { view } = await steps.timeAndGet("open", () => d.open("big.rs"));
    await mark(d, "start");
    let line = 1;
    for (let i = 0; i < 100; i++) {
      line = Math.min(view.state.doc.lines, line + 40);
      const pos = view.state.doc.line(line).from;
      await steps.time("page", async () => {
        const d0 = performance.now();
        caretTo(view, pos);
        steps.add("page_dispatch", performance.now() - d0);
      });
    }
    await mark(d, "end");
  },

  // A 10 MB file: open, go to the end, type there.
  async large(d, steps) {
    await mark(d, "start");
    const handle = await steps.timeAndGet("open", () => d.open("huge.txt"));
    const { view } = handle;
    await steps.time("to_end", async () => caretTo(view, view.state.doc.length));
    for (const c of chars(50)) await typeAndAck(steps, handle, c, "type");
    await mark(d, "end");
  },

  // One 1 MB line: open, caret to its end, type there.
  async longline(d, steps) {
    await mark(d, "start");
    const handle = await steps.timeAndGet("open", () => d.open("line.txt"));
    const { view } = handle;
    await steps.time("to_end", async () => caretTo(view, view.state.doc.length));
    for (const c of chars(50)) await typeAndAck(steps, handle, c, "type");
    await mark(d, "end");
  },

  // Idle (H08): with a file open and settled, what still happens in the
  // page over 10 s: bridge calls, events and renders. It counts no
  // animation frames on purpose, because a requestAnimationFrame loop would
  // itself keep WebKit drawing; scripts/idle_cpu.py measures idle CPU.
  async idle(d, steps, extra) {
    await d.open("main.rs");
    await new Promise((r) => setTimeout(r, 5000));
    await mark(d, "start");
    resetMeter(true);
    await new Promise((r) => setTimeout(r, 10_000));
    extra.idle_calls = meter.calls;
    extra.idle_events = meter.events;
    extra.idle_by_command = { ...meter.byCommand };
    extra.idle_by_event = { ...meter.byEvent };
    extra.idle_renders = { ...meter.renders };
    steps.add("idle_window", 10_000);
    await mark(d, "end");
  },

  // Bridge round trips (H06): a trivial command, one viewport of syntax
  // spans, and a burst of concurrent calls, with the page otherwise idle.
  async ipc(d, steps) {
    const handle = await d.open("big.rs");
    const doc = handle.sync.doc;
    await painted();
    await mark(d, "start");
    for (let i = 0; i < 200; i++) await steps.time("debug_state", async () => void (await d.host.debugState()));
    // Without waiting for frames: the bridge alone.
    for (let i = 0; i < 200; i++) {
      const t0 = performance.now();
      await d.host.debugState();
      steps.add("debug_state_no_frame", performance.now() - t0);
    }
    for (let i = 0; i < 100; i++) {
      const t0 = performance.now();
      await d.host.spans(doc, i * 10, i * 10 + 60);
      steps.add("spans_60_lines", performance.now() - t0);
    }
    for (let i = 0; i < 20; i++) {
      const t0 = performance.now();
      await Promise.all(Array.from({ length: 10 }, () => d.host.debugState()));
      steps.add("burst_10", performance.now() - t0);
    }
    await mark(d, "end");
  },

  // Kinds of large and long-line files (H04): open, go to the end, type.
  async files(d, steps) {
    await mark(d, "start");
    for (const [path, key] of FILES) {
      const handle = await steps.timeAndGet(`${key}_open`, () => d.open(path));
      await steps.time(`${key}_to_end`, async () => caretTo(handle.view, handle.view.state.doc.length));
      for (const c of chars(10)) await typeAndAck(steps, handle, c, `${key}_type`, `${key}_ack`);
      await d.closeActive();
    }
    await mark(d, "end");
  },

  // 100 documents opened one after another.
  async open100(d, steps, extra) {
    await mark(d, "start");
    for (const path of MANY_ALL) await steps.time("open", async () => void (await d.open(path)));
    extra.live_views = document.querySelectorAll(".editor-slot .cm-editor").length;
    await mark(d, "end");
  },

  // Tab switching in a fixed pseudo-random order across 50 documents.
  async tabsrandom(d, steps) {
    const docs: string[] = [];
    for (const path of MANY) docs.push((await d.open(path)).sync.doc);
    await painted();
    const next = random(2026);
    await mark(d, "start");
    for (let i = 0; i < 100; i++) {
      const before = d.active()?.sync.doc;
      let doc = docs[Math.floor(next() * docs.length)]!;
      if (doc === before) doc = docs[(docs.indexOf(doc) + 1) % docs.length]!;
      const t0 = performance.now();
      const committed = shownSlotHidden();
      await steps.time("switch", async () => {
        d.activate(doc);
        await until("tab", () => d.active()?.sync.doc === doc);
      });
      steps.add("switch_commit", (await committed) - t0);
    }
    await mark(d, "end");
  },

  // Editor lifecycle (H03): a document whose view was parked keeps its
  // text, selection, folds, scroll position and breakpoints, and backend
  // changes (a core undo) reach it while parked.
  async lifecycle(d, steps, extra) {
    const h0 = await d.open(MANY[0]!);
    const doc0 = h0.sync.doc;
    await mark(d, "start");
    let view = h0.view;
    caretTo(view, view.state.doc.line(60).to);
    type(view, " // kept");
    await until("core acknowledgement", () => h0.sync.unconfirmed() === 0, 30_000);
    view.dispatch({ effects: foldEffect.of({ from: view.state.doc.line(10).to, to: view.state.doc.line(20).to }) });
    const sel = EditorSelection.create([EditorSelection.range(view.state.doc.line(70).from + 4, view.state.doc.line(71).from + 9)]);
    view.dispatch({ selection: sel, effects: EditorView.scrollIntoView(view.state.doc.line(110).from, { y: "start" }) });
    await d.host.toggleBreakpoint(doc0, 30);
    await until("breakpoint shown", () => h0.view.state.field(breakpointsField, false)?.has(30) ?? false, 10_000);
    await painted();
    const before = snapshot(h0.view);
    const parkAll = async () => {
      for (const path of MANY.slice(1, 9)) {
        const h = await d.open(path);
        d.activate(h.sync.doc);
        await painted();
      }
      if (slotLive(doc0)) throw new Error("the first editor was not parked");
    };
    await parkAll();
    extra.live_views = document.querySelectorAll(".editor-slot .cm-editor").length;
    extra.open_documents = document.querySelectorAll(".editor-slot").length;
    await steps.time("unpark", async () => {
      d.activate(doc0);
      await until("first tab", () => d.active()?.sync.doc === doc0 && slotLive(doc0));
    });
    const after = snapshot(h0.view);
    for (const key of Object.keys(before) as (keyof typeof before)[]) {
      const ok = key === "scrollTop" ? Math.abs(before[key] - after[key]) <= 2 : before[key] === after[key];
      if (!ok) throw new Error(`parking lost ${key}: ${String(before[key])} -> ${String(after[key])}`);
    }
    // A backend change while parked: undo in the core, then redo.
    await parkAll();
    h0.sync.undo();
    await new Promise((r) => setTimeout(r, 300));
    if (slotLive(doc0)) throw new Error("the undo rebuilt the parked view");
    d.activate(doc0);
    await until("undo shown", () => !h0.view.state.doc.toString().includes("// kept"), 10_000);
    h0.sync.redo();
    await until("redo shown", () => h0.view.state.doc.toString().includes("// kept"), 10_000);
    extra.preserved = Object.keys(before);
    await mark(d, "end");
  },

  // Opening and closing the 900 KB file 30 times (resource reclamation).
  async cycles(d, steps) {
    await d.open("main.rs");
    await mark(d, "start");
    for (let i = 0; i < 30; i++) {
      const doc = (await steps.timeAndGet("open", () => d.open("big.rs"))).sync.doc;
      await steps.time("close", async () => {
        await d.closeActive();
        await until("closed", () => d.active()?.sync.doc !== doc);
      });
      if (i === 9) await mark(d, "after_10");
    }
    await mark(d, "end");
  },

  // Ten carets in the 900 KB file, typing 50 characters at each.
  async multiselect(d, steps, extra) {
    const handle = await d.open("big.rs");
    const { view } = handle;
    const ranges = Array.from({ length: 10 }, (_, i) => EditorSelection.cursor(view.state.doc.line(1 + i * 100).to));
    view.dispatch({ selection: EditorSelection.create(ranges), scrollIntoView: true });
    await painted();
    await mark(d, "start");
    for (const c of chars(50)) await typeAndAck(steps, handle, c, "type");
    extra.carets = view.state.selection.ranges.length;
    await mark(d, "end");
  },

  // Switching between two folders ten times, opening a file in each.
  async workspace(d, steps) {
    await d.open("main.rs");
    await mark(d, "start");
    for (let i = 0; i < 10; i++) {
      const before = d.workspaceName();
      await steps.time("switch", async () => {
        await d.openRecent(1);
        await until("other folder", () => d.workspaceName() !== before && d.workspaceName() !== null);
      });
      await steps.time("open_after_switch", async () => void (await d.open(i % 2 === 0 ? "f00.rs" : "main.rs")));
      if (i === 1) await mark(d, "after_2");
    }
    await mark(d, "end");
  },

  // Two views of the 900 KB file; typing in one shows in both.
  async split(d, steps) {
    const handle = await d.open("big.rs");
    const doc = handle.sync.doc;
    await mark(d, "start");
    await steps.time("split", async () => {
      d.toggleSplit(doc);
      await until("split view", () => d.splitView(doc) !== null);
    });
    const follower = d.splitView(doc)!;
    caretTo(handle.view, handle.view.state.doc.line(Math.min(2000, handle.view.state.doc.lines)).from);
    await painted();
    for (const c of chars(100)) {
      await steps.time("type_both", async () => {
        const want = handle.view.state.doc.length + 1;
        type(handle.view, c);
        await until("follower", () => follower.state.doc.length === want);
      });
    }
    await mark(d, "end");
  },

  // A terminal printing 200,000 lines.
  async terminal(d, steps, extra) {
    await d.command("terminal.new");
    await until("terminal", () => document.querySelector(".terminal-input") !== null);
    const [term] = await waitFor(() => d.host.terminalList(), (l) => l.length > 0);
    const rows = () => document.querySelector(".terminal-rows")?.textContent ?? "";
    await d.host.terminalInput(term!.id, { kind: "text", text: "echo rea''dy\r" });
    await until("shell", () => rows().includes("ready"), 30_000);
    await painted();
    await mark(d, "start");
    const { frames } = await frameIntervals(() =>
      steps.time("flood", async () => {
        await d.host.terminalInput(term!.id, { kind: "text", text: "seq 1 200000; echo flood-$((40+2))\r" });
        await until("flood output", () => rows().includes("flood-42"));
      }),
    );
    extra.frame_interval = frames;
    await mark(d, "end");
  },

  // AI chat: a streamed answer of about 2,000 chunks from a local fake
  // provider. The request goes out only after the native confirmation,
  // which the driver answers.
  async ai(d, steps, extra) {
    const { view } = await d.open("main.rs");
    await d.command("ai.toggleChat");
    await until("chat panel", () => document.querySelector(".ai-view") !== null, 30_000);
    view.dispatch({ selection: { anchor: view.state.doc.line(2).from, head: view.state.doc.line(2).to } });
    await d.command("ai.explainSelection");
    await until("preview", () => findButton("Send…") !== null, 30_000);
    await mark(d, "start");
    findButton("Send…")!.click();
    await mark(d, "approve");
    const answer = () => document.querySelector(".ai-turns")?.textContent ?? "";
    await until("first chunk", () => answer().includes("chunk-0 "), 60_000);
    const { frames } = await frameIntervals(() =>
      steps.time("stream", async () => {
        await until("end of stream", () => answer().includes("END-OF-STREAM"), 120_000);
      }),
    );
    extra.frame_interval = frames;
    extra.answer_chars = answer().length;
    await mark(d, "end");
  },

  // Language services: diagnostics from a language server after each
  // edit, then the server's idle shutdown once its file is closed.
  async language(d, steps, extra) {
    await mark(d, "start");
    const { view } = await steps.timeAndGet("open_to_diagnostics", async () => {
      const h = await d.open("lang.rs");
      await until("first diagnostic", () => count(h.view) >= 1, 60_000);
      return h;
    });
    for (let i = 0; i < 20; i++) {
      const want = count(view) + 1;
      caretTo(view, view.state.doc.length);
      const t0 = performance.now();
      const total = await steps.time("edit_to_diagnostics", async () => {
        type(view, "\nERROR");
        await until("diagnostic", () => count(view) >= want, 30_000);
      });
      // Host side (replica sync, core, language server) against
      // presentation (fetch, map, draw): split at the announcing event.
      const event = arrivalAfter("diagnosticsChanged", t0);
      if (event !== null) {
        steps.add("edit_to_event", event - t0);
        steps.add("event_to_shown", t0 + total - event);
      }
    }
    // Problems are fetched only while their panel shows (H02): opening it
    // after the changes must show them, and an edit while it is open must
    // reach it too.
    const problemRows = () => document.querySelectorAll(".problems .problem").length;
    await steps.time("problems_panel_open", async () => {
      await d.command("view.toggleProblems");
      await until("problems listed", () => problemRows() >= count(view), 10_000);
    });
    const rows = problemRows();
    caretTo(view, view.state.doc.length);
    await steps.time("edit_to_problems", async () => {
      type(view, "\nERROR");
      await until("problem listed", () => problemRows() > rows, 10_000);
    });
    extra.problem_rows = problemRows();
    await d.command("view.toggleProblems");
    // The status bar shows the server's state, also after a tab switch
    // answered from the per-document cache (H06).
    const badge = () => document.body.innerText.includes("rust-analyzer: running");
    await until("status bar shows the server running", badge, 10_000);
    const langDoc = d.active()!.sync.doc;
    await d.open("main.rs");
    d.activate(langDoc);
    await until("status bar after switching back", () => d.active()?.sync.doc === langDoc && badge(), 10_000);
    const doc = view.state.doc.length;
    extra.document_utf16 = doc;
    const status = await d.host.languageStatus(d.active()!.sync.doc);
    extra.server_state_open = status;
    await mark(d, "before_close");
    await d.closeActive();
    // main.rs (opened for the switch) needs the same server: close it too.
    await until("main.rs shown", () => d.active() !== null && d.active()!.sync.doc !== langDoc, 10_000);
    await d.closeActive();
    // The profile's idle grace (set by the driver) stops the server.
    await new Promise((r) => setTimeout(r, 12_000));
    await mark(d, "after_idle");
  },
};

/** A progress mark; the pause lets the driver sample the process tree
 * while it is in this state. */
async function mark(d: WorkloadDriver, name: string): Promise<void> {
  await d.host.perfMark(name);
  await new Promise((r) => setTimeout(r, 500));
}

/** When the editor slot shown now gets hidden, i.e. React committed a
 * tab switch (what follows until the frame is style, layout and paint). */
function shownSlotHidden(): Promise<number> {
  const slot = document.querySelector<HTMLElement>(".editor-slot:not([hidden])");
  if (!slot) return Promise.resolve(performance.now());
  return new Promise((resolve) => {
    const observer = new MutationObserver(() => {
      if (!slot.hidden) return;
      observer.disconnect();
      resolve(performance.now());
    });
    observer.observe(slot, { attributes: true, attributeFilter: ["hidden"] });
  });
}

/** Whether the document's slot holds a live CodeMirror view. */
function slotLive(doc: string): boolean {
  return document.querySelector(`.editor-slot[data-doc="${CSS.escape(doc)}"] .cm-editor`) !== null;
}

/** What parking must keep (H03). */
function snapshot(view: EditorView) {
  const { state } = view;
  let folds = "";
  foldedRanges(state).between(0, state.doc.length, (from, to) => void (folds += `${from}-${to};`));
  return {
    text: state.doc.toString(),
    selection: JSON.stringify(state.selection.toJSON()),
    folds,
    breakpoints: [...(state.field(breakpointsField, false) ?? [])].sort((a, b) => a - b).join(","),
    scrollTop: view.scrollDOM.scrollTop,
  };
}

function count(view: EditorView): number {
  return view.state.field(diagnosticsField, false)?.items.length ?? 0;
}

function findButton(text: string): HTMLButtonElement | null {
  return [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === text) ?? null;
}

async function waitFor<T>(get: () => Promise<T>, ok: (v: T) => boolean): Promise<T> {
  const end = performance.now() + 30_000;
  for (;;) {
    const v = await get();
    if (ok(v)) return v;
    if (performance.now() > end) throw new Error("timed out");
    await new Promise((r) => setTimeout(r, 20));
  }
}

export const WORKLOAD_NAMES = Object.keys(WORKLOADS);

export async function runWorkload(driver: WorkloadDriver, name: string): Promise<void> {
  const steps = new Steps();
  const extra: Record<string, unknown> = {};
  const run = WORKLOADS[name];
  let error: string | null = null;
  const t0 = performance.now();
  resetMeter(true);
  if (!run) error = `unknown workload ${name}; known: ${WORKLOAD_NAMES.join(", ")}`;
  else {
    try {
      await run(driver, steps, extra);
    } catch (err) {
      error = err instanceof Error ? err.message : JSON.stringify(err);
    }
  }
  await driver.host.report({
    metric: "workload",
    frontend: "web",
    name,
    ok: error === null,
    error,
    total_ms: Math.round(performance.now() - t0),
    steps: steps.report(),
    ipc: {
      calls: meter.calls,
      events: meter.events,
      arg_kib: Math.round(meter.argBytes / 1024),
      reply_kib: Math.round(meter.replyBytes / 1024),
      event_kib: Math.round(meter.eventBytes / 1024),
      by_command: meter.byCommand,
      ms_by_command: Object.fromEntries(Object.entries(meter.commandMs).map(([k, v]) => [k, Math.round(v)])),
      by_event: meter.byEvent,
    },
    renders: meter.renders,
    render_ms: Math.round(meter.renderMs),
    ...extra,
  });
}
