// Bridge traffic counters for benchmark runs (Phase 2.5H). Counting is two
// integer increments per message; sizes (JSON length in UTF-16 units of
// the arguments, replies and events) are computed only while `meter.sizes`
// is on, which only the benchmark workloads do.
import type { BridgeEvent } from "./protocol";
import type { Command, Commands, Transport } from "./transport";

export interface Meter {
  sizes: boolean;
  calls: number;
  events: number;
  argBytes: number;
  replyBytes: number;
  eventBytes: number;
  byCommand: Record<string, number>;
  /** Total round-trip time per command while `sizes` is on (H06), ms. */
  commandMs: Record<string, number>;
  byEvent: Record<string, number>;
  /** Arrival times (performance.now) per event type, while `sizes` is on;
   * the workloads split latency into host and presentation with them. */
  arrivals: Record<string, number[]>;
  /** React renders per component (H05), counted always (one increment). */
  renders: Record<string, number>;
  /** Time from the workbench's render start to its layout effects (render
   * and commit of the whole tree, H05), in ms. */
  renderMs: number;
}

export const meter: Meter = {
  sizes: false,
  calls: 0,
  events: 0,
  argBytes: 0,
  replyBytes: 0,
  eventBytes: 0,
  byCommand: {},
  commandMs: {},
  byEvent: {},
  arrivals: {},
  renders: {},
  renderMs: 0,
};

/** Count one render of `component` (benchmark reports only read it). */
export function countRender(component: string): void {
  meter.renders[component] = (meter.renders[component] ?? 0) + 1;
}

/** Most arrival times kept per event type (bounds a long workload). */
const MAX_ARRIVALS = 10_000;

/** First arrival of `type` at or after `since`, if any. */
export function arrivalAfter(type: string, since: number): number | null {
  return meter.arrivals[type]?.find((t) => t >= since) ?? null;
}

export function resetMeter(sizes: boolean): void {
  Object.assign(meter, { sizes, calls: 0, events: 0, argBytes: 0, replyBytes: 0, eventBytes: 0, byCommand: {}, commandMs: {}, byEvent: {}, arrivals: {}, renders: {}, renderMs: 0 });
}

function size(v: unknown): number {
  try {
    // A document's text (opens, attaches, resyncs) is counted by length:
    // stringifying megabytes here would add to the measured step (H06).
    if (v && typeof v === "object" && typeof (v as { text?: unknown }).text === "string") {
      const text = (v as { text: string }).text;
      return text.length + JSON.stringify({ ...v, text: "" }).length;
    }
    return JSON.stringify(v ?? null).length;
  } catch {
    return 0;
  }
}

export function metered(inner: Transport): Transport {
  return {
    async call<C extends Command>(command: C, args: Commands[C]["args"]): Promise<Commands[C]["reply"]> {
      meter.calls++;
      meter.byCommand[command] = (meter.byCommand[command] ?? 0) + 1;
      if (!meter.sizes) return inner.call(command, args);
      meter.argBytes += size(args);
      const t0 = performance.now();
      const reply = await inner.call(command, args);
      meter.commandMs[command] = (meter.commandMs[command] ?? 0) + (performance.now() - t0);
      meter.replyBytes += size(reply);
      return reply;
    },
    subscribe(generation: string, onEvent: (event: BridgeEvent) => void): Promise<void> {
      return inner.subscribe(generation, (event) => {
        meter.events++;
        const kind = event.type;
        meter.byEvent[kind] = (meter.byEvent[kind] ?? 0) + 1;
        if (meter.sizes) {
          meter.eventBytes += size(event);
          const times = (meter.arrivals[kind] ??= []);
          if (times.length < MAX_ARRIVALS) times.push(performance.now());
        }
        onEvent(event);
      });
    },
    ...(inner.unchecked ? { unchecked: inner.unchecked.bind(inner) } : {}),
  };
}
