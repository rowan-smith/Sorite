// --perf-bridge: bridge-level workloads for 004G, run against the real core
// over the real transport. Open latency per file, edit + undo round trips,
// and open/close cycles (the driver measures process memory when the
// "cycles done" mark appears). JS heap only where the engine exposes it.
import type { Host } from "../bridge/host";
import type { OpenedDocument } from "../bridge/protocol";
import { stats } from "./stats";

function heap(): number | null {
  const m = (performance as unknown as { memory?: { usedJSHeapSize: number } }).memory;
  return m ? Math.round(m.usedJSHeapSize / 1024) : null;
}

export async function runPerfBridge(host: Host): Promise<void> {
  const files = (await host.listFiles()).filter((f) => !f.endsWith("/"));
  const open: Record<string, { ms: number; lenUtf16: number }> = {};
  for (const f of files) {
    const t0 = performance.now();
    const doc = await host.open(f);
    open[f] = { ms: Math.round((performance.now() - t0) * 1000) / 1000, lenUtf16: doc.state.lenUtf16 };
    await host.close(doc.doc, true);
  }

  // Edit + undo through the core: one sync, then an undo, as a pair.
  const small = files.find((f) => f.startsWith("small")) ?? files[0];
  const editUndo: number[] = [];
  if (small) {
    const doc = await host.open(small);
    let base = doc.state.revision;
    for (let i = 0; i < 100; i++) {
      const t0 = performance.now();
      const r = await host.sync(doc.doc, base, [{ changes: [{ from: 0, to: 0, insert: "x" }], hint: "standalone", seal: true, selection: null, secondary: null }]);
      const u = await host.undo(doc.doc, r.state.revision);
      base = u.state.revision;
      editUndo.push(performance.now() - t0);
    }
    await host.close(doc.doc, true);
  }

  // Open/close cycles of the largest file.
  const largest = Object.entries(open).sort((a, b) => b[1].lenUtf16 - a[1].lenUtf16)[0]?.[0];
  const heapBefore = heap();
  const cycle: number[] = [];
  if (largest) {
    for (let i = 0; i < 20; i++) {
      const t0 = performance.now();
      const doc = await host.open(largest);
      await host.close(doc.doc, true);
      cycle.push(performance.now() - t0);
    }
  }
  await host.perfMark("cycles done");
  // Give the driver time to sample process memory after the cycles.
  await new Promise((r) => setTimeout(r, 4000));
  await host.report({
    metric: "bridge",
    frontend: "web",
    open,
    edit_undo_round_trip: stats(editUndo),
    open_close_cycle: { file: largest ?? null, ...stats(cycle) },
    js_heap_kib: { before_cycles: heapBefore, after_cycles: heap() },
  });
}

/** Mounts an opened document in the real workbench editor (CodeMirror) and
 * unmounts it again; supplied by the workbench for `--perf-cycles`. */
export interface EditorMount {
  show(opened: OpenedDocument): Promise<void>;
  hide(): Promise<void>;
  lifecycle(): { created: number; destroyed: number; collected: number };
}

/** --perf-cycles N: open and close the largest file N times. With `mount`
 * each cycle mounts the document in CodeMirror, scrolls to its end (so the
 * viewport, highlighting and span requests run) and unmounts the editor
 * view before the core closes the document; `--diag cycles-bridge` keeps
 * the older bridge-only cycle. At each checkpoint (start, after one open,
 * 20, 100, 500, N cycles, then 30 s idle) it announces "mem <label>" and
 * pauses 2 s so an external driver (scripts/memory_cycles.py) can sample
 * every process. */
export async function runPerfCycles(host: Host, total: number, mount: EditorMount | null): Promise<void> {
  await host.perfMark("mem start");
  await new Promise((r) => setTimeout(r, 2000));
  const files = await host.listFiles();
  const sizes: [string, number][] = [];
  for (const f of files) {
    const d = await host.open(f);
    sizes.push([f, d.state.lenUtf16]);
    await host.close(d.doc, true);
  }
  const file = sizes.sort((a, b) => b[1] - a[1])[0]?.[0];
  if (!file) {
    await host.report({ metric: "cycles", ok: false, error: "no file" });
    return;
  }
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const editorDom = () => document.querySelectorAll(".cm-editor").length;
  const checkpoint = async (label: string, wait = 2000) => {
    await host.perfMark(`mem ${label}`);
    await pause(wait);
  };
  const cycle = async () => {
    const d = await host.open(file);
    if (mount) {
      await mount.show(d);
      await mount.hide();
    }
    await host.close(d.doc, true);
  };
  await checkpoint("before");
  await cycle();
  await checkpoint("after 1");
  const stops = [20, 100, 500, total].filter((n, i, a) => n <= total && a.indexOf(n) === i);
  const timings: number[] = [];
  let done = 1;
  const views: Record<string, unknown> = {};
  for (const stop of stops) {
    for (; done < stop; done++) {
      const t0 = performance.now();
      await cycle();
      timings.push(performance.now() - t0);
    }
    await checkpoint(`cycles ${stop}`);
    if (mount) views[`cycles_${stop}`] = { ...mount.lifecycle(), dom_editors: editorDom() };
  }
  await pause(28000);
  await checkpoint("idle 30s");
  const lifecycle = mount?.lifecycle();
  // Ordinary cleaning up: how long the engine takes by itself, with nothing
  // going on, to collect every closed view. Two more minutes at most.
  const idleSince = performance.now() - 30_000;
  const collectedAll = () => mount!.lifecycle().collected >= mount!.lifecycle().destroyed;
  let collectedByItself: number | null = null;
  if (mount) {
    while (!collectedAll() && performance.now() - idleSince < 150_000) await pause(1000);
    if (collectedAll()) collectedByItself = Math.round((performance.now() - idleSince) / 1000);
    await checkpoint("ordinary");
  }
  // New objects make the engine collect: what is still there afterwards is
  // held by something. The check of kept documents judges this figure
  // (owner, 2027-01-01); the ordinary one above is reported beside it.
  for (let round = 0; round < 40; round++) {
    let made: unknown[] | null = Array.from({ length: 200_000 }, (_, i) => ({ i }));
    await pause(made.length > 0 ? 50 : 0);
    made = null;
  }
  await checkpoint("after a collection", 8000);
  const collected = mount?.lifecycle();
  await host.report({
    metric: "cycles",
    file,
    cycles: total,
    editor_mounted: mount !== null,
    open_close: stats(timings),
    // created == destroyed and no .cm-editor left: every closed view was
    // torn down. collected counts views the GC has since reclaimed
    // (FinalizationRegistry; timing is up to the engine).
    editor_views: mount ? { ...views, idle_30s: { ...lifecycle, dom_editors: editorDom() }, after_a_collection: collected } : null,
    // Seconds without work until the engine had collected every closed
    // view by itself (30 at least, null when not within 150).
    collected_by_itself_s: collectedByItself,
    ok: !mount || (lifecycle!.created === lifecycle!.destroyed && editorDom() === 0),
  });
}
