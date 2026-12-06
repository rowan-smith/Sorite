// Pure conversions between CodeMirror changes and the bridge wire format.
import { ChangeSet, type Transaction } from "@codemirror/state";
import type { WireChange, WireFeedEntry, WireHint } from "../bridge/protocol";

/** Wire changes for a ChangeSet, in its own pre-change coordinates. */
export function changesToWire(changes: ChangeSet): WireChange[] {
  const out: WireChange[] = [];
  changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
    out.push({ from: fromA, to: toA, insert: inserted.toString() });
  });
  return out;
}

/** Undo grouping hint for the core's history, from the user event. */
export function hintFor(tr: Transaction | undefined): WireHint {
  if (!tr) return "standalone";
  if (tr.isUserEvent("input.type")) return "typing";
  if (tr.isUserEvent("delete.backward") || tr.isUserEvent("delete.forward")) return "deleting";
  return "standalone";
}

/**
 * Backend feed entries as ChangeSets, one per entry, each against the text
 * the previous one left. `length` is the length of the confirmed text.
 * Throws if an entry does not fit (the replica has diverged).
 */
export function feedToChangeSets(entries: WireFeedEntry[], length: number): ChangeSet[] {
  const out: ChangeSet[] = [];
  let len = length;
  for (const e of entries) {
    if (e.from < 0 || e.to < e.from || e.to > len) {
      throw new Error(`feed entry ${e.from}..${e.to} does not fit length ${len}`);
    }
    const cs = ChangeSet.of([{ from: e.from, to: e.to, insert: e.insert }], len, "\n");
    out.push(cs);
    len = cs.newLength;
  }
  return out;
}

/** Revisions are u64 decimal strings: compare without losing precision. */
export function compareRevision(a: string, b: string): number {
  const x = BigInt(a);
  const y = BigInt(b);
  return x < y ? -1 : x > y ? 1 : 0;
}
