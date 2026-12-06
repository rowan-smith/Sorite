// Unit tests of the client-side sync queue against a small in-memory model
// of the core's rules (base revision check, one revision per change, change
// feed). The same scenarios run against the real core in the WebView
// self-test (src/perf/selftest.ts); these isolate the client's rebasing.
import { EditorState, Transaction, type TransactionSpec } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import type {
  DocumentTransport,
  SpansReply,
  SyncReply,
  WireFeedEntry,
  WireState,
  WireUpdate,
} from "../src/bridge/protocol";
import { DocumentSync, type JournalStore, type StateTarget } from "../src/editor/sync";
import { feedToChangeSets } from "../src/editor/wire";

class ModelCore implements DocumentTransport {
  text: string;
  revision = 0n;
  log: WireFeedEntry[] = [];
  delayMs = 0;
  lie = false;
  requests = 0;
  constructor(text: string) {
    this.text = text;
  }
  state(): WireState {
    return { revision: this.revision.toString(), lenUtf16: this.text.length + (this.lie ? 1 : 0), dirty: false, selection: [0, 0] };
  }
  /** A backend-originated edit (undo, AI, reload stand-in). */
  edit(from: number, to: number, insert: string): void {
    this.text = this.text.slice(0, from) + insert + this.text.slice(to);
    this.revision++;
    this.log.push({ revision: this.revision.toString(), from, to, insert });
  }
  private since(base: string): WireFeedEntry[] {
    return this.log.filter((e) => BigInt(e.revision) > BigInt(base));
  }
  private async wait() {
    this.requests++;
    if (this.delayMs) await new Promise((r) => setTimeout(r, Math.random() * this.delayMs));
  }
  async sync(_doc: string, base: string, updates: WireUpdate[]): Promise<SyncReply> {
    await this.wait();
    if (BigInt(base) !== this.revision) return { status: "behind", changes: this.since(base), state: this.state() };
    for (const u of updates) {
      for (const c of [...u.changes].reverse()) {
        if (c.from === c.to && c.insert === "") continue;
        this.edit(c.from, c.to, c.insert);
      }
    }
    return { status: "applied", state: this.state() };
  }
  async undo(doc: string, base: string): Promise<SyncReply> {
    await this.wait();
    if (BigInt(base) !== this.revision) return { status: "behind", changes: this.since(base), state: this.state() };
    const last = this.log[this.log.length - 1];
    if (last) {
      const removed = this.text.slice(last.from, last.from + last.insert.length);
      void removed;
      this.edit(last.from, last.from + last.insert.length, "");
    }
    void doc;
    return { status: "changes", changes: this.since(base), state: this.state() };
  }
  redo = this.undo;
  async save(_doc: string, _base: string): Promise<SyncReply> {
    return { status: "saving", state: this.state() };
  }
  async spans(): Promise<SpansReply> {
    return { revision: this.revision.toString(), spans: [] };
  }
  async snapshot() {
    this.lie = false;
    return { text: this.text, state: this.state() };
  }
}

class Holder implements StateTarget {
  state: EditorState;
  sync: DocumentSync;
  constructor(core: ModelCore, journal: JournalStore | null = null) {
    this.sync = new DocumentSync("1", core, core.state(), {}, journal ? { store: journal, key: "k" } : null);
    this.state = EditorState.create({ doc: core.text, extensions: this.sync.extensions() });
    this.sync.attach(this);
  }
  dispatch(spec: Transaction | TransactionSpec): void {
    const tr = spec instanceof Transaction ? spec : this.state.update(spec);
    this.state = tr.state;
    this.sync.observe([tr]);
  }
  type(at: number, text: string) {
    this.dispatch({ changes: { from: at, insert: text }, userEvent: "input.type" });
  }
}

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("DocumentSync", () => {
  it("sends incremental typing and confirms the core revision", async () => {
    const core = new ModelCore("abc");
    const h = new Holder(core);
    h.type(3, "d");
    h.type(4, "e");
    await h.sync.settled();
    expect(core.text).toBe("abcde");
    expect(h.state.doc.toString()).toBe("abcde");
    expect(h.sync.confirmedRevision).toBe("2");
    expect(core.requests).toBe(1); // both keystrokes in one request
  });

  it("rebases unconfirmed edits over a backend edit (both kept)", async () => {
    const core = new ModelCore("base\n");
    const h = new Holder(core);
    h.type(5, "LOCAL");
    core.edit(0, 0, "REMOTE "); // lands before the client's request
    await h.sync.settled();
    expect(core.text).toBe("REMOTE base\nLOCAL");
    expect(h.state.doc.toString()).toBe(core.text);
  });

  it("converges under random local and backend edits with delayed replies", async () => {
    for (let seed = 1; seed <= 20; seed++) {
      let x = seed * 2654435761;
      const rnd = (n: number) => ((x = (x * 1103515245 + 12345) % 2147483648), x % Math.max(1, n));
      const core = new ModelCore("start\n");
      core.delayMs = 3;
      const h = new Holder(core);
      for (let i = 0; i < 150; i++) {
        const len = h.state.doc.length;
        if (rnd(5) === 0) {
          const at = rnd(core.text.length + 1);
          core.edit(at, at, "R");
          h.sync.backendChanged(core.revision.toString());
        } else if (rnd(4) === 0 && len > 0) {
          const at = rnd(len);
          h.dispatch({ changes: { from: at, to: at + 1 }, userEvent: "delete.backward" });
        } else {
          h.type(rnd(len + 1), "ab".slice(0, 1 + rnd(2)));
        }
        if (rnd(10) === 0) await tick();
      }
      await h.sync.settled();
      expect(h.state.doc.toString(), `seed ${seed}`).toBe(core.text);
    }
  });

  it("splits large backlogs into bounded requests", async () => {
    const core = new ModelCore("");
    const sizes: number[] = [];
    const inner = core.sync.bind(core);
    core.sync = async (d, b, u) => (sizes.push(u.length), inner(d, b, u));
    const h = new Holder(core);
    for (let i = 0; i < 1500; i++) h.dispatch({ changes: { from: 0, insert: "p" }, userEvent: "input.paste" });
    await h.sync.settled();
    expect(core.text.length).toBe(1500);
    expect(Math.max(...sizes)).toBeLessThanOrEqual(512);
  });

  it("queues undo behind pending edits and applies the core's result", async () => {
    const core = new ModelCore("");
    const h = new Holder(core);
    h.type(0, "x");
    h.sync.undo();
    await h.sync.settled();
    expect(core.text).toBe("");
    expect(h.state.doc.toString()).toBe("");
  });

  it("detects divergence by length and resyncs from a snapshot", async () => {
    const core = new ModelCore("abc");
    const h = new Holder(core);
    core.lie = true;
    h.type(0, "z");
    await h.sync.settled();
    expect(h.state.doc.toString()).toBe(core.text);
  });

  it("replays a journal after a reload, rebased over backend edits", async () => {
    const core = new ModelCore("hello");
    const store = new Map<string, string>();
    const journal: JournalStore = { get: (k) => store.get(k) ?? null, set: (k, v) => void store.set(k, v), remove: (k) => void store.delete(k) };
    // First page: an edit that never reaches the core.
    const neverReplies: DocumentTransport = { ...core, sync: () => new Promise<SyncReply>(() => {}) } as unknown as DocumentTransport;
    const first = new DocumentSync("1", neverReplies, core.state(), {}, { store: journal, key: "k" });
    let st = EditorState.create({ doc: core.text, extensions: first.extensions() });
    first.attach({ get state() { return st; }, dispatch: (s) => { const tr = s instanceof Transaction ? s : st.update(s); st = tr.state; first.observe([tr]); } });
    const tr = st.update({ changes: { from: 5, insert: " world" }, userEvent: "input.type" });
    st = tr.state;
    first.observe([tr]);
    await tick();
    expect(store.get("k")).toBeTruthy();
    // Meanwhile the core changed.
    core.edit(0, 0, ">> ");
    // Reloaded page: opens the current text and replays the journal.
    const h = new Holder(core, journal);
    await tick();
    await h.sync.settled();
    expect(core.text).toBe(">> hello world");
    expect(h.state.doc.toString()).toBe(core.text);
    expect(store.get("k")).toBeUndefined();
  });

  it("feed entries must fit the confirmed length", () => {
    expect(() => feedToChangeSets([{ revision: "1", from: 0, to: 5, insert: "" }], 3)).toThrow();
    const sets = feedToChangeSets(
      [
        { revision: "1", from: 0, to: 0, insert: "ab" },
        { revision: "2", from: 4, to: 5, insert: "" },
      ],
      3,
    );
    expect(sets.map((s) => s.newLength)).toEqual([5, 4]);
  });
});
