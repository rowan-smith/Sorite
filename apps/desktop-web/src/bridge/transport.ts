// The frontend's only view of "how to reach the session host". Components
// and the editor talk to a typed `Host` client (host.ts); the client talks to
// a `Transport`. Adapters: Tauri IPC (tauri.ts, used by Tauri 2, Tauri 3 and
// the Servo runtime alike) and in memory (memory.ts, tests). A future local
// or remote socket adapter implements the same interface against the same
// shared session host. There is no generic gateway: `Commands` is a closed
// list and the host side registers each command explicitly.
import type {
  BridgeError,
  BridgeEvent,
  Digest,
  Hello,
  OpenedDocument,
  QuitReply,
  SpansReply,
  SyncReply,
  TxnProbe,
  WireState,
  WireUpdate,
} from "./protocol";

type Gen = { generation: string };
type Doc = Gen & { doc: string };
type Txn = { txn: string | null };

/** Every command the frontend may send, with its arguments and reply. */
export interface Commands {
  hello: { args: Record<string, never>; reply: Hello };
  list_files: { args: Gen; reply: string[] };
  open_document: { args: Gen & { path: string }; reply: OpenedDocument };
  close_document: { args: Doc & { force: boolean }; reply: void };
  sync_document: { args: Doc & Txn & { base: string; updates: WireUpdate[] }; reply: SyncReply };
  undo: { args: Doc & Txn & { base: string }; reply: SyncReply };
  redo: { args: Doc & Txn & { base: string }; reply: SyncReply };
  save_document: { args: Doc & Txn & { base: string }; reply: SyncReply };
  probe_transaction: { args: Doc & { txn: string }; reply: TxnProbe };
  document_digest: { args: Doc; reply: Digest };
  document_snapshot: { args: Doc; reply: { text: string; state: WireState } };
  document_state: { args: Doc; reply: WireState };
  syntax_spans: { args: Doc & { fromLine: number; toLine: number }; reply: SpansReply };
  perf_mark: { args: { name: string }; reply: void };
  renderer_report: { args: { renderer: string }; reply: { software: boolean } };
  selftest_report: { args: { report: unknown }; reply: void };
  quit: { args: Gen & { force: boolean }; reply: QuitReply };
}

export type Command = keyof Commands;

/** Errors the client adds to the host's own `BridgeError`s. */
export type ClientError =
  | BridgeError
  /** The caller aborted; the host may still complete the request. */
  | { kind: "cancelled" }
  /** The transport itself failed (not an answer from the host). */
  | { kind: "transport"; detail: string }
  /** The host speaks a protocol version this client does not know. */
  | { kind: "unsupported"; detail: string };

export interface Transport {
  /** Send one command; resolves with the reply or rejects with a ClientError. */
  call<C extends Command>(command: C, args: Commands[C]["args"]): Promise<Commands[C]["reply"]>;
  /** Ordered host events for this session generation. */
  subscribe(generation: string, onEvent: (event: BridgeEvent) => void): Promise<void>;
  /** Self-test only: send a malformed request to check host validation. */
  unchecked?(command: string, args: Record<string, unknown>): Promise<unknown>;
}

/** Resolve with `p`, or reject with `cancelled` once `signal` aborts. The
 * request itself is not withdrawn: commands are short and idempotent by
 * transaction id, and the host has no long-running cancellable command yet. */
export function cancellable<T>(p: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return p;
  if (signal.aborted) return Promise.reject({ kind: "cancelled" } satisfies ClientError);
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => reject({ kind: "cancelled" } satisfies ClientError);
    signal.addEventListener("abort", onAbort, { once: true });
    p.then(
      (v) => {
        signal.removeEventListener("abort", onAbort);
        resolve(v);
      },
      (e: unknown) => {
        signal.removeEventListener("abort", onAbort);
        reject(e);
      },
    );
  });
}
