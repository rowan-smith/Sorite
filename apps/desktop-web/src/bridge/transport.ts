// The frontend's only view of "how to reach the session host". Components
// and the editor talk to a typed `Host` client (host.ts); the client talks to
// a `Transport`. Adapters: Tauri IPC (tauri.ts, used by Tauri 2, Tauri 3 and
// the Servo runtime alike) and in memory (memory.ts, tests). A future local
// or remote socket adapter implements the same interface against the same
// shared session host. There is no generic gateway: `Commands` is a closed
// list, generated from the host's contract, and the host side registers
// each command explicitly. Each command takes one argument object.
import type { BridgeError, BridgeEvent } from "./protocol";
import type { Commands } from "./generated/contract";

/** Every command the frontend may send, with its arguments and reply,
 * generated from the host's contract (src-tauri/src/contract.rs). */
export type { Commands };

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

/** Resolve with `p`, or reject with `cancelled` once `signal` aborts.
 * `withdraw` asks the host to stop the request too (commands that take a
 * request id, such as `open_document`); short commands are not withdrawn,
 * and edits are idempotent by transaction id. */
export function cancellable<T>(p: Promise<T>, signal?: AbortSignal, withdraw?: () => void): Promise<T> {
  if (!signal) return p;
  if (signal.aborted) {
    withdraw?.();
    return Promise.reject({ kind: "cancelled" } satisfies ClientError);
  }
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => {
      withdraw?.();
      reject({ kind: "cancelled" } satisfies ClientError);
    };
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
