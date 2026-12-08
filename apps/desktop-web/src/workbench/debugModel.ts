// Pure helpers for the debug panel and the editor's debug marks.
import type { DebugStateReply, WirePrediction, WireSession, WireWatchResult } from "../bridge/protocol";
import type { DebugMarks } from "../editor/debugView";

/** What the editor of `doc` draws for this debug state (null: nothing). */
export function debugMarks(state: DebugStateReply | null, doc: string): DebugMarks | null {
  if (!state) return null;
  const position = state.session?.state.state === "stopped" ? state.session.position : null;
  const paused = position && position.doc === doc ? position.line : null;
  const p = state.prediction;
  const ready = p.state === "ready" && p.doc === doc ? p : null;
  if (paused === null && !ready) return null;
  return {
    paused,
    notes: ready ? ready.notes : [],
    unreachable: ready ? ready.unreachable : [],
    nextLine: ready ? ready.nextLine : null,
    failureLine: ready ? ready.failureLine : null,
  };
}

/** One line for the session's state. */
export function sessionText(s: WireSession): string {
  const st = s.state;
  switch (st.state) {
    case "launching":
    case "initializing":
    case "configuring":
      return "Starting…";
    case "running":
      return "Running";
    case "stopped":
      return s.stop ? `Paused (${s.stop})` : "Paused";
    case "terminating":
      return "Stopping…";
    case "ended":
      return s.exitCode !== null ? `Ended (exit code ${s.exitCode})` : "Ended";
    case "failed":
      return `Failed: ${st.message}`;
  }
}

/** The prediction line under the toolbar (null: nothing to say). */
export function predictionText(p: WirePrediction): string | null {
  switch (p.state) {
    case "hidden":
      return null;
    case "off":
      return "Prediction is off.";
    case "waiting":
      return "Predicting…";
    case "unavailable":
      return `No prediction: ${p.reason}`;
    case "ready":
      return p.status;
  }
}

export function watchText(r: WireWatchResult): string {
  switch (r.state) {
    case "notEvaluated":
      return "not evaluated";
    case "pending":
      return "…";
    case "value":
      return r.typeName ? `${r.value} (${r.typeName})` : r.value;
    case "error":
      return `error: ${r.message}`;
  }
}

/** Where F5 goes: continue a paused session, or start a new one. */
export function startOrContinue(state: DebugStateReply | null): "continue" | "start" | "none" {
  const s = state?.session;
  if (!s || !s.live) return "start";
  return s.state.state === "stopped" ? "continue" : "none";
}

/** A new stop to reveal: a different suspend generation or frame position. */
export function stopKey(state: DebugStateReply | null): string | null {
  const s = state?.session;
  if (!s || s.state.state !== "stopped" || !s.position) return null;
  return `${s.id}:${s.suspend}:${s.position.path}:${s.position.line}`;
}
