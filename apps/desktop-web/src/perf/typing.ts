// --perf-typing N: type N characters at the start of the opened file, one
// per frame, like the egui app's --perf-typing. Measures the JavaScript
// transaction (CodeMirror state + DOM update) and the time until the next
// frame callback, plus the bridge round trip to the core. Not the same
// quantity as egui's frame CPU; see the feasibility page.
import type { Host } from "../bridge/host";
import type { EditorHandle } from "../editor/Editor";
import { nextFrame, stats } from "./stats";

export async function runPerfTyping(host: Host, editor: EditorHandle, count: number): Promise<void> {
  const { view, sync } = editor;
  const dispatch: number[] = [];
  const frame: number[] = [];
  for (let i = 0; i < 3; i++) await nextFrame();
  // Frame cadence with no edits, to separate the WebView's frame interval
  // from the cost of an edit.
  const idleFrame: number[] = [];
  for (let i = 0; i < 60; i++) {
    const f0 = performance.now();
    await nextFrame();
    idleFrame.push(performance.now() - f0);
  }
  view.dispatch({ selection: { anchor: 0 } });
  for (let i = count; i > 0; i--) {
    const ch = i % 6 === 0 ? " " : "x";
    const t0 = performance.now();
    const at = view.state.selection.main.head;
    view.dispatch({
      changes: { from: at, insert: ch },
      selection: { anchor: at + 1 },
      userEvent: "input.type",
      scrollIntoView: true,
    });
    const t1 = performance.now();
    await nextFrame();
    dispatch.push(t1 - t0);
    frame.push(performance.now() - t0);
  }
  const t = performance.now();
  await sync.settled();
  const drain = performance.now() - t;
  // IPC round trip with no edit: an empty sync at the confirmed revision.
  const roundTrip: number[] = [];
  for (let i = 0; i < 100; i++) {
    const r0 = performance.now();
    await host.sync(sync.doc, sync.confirmedRevision, []);
    roundTrip.push(performance.now() - r0);
  }
  const state = await host.state(sync.doc);
  await host.report({
    metric: "typing",
    frontend: "web",
    document_lines: view.state.doc.lines,
    js_transaction: stats(dispatch),
    to_next_frame: stats(frame),
    idle_frame_interval: stats(idleFrame),
    ipc_round_trip: stats(roundTrip),
    drain_after_last_ms: Math.round(drain * 1000) / 1000,
    converged: state.lenUtf16 === view.state.doc.length && sync.unconfirmed() === 0,
    core_revision: state.revision,
  });
}
