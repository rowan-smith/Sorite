// Unit tests of the client-side sync queue against a small in-memory model
// of the core's rules (base revision check, one revision per change, change
// feed). The same scenarios run against the real core in the WebView
// self-test (src/perf/selftest.ts); these isolate the client's rebasing.
import { EditorSelection, EditorState, Transaction, type TransactionSpec } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import type {
  Digest,
  DocumentTransport,
  SpansReply,
  SyncReply,
  TxnProbe,
  WireFeedEntry,
  WireState,
  WireUpdate,
} from "../src/bridge/protocol";
import {
  type Conflict,
  DocumentSync,
  type JournalStore,
  MAX_TRANSACTION_UNITS,
  type StateTarget,
  utf16Digest,
} from "../src/editor/sync";
import { diffBlock } from "../src/editor/reconcile";
import { feedToChangeSets } from "../src/editor/wire";

class ModelCore implements DocumentTransport {
  text: string;
  revision = 0n;
  log: WireFeedEntry[] = [];
  delayMs = 0;
  lie = false;
  requests = 0;
  /** Transaction id -> revision after it ("abandoned" after a failed probe). */
  txns = new Map<string, bigint | "abandoned">();
  /** Replies to drop after the request was processed (lost acknowledgements). */
  loseReplies = 0;
  /** Requests to fail before they reach the core. */
  failBefore = 0;
  undos = 0;
  saves = 0;
  /** Selections of record, as the last update set them. */
  selection: [number, number] = [0, 0];
  secondary: [number, number][] = [];
  /** What undo restores (the core's history keeps the selections before). */
  undoSelection: { selection: [number, number]; secondary: [number, number][] } | null = null;
  constructor(text: string) {
    this.text = text;
  }
  state(): WireState {
    return {
      revision: this.revision.toString(),
      lenUtf16: this.text.length + (this.lie ? 1 : 0),
      dirty: false,
      selection: this.selection,
      secondary: this.secondary,
    };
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
    if (this.failBefore > 0) {
      this.failBefore--;
      throw new Error("transport failed (test)");
    }
  }
  private reply<T>(value: T): T {
    if (this.loseReplies > 0) {
      this.loseReplies--;
      throw new Error("reply lost (test)");
    }
    return value;
  }
  async sync(_doc: string, base: string, updates: WireUpdate[], txn?: string): Promise<SyncReply> {
    await this.wait();
    const known = txn ? this.txns.get(txn) : undefined;
    if (known === "abandoned") throw { kind: "invalid", detail: "abandoned" };
    if (known !== undefined) {
      return this.reply({ status: "duplicate", applied: known.toString(), changes: this.since(known.toString()), state: this.state() });
    }
    if (BigInt(base) !== this.revision) return this.reply({ status: "behind", changes: this.since(base), state: this.state() });
    for (const u of updates) {
      for (const c of [...u.changes].reverse()) {
        if (c.from === c.to && c.insert === "") continue;
        this.edit(c.from, c.to, c.insert);
      }
      if (u.selection) {
        this.selection = u.selection;
        this.secondary = u.secondary ?? [];
      }
    }
    if (txn) this.txns.set(txn, this.revision);
    return this.reply({ status: "applied", state: this.state() });
  }
  async undo(_doc: string, base: string, txn?: string): Promise<SyncReply> {
    await this.wait();
    if (txn && this.txns.has(txn)) return this.reply({ status: "changes", changes: this.since(base), state: this.state() });
    if (BigInt(base) !== this.revision) return this.reply({ status: "behind", changes: this.since(base), state: this.state() });
    const last = this.log[this.log.length - 1];
    if (last) this.edit(last.from, last.from + last.insert.length, "");
    if (this.undoSelection) ({ selection: this.selection, secondary: this.secondary } = this.undoSelection);
    this.undos++;
    if (txn) this.txns.set(txn, this.revision);
    return this.reply({ status: "changes", changes: this.since(base), state: this.state() });
  }
  redo = this.undo;
  async save(_doc: string, base: string, txn?: string): Promise<SyncReply> {
    await this.wait();
    if (txn && this.txns.has(txn)) return this.reply({ status: "saving", state: this.state() });
    if (BigInt(base) !== this.revision) return this.reply({ status: "behind", changes: this.since(base), state: this.state() });
    this.saves++;
    if (txn) this.txns.set(txn, this.revision);
    return this.reply({ status: "saving", state: this.state() });
  }
  /** Files that exist (Save As refuses them); the document's path. */
  files = new Set<string>(["a.txt"]);
  path = "a.txt";
  savedText: string | null = null;
  async saveAs(_doc: string, base: string, path: string, txn?: string): Promise<SyncReply> {
    await this.wait();
    if (txn && this.txns.has(txn)) return this.reply({ status: "savedAs", path: this.path, language: "text", state: this.state() });
    if (BigInt(base) !== this.revision) return this.reply({ status: "behind", changes: this.since(base), state: this.state() });
    if (this.files.has(path)) throw { kind: "refused", detail: "a file with that name already exists" };
    this.files.add(path);
    this.path = path;
    this.savedText = this.text;
    this.saves++;
    if (txn) this.txns.set(txn, this.revision);
    return this.reply({ status: "savedAs", path, language: "text", state: this.state() });
  }
  async probe(_doc: string, txn: string): Promise<TxnProbe> {
    const known = this.txns.get(txn);
    if (known === undefined || known === "abandoned") {
      this.txns.set(txn, "abandoned");
      return { status: "notApplied" };
    }
    return { status: "applied", revision: known.toString() };
  }
  async digest(): Promise<Digest> {
    return { revision: this.revision.toString(), digest: utf16Digest(this.text) };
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
  conflicts: (Conflict | null)[] = [];
  journalOk: boolean[] = [];
  refused: string[] = [];
  constructor(core: ModelCore, journal: JournalStore | null = null, generation?: string) {
    this.sync = new DocumentSync(
      "1",
      core,
      core.state(),
      {
        conflict: (c) => this.conflicts.push(c),
        journal: (ok) => this.journalOk.push(ok),
        refused: (r) => this.refused.push(r),
      },
      journal ? { store: journal, key: "k", generation } : null,
    );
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

class MultiHolder extends Holder {
  constructor(core: ModelCore) {
    super(core);
    this.state = EditorState.create({
      doc: core.text,
      extensions: [this.sync.extensions(), EditorState.allowMultipleSelections.of(true)],
    });
  }
}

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

  it("a lost acknowledgement is not applied twice", async () => {
    const core = new ModelCore("abc");
    const h = new Holder(core);
    core.loseReplies = 1;
    h.type(3, "d");
    await h.sync.settled();
    expect(core.text).toBe("abcd");
    expect(h.state.doc.toString()).toBe("abcd");
  });

  it("a lost acknowledgement followed by a backend edit converges", async () => {
    const core = new ModelCore("abc");
    const h = new Holder(core);
    core.loseReplies = 1;
    const inner = core.sync.bind(core);
    let first = true;
    core.sync = async (d, b, u, t) => {
      const r = inner(d, b, u, t);
      if (first) {
        first = false;
        await r.catch(() => undefined);
        core.edit(0, 0, "R"); // lands between the lost reply and the retry
      }
      return r;
    };
    h.type(3, "d");
    await h.sync.settled();
    expect(core.text).toBe("Rabcd");
    expect(h.state.doc.toString()).toBe("Rabcd");
  });

  it("a lost undo acknowledgement undoes once", async () => {
    const core = new ModelCore("");
    const h = new Holder(core);
    h.type(0, "x");
    h.type(1, "y");
    await h.sync.settled();
    core.loseReplies = 1;
    h.sync.undo();
    await h.sync.settled();
    expect(core.undos).toBe(1);
    expect(h.state.doc.toString()).toBe(core.text);
  });

  it("failed undo and save requests stay queued and run once", async () => {
    const core = new ModelCore("");
    const h = new Holder(core);
    h.type(0, "x");
    await h.sync.settled();
    core.failBefore = 2;
    h.sync.undo();
    h.sync.save();
    await h.sync.settled();
    expect(core.undos).toBe(1);
    expect(core.saves).toBe(1);
    expect(core.text).toBe("");
  });

  it("a conflict stays until resolved and survives ordinary status changes", async () => {
    const core = new ModelCore("abc");
    const store = new Map<string, string>();
    const journal: JournalStore = { get: (k) => store.get(k) ?? null, set: (k, v) => void store.set(k, v), remove: (k) => void store.delete(k) };
    const h = new Holder(core, journal);
    // The core refuses the next request as invalid: resync with local edits.
    const inner = core.sync.bind(core);
    let refuse = true;
    core.sync = async (d, b, u, t) => {
      if (refuse && u.length > 0) {
        refuse = false;
        throw { kind: "invalid", detail: "test" };
      }
      return inner(d, b, u, t);
    };
    h.type(3, "LOCAL");
    await h.sync.settled();
    expect(h.state.doc.toString()).toBe("abc");
    expect(h.sync.conflict?.localText).toBe("abcLOCAL");
    // Later typing syncs normally; the conflict is still there.
    h.type(0, ">");
    await h.sync.settled();
    expect(core.text).toBe(">abc");
    expect(h.sync.conflict?.localText).toBe("abcLOCAL");
    expect(store.get("k#conflict")).toContain("abcLOCAL");
    // A reloaded page still has it.
    const again = new Holder(core, journal);
    expect(again.sync.conflict?.localText).toBe("abcLOCAL");
    again.sync.resolveConflict();
    expect(store.has("k#conflict")).toBe(false);
    expect(again.conflicts.at(-1)).toBeNull();
  });

  it("reload while a request was in flight and applied: not applied twice", async () => {
    const core = new ModelCore("hello");
    const store = new Map<string, string>();
    const journal: JournalStore = { get: (k) => store.get(k) ?? null, set: (k, v) => void store.set(k, v), remove: (k) => void store.delete(k) };
    // First page: the request reaches the core, the page reloads before the reply.
    const inner = core.sync.bind(core);
    const lost: DocumentTransport = Object.assign(Object.create(core) as ModelCore, {
      sync: (d: string, b: string, u: WireUpdate[], t?: string) => {
        void inner(d, b, u, t);
        return new Promise<SyncReply>(() => {});
      },
    });
    const first = new DocumentSync("1", lost, core.state(), {}, { store: journal, key: "k", generation: "g" });
    let st = EditorState.create({ doc: core.text, extensions: first.extensions() });
    first.attach({ get state() { return st; }, dispatch: (s) => { const tr = s instanceof Transaction ? s : st.update(s); st = tr.state; first.observe([tr]); } });
    const tr = st.update({ changes: { from: 5, insert: " world" }, userEvent: "input.type" });
    st = tr.state;
    first.observe([tr]);
    await tick();
    await tick();
    expect(core.text).toBe("hello world");
    expect(JSON.parse(store.get("k")!).inflight).not.toBeNull();
    // Reloaded page: opens the current text and replays the journal.
    const h = new Holder(core, journal, "g");
    await tick();
    await h.sync.settled();
    expect(core.text).toBe("hello world");
    expect(h.state.doc.toString()).toBe("hello world");
    expect(h.sync.conflict).toBeNull();
    expect(store.get("k")).toBeUndefined();
  });

  it("reload while a request was in flight and not applied: applied once, late copy refused", async () => {
    const core = new ModelCore("hello");
    const store = new Map<string, string>();
    const journal: JournalStore = { get: (k) => store.get(k) ?? null, set: (k, v) => void store.set(k, v), remove: (k) => void store.delete(k) };
    let late: (() => Promise<SyncReply>) | null = null;
    const inner = core.sync.bind(core);
    const held: DocumentTransport = Object.assign(Object.create(core) as ModelCore, {
      sync: (d: string, b: string, u: WireUpdate[], t?: string) => {
        late = () => inner(d, b, u, t);
        return new Promise<SyncReply>(() => {});
      },
    });
    const first = new DocumentSync("1", held, core.state(), {}, { store: journal, key: "k", generation: "g" });
    let st = EditorState.create({ doc: core.text, extensions: first.extensions() });
    first.attach({ get state() { return st; }, dispatch: (s) => { const tr = s instanceof Transaction ? s : st.update(s); st = tr.state; first.observe([tr]); } });
    const tr = st.update({ changes: { from: 5, insert: "!" }, userEvent: "input.type" });
    st = tr.state;
    first.observe([tr]);
    await tick();
    await tick();
    const h = new Holder(core, journal, "g");
    await tick();
    await h.sync.settled();
    expect(core.text).toBe("hello!");
    // The old page's request arrives after all: refused, not applied twice.
    await expect(late!()).rejects.toMatchObject({ kind: "invalid" });
    expect(core.text).toBe("hello!");
  });

  it("unreadable, stale and oversized journals are never replayed blindly", async () => {
    const core = new ModelCore("abc");
    const store = new Map<string, string>([["k", "{not json"]]);
    const journal: JournalStore = { get: (k) => store.get(k) ?? null, set: (k, v) => void store.set(k, v), remove: (k) => void store.delete(k) };
    const h = new Holder(core, journal, "g");
    expect(h.sync.conflict?.reason).toBe("unreadable");
    expect(h.sync.conflict?.localText).toBe("{not json");
    h.sync.resolveConflict();

    store.set("k", JSON.stringify({ v: 2, generation: "old", base: "0", baseLength: 3, inflight: null, rest: [3, [0, "X"]] }));
    const stale = new Holder(core, journal, "g");
    await stale.sync.settled();
    expect(core.text).toBe("abc");
    expect(stale.sync.conflict).toMatchObject({ reason: "journal", localText: "X" });
    stale.sync.resolveConflict();

    // Oversized: the old (smaller) journal must not survive.
    store.set("k", "old");
    const big = new Holder(core, null);
    void big;
    const h2 = new Holder(core, { get: () => null, set: (k, v) => void store.set(k, v), remove: (k) => void store.delete(k) }, "g");
    core.delayMs = 0;
    const gate = core.sync.bind(core);
    core.sync = () => new Promise<SyncReply>(() => {});
    h2.dispatch({ changes: { from: 0, insert: "y".repeat((1 << 20) + 10) }, userEvent: "input.paste" });
    await tick();
    await tick();
    expect(store.has("k")).toBe(false);
    expect(h2.journalOk.at(-1)).toBe(false);
    core.sync = gate;
  });

  it("unconfirmed edits are bounded by size and huge single edits are refused", async () => {
    const core = new ModelCore("");
    core.sync = () => new Promise<SyncReply>(() => {});
    const h = new Holder(core);
    h.dispatch({ changes: { from: 0, insert: "a".repeat(MAX_TRANSACTION_UNITS + 1) }, userEvent: "input.paste" });
    await tick();
    expect(h.state.doc.length).toBe(0);
    expect(h.refused.length).toBe(1);
    for (let i = 0; i < 3; i++) h.dispatch({ changes: { from: 0, insert: "b".repeat(3 << 20) }, userEvent: "input.paste" });
    await tick();
    expect(h.state.readOnly).toBe(true);
  });

  it("digest matches the core's function and catches same-length divergence", async () => {
    expect(utf16Digest("a\u{1F600}")).toBe("74ceb516f0f76d59");
    expect(utf16Digest("")).toBe("cbf29ce484222325");
    const core = new ModelCore("abc");
    const h = new Holder(core);
    h.type(3, "d");
    await h.sync.settled();
    expect(await h.sync.verify()).toBe(true);
    // Same length, different content in the core (a bug elsewhere).
    core.text = "abcX";
    expect(await h.sync.verify()).toBe(false);
    await h.sync.settled();
    expect(h.state.doc.toString()).toBe("abcX");
  });

  it("settled() sends a moved selection instead of waiting for the next edit", async () => {
    const core = new ModelCore("abcdef");
    const h = new Holder(core);
    h.dispatch({ selection: { anchor: 2, head: 4 } });
    const done = await Promise.race([h.sync.settled().then(() => true), new Promise((r) => setTimeout(() => r(false), 200))]);
    expect(done).toBe(true);
    expect(core.selection).toEqual([2, 4]);
  });

  it("multi-cursor edits send every selection range and undo restores them", async () => {
    const core = new ModelCore("a\nb\nc\n");
    const h = new MultiHolder(core);
    // Carets after a, b and c; the second is the main one.
    h.dispatch({ selection: EditorSelection.create([EditorSelection.cursor(1), EditorSelection.cursor(3), EditorSelection.cursor(5)], 1) });
    h.dispatch(h.state.update(h.state.replaceSelection("x"), { userEvent: "input.type" }));
    await h.sync.settled();
    expect(core.text).toBe("ax\nbx\ncx\n");
    expect(core.selection).toEqual([5, 5]);
    expect(core.secondary).toEqual([[2, 2], [8, 8]]);
    // The core's undo restores the three carets; the editor shows all of them.
    core.undoSelection = { selection: [3, 3], secondary: [[1, 1], [5, 5]] };
    h.sync.undo();
    await h.sync.settled();
    expect(h.state.doc.toString()).toBe(core.text);
    const ranges = h.state.selection.ranges.map((r) => r.head);
    expect(ranges.sort((x, y) => x - y)).toEqual([1, 3, 5]);
    expect(h.state.selection.main.head).toBe(3);
  });

  it("two views of one document converge under interleaved edits", async () => {
    for (let seed = 1; seed <= 10; seed++) {
      let x = seed * 2654435761;
      const rnd = (n: number) => ((x = (x * 1103515245 + 12345) % 2147483648), x % Math.max(1, n));
      const core = new ModelCore("shared\n");
      core.delayMs = 2;
      const a = new Holder(core);
      const b = new Holder(core);
      // Each view hears about the other's edits as backend changes.
      const notify = () => {
        for (const h of [a, b]) h.sync.backendChanged(core.revision.toString());
      };
      for (let i = 0; i < 80; i++) {
        const h = rnd(2) ? a : b;
        const at = rnd(h.state.doc.length + 1);
        h.type(at, String.fromCharCode(97 + rnd(26)));
        if (rnd(3) === 0) await tick();
        notify();
      }
      await Promise.all([a.sync.settled(), b.sync.settled()]);
      notify();
      await Promise.all([a.sync.settled(), b.sync.settled()]);
      expect(a.state.doc.toString()).toBe(core.text);
      expect(b.state.doc.toString()).toBe(core.text);
      expect(core.text.length).toBe("shared\n".length + 80);
    }
  });

  it("keeping my version after a resync replaces the text as one edit", async () => {
    const core = new ModelCore("abc");
    const h = new Holder(core);
    const inner = core.sync.bind(core);
    let refuse = true;
    core.sync = async (d, b, u, t) => {
      if (refuse && u.length > 0) {
        refuse = false;
        throw { kind: "invalid", detail: "test" };
      }
      return inner(d, b, u, t);
    };
    h.type(3, "MINE");
    await h.sync.settled();
    expect(h.sync.conflict?.reason).toBe("resync");
    expect(diffBlock(h.state.doc.toString(), h.sync.conflict!.localText)).toEqual({
      line: 1,
      core: ["abc"],
      mine: ["abcMINE"],
      omitted: { core: 0, mine: 0 },
    });
    expect(h.sync.keepLocalVersion()).toBe(true);
    await h.sync.settled();
    expect(core.text).toBe("abcMINE");
    expect(h.sync.conflict).toBeNull();
    // Only a resync conflict holds a whole text.
    expect(h.sync.keepLocalVersion()).toBe(false);
  });
});

describe("diffBlock", () => {
  it("trims common lines and bounds the shown block", () => {
    expect(diffBlock("a\nb\nc", "a\nb\nc")).toBeNull();
    expect(diffBlock("a\nx\nc", "a\ny\ny\nc")).toEqual({ line: 2, core: ["x"], mine: ["y", "y"], omitted: { core: 0, mine: 0 } });
    const big = Array.from({ length: 500 }, (_, i) => `l${i}`).join("\n");
    const block = diffBlock("", big, 100)!;
    expect(block.mine.length).toBe(100);
    expect(block.omitted.mine).toBe(400);
  });
});

describe("save as", () => {
  it("waits for pending edits, so the new file has exactly the text shown", async () => {
    const core = new ModelCore("hello");
    core.delayMs = 5;
    const h = new Holder(core);
    h.type(5, " world");
    h.type(11, "!");
    const result = await h.sync.saveAs("b.txt");
    expect(result).toEqual({ ok: true, path: "b.txt", language: "text" });
    expect(core.savedText).toBe("hello world!");
    expect(h.state.doc.toString()).toBe("hello world!");
  });

  it("reports a refusal once instead of retrying", async () => {
    const core = new ModelCore("x");
    const h = new Holder(core);
    const before = core.requests;
    const result = await h.sync.saveAs("a.txt");
    expect(result.ok).toBe(false);
    expect(core.requests - before).toBe(1);
    // The sync keeps working afterwards.
    h.type(1, "y");
    await h.sync.settled();
    expect(core.text).toBe("xy");
  });

  it("a lost reply is answered from the record, not saved twice", async () => {
    const core = new ModelCore("x");
    const h = new Holder(core);
    core.loseReplies = 1;
    const result = await h.sync.saveAs("b.txt");
    expect(result).toEqual({ ok: true, path: "b.txt", language: "text" });
    expect(core.saves).toBe(1);
  });

  it("the journal follows the document to its new name", () => {
    const store = new Map<string, string>([["k/a.txt", JSON.stringify({ v: 2, generation: null, base: "0", baseLength: 0, inflight: null, rest: null })], ["k/a.txt#conflict", '{"reason":"resync","localText":"z"}']]);
    const journal = {
      get: (k: string) => store.get(k) ?? null,
      set: (k: string, v: string) => void store.set(k, v),
      remove: (k: string) => void store.delete(k),
    };
    const sync = new DocumentSync("1", new ModelCore(""), new ModelCore("").state(), {}, { store: journal, key: "k/a.txt" });
    sync.renameJournal("k/b.txt");
    expect([...store.keys()].sort()).toEqual(["k/b.txt", "k/b.txt#conflict"]);
  });
});

