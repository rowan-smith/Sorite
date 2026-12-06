// Keeps a CodeMirror state in step with the authoritative Rust document.
//
// Local edits are shown at once and kept as unconfirmed updates by
// @codemirror/collab. One request per document is in flight at a time:
// it carries every unconfirmed update against the last confirmed core
// revision. The core either applies them ("applied"), or answers "behind"
// with the changes since that revision; those are applied here and the
// unconfirmed updates are rebased over them (collab's receiveUpdates) and
// sent again. Undo, redo and save are queued behind pending edits and run
// in the core. See docs/docs/architecture/desktop-web.md.

import { collab, receiveUpdates, sendableUpdates } from "@codemirror/collab";
import {
  ChangeSet,
  Compartment,
  EditorState,
  type Extension,
  Transaction,
  type TransactionSpec,
} from "@codemirror/state";
import type {
  DocumentTransport,
  SyncReply,
  WireState,
  WireUpdate,
} from "../bridge/protocol";
import { changesToWire, compareRevision, feedToChangeSets, hintFor } from "./wire";

/** What the sync drives: an EditorView, or a plain holder in tests. */
export interface StateTarget {
  readonly state: EditorState;
  dispatch(tr: Transaction | TransactionSpec): void;
}

export type SyncStatus =
  | { kind: "synced" }
  | { kind: "pending"; updates: number }
  | { kind: "stalled"; reason: string }
  | { kind: "conflict"; localText: string };

/**
 * Where unconfirmed edits are kept so a WebView reload does not lose them.
 * The default is sessionStorage (in memory for the WebView's session).
 */
export interface JournalStore {
  get(key: string): string | null;
  set(key: string, value: string): void;
  remove(key: string): void;
}

interface JournalRecord {
  base: string;
  baseLength: number;
  changes: unknown;
}

/** Journal size above which it is not written (the edit stays in memory). */
export const MAX_JOURNAL_CHARS = 1 << 20;

export interface SyncObserver {
  status?(status: SyncStatus): void;
  /** Core state after every reply (revision, dirty flag). */
  state?(state: WireState): void;
  saved?(ok: boolean, message?: string): void;
}

/** Unconfirmed updates beyond this pause editing instead of growing. */
export const MAX_UNCONFIRMED = 5000;
/** Per request, below the core's limits (1024 updates, 16 MiB). */
export const MAX_UPDATES_PER_REQUEST = 512;
export const MAX_BYTES_PER_REQUEST = 4 << 20;
const CLIENT_ID = "webview";
const CORE_ID = "core";

type Op = "undo" | "redo" | "save";

export class DocumentSync {
  private confirmed: string;
  private confirmedLength: number;
  private busy = false;
  private pull = false;
  private ops: Op[] = [];
  private selectionMoved = false;
  private sendSelection = false;
  private readonly sealed = new WeakSet<Transaction>();
  private readonly collabSlot = new Compartment();
  private readonly editable = new Compartment();
  private closed = false;
  private stalled = false;
  private frozen = false;
  private resyncNeeded = false;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private retryDelay = 50;
  private settledWaiters: (() => void)[] = [];

  private journalPending: JournalRecord | null = null;
  private journalScheduled = false;

  constructor(
    readonly doc: string,
    private readonly transport: DocumentTransport,
    initial: WireState,
    private readonly observer: SyncObserver = {},
    private readonly journal: { store: JournalStore; key: string } | null = null,
  ) {
    this.confirmed = initial.revision;
    this.confirmedLength = initial.lenUtf16;
    const saved = journal?.store.get(journal.key);
    if (saved) {
      try {
        this.journalPending = JSON.parse(saved) as JournalRecord;
      } catch {
        journal?.store.remove(journal.key);
      }
    }
  }

  /** Extensions to install in the editor state. */
  extensions(): Extension[] {
    return [
      // A lone CR is an ordinary character in the core: keep it one here.
      EditorState.lineSeparator.of("\n"),
      this.collabSlot.of(collab({ clientID: CLIENT_ID })),
      this.editable.of([]),
    ];
  }

  /** Call from the editor's update listener for every transaction. */
  observe(transactions: readonly Transaction[]): void {
    let changed = false;
    for (const tr of transactions) {
      if (tr.annotation(Transaction.remote)) continue;
      if (tr.docChanged) {
        if (this.selectionMoved) this.sealed.add(tr);
        this.selectionMoved = false;
        changed = true;
      } else if (tr.selection) {
        this.selectionMoved = true;
        this.sendSelection = true;
      }
    }
    if (changed) {
      this.writeJournal();
      this.schedule();
      // Pause typing once too much is unconfirmed (not inside the update).
      queueMicrotask(() => this.setFrozen(this.unconfirmed() > MAX_UNCONFIRMED));
    }
  }

  /** Persist the unconfirmed edits (coalesced to once per task). */
  private writeJournal(): void {
    if (!this.journal || this.journalScheduled) return;
    this.journalScheduled = true;
    queueMicrotask(() => {
      this.journalScheduled = false;
      const journal = this.journal;
      const target = this.target;
      if (!journal || !target) return;
      const pending = sendableUpdates(target.state);
      if (pending.length === 0) {
        journal.store.remove(journal.key);
        return;
      }
      let composed = pending[0]!.changes;
      for (const u of pending.slice(1)) composed = composed.compose(u.changes);
      const value = JSON.stringify({
        base: this.confirmed,
        baseLength: this.confirmedLength,
        changes: composed.toJSON(),
      } satisfies JournalRecord);
      if (value.length <= MAX_JOURNAL_CHARS) journal.store.set(journal.key, value);
    });
  }

  /**
   * Replay edits journaled before a WebView reload: rebase them over what
   * the core did since (changes since the journal's base) and send them.
   */
  private async replayJournal(target: StateTarget, record: JournalRecord): Promise<void> {
    const local = ChangeSet.fromJSON(record.changes);
    const reply = await this.transport.sync(this.doc, record.base, []);
    let rebased: ChangeSet | null = null;
    if (reply.status === "applied") {
      rebased = local;
    } else if (reply.status === "behind") {
      const sets = feedToChangeSets(reply.changes, record.baseLength);
      let remote: ChangeSet | null = null;
      for (const cs of sets) remote = remote ? remote.compose(cs) : cs;
      rebased = remote ? local.map(remote) : local;
    }
    if (rebased && reply.state.revision === this.confirmed && rebased.length === target.state.doc.length) {
      target.dispatch({ changes: rebased, userEvent: "input.journal" });
    } else {
      let text = "";
      local.iterChanges((_a, _b, _c, _d, inserted) => (text += inserted.toString()));
      this.observer.status?.({ kind: "conflict", localText: text });
    }
  }

  /** Bring the core's selection of record up to date (cheap, lazy). */
  flushSelection(): void {
    if (this.sendSelection) this.schedule();
  }

  undo(): void {
    this.ops.push("undo");
    this.schedule();
  }

  redo(): void {
    this.ops.push("redo");
    this.schedule();
  }

  save(): void {
    this.ops.push("save");
    this.schedule();
  }

  /** The core reports a newer revision (backend-originated change). */
  backendChanged(revision: string): void {
    if (compareRevision(revision, this.confirmed) > 0) {
      this.pull = true;
      this.schedule();
    }
  }

  get confirmedRevision(): string {
    return this.confirmed;
  }

  get confirmedLen(): number {
    return this.confirmedLength;
  }

  unconfirmed(): number {
    return this.target ? sendableUpdates(this.target.state).length : 0;
  }

  /** Resolves when nothing is pending (edits, pulls and operations). */
  settled(): Promise<void> {
    if (this.idle()) return Promise.resolve();
    return new Promise((resolve) => this.settledWaiters.push(resolve));
  }

  close(): void {
    this.closed = true;
    if (this.retryTimer) clearTimeout(this.retryTimer);
  }

  private target: StateTarget | null = null;

  attach(target: StateTarget): void {
    this.target = target;
    if (this.journalPending) this.schedule();
  }

  private idle(): boolean {
    return (
      !this.busy &&
      !this.pull &&
      this.ops.length === 0 &&
      this.journalPending === null &&
      !this.sendSelection &&
      this.unconfirmed() === 0
    );
  }

  private schedule(): void {
    if (this.busy || this.closed || this.retryTimer) return;
    // Let the current transaction finish before reading the state.
    queueMicrotask(() => void this.pump());
  }

  private async pump(): Promise<void> {
    const target = this.target;
    if (this.busy || this.closed || !target) return;
    this.busy = true;
    try {
      for (;;) {
        if (this.journalPending) {
          const record = this.journalPending;
          this.journalPending = null;
          await this.replayJournal(target, record);
          continue;
        }
        if (this.resyncNeeded) {
          this.resyncNeeded = false;
          const snap = await this.transport.snapshot(this.doc);
          this.handle(target, { status: "resync", text: snap.text, state: snap.state }, []);
          continue;
        }
        const pending = sendableUpdates(target.state);
        this.report(pending.length);
        this.setFrozen(pending.length > MAX_UNCONFIRMED);
        if (pending.length > 0 || this.pull || this.sendSelection) {
          const sent = [];
          const updates: WireUpdate[] = [];
          let bytes = 0;
          for (const u of pending) {
            const changes = changesToWire(u.changes);
            const size = changes.reduce((n, c) => n + c.insert.length * 3, 0);
            if (sent.length > 0 && (sent.length >= MAX_UPDATES_PER_REQUEST || bytes + size > MAX_BYTES_PER_REQUEST)) break;
            bytes += size;
            sent.push(u);
            updates.push({ changes, hint: hintFor(u.origin), seal: this.sealed.has(u.origin), selection: null });
          }
          // The current selection belongs after the last pending update.
          const last = updates[updates.length - 1];
          if (last && sent.length === pending.length) last.selection = this.selection(target);
          if (sent.length === 0 && this.sendSelection) {
            updates.push({ changes: [], hint: "standalone", seal: true, selection: this.selection(target) });
          }
          this.pull = false;
          this.sendSelection = false;
          const reply = await this.transport.sync(this.doc, this.confirmed, updates);
          this.handle(target, reply, sent);
          continue;
        }
        const op = this.ops.shift();
        if (!op) break;
        const reply =
          op === "save"
            ? await this.transport.save(this.doc, this.confirmed)
            : await this.transport[op](this.doc, this.confirmed);
        if (reply.status === "behind") {
          // Nothing happened: catch up, then run the operation again.
          this.ops.unshift(op);
        }
        this.handle(target, reply, []);
        if (op === "save" && reply.status === "saving") {
          this.observer.status?.({ kind: "pending", updates: 0 });
        }
      }
      this.retryDelay = 50;
      this.setStalled(false);
    } catch (err) {
      // Busy owner, IPC failure or divergence: keep every local edit and
      // retry with backoff. Edits stay visible and unconfirmed.
      // A refused update would be refused again: take the core's text and
      // keep the local version for the user (never dropped silently).
      if (err instanceof DivergenceError || isInvalid(err)) this.resyncNeeded = true;
      this.setStalled(true, describe(err));
      this.retryDelay = Math.min(this.retryDelay * 2, 2000);
      this.retryTimer = setTimeout(() => {
        this.retryTimer = null;
        this.pull = true;
        void this.pump();
      }, this.retryDelay);
    } finally {
      this.busy = false;
    }
    if (this.idle()) {
      this.report(0);
      const waiters = this.settledWaiters.splice(0);
      for (const w of waiters) w();
    } else if (!this.retryTimer) {
      this.schedule();
    }
  }

  private handle(
    target: StateTarget,
    reply: SyncReply,
    sent: readonly { changes: ChangeSet; clientID: string }[],
  ): void {
    switch (reply.status) {
      case "applied": {
        if (sent.length > 0) target.dispatch(receiveUpdates(target.state, sent));
        this.confirm(target, reply.state);
        break;
      }
      case "behind":
      case "changes": {
        const sets = feedToChangeSets(reply.changes, this.confirmedLength);
        if (sets.length > 0) {
          target.dispatch(
            receiveUpdates(
              target.state,
              sets.map((changes) => ({ changes, clientID: CORE_ID })),
            ),
          );
        }
        this.confirm(target, reply.state);
        if (reply.status === "changes" && this.unconfirmed() === 0) {
          // Undo and redo restore the core's selection.
          const [anchor, head] = reply.state.selection;
          target.dispatch({ selection: { anchor, head }, scrollIntoView: true });
        }
        break;
      }
      case "resync": {
        this.replace(target, reply.text);
        this.confirm(target, reply.state);
        break;
      }
      case "saving":
        this.observer.state?.(reply.state);
        break;
    }
  }

  private confirm(target: StateTarget, state: WireState): void {
    this.confirmed = state.revision;
    this.confirmedLength = state.lenUtf16;
    this.writeJournal();
    if (sendableUpdates(target.state).length === 0 && target.state.doc.length !== state.lenUtf16) {
      // Cheap divergence check on every reply: lengths must agree once
      // nothing is unconfirmed. Recover by resyncing.
      throw new DivergenceError(`replica length ${target.state.doc.length} != core ${state.lenUtf16}`);
    }
    this.observer.state?.(state);
  }

  /**
   * Replace the replica with the core's text. Unconfirmed local edits that
   * cannot be rebased are kept and reported, never dropped silently.
   */
  private replace(target: StateTarget, text: string): void {
    const local = sendableUpdates(target.state).length > 0 ? target.state.doc.toString() : null;
    target.dispatch({
      changes: { from: 0, to: target.state.doc.length, insert: text },
      effects: this.collabSlot.reconfigure(collab({ clientID: CLIENT_ID })),
      annotations: [Transaction.remote.of(true), Transaction.addToHistory.of(false)],
    });
    if (local !== null) this.observer.status?.({ kind: "conflict", localText: local });
  }

  private selection(target: StateTarget): [number, number] {
    const main = target.state.selection.main;
    return [main.anchor, main.head];
  }

  private setStalled(stalled: boolean, reason = ""): void {
    if (stalled === this.stalled) return;
    this.stalled = stalled;
    this.observer.status?.(stalled ? { kind: "stalled", reason } : { kind: "synced" });
  }

  /** Pause typing (not the sync) while too much is unconfirmed. */
  private setFrozen(frozen: boolean): void {
    if (frozen === this.frozen) return;
    this.frozen = frozen;
    this.target?.dispatch({
      effects: this.editable.reconfigure(frozen ? EditorState.readOnly.of(true) : []),
    });
  }

  private report(updates: number): void {
    if (this.stalled) return;
    this.observer.status?.(updates > 0 ? { kind: "pending", updates } : { kind: "synced" });
  }
}

export class DivergenceError extends Error {}

function isInvalid(err: unknown): boolean {
  return typeof err === "object" && err !== null && (err as { kind?: string }).kind === "invalid";
}

function describe(err: unknown): string {
  if (err instanceof Error) return err.message;
  try {
    return JSON.stringify(err);
  } catch {
    return String(err);
  }
}
