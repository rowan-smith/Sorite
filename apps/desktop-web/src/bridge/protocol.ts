// Wire types mirrored from session-host/src/protocol.rs and owner.rs.
// Ids and revisions are decimal strings: JavaScript numbers cannot hold
// every u64.

export type BridgeError =
  | { kind: "staleSession" }
  | { kind: "busy" }
  | { kind: "sessionEnded" }
  | { kind: "noWorkspace" }
  | { kind: "notFound"; detail: string }
  | { kind: "invalid"; detail: string }
  | { kind: "refused"; detail: string };

export interface Hello {
  /** Wire protocol version (session-host PROTOCOL_VERSION). */
  protocol: number;
  /** Optional features the session host offers. */
  capabilities: string[];
  generation: string;
  workspace: { name: string; trusted: boolean } | null;
  notices: string[];
  initialFile: string | null;
  perfStartup: boolean;
  perfTyping: number | null;
  selftest: boolean;
  /** `--compat`: run the engine compatibility checks and report. */
  compat: boolean;
  /** `--perf-bridge`: run the bridge workloads in perf/bridge.ts and report. */
  perfBridge: boolean;
  /** `--perf-cycles N`: open/close cycles with memory checkpoints. */
  perfCycles: number | null;
  /** `--diag a,b`: measurement switches (004K); empty in normal use. */
  diag: string[];
  /** Engine decisions the host made before the WebView existed. */
  engine: EngineReport;
}

export interface EngineReport {
  sandbox: "on" | "flatpak" | "offByUser" | "notApplicable";
  renderer: { software: boolean; reason: string; probe: boolean };
}

export type BridgeEvent =
  | { type: "changed" }
  | { type: "documentChanged"; doc: string; revision: string }
  | { type: "saved"; doc: string; state: WireState | null }
  | { type: "saveFailed"; doc: string; message: string }
  | { type: "notice"; level: "info" | "warning" | "error"; text: string }
  | { type: "closeRequested" };

export type QuitReply = { status: "unsaved"; paths: string[] } | { status: "quitting" };

export function isBridgeError(value: unknown): value is BridgeError {
  return typeof value === "object" && value !== null && "kind" in value;
}

export interface WireState {
  revision: string;
  lenUtf16: number;
  dirty: boolean;
  selection: [number, number];
}

export interface OpenedDocument {
  doc: string;
  path: string;
  language: string;
  text: string;
  state: WireState;
}

export interface WireChange {
  from: number;
  to: number;
  insert: string;
}

export type WireHint = "typing" | "deleting" | "standalone";

export interface WireUpdate {
  changes: WireChange[];
  hint: WireHint;
  seal: boolean;
  selection: [number, number] | null;
}

export interface WireFeedEntry {
  revision: string;
  from: number;
  to: number;
  insert: string;
}

export type SyncReply =
  | { status: "applied"; state: WireState }
  | { status: "behind"; changes: WireFeedEntry[]; state: WireState }
  | { status: "changes"; changes: WireFeedEntry[]; state: WireState }
  | { status: "resync"; text: string; state: WireState }
  | { status: "saving"; state: WireState }
  | { status: "duplicate"; applied: string; changes: WireFeedEntry[] | null; state: WireState };

export type TxnProbe = { status: "applied"; revision: string } | { status: "notApplied" };

export interface Digest {
  revision: string;
  /** 64-bit FNV-1a over UTF-16 code units, 16 hex digits. */
  digest: string;
}

export interface SpansReply {
  revision: string;
  spans: [number, number, string][];
}

/** The document operations the editor needs; Host implements it over IPC. */
export interface DocumentTransport {
  /** `txn` identifies the request; a repeat answers "duplicate". */
  sync(doc: string, base: string, updates: WireUpdate[], txn?: string): Promise<SyncReply>;
  undo(doc: string, base: string, txn?: string): Promise<SyncReply>;
  redo(doc: string, base: string, txn?: string): Promise<SyncReply>;
  save(doc: string, base: string, txn?: string): Promise<SyncReply>;
  spans(doc: string, fromLine: number, toLine: number): Promise<SpansReply>;
  snapshot(doc: string): Promise<{ text: string; state: WireState }>;
  /** After a reload: was this transaction applied? (Unknown ones are abandoned.) */
  probe(doc: string, txn: string): Promise<TxnProbe>;
  digest(doc: string): Promise<Digest>;
}
