// --perf-bridge: bridge-level workloads for 004G, run against the real core
// over the real transport. Open latency per file, edit + undo round trips,
// and open/close cycles (the driver measures process memory when the
// "cycles done" mark appears). JS heap only where the engine exposes it.
import type { Host } from "../bridge/host";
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
      const r = await host.sync(doc.doc, base, [{ changes: [{ from: 0, to: 0, insert: "x" }], hint: "standalone", seal: true, selection: null }]);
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

/** --perf-cycles N: open and close the largest file N times. At each
 * checkpoint (start, after one open, 20, 100, 500, N cycles, then 30 s idle) it announces
 * "mem <label>" and pauses 2 s so an external driver
 * (scripts/memory_cycles.py) can sample every process. */
export async function runPerfCycles(host: Host, total: number): Promise<void> {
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
  const checkpoint = async (label: string, wait = 2000) => {
    await host.perfMark(`mem ${label}`);
    await pause(wait);
  };
  await checkpoint("before");
  const stops = [20, 100, 500, total].filter((n, i, a) => n <= total && a.indexOf(n) === i);
  const timings: number[] = [];
  let done = 0;
  for (const stop of stops) {
    for (; done < stop; done++) {
      const t0 = performance.now();
      const d = await host.open(file);
      await host.close(d.doc, true);
      timings.push(performance.now() - t0);
    }
    await checkpoint(`cycles ${stop}`);
  }
  await pause(28000);
  await checkpoint("idle 30s");
  await host.report({ metric: "cycles", file, cycles: total, open_close: stats(timings) });
}
