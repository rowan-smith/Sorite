// Wire types mirrored from src-tauri/src/protocol.rs and owner.rs.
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
  generation: string;
  workspace: { name: string; trusted: boolean } | null;
  notices: string[];
  perfStartup: boolean;
}

export type BridgeEvent =
  | { type: "changed" }
  | { type: "documentChanged"; doc: string; revision: string }
  | { type: "saved"; doc: string }
  | { type: "saveFailed"; doc: string; message: string }
  | { type: "notice"; level: "info" | "warning" | "error"; text: string }
  | { type: "closeRequested" };

export type QuitReply = { status: "unsaved"; paths: string[] } | { status: "quitting" };

export function isBridgeError(value: unknown): value is BridgeError {
  return typeof value === "object" && value !== null && "kind" in value;
}
