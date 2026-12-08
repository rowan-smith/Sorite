// Wire types. They are generated from the Rust host (src-tauri/src/contract.rs
// and the session host) into generated/contract.ts, and a Rust test fails when
// that file drifts from the Rust types. This module re-exports them under the
// frontend's names and adds the client-side interfaces.
// Ids and revisions are decimal strings: JavaScript numbers cannot hold
// every u64.
import type {
  BridgeError,
  Digest,
  SpansReply,
  SyncReply,
  TxnProbe,
  WireState,
  WireUpdate,
} from "./generated/contract";

export type {
  WireDebugTarget,
  WireTargetOption,
  WireSessionState,
  WireFrame,
  WireScope,
  WireWatch,
  WireWatchResult,
  WireConsoleLine,
  WirePosition,
  WireSession,
  WireNote,
  WireNoteKind,
  WirePrediction,
  WirePredictionSettings,
  WireLanguageSetting,
  DebugStateReply,
  WireVariable,
  ChildrenReply,
  WireDebugAction,
  WireTerminal,
  WireTerminalExit,
  WireScreen,
  WireTermInput,
  WireTermKey,
  TaskListReply,
  WireTask,
  WireRun,
  WireRunState,
  WireDiscovery,
  WireTaskAction,
  RunResultsReply,
  WireTaskProblem,
  WireTaskSeverity,
  WireTestResult,
  WireTestOutcome,
  OutputChunkReply,
  WireStream,
  ToolchainReply,
  WireToolchainCandidate,
  WireResultKind,
  WireTaskDraft,
  WireEnv,
  WireDiskState,
  WireLanguageStatus,
  WireService,
  QuickOpenReply,
  WireHit,
  WireSearch,
  FileOpReply,
  FolderReply,
  WireEntry,
  Appearance,
  DecorationsReply,
  WireAppColors,
  WireDecoration,
  WireDecorationStyle,
  WireEditorColors,
  WireThemeInfo,
  BridgeError,
  CommandInfo,
  DiagnosticsReply,
  ProblemsReply,
  WireDiagnostic,
  WireProblemFile,
  FindReply,
  ReplaceReply,
  CompareReply,
  WireQuery,
  SemanticReply,
  SemanticState,
  WireSemanticAction,
  WireSemanticRequest,
  WireCompletion,
  WireCompletionEntry,
  WireHover,
  WireSignature,
  WireCodeAction,
  LocationsReply,
  WireLocation,
  WireLocationAction,
  WireReview,
  WireReviewFile,
  WireReviewEdit,
  ReviewOutcome,
  CommandRun,
  Digest,
  EngineReport,
  Event as BridgeEvent,
  HelloReply as Hello,
  NoticeLevel,
  OpenedDocument,
  PermissionReply,
  QuitReply,
  RecentFolder,
  RecoverableBuffer,
  Snapshot,
  WorkspaceInfo,
  WorkspacePermission,
  WorkspaceSwitch,
  SpansReply,
  SyncReply,
  TxnProbe,
  WireChange,
  WireFeedEntry,
  WireHint,
  WireState,
  WireChord,
  WireLayout,
  WireUpdate,
  WorkbenchInfo,
} from "./generated/contract";

export function isBridgeError(value: unknown): value is BridgeError {
  return typeof value === "object" && value !== null && "kind" in value;
}

/** The document operations the editor needs; Host implements it over IPC. */
export interface DocumentTransport {
  /** `txn` identifies the request; a repeat answers "duplicate". */
  sync(doc: string, base: string, updates: WireUpdate[], txn?: string): Promise<SyncReply>;
  undo(doc: string, base: string, txn?: string): Promise<SyncReply>;
  redo(doc: string, base: string, txn?: string): Promise<SyncReply>;
  save(doc: string, base: string, txn?: string): Promise<SyncReply>;
  /** Save As to a new workspace-relative path; answers `savedAs` or catches up. */
  saveAs(doc: string, base: string, path: string, txn?: string): Promise<SyncReply>;
  spans(doc: string, fromLine: number, toLine: number): Promise<SpansReply>;
  snapshot(doc: string): Promise<{ text: string; state: WireState }>;
  /** After a reload: was this transaction applied? (Unknown ones are abandoned.) */
  probe(doc: string, txn: string): Promise<TxnProbe>;
  digest(doc: string): Promise<Digest>;
}
