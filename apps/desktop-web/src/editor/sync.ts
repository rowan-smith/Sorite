// Keeps a CodeMirror state in step with the authoritative Rust document.
//
// Local edits are shown at once and kept as unconfirmed updates by
// @codemirror/collab. One request per document is in flight at a time:
// it carries unconfirmed updates against the last confirmed core
// revision. The core either applies them ("applied"), or answers "behind"
// with the changes since that revision; those are applied here and the
// unconfirmed updates are rebased over them (collab's receiveUpdates) and
// sent again. Undo, redo and save are queued behind pending edits and run
// in the core. See docs/docs/architecture/desktop-web.md.
//
// Every request carries a transaction id. A request whose reply was lost
// is sent again unchanged (same id, same updates) before anything else;
// the core answers a repeat from its record ("duplicate") instead of
// applying it twice. Local edits that cannot be reconciled are kept as a
// conflict (and in the journal store) until the user resolves it.

import { collab, receiveUpdates, sendableUpdates } from "@codemirror/collab";
import {
  ChangeSet,
  EditorSelection,
  Compartment,
  EditorState,
  type Extension,
  type Text,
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
/** Further selection ranges the core keeps (ide_text::MAX_SELECTION_RANGES - 1). */
const MAX_SECONDARY = 999;

/** The non-main ranges of `selection`, or null when there is one. */
function secondaryOf(selection: EditorSelection): [number, number][] | null {
  const { ranges, mainIndex } = selection;
  if (ranges.length < 2) return null;
  return ranges
    .filter((_, i) => i !== mainIndex)
    .slice(0, MAX_SECONDARY)
    .map((r) => [r.anchor, r.head]);
}

/** The core's selections of record as a CodeMirror selection (the primary
 * first and main). Ranges are clamped by the caller's document. */
export function selectionOf(state: WireState): EditorSelection {
  const ranges = [state.selection, ...state.secondary].map(([anchor, head]) => EditorSelection.range(anchor, head));
  return EditorSelection.create(ranges, 0);
}

export interface StateTarget {
  readonly state: EditorState;
  dispatch(tr: Transaction | TransactionSpec): void;
}

/** Progress of the sync. Conflicts are reported separately and stay. */
export type SyncStatus =
  | { kind: "synced" }
  | { kind: "pending"; updates: number }
  | { kind: "stalled"; reason: string };

/** Local text the replica could not reconcile with the core. */
export interface Conflict {
  /** Why: "resync", "journal" (could not be replayed) or "unreadable". */
  reason: string;
  /** The user's version (whole replica text, or the journal's inserts). */
  localText: string;
}

/**
 * Where unconfirmed edits are kept so a WebView reload does not lose them.
 * The default is sessionStorage (in memory for the WebView's session).
 */
export interface JournalStore {
  get(key: string): string | null;
  set(key: string, value: string): void;
  remove(key: string): void;
}

export interface JournalOptions {
  store: JournalStore;
  key: string;
  /** Session generation; a journal from another session is not replayed. */
  generation?: string | undefined;
}

interface JournalRecord {
  v: 2;
  generation: string | null;
  base: string;
  baseLength: number;
  /** The request in flight when the journal was written, if any. */
  inflight: { txn: string; changes: unknown } | null;
  /** Unconfirmed edits after the in-flight ones. */
  rest: unknown;
}

/** Journal size above which it is not written (and the old one removed). */
export const MAX_JOURNAL_CHARS = 1 << 20;

export interface SyncObserver {
  status?(status: SyncStatus): void;
  /** Core state after every reply (revision, dirty flag). */
  state?(state: WireState): void;
  saved?(ok: boolean, message?: string): void;
  /** A conflict appeared (or was resolved: `null`). */
  conflict?(conflict: Conflict | null): void;
  /** Whether unconfirmed edits currently survive a reload. */
  journal?(ok: boolean): void;
  /** An edit was refused before it reached the editor. */
  refused?(reason: string): void;
}

/** Unconfirmed updates beyond this pause editing instead of growing. */
export const MAX_UNCONFIRMED = 5000;
/** Unconfirmed inserted text (UTF-16 units) beyond this pauses editing. */
export const MAX_UNCONFIRMED_UNITS = 8 << 20;
/** One local transaction may insert at most this much (below the core's 16 MiB request limit). */
export const MAX_TRANSACTION_UNITS = 4 << 20;
/** Per request, below the core's limits (1024 updates, 16 MiB). */
export const MAX_UPDATES_PER_REQUEST = 512;
export const MAX_BYTES_PER_REQUEST = 4 << 20;
/** Idle time before the content digest is compared with the core. */
export const VERIFY_DELAY_MS = 1000;
/** Documents above this are not digest-checked (linear cost). */
export const MAX_VERIFY_UNITS = 32 << 20;
const CLIENT_ID = "webview";
const CORE_ID = "core";

/** Result of Save As: the new place, or the host's reason for refusing. */
export type SaveAsResult = { ok: true; path: string; language: string } | { ok: false; error: unknown };

type Op =
  | { kind: "undo" | "redo" | "save" }
  | { kind: "saveAs"; path: string; settle: (result: SaveAsResult) => void };

type InFlight =
  | { kind: "sync"; txn: string; base: string; updates: WireUpdate[]; sent: { changes: ChangeSet; clientID: string }[] }
  | { kind: "op"; txn: string; base: string; op: Op };

export class DocumentSync {
  private confirmed: string;
  private confirmedLength: number;
  private busy = false;
  private pull = false;
  private ops: Op[] = [];
  private inflight: InFlight | null = null;
  private readonly clientId = randomId();
  private seq = 0;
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
  private verifyTimer: ReturnType<typeof setTimeout> | null = null;
  private retryDelay = 50;
  private settledWaiters: (() => void)[] = [];
  private conflictState: Conflict | null = null;
  private journalOk = true;

  private journal: JournalOptions | null;
  private saveWaiters: (() => void)[] = [];
  private journalPending: JournalRecord | null = null;
  private journalScheduled = false;

  constructor(
    readonly doc: string,
    private readonly transport: DocumentTransport,
    initial: WireState,
    private readonly observer: SyncObserver = {},
    journal: JournalOptions | null = null,
  ) {
    this.journal = journal;
    this.confirmed = initial.revision;
    this.confirmedLength = initial.lenUtf16;
    if (!journal) return;
    const kept = safeGet(journal.store, conflictKey(journal.key));
    if (kept) {
      try {
        this.conflictState = JSON.parse(kept) as Conflict;
      } catch {
        this.conflictState = { reason: "unreadable", localText: kept };
      }
    }
    const saved = safeGet(journal.store, journal.key);
    if (saved) {
      let record: JournalRecord | null = null;
      try {
        const parsed = JSON.parse(saved) as Partial<JournalRecord>;
        if (parsed.v === 2 && typeof parsed.base === "string") record = parsed as JournalRecord;
      } catch {
        record = null;
      }
      if (!record) {
        // Never drop it silently: keep the raw text for the user.
        this.setConflict({ reason: "unreadable", localText: saved });
        safeRemove(journal.store, journal.key);
      } else if (journal.generation && record.generation && record.generation !== journal.generation) {
        // Another session: its revisions mean nothing here.
        this.setConflict({ reason: "journal", localText: insertedText(record) });
        safeRemove(journal.store, journal.key);
      } else {
        // Stays stored until replayed (a second reload replays it again).
        this.journalPending = record;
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
      // A single huge paste would exceed the core's request limit.
      EditorState.transactionFilter.of((tr) => {
        if (!tr.docChanged || tr.annotation(Transaction.remote)) return tr;
        let units = 0;
        tr.changes.iterChanges((_a, _b, _c, _d, inserted) => (units += inserted.length));
        if (units <= MAX_TRANSACTION_UNITS) return tr;
        queueMicrotask(() => this.observer.refused?.(`edit too large (${units} characters)`));
        return [];
      }),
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
      this.cancelVerify();
      this.writeJournal();
      this.schedule();
      // Pause typing once too much is unconfirmed (not inside the update).
      queueMicrotask(() => this.setFrozen(this.overBudget()));
    }
  }

  /** The current conflict, if any (kept until resolved). */
  get conflict(): Conflict | null {
    return this.conflictState;
  }

  /** The user has dealt with the conflict (copied or discarded it). */
  resolveConflict(): void {
    this.setConflict(null);
  }

  /** Resolve a `resync` conflict by keeping the user's version: it replaces
   * the text as one ordinary edit, so the core can undo it. Only a resync
   * conflict holds a whole text; others hold fragments and return false. */
  keepLocalVersion(): boolean {
    const conflict = this.conflictState;
    const target = this.target;
    if (!conflict || conflict.reason !== "resync" || !target) return false;
    target.dispatch({
      changes: { from: 0, to: target.state.doc.length, insert: conflict.localText },
      userEvent: "input.paste",
    });
    this.setConflict(null);
    return true;
  }

  private setConflict(conflict: Conflict | null): void {
    if (conflict && this.conflictState) {
      // Keep both versions rather than replacing the first.
      conflict = {
        reason: conflict.reason,
        localText: `${this.conflictState.localText}\n${conflict.localText}`,
      };
    }
    this.conflictState = conflict;
    if (this.journal) {
      const key = conflictKey(this.journal.key);
      if (conflict) {
        if (!safeSet(this.journal.store, key, JSON.stringify(conflict))) this.setJournalOk(false);
      } else {
        safeRemove(this.journal.store, key);
      }
    }
    this.observer.conflict?.(conflict);
  }

  private setJournalOk(ok: boolean): void {
    if (ok === this.journalOk) return;
    this.journalOk = ok;
    this.observer.journal?.(ok);
  }

  /** Persist the unconfirmed edits (coalesced to once per task). */
  private writeJournal(): void {
    if (!this.journal || this.journalScheduled) return;
    // Until the stored journal is replayed, it is the only copy.
    if (this.journalPending) return;
    this.journalScheduled = true;
    queueMicrotask(() => {
      this.journalScheduled = false;
      const journal = this.journal;
      const target = this.target;
      if (!journal || !target) return;
      const pending = sendableUpdates(target.state);
      if (pending.length === 0) {
        safeRemove(journal.store, journal.key);
        this.setJournalOk(true);
        return;
      }
      const inflightCount = this.inflight?.kind === "sync" ? this.inflight.sent.length : 0;
      const head = pending.slice(0, inflightCount);
      const tail = pending.slice(inflightCount);
      const value = JSON.stringify({
        v: 2,
        generation: journal.generation ?? null,
        base: this.confirmed,
        baseLength: this.confirmedLength,
        inflight:
          head.length > 0 && this.inflight
            ? { txn: this.inflight.txn, changes: compose(head.map((u) => u.changes))!.toJSON() }
            : null,
        rest: tail.length > 0 ? compose(tail.map((u) => u.changes))!.toJSON() : null,
      } satisfies JournalRecord);
      // A journal that cannot be written must not leave an older one
      // behind: replaying that would apply a stale subset.
      const ok = value.length <= MAX_JOURNAL_CHARS && safeSet(journal.store, journal.key, value);
      if (!ok) safeRemove(journal.store, journal.key);
      this.setJournalOk(ok);
    });
  }

  /**
   * Replay edits journaled before a WebView reload: find out whether the
   * request in flight then was applied, rebase the rest over what the core
   * did since, and send them. Anything that cannot be rebased becomes a
   * conflict (kept, never dropped).
   */
  private async replayJournal(target: StateTarget, record: JournalRecord): Promise<void> {
    let base = record.base;
    let baseLength = record.baseLength;
    let local: ChangeSet | null = record.rest ? ChangeSet.fromJSON(record.rest) : null;
    if (record.inflight) {
      const inflight = ChangeSet.fromJSON(record.inflight.changes);
      const probe = await this.transport.probe(this.doc, record.inflight.txn);
      if (probe.status === "applied") {
        // Already in the core: only the rest is still local.
        base = probe.revision;
        baseLength = inflight.newLength;
      } else {
        local = local ? inflight.compose(local) : inflight;
      }
    }
    if (!local) {
      this.writeJournal();
      return;
    }
    const reply = await this.transport.sync(this.doc, base, []);
    let rebased: ChangeSet | null = null;
    if (reply.status === "applied") {
      rebased = local;
    } else if (reply.status === "behind") {
      const remote = compose(feedToChangeSets(reply.changes, baseLength));
      rebased = remote ? local.map(remote) : local;
    }
    if (
      rebased &&
      local.length === baseLength &&
      reply.state.revision === this.confirmed &&
      rebased.length === target.state.doc.length
    ) {
      target.dispatch({ changes: rebased, userEvent: "input.journal" });
    } else {
      this.setConflict({ reason: "journal", localText: insertedOf(local) });
    }
    this.writeJournal();
  }

  /** Bring the core's selection of record up to date (cheap, lazy). */
  flushSelection(): void {
    if (this.sendSelection) this.schedule();
  }

  undo(): void {
    this.ops.push({ kind: "undo" });
    this.schedule();
  }

  redo(): void {
    this.ops.push({ kind: "redo" });
    this.schedule();
  }

  save(): void {
    this.ops.push({ kind: "save" });
    this.schedule();
  }

  /** Save, then wait for the host's `saved` or `saveFailed` event (passed in
   * through `saveFinished`), at most `timeoutMs`. The caller asks the core
   * for the outcome (`dirty`) afterwards; this only waits. */
  async saveAndWait(timeoutMs = 10_000): Promise<void> {
    const finished = new Promise<void>((resolve) => this.saveWaiters.push(resolve));
    this.save();
    await this.settled();
    await Promise.race([finished, new Promise((r) => setTimeout(r, timeoutMs))]);
  }

  /** The host reported the end of a save of this document. */
  saveFinished(): void {
    for (const w of this.saveWaiters.splice(0)) w();
  }

  /** Save As: queued behind pending edits like save, so the file gets
   * exactly the text the user sees. Resolves with the new place, or with
   * the host's refusal (the file exists, the path is outside the workspace). */
  saveAs(path: string): Promise<SaveAsResult> {
    return new Promise((settle) => {
      this.ops.push({ kind: "saveAs", path, settle });
      this.schedule();
    });
  }

  /** The document's journal moves with it (after Save As). */
  renameJournal(key: string): void {
    const journal = this.journal;
    if (!journal || journal.key === key) return;
    for (const [from, to] of [
      [journal.key, key],
      [conflictKey(journal.key), conflictKey(key)],
    ] as const) {
      const value = safeGet(journal.store, from);
      if (value !== null && safeSet(journal.store, to, value)) safeRemove(journal.store, from);
    }
    this.journal = { ...journal, key };
  }

  /** The core reports a newer revision (backend-originated change). */
  backendChanged(revision: string): void {
    if (compareRevision(revision, this.confirmed) > 0) {
      this.cancelVerify();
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

  /** Inserted UTF-16 units waiting for the core. */
  unconfirmedUnits(): number {
    if (!this.target) return 0;
    let units = 0;
    for (const u of sendableUpdates(this.target.state)) {
      u.changes.iterChanges((_a, _b, _c, _d, inserted) => (units += inserted.length));
    }
    return units;
  }

  private overBudget(): boolean {
    return this.unconfirmed() > MAX_UNCONFIRMED || this.unconfirmedUnits() > MAX_UNCONFIRMED_UNITS;
  }

  /** Resolves when nothing is pending (edits, pulls and operations). */
  settled(): Promise<void> {
    if (this.idle()) return Promise.resolve();
    // A moved selection is otherwise sent lazily (with the next edit or on
    // blur); whoever waits here needs it in the core now.
    this.flushSelection();
    return new Promise((resolve) => this.settledWaiters.push(resolve));
  }

  /** Compare content with the core now (normally done after idling). */
  async verify(): Promise<boolean> {
    const target = this.target;
    if (!target || !this.idle() || target.state.doc.length > MAX_VERIFY_UNITS) return true;
    const reply = await this.transport.digest(this.doc);
    if (!this.idle() || reply.revision !== this.confirmed) return true; // moved on; checked later
    if (reply.digest === utf16Digest(target.state.doc)) return true;
    this.resyncNeeded = true;
    this.schedule();
    return false;
  }

  close(): void {
    this.closed = true;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.cancelVerify();
    // Drop the view so a closed sync never keeps the editor alive.
    this.target = null;
  }

  private target: StateTarget | null = null;

  attach(target: StateTarget): void {
    this.target = target;
    if (this.conflictState) this.observer.conflict?.(this.conflictState);
    if (this.journalPending) this.schedule();
  }

  private idle(): boolean {
    return (
      !this.busy &&
      !this.pull &&
      !this.resyncNeeded &&
      this.inflight === null &&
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

  private nextTxn(): string {
    this.seq += 1;
    return `${this.clientId}:${this.seq}`;
  }

  private async pump(): Promise<void> {
    const target = this.target;
    if (this.busy || this.closed || !target) return;
    this.busy = true;
    try {
      for (;;) {
        // A request whose reply was lost goes again first, unchanged.
        if (this.inflight) {
          await this.send(target, this.inflight);
          continue;
        }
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
        this.setFrozen(this.overBudget());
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
            const sealed = this.sealed.has(u.origin);
            if (sealed && u.origin) {
              // The caret moved before this edit: tell the core where it was,
              // so undo of this step restores those selections.
              const before = u.origin.startState.selection;
              updates.push({
                changes: [],
                hint: "standalone",
                seal: true,
                selection: [before.main.anchor, before.main.head],
                secondary: secondaryOf(before),
              });
            }
            updates.push({ changes, hint: hintFor(u.origin), seal: sealed, selection: null, secondary: null });
          }
          // The current selection belongs after the last pending update.
          const last = updates[updates.length - 1];
          if (last && sent.length === pending.length) {
            last.selection = this.selection(target);
            last.secondary = this.secondary(target);
          }
          if (sent.length === 0 && this.sendSelection) {
            updates.push({ changes: [], hint: "standalone", seal: true, selection: this.selection(target), secondary: this.secondary(target) });
          }
          this.pull = false;
          this.sendSelection = false;
          this.inflight = { kind: "sync", txn: this.nextTxn(), base: this.confirmed, updates, sent };
          this.writeJournal();
          continue;
        }
        const op = this.ops[0];
        if (!op) break;
        this.inflight = { kind: "op", txn: this.nextTxn(), base: this.confirmed, op };
      }
      this.retryDelay = 50;
      this.setStalled(false);
    } catch (err) {
      // Busy owner, IPC failure or divergence: keep every local edit and
      // retry with backoff. Edits stay visible and unconfirmed; a request
      // in flight is repeated unchanged (the core recognises it).
      // A refused request would be refused again: take the core's text and
      // keep the local version as a conflict (never dropped silently).
      if (err instanceof DivergenceError || isInvalid(err)) {
        this.inflight = null;
        this.resyncNeeded = true;
      }
      this.setStalled(true, describe(err));
      this.retryDelay = Math.min(this.retryDelay * 2, 2000);
      this.retryTimer = setTimeout(() => {
        this.retryTimer = null;
        void this.pump();
      }, this.retryDelay);
    } finally {
      this.busy = false;
    }
    if (this.idle()) {
      this.report(0);
      this.scheduleVerify();
      const waiters = this.settledWaiters.splice(0);
      for (const w of waiters) w();
    } else if (!this.retryTimer) {
      this.schedule();
    }
  }

  /** Send the in-flight request and settle it from the reply. */
  private async send(target: StateTarget, req: InFlight): Promise<void> {
    if (req.kind === "sync") {
      const reply = await this.transport.sync(this.doc, req.base, req.updates, req.txn);
      this.inflight = null;
      this.handle(target, reply, req.sent);
      return;
    }
    const op = req.op;
    let reply: SyncReply;
    try {
      reply =
        op.kind === "saveAs"
          ? await this.transport.saveAs(this.doc, req.base, op.path, req.txn)
          : await this.transport[op.kind](this.doc, req.base, req.txn);
    } catch (err) {
      // A refused Save As (file exists, bad path) would be refused again:
      // report it instead of retrying. Transport failures retry as usual.
      if (op.kind === "saveAs" && isFinal(err)) {
        this.inflight = null;
        this.ops.shift();
        op.settle({ ok: false, error: err });
        return;
      }
      throw err;
    }
    this.inflight = null;
    // "behind": nothing happened. Catch up, then run the operation again
    // (with a new transaction id); otherwise it is done.
    if (reply.status !== "behind") this.ops.shift();
    this.handle(target, reply, []);
    if (op.kind === "save" && reply.status === "saving") {
      this.observer.status?.({ kind: "pending", updates: 0 });
    }
    if (op.kind === "saveAs" && reply.status === "savedAs") {
      op.settle({ ok: true, path: reply.path, language: reply.language });
    } else if (op.kind === "saveAs" && reply.status !== "behind") {
      op.settle({ ok: false, error: { kind: "refused", detail: `unexpected reply ${reply.status}` } });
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
      case "duplicate": {
        // Our updates were applied by an earlier copy of this request.
        if (sent.length > 0) target.dispatch(receiveUpdates(target.state, sent));
        this.confirmed = reply.applied;
        this.confirmedLength = sent.length > 0 ? sent[sent.length - 1]!.changes.newLength : this.confirmedLength;
        if (reply.changes) {
          this.handle(target, { status: "behind", changes: reply.changes, state: reply.state }, []);
        } else {
          this.resyncNeeded = true;
        }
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
          // Undo and redo restore the core's selections (every cursor).
          target.dispatch({ selection: selectionOf(reply.state), scrollIntoView: true });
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
      case "savedAs":
        this.confirm(target, reply.state);
        break;
    }
  }

  private confirm(target: StateTarget, state: WireState): void {
    this.confirmed = state.revision;
    this.confirmedLength = state.lenUtf16;
    this.writeJournal();
    if (sendableUpdates(target.state).length === 0 && target.state.doc.length !== state.lenUtf16) {
      // Cheap divergence check on every reply: lengths must agree once
      // nothing is unconfirmed (content is compared when idle).
      throw new DivergenceError(`replica length ${target.state.doc.length} != core ${state.lenUtf16}`);
    }
    this.observer.state?.(state);
  }

  /**
   * Replace the replica with the core's text. Unconfirmed local edits that
   * cannot be rebased are kept as a conflict, never dropped silently.
   */
  private replace(target: StateTarget, text: string): void {
    const local = sendableUpdates(target.state).length > 0 ? target.state.doc.toString() : null;
    target.dispatch({
      changes: { from: 0, to: target.state.doc.length, insert: text },
      effects: this.collabSlot.reconfigure(collab({ clientID: CLIENT_ID })),
      annotations: [Transaction.remote.of(true), Transaction.addToHistory.of(false)],
    });
    if (local !== null) this.setConflict({ reason: "resync", localText: local });
  }

  private scheduleVerify(): void {
    if (this.verifyTimer || this.closed) return;
    this.verifyTimer = setTimeout(() => {
      this.verifyTimer = null;
      void this.verify().catch(() => undefined);
    }, VERIFY_DELAY_MS);
  }

  private cancelVerify(): void {
    if (this.verifyTimer) clearTimeout(this.verifyTimer);
    this.verifyTimer = null;
  }

  private selection(target: StateTarget): [number, number] {
    const main = target.state.selection.main;
    return [main.anchor, main.head];
  }

  /** The other selection ranges (multi-cursor), or null for one. */
  private secondary(target: StateTarget): [number, number][] | null {
    return secondaryOf(target.state.selection);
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

/**
 * FNV-1a (64 bit) over UTF-16 code units, the same function as the core's
 * `replica_digest`; 16 lowercase hex digits.
 */
export function utf16Digest(text: Text | string): string {
  // 64-bit state as two 32-bit halves; prime = 2^40 + 0x1b3.
  let hi = 0xcbf29ce4;
  let lo = 0x84222325;
  const step = (unit: number) => {
    lo = (lo ^ unit) >>> 0;
    const l = lo * 0x1b3;
    const carry = Math.floor(l / 0x100000000);
    const newLo = l >>> 0;
    const newHi = (hi * 0x1b3 + carry + ((lo << 8) >>> 0)) % 0x100000000;
    lo = newLo;
    hi = newHi >>> 0;
  };
  const chunks: Iterable<string> = typeof text === "string" ? [text] : textChunks(text);
  for (const chunk of chunks) {
    for (let i = 0; i < chunk.length; i++) step(chunk.charCodeAt(i));
  }
  return hi.toString(16).padStart(8, "0") + lo.toString(16).padStart(8, "0");
}

function* textChunks(text: Text): Iterable<string> {
  const iter = text.iter();
  while (!iter.next().done) yield iter.value;
}

function compose(sets: ChangeSet[]): ChangeSet | null {
  let out: ChangeSet | null = null;
  for (const cs of sets) out = out ? out.compose(cs) : cs;
  return out;
}

function insertedOf(changes: ChangeSet): string {
  let text = "";
  changes.iterChanges((_a, _b, _c, _d, inserted) => (text += inserted.toString()));
  return text;
}

function insertedText(record: JournalRecord): string {
  const parts: string[] = [];
  try {
    if (record.inflight) parts.push(insertedOf(ChangeSet.fromJSON(record.inflight.changes)));
    if (record.rest) parts.push(insertedOf(ChangeSet.fromJSON(record.rest)));
  } catch {
    return JSON.stringify(record);
  }
  return parts.join("");
}

function conflictKey(key: string): string {
  return `${key}#conflict`;
}

function safeGet(store: JournalStore, key: string): string | null {
  try {
    return store.get(key);
  } catch {
    return null;
  }
}

function safeSet(store: JournalStore, key: string, value: string): boolean {
  try {
    store.set(key, value);
    return true;
  } catch {
    return false;
  }
}

function safeRemove(store: JournalStore, key: string): void {
  try {
    store.remove(key);
  } catch {
    // Nothing more to do: the next write replaces it.
  }
}

function randomId(): string {
  const bytes = new Uint8Array(8);
  globalThis.crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** Host answers that a retry would only repeat. */
function isFinal(err: unknown): boolean {
  const kind = typeof err === "object" && err !== null ? (err as { kind?: string }).kind : undefined;
  return kind === "refused" || kind === "invalid" || kind === "notFound" || kind === "noWorkspace";
}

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
