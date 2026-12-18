// Typed client for the session host. Components receive a Host and never see
// the transport underneath (see transport.ts).
import type {
  WireMarkdownPreview,
  WireHistory,
  WireVcsState,
  WireToolchains,
  WireRequirements,
  WireTaskEnvironment,
  WireManaged,
  WireManagedAction,
  WireInstallPlan,
  WireVcsChange,
  WireIgnoreExplanation,
  WireComparison,
  WireDiffSide,
  WireDocumentChanges,
  WireFileOffer,
  WireSelection,
  WireOperationTarget,
  WireOperationsOffer,
  WireChoices,
  WirePlan,
  WireOperationRun,
  WireVcsHistory, WireVcsHistoryFilter, WireRevision, WireRevisionRef, WireGraphRow, WireRevisionChange, WireRevisionDetail, WireAnnotatedRevision, WireAnnotation, WireRevisionAnnotation, WireMerge,
  WireHistoryText,
  WirePresentation,
  WireViewData,
  WireDeletedFiles,
  WireFileOperation,
  WireResourceOp,
  ExtensionsReply,
  AiStateReply,
  AiStart,
  InlineReply,
  WireAgentAction,
  WireAiCommand,
  WireAttachKind,
  WireGhost,
  WirePurpose,
  WireDebugTarget,
  WireTargetOption,
  WireDebugAction,
  DebugStateReply,
  ChildrenReply,
  WireDiskState,
  TaskListReply,
  WireTaskAction,
  RunResultsReply,
  OutputChunkReply,
  WireStream,
  ToolchainReply,
  WireResultKind,
  WireTaskDraft,
  WireTerminal,
  WireScreen,
  WireTermInput,
  WireLanguageStatus,
  QuickOpenReply,
  WireSearch,
  WireSymbols,
  FileOpReply,
  FolderReply,
  Appearance,
  DecorationsReply,
  BridgeEvent,
  CommandInfo,
  WireInvocation,
  CommandRun,
  DiagnosticsReply,
  ProblemsReply,
  FindReply,
  ReplaceReply,
  CompareReply,
  SemanticReply,
  SemanticState,
  WireOutline,
  WireTemplate,
  WireInspectionAction,
  WireTokens,
  LocationsReply,
  ReviewOutcome,
  WireLocationAction,
  WireReview,
  WireQuery,
  WireSemanticAction,
  WireSemanticRequest,
  Digest,
  DocumentTransport,
  Hello,
  OpenedDocument,
  PermissionReply,
  RootsReply,
  QuitReply,
  RecoverableBuffer,
  SpansReply,
  WorkspacePermission,
  WorkspaceSwitch,
  SyncReply,
  TxnProbe,
  WireState,
  WireLayout,
  WireUpdate,
  WorkbenchInfo,
} from "./protocol";
import { cancellable, type ClientError, type Transport } from "./transport";
import { CONTRACT_DIGEST } from "./generated/contract";

let requestCounter = 0;
/** Client request ids: unique within this page (the host scopes them to
 * the session generation). */
function newRequestId(): string {
  requestCounter += 1;
  return `r${requestCounter}`;
}

/** Protocol versions this client understands (session-host PROTOCOL_VERSION). */
const SUPPORTED_PROTOCOLS = [1];

export class Host implements DocumentTransport {
  private constructor(
    readonly hello: Hello,
    private readonly transport: Transport,
  ) {}

  /** Connect over `transport`: check the protocol, then subscribe to events. */
  static async connect(onEvent: (event: BridgeEvent) => void, transport: Transport): Promise<Host> {
    const hello = await transport.call("hello", {});
    if (!SUPPORTED_PROTOCOLS.includes(hello.protocol)) {
      throw { kind: "unsupported", detail: `protocol ${hello.protocol}` } satisfies ClientError;
    }
    // Version skew: a page built from another command contract than the
    // host's would send arguments the host cannot read. A host that does
    // not report a digest predates the check and is still accepted.
    if (hello.contract !== null && hello.contract !== CONTRACT_DIGEST) {
      throw { kind: "unsupported", detail: `contract ${hello.contract} (page ${CONTRACT_DIGEST})` } satisfies ClientError;
    }
    await transport.subscribe(hello.generation, onEvent);
    return new Host(hello, transport);
  }

  /** Session identity: every call carries it; a restarted host refuses old ones. */
  get generation(): string {
    return this.hello.generation;
  }

  /** Capability discovery: only use optional features the host lists. */
  has(capability: string): boolean {
    return this.hello.capabilities.includes(capability);
  }

  listFiles(signal?: AbortSignal): Promise<string[]> {
    return cancellable(this.transport.call("list_files", { generation: this.generation }), signal);
  }

  /** Open a document. Aborting `signal` also cancels the open on the host,
   * which closes the document again if nothing else holds it. */
  open(path: string, signal?: AbortSignal): Promise<OpenedDocument> {
    const request = signal ? newRequestId() : null;
    const reply = this.transport.call("open_document", { generation: this.generation, path, request });
    return cancellable(reply, signal, () => {
      if (request) void this.transport.call("cancel_request", { generation: this.generation, request }).catch(() => undefined);
    });
  }

  async close(doc: string, force: boolean): Promise<void> {
    await this.transport.call("close_document", { generation: this.generation, doc, force });
  }

  sync(doc: string, base: string, updates: WireUpdate[], txn?: string): Promise<SyncReply> {
    return this.transport.call("sync_document", { generation: this.generation, doc, base, updates, txn: txn ?? null });
  }

  undo(doc: string, base: string, txn?: string): Promise<SyncReply> {
    return this.transport.call("undo", { generation: this.generation, doc, base, txn: txn ?? null });
  }

  redo(doc: string, base: string, txn?: string): Promise<SyncReply> {
    return this.transport.call("redo", { generation: this.generation, doc, base, txn: txn ?? null });
  }

  save(doc: string, base: string, txn?: string): Promise<SyncReply> {
    return this.transport.call("save_document", { generation: this.generation, doc, base, txn: txn ?? null });
  }

  saveAs(doc: string, base: string, path: string, txn?: string): Promise<SyncReply> {
    return this.transport.call("save_document_as", { generation: this.generation, doc, base, path, txn: txn ?? null });
  }

  /** Replace the text with the file on disk; refused with unsaved changes unless `force`. */
  async reload(doc: string, force: boolean): Promise<void> {
    await this.transport.call("reload_document", { generation: this.generation, doc, force });
  }

  /** Open another folder: the host shows its native folder chooser. */
  switchWorkspace(force: boolean): Promise<WorkspaceSwitch> {
    return this.transport.call("switch_workspace", { generation: this.generation, force });
  }

  /** Grant or revoke trust or sharing for the open folder. The host asks
   * the user to confirm a grant in a native dialog. */
  setPermission(permission: WorkspacePermission, granted: boolean): Promise<PermissionReply> {
    return this.transport.call("set_workspace_permission", { generation: this.generation, permission, granted });
  }

  /** Add a folder to the workspace: the host shows its native chooser.
   * `rootsChanged` follows when it is added. */
  addFolder(): Promise<RootsReply> {
    return this.transport.call("add_workspace_folder", { generation: this.generation });
  }

  /** Remove a folder from the workspace (its files stay on disk). */
  removeFolder(root: string): Promise<RootsReply> {
    return this.transport.call("remove_workspace_folder", { generation: this.generation, root });
  }

  moveFolder(root: string, index: number): Promise<RootsReply> {
    return this.transport.call("move_workspace_folder", { generation: this.generation, root, index });
  }

  /** Open a saved workspace file: the host shows its native chooser;
   * `workspaceChanged` follows. */
  openWorkspaceFile(force: boolean): Promise<RootsReply> {
    return this.transport.call("open_workspace_file", { generation: this.generation, force });
  }

  /** Save the workspace's folders to a file chosen natively. */
  saveWorkspaceFile(): Promise<RootsReply> {
    return this.transport.call("save_workspace_file", { generation: this.generation });
  }

  /** Grant or revoke trust or sharing for one folder of the workspace;
   * a grant is confirmed natively, naming that folder. */
  setRootPermission(root: string, permission: WorkspacePermission, granted: boolean): Promise<PermissionReply> {
    return this.transport.call("set_root_permission", { generation: this.generation, root, permission, granted });
  }

  /** Commands from the core registry (titles, shortcuts, owner). */
  listCommands(): Promise<CommandInfo[]> {
    return this.transport.call("list_commands", { generation: this.generation });
  }

  /** Run a core command; the host refuses anything that is not core-run. */
  /** `invocation` says where it was invoked from (selection, Explorer
   * item); the core decides workspace, trust and editor itself. */
  executeCommand(id: string, doc: string | null, invocation: WireInvocation | null = null): Promise<CommandRun> {
    return this.transport.call("execute_command", { generation: this.generation, id, doc, invocation });
  }

  /** Saved layout and recent folders. */
  workbenchState(): Promise<WorkbenchInfo> {
    return this.transport.call("workbench_state", { generation: this.generation });
  }

  /** Store the layout; the host clamps it and returns what it kept. */
  saveLayout(layout: WireLayout): Promise<WireLayout> {
    return this.transport.call("save_layout", { generation: this.generation, layout });
  }

  /** Reopen a recent folder by its index in the host's own list. */
  openRecent(index: number, force: boolean): Promise<WorkspaceSwitch> {
    return this.transport.call("open_recent", { generation: this.generation, index, force });
  }

  /** Matches in one document through the core's search (UTF-16, tagged
   * with the revision they were found in). */
  find(doc: string, query: WireQuery, signal?: AbortSignal): Promise<FindReply> {
    return cancellable(this.transport.call("find_in_document", { generation: this.generation, doc, query }), signal);
  }

  /** Replace the match `at`, or every match, in the core; the editor gets
   * the edit like any backend change. `stale` means search again. */
  replace(doc: string, query: WireQuery, replacement: string, revision: string, at: [number, number] | null): Promise<ReplaceReply> {
    return this.transport.call("replace_in_document", { generation: this.generation, doc, query, replacement, revision, at });
  }

  /** The file on disk and the buffer, for a read-only comparison. */
  compareWithDisk(doc: string): Promise<CompareReply> {
    return this.transport.call("compare_with_disk", { generation: this.generation, doc });
  }

  /** A folder of the explorer ("" is the open folder); `loading` until the
   * core has read it, then `explorerChanged`. */
  listFolder(path: string): Promise<FolderReply> {
    return this.transport.call("list_folder", { generation: this.generation, path });
  }

  /** Create an empty file (it opens) or a folder in `dir`. */
  createEntry(dir: string, name: string, folder: boolean): Promise<FileOpReply> {
    return this.transport.call("create_entry", { generation: this.generation, dir, name, folder });
  }

  /** Rename in place; open documents follow (`documentRenamed`). */
  renameEntry(path: string, name: string): Promise<FileOpReply> {
    return this.transport.call("rename_entry", { generation: this.generation, path, name });
  }

  /** Delete permanently; documents inside close (`documentClosed`). */
  deleteEntry(path: string, discard: boolean): Promise<FileOpReply> {
    return this.transport.call("delete_entry", { generation: this.generation, path, discard });
  }

  /** Version control repositories and providers. The first call turns
   * version control on; `vcsChanged` follows discovery and each status. */
  vcsState(): Promise<WireVcsState> {
    return this.transport.call("vcs_state", { generation: this.generation });
  }

  /** Toolchains found so far. The first call activates every
   * ecosystem; `toolchainsChanged` follows each newer snapshot. */
  toolchainList(): Promise<WireToolchains> {
    return this.transport.call("toolchain_list", { generation: this.generation });
  }

  /** Discover toolchains again. */
  async toolchainRediscover(): Promise<void> {
    await this.transport.call("toolchain_rediscover", { generation: this.generation });
  }

  /** Sorite-managed installations, their jobs, remembered sources and the
   * catalogue; `managedToolchainsChanged` follows each change. */
  toolchainManaged(): Promise<WireManaged> {
    return this.transport.call("toolchain_managed", { generation: this.generation });
  }

  /** What installing a catalogued tool would do. */
  toolchainPlan(tool: string, version: string | null): Promise<WireInstallPlan> {
    return this.transport.call("toolchain_plan", { generation: this.generation, tool, version });
  }

  /** Install or repair a tool. The native host confirms first (naming the
   * download host) unless consent for its source was remembered; returns
   * the job id. */
  async toolchainInstall(tool: string, version: string | null, repair: boolean, remember: boolean): Promise<number> {
    return Number(await this.transport.call("toolchain_install", { generation: this.generation, tool, version, repair, remember }));
  }

  /** Remove a managed installation (the native host confirms). */
  async toolchainRemove(folder: string): Promise<number> {
    return Number(await this.transport.call("toolchain_remove", { generation: this.generation, folder }));
  }

  /** Cancel a job, or forget remembered consent for a source. */
  async toolchainManage(action: WireManagedAction): Promise<void> {
    await this.transport.call("toolchain_manage", { generation: this.generation, action });
  }

  /** What each project needs and what it resolves to; the first call
   * starts reading the projects' version files. */
  toolchainRequirements(): Promise<WireRequirements> {
    return this.transport.call("toolchain_requirements", { generation: this.generation });
  }

  /** Choose entry `index` of a requirement's candidates for a project's
   * tool (with the executable shown there), or forget the choice. */
  async toolchainSelect(
    project: string,
    tool: string,
    choice: { index: number; executable: string } | null,
  ): Promise<void> {
    await this.transport.call("toolchain_select", {
      generation: this.generation,
      project,
      tool,
      index: choice?.index ?? null,
      executable: choice?.executable ?? null,
    });
  }

  /** Set the user's override for a tool: the native host asks for the
   * executable or folder with its own picker. `clear` removes the one set
   * from the Development Environment view. */
  async toolchainOverride(tool: string, clear: boolean): Promise<void> {
    await this.transport.call("toolchain_override", { generation: this.generation, tool, clear });
  }

  /** The environment a task of `project` (null: a custom task) would get,
   * built from the resolved installations; nothing runs. */
  toolchainEnvironment(project: string | null): Promise<WireTaskEnvironment> {
    return this.transport.call("toolchain_environment", { generation: this.generation, project });
  }

  /** Look for repositories and read every status again. */
  async vcsRefresh(): Promise<void> {
    await this.transport.call("vcs_refresh", { generation: this.generation });
  }

  /** A repository's changes (id from `vcsState`). */
  vcsChanges(id: string): Promise<WireVcsChange[]> {
    return this.transport.call("vcs_changes", { generation: this.generation, id });
  }

  /** The ignore rule that decides for an entry, if any. */
  vcsExplainIgnore(path: string): Promise<WireIgnoreExplanation | null> {
    return this.transport.call("vcs_explain_ignore", { generation: this.generation, path });
  }

  /** Propose a rule ignoring an entry; the review follows. */
  async vcsIgnore(path: string): Promise<void> {
    await this.transport.call("vcs_ignore", { generation: this.generation, path });
  }

  /** What can be compared and done for a file (null outside every
   * repository that offers content). */
  vcsFileOffer(path: string): Promise<WireFileOffer | null> {
    return this.transport.call("vcs_file_offer", { generation: this.generation, path });
  }

  /** Start a comparison; `vcsDiffChanged` names it once it was read. */
  vcsCompare(path: string, left: WireDiffSide, right: WireDiffSide): Promise<string> {
    return this.transport.call("vcs_compare", { generation: this.generation, path, left, right });
  }

  vcsComparison(id: string): Promise<WireComparison> {
    return this.transport.call("vcs_comparison", { generation: this.generation, id });
  }

  async vcsCloseComparison(id: string): Promise<void> {
    await this.transport.call("vcs_close_comparison", { generation: this.generation, id });
  }

  /** Run a provider action on a file, or on lines chosen in a comparison;
   * the outcome arrives as a notice. */
  async vcsApplyChange(path: string, action: string, comparison: string | null, selection: WireSelection | null): Promise<void> {
    await this.transport.call("vcs_apply_change", { generation: this.generation, path, action, comparison, selection });
  }

  /** A document's change marks (asking keeps them up to date). */
  vcsDocumentChanges(doc: string): Promise<WireDocumentChanges | null> {
    return this.transport.call("vcs_document_changes", { generation: this.generation, doc });
  }

  /** Version control operations offered for a path: its repository's,
   * and for a folder that is no repository root, initialise and clone. */
  vcsOperations(path: string): Promise<WireOperationsOffer[]> {
    return this.transport.call("vcs_operations", { generation: this.generation, path });
  }

  /** Start reading an argument's values; `vcsOperationsChanged` follows. */
  vcsOperationChoices(target: WireOperationTarget, source: string, args: Record<string, string>): Promise<string> {
    return this.transport.call("vcs_operation_choices", { generation: this.generation, target, source, args });
  }

  vcsChoices(id: string): Promise<WireChoices> {
    return this.transport.call("vcs_choices", { generation: this.generation, id });
  }

  /** The core's plan for a request, to review before running it. */
  vcsPlanOperation(target: WireOperationTarget, operation: string, args: Record<string, string>): Promise<WirePlan> {
    return this.transport.call("vcs_plan_operation", { generation: this.generation, target, operation, args });
  }

  /** Run a reviewed plan; the host confirms risky plans natively. */
  vcsRunOperation(plan: string): Promise<string> {
    return this.transport.call("vcs_run_operation", { generation: this.generation, plan });
  }

  vcsCancelOperation(run: string): Promise<boolean> {
    return this.transport.call("vcs_cancel_operation", { generation: this.generation, run });
  }

  vcsOperationRuns(): Promise<WireOperationRun[]> {
    return this.transport.call("vcs_operation_runs", { generation: this.generation });
  }

  /** Open a history view of a repository (id from `vcsState`) or of a
   * workspace file or folder; `vcsHistoryChanged` names it as pages arrive. */
  vcsOpenHistory(repository: string | null, path: string | null, isDir: boolean): Promise<string> {
    return this.transport.call("vcs_open_history", { generation: this.generation, repository, path, isDir });
  }

  /** A history view's revisions from `from` (the page keeps the rest). */
  vcsHistory(id: string, from: number): Promise<WireVcsHistory> {
    return this.transport.call("vcs_history", { generation: this.generation, id, from });
  }

  async vcsHistoryMore(id: string): Promise<void> {
    await this.transport.call("vcs_history_more", { generation: this.generation, id });
  }

  async vcsHistoryFilter(id: string, filter: WireVcsHistoryFilter): Promise<void> {
    await this.transport.call("vcs_history_filter", { generation: this.generation, id, filter });
  }

  async vcsCloseHistory(id: string): Promise<void> {
    await this.transport.call("vcs_close_history", { generation: this.generation, id });
  }

  /** A revision's details (`loading` first; `vcsHistoryChanged` with
   * `details` follows). */
  vcsRevision(repository: string, revision: string): Promise<WireRevisionDetail> {
    return this.transport.call("vcs_revision", { generation: this.generation, repository, revision });
  }

  /** Compare one change of a revision whose details were read. */
  vcsCompareRevisionChange(repository: string, revision: string, index: number): Promise<string> {
    return this.transport.call("vcs_compare_revision_change", { generation: this.generation, repository, revision, index });
  }

  /** Annotate an open document (or stop). */
  async vcsAnnotate(doc: string, on: boolean): Promise<void> {
    await this.transport.call("vcs_annotate", { generation: this.generation, doc, on });
  }

  vcsAnnotation(doc: string): Promise<WireAnnotation> {
    return this.transport.call("vcs_annotation", { generation: this.generation, doc });
  }

  /** Annotate a file as it was in a revision. */
  vcsAnnotateRevision(path: string, revision: string): Promise<string> {
    return this.transport.call("vcs_annotate_revision", { generation: this.generation, path, revision });
  }

  vcsRevisionAnnotation(id: string): Promise<WireRevisionAnnotation> {
    return this.transport.call("vcs_revision_annotation", { generation: this.generation, id });
  }

  async vcsCloseRevisionAnnotation(id: string): Promise<void> {
    await this.transport.call("vcs_close_revision_annotation", { generation: this.generation, id });
  }

  /** Open the merge editor for a conflicted file; `vcsMergeChanged`
   * follows when its sides are loaded. */
  async vcsOpenMerge(path: string): Promise<void> {
    await this.transport.call("vcs_open_merge", { generation: this.generation, path });
  }

  vcsMerge(path: string): Promise<WireMerge> {
    return this.transport.call("vcs_merge", { generation: this.generation, path });
  }

  /** Keep `take` (ours, theirs, both, base) for block `block` of the
   * result at `revision` (both from the latest `vcsMerge`). */
  async vcsMergeTake(path: string, block: number, take: string, revision: string): Promise<void> {
    await this.transport.call("vcs_merge_take", { generation: this.generation, path, block, take, revision });
  }

  async vcsMergeReset(path: string): Promise<void> {
    await this.transport.call("vcs_merge_reset", { generation: this.generation, path });
  }

  async vcsMergeResolve(path: string): Promise<void> {
    await this.transport.call("vcs_merge_resolve", { generation: this.generation, path });
  }

  async vcsCloseMerge(path: string): Promise<void> {
    await this.transport.call("vcs_close_merge", { generation: this.generation, path });
  }

  /** Add a worktree an inspection of `path`'s repository listed. */
  async vcsOpenFolder(path: string, folder: string): Promise<void> {
    await this.transport.call("vcs_open_folder", { generation: this.generation, path, folder });
  }

  /** The core's views, activities and status items (PF-010);
   * `presentationChanged` says to read them again. */
  presentation(): Promise<WirePresentation> {
    return this.transport.call("presentation", { generation: this.generation });
  }

  /** Ask for a page of a shown declarative view's data; `pending` is
   * answered later with `viewDataChanged`. */
  viewDataRequest(view: string, page: string | null): Promise<WireViewData> {
    return this.transport.call("view_data_request", { generation: this.generation, view, page });
  }

  viewData(view: string): Promise<WireViewData> {
    return this.transport.call("view_data", { generation: this.generation, view });
  }

  /** The view is hidden: stop its call and drop its data. */
  async viewDataRelease(view: string): Promise<void> {
    await this.transport.call("view_data_release", { generation: this.generation, view });
  }

  /** A file's local history (newest first); `historyChanged` follows a
   * change or a finished read. */
  historyState(path: string): Promise<WireHistory> {
    return this.transport.call("history_state", { generation: this.generation, path });
  }

  /** Turn local history on or off for a workspace folder ("" for a single
   * folder, else its label). */
  async setHistoryEnabled(folder: string, enabled: boolean): Promise<void> {
    await this.transport.call("set_history_enabled", { generation: this.generation, folder, enabled });
  }

  /** A kept copy's text (`loading` first; `historyChanged` follows). */
  historyText(id: string): Promise<WireHistoryText> {
    return this.transport.call("history_text", { generation: this.generation, id });
  }

  /** Restore a file to a kept copy through the review. */
  async historyRestore(path: string, id: string): Promise<void> {
    await this.transport.call("history_restore", { generation: this.generation, path, id });
  }

  /** Deleted files that have kept copies. */
  historyDeleted(): Promise<WireDeletedFiles> {
    return this.transport.call("history_deleted", { generation: this.generation });
  }

  /** Remove the kept copies of a workspace folder's files. */
  async clearHistory(folder: string): Promise<void> {
    await this.transport.call("clear_history", { generation: this.generation, folder });
  }

  /** Move, copy, duplicate, create or delete as one checked, undoable
   * transaction; nothing is overwritten. */
  fileOperation(title: string, ops: WireResourceOp[]): Promise<FileOpReply> {
    return this.transport.call("file_operation", { generation: this.generation, title, ops });
  }

  /** Recent file operations, newest first. */
  fileOperations(): Promise<WireFileOperation[]> {
    return this.transport.call("file_operations", { generation: this.generation });
  }

  /** Undo what a file operation completed (refused if it changed since). */
  async undoFileOperation(id: string): Promise<void> {
    await this.transport.call("undo_file_operation", { generation: this.generation, id });
  }

  /** Check open files for changes by other programs (the host also does
   * this whenever the window regains focus); clean documents reload,
   * dirty ones get `diskChanged`. */
  async checkExternalChanges(): Promise<void> {
    await this.transport.call("check_external_changes", { generation: this.generation });
  }

  diskState(doc: string): Promise<WireDiskState> {
    return this.transport.call("disk_state", { generation: this.generation, doc });
  }

  /** Open a terminal (the user's shell in the folder); needs trust. */
  openTerminal(rows: number, cols: number): Promise<WireTerminal> {
    return this.transport.call("open_terminal", { generation: this.generation, rows, cols });
  }

  terminalList(): Promise<WireTerminal[]> {
    return this.transport.call("terminal_list", { generation: this.generation });
  }

  /** The screen as the core's emulator has it. */
  terminalScreen(id: string): Promise<WireScreen> {
    return this.transport.call("terminal_screen", { generation: this.generation, id });
  }

  async terminalInput(id: string, input: WireTermInput): Promise<void> {
    await this.transport.call("terminal_input", { generation: this.generation, id, input });
  }

  async terminalResize(id: string, rows: number, cols: number): Promise<void> {
    await this.transport.call("terminal_resize", { generation: this.generation, id, rows, cols });
  }

  /** Scroll back (positive) or forward (negative) by lines. */
  async terminalScroll(id: string, lines: number): Promise<void> {
    await this.transport.call("terminal_scroll", { generation: this.generation, id, lines });
  }

  async closeTerminal(id: string): Promise<void> {
    await this.transport.call("close_terminal", { generation: this.generation, id });
  }

  /** Installed extensions and the active profile. */
  extensionsState(): Promise<ExtensionsReply> {
    return this.transport.call("extensions_state", { generation: this.generation });
  }

  /** Persists; contributions (commands, languages, themes) are rebuilt. */
  async setExtensionEnabled(id: string, enabled: boolean): Promise<void> {
    await this.transport.call("set_extension_enabled", { generation: this.generation, id, enabled });
  }

  /** Chat, preview, inline and agent state (`aiChanged` announces changes).
   *  It never holds provider settings or secrets. */
  aiState(): Promise<AiStateReply> {
    return this.transport.call("ai_state", { generation: this.generation });
  }

  async aiSetEnabled(enabled: boolean): Promise<void> {
    await this.transport.call("ai_set_enabled", { generation: this.generation, enabled });
  }

  /** Prepare a request; nothing is sent until the preview is approved. */
  aiAsk(purpose: WirePurpose, text: string, doc: string | null): Promise<AiStart> {
    return this.transport.call("ai_ask", { generation: this.generation, purpose, text, doc });
  }

  aiCommand(command: WireAiCommand, doc: string | null): Promise<AiStart> {
    return this.transport.call("ai_command", { generation: this.generation, command, doc });
  }

  aiEditSelection(instruction: string, doc: string | null): Promise<AiStart> {
    return this.transport.call("ai_edit_selection", { generation: this.generation, instruction, doc });
  }

  /** The host confirms natively before sending; false: the user declined. */
  aiSend(id: string): Promise<boolean> {
    return this.transport.call("ai_send", { generation: this.generation, id });
  }

  async aiDismiss(id: string): Promise<void> {
    await this.transport.call("ai_dismiss", { generation: this.generation, id });
  }

  async aiCancel(): Promise<void> {
    await this.transport.call("ai_cancel", { generation: this.generation });
  }

  aiRetry(): Promise<AiStart> {
    return this.transport.call("ai_retry", { generation: this.generation });
  }

  async aiClear(): Promise<void> {
    await this.transport.call("ai_clear", { generation: this.generation });
  }

  async aiAttach(kind: WireAttachKind, doc: string | null): Promise<void> {
    await this.transport.call("ai_attach", { generation: this.generation, kind, doc });
  }

  async aiAttachFile(path: string): Promise<void> {
    await this.transport.call("ai_attach_file", { generation: this.generation, path });
  }

  async aiRemoveAttachment(index: number): Promise<void> {
    await this.transport.call("ai_remove_attachment", { generation: this.generation, index });
  }

  aiInlineRequest(doc: string): Promise<InlineReply> {
    return this.transport.call("ai_inline_request", { generation: this.generation, doc });
  }

  /** Native opt-in for this folder; false: declined. */
  aiAllowInline(): Promise<boolean> {
    return this.transport.call("ai_allow_inline", { generation: this.generation });
  }

  async aiStopInline(): Promise<void> {
    await this.transport.call("ai_stop_inline", { generation: this.generation });
  }

  /** The suggestion for `doc` (UTF-16 offset at `revision`), if any. */
  aiGhost(doc: string): Promise<WireGhost | null> {
    return this.transport.call("ai_ghost", { generation: this.generation, doc });
  }

  /** Insert the suggestion as one change; false: it no longer applies. */
  aiAcceptGhost(doc: string): Promise<boolean> {
    return this.transport.call("ai_accept_ghost", { generation: this.generation, doc });
  }

  async aiDismissGhost(): Promise<void> {
    await this.transport.call("ai_dismiss_ghost", { generation: this.generation });
  }

  /** Native consent to share debugger state; false: declined. */
  aiAllowDebugger(): Promise<boolean> {
    return this.transport.call("ai_allow_debugger", { generation: this.generation });
  }

  async aiStopDebugger(): Promise<void> {
    await this.transport.call("ai_stop_debugger", { generation: this.generation });
  }

  async aiAgentStart(objective: string, acceptUnknownCost: boolean): Promise<void> {
    await this.transport.call("ai_agent_start", { generation: this.generation, objective, acceptUnknownCost });
  }

  /** Approve the plan or the pending task in a native dialog; false: declined. */
  aiAgentApprove(): Promise<boolean> {
    return this.transport.call("ai_agent_approve", { generation: this.generation });
  }

  async aiAgentAction(action: WireAgentAction): Promise<void> {
    await this.transport.call("ai_agent_action", { generation: this.generation, action });
  }

  /** What can be debugged: programs of the project that owns `doc`, and
   * test artifacts of finished runs. */
  debugTargets(doc: string | null): Promise<WireTargetOption[]> {
    return this.transport.call("debug_targets", { generation: this.generation, doc });
  }

  /** Start debugging; needs trust. Returns the session id. */
  debugStart(target: WireDebugTarget): Promise<string> {
    return this.transport.call("debug_start", { generation: this.generation, target });
  }

  async debugAction(action: WireDebugAction): Promise<void> {
    await this.transport.call("debug_action", { generation: this.generation, action });
  }

  /** The session, prediction and settings (`debugChanged` announces changes). */
  debugState(): Promise<DebugStateReply> {
    return this.transport.call("debug_state", { generation: this.generation });
  }

  async debugSelectFrame(frame: string): Promise<void> {
    await this.transport.call("debug_select_frame", { generation: this.generation, frame });
  }

  async debugExpand(reference: string): Promise<void> {
    await this.transport.call("debug_expand", { generation: this.generation, reference });
  }

  async debugCollapse(reference: string): Promise<void> {
    await this.transport.call("debug_collapse", { generation: this.generation, reference });
  }

  debugChildren(reference: string): Promise<ChildrenReply> {
    return this.transport.call("debug_children", { generation: this.generation, reference });
  }

  debugAddWatch(expression: string): Promise<string> {
    return this.transport.call("debug_add_watch", { generation: this.generation, expression });
  }

  /** Evaluating a watch runs code in the debuggee. */
  async debugEvaluateWatch(id: string): Promise<void> {
    await this.transport.call("debug_evaluate_watch", { generation: this.generation, id });
  }

  async debugRemoveWatch(id: string): Promise<void> {
    await this.transport.call("debug_remove_watch", { generation: this.generation, id });
  }

  /** Turn predictions on or off, globally and optionally for one language
   * (`languageValue: null` clears the language override). */
  async setPrediction(enabled: boolean, language: string | null, languageValue: boolean | null): Promise<void> {
    await this.transport.call("set_prediction", { generation: this.generation, enabled, language, languageValue });
  }

  /** Tasks, runs and project discovery (started on the first call). */
  taskList(): Promise<TaskListReply> {
    return this.transport.call("task_list", { generation: this.generation });
  }

  /** Queue a task; refused in an untrusted folder. Returns the run id. */
  runTask(task: string): Promise<string> {
    return this.transport.call("run_task", { generation: this.generation, task });
  }

  /** The build or test task of the project that owns `doc`. */
  runTaskAction(action: WireTaskAction, doc: string | null): Promise<string> {
    return this.transport.call("run_task_action", { generation: this.generation, action, doc });
  }

  async cancelTask(run: string): Promise<void> {
    await this.transport.call("cancel_task", { generation: this.generation, run });
  }

  runResults(run: string): Promise<RunResultsReply> {
    return this.transport.call("run_results", { generation: this.generation, run });
  }

  /** Output from byte `offset` on, in bounded chunks (`more` says ask again). */
  taskOutput(run: string, stream: WireStream, offset: string): Promise<OutputChunkReply> {
    return this.transport.call("task_output", { generation: this.generation, run, stream, offset });
  }

  /** Go to a problem or failed test (`navigate` follows). */
  async openTaskResult(run: string, kind: WireResultKind, index: number): Promise<void> {
    await this.transport.call("open_task_result", { generation: this.generation, run, kind, index });
  }

  /** A task as the editor shows it (secret values are left out). */
  taskDraft(task: string): Promise<WireTaskDraft> {
    return this.transport.call("task_draft", { generation: this.generation, task });
  }

  /** Add a command or change a task; returns its id. */
  saveTask(draft: WireTaskDraft): Promise<string> {
    return this.transport.call("save_task", { generation: this.generation, draft });
  }

  async removeTask(task: string): Promise<void> {
    await this.transport.call("remove_task", { generation: this.generation, task });
  }

  taskToolchain(project: string): Promise<ToolchainReply> {
    return this.transport.call("task_toolchain", { generation: this.generation, project });
  }

  async selectToolchain(project: string, index: number | null): Promise<void> {
    await this.transport.call("select_toolchain", { generation: this.generation, project, index });
  }

  /** The document's language and its server's state (`languageChanged`
   * announces a change). */
  languageStatus(doc: string): Promise<WireLanguageStatus> {
    return this.transport.call("language_status", { generation: this.generation, doc });
  }

  /** Download the document's remote schema (the host asks the user
   * natively first; the page cannot skip that). Resolves to the URL. */
  schemaDownload(doc: string): Promise<string> {
    return this.transport.call("schema_download", { generation: this.generation, doc });
  }

  /** The Markdown preview of a document (`null`: not Markdown). */
  markdownPreview(doc: string): Promise<WireMarkdownPreview | null> {
    return this.transport.call("markdown_preview", { generation: this.generation, doc });
  }

  /** Follow a local link of a Markdown document (inside the workspace
   * folder; web links are refused by the core). */
  markdownFollowLink(doc: string, dest: string): Promise<void> {
    return this.transport.call("markdown_follow_link", { generation: this.generation, doc, dest }).then(() => undefined);
  }

  /** Keep the buffer over the version on disk the core reported. */
  async keepBuffer(doc: string): Promise<void> {
    await this.transport.call("keep_buffer", { generation: this.generation, doc });
  }

  /** Files for Go to File, best match first (`ready: false` until the
   * core has listed the folder; `searchChanged` follows). */
  quickOpen(query: string, limit: number): Promise<QuickOpenReply> {
    return this.transport.call("quick_open", { generation: this.generation, query, limit });
  }

  /** Ask the running language servers for workspace symbols (replaces the
   * previous query); results stream in on `searchChanged`. */
  symbolSearch(query: string): Promise<number> {
    return this.transport.call("symbol_search", { generation: this.generation, query });
  }

  symbolResults(): Promise<WireSymbols | null> {
    return this.transport.call("symbol_results", { generation: this.generation });
  }

  async cancelSymbolSearch(): Promise<void> {
    await this.transport.call("cancel_symbol_search", { generation: this.generation });
  }

  /** Go to a result of the query numbered `queryGeneration`. */
  async openSymbol(queryGeneration: number, index: number): Promise<void> {
    await this.transport.call("open_symbol", { generation: this.generation, queryGeneration, index });
  }

  /** Search the folder in the background; results on `searchChanged`. */
  async searchWorkspace(query: WireQuery): Promise<void> {
    await this.transport.call("search_workspace", { generation: this.generation, query });
  }

  async cancelSearch(): Promise<void> {
    await this.transport.call("cancel_search", { generation: this.generation });
  }

  searchResults(): Promise<WireSearch> {
    return this.transport.call("search_results", { generation: this.generation });
  }

  /** Theme colours (application and editor) and the themes to pick from. */
  appearance(): Promise<Appearance> {
    return this.transport.call("appearance", { generation: this.generation });
  }

  /** Switch theme (saved); every window repaints on `appearanceChanged`. */
  setTheme(id: string): Promise<Appearance> {
    return this.transport.call("set_theme", { generation: this.generation, id });
  }

  /** Decorations from the core's providers for zero-based lines `[fromLine, toLine)`. */
  decorations(doc: string, fromLine: number, toLine: number): Promise<DecorationsReply> {
    return this.transport.call("document_decorations", { generation: this.generation, doc, fromLine, toLine });
  }

  /** Breakpoint lines (1-based) of a document's file. */
  breakpoints(doc: string): Promise<number[]> {
    return this.transport.call("breakpoints", { generation: this.generation, doc });
  }

  /** Set or clear a breakpoint (1-based); `breakpointsChanged` follows. */
  toggleBreakpoint(doc: string, line: number): Promise<boolean> {
    return this.transport.call("toggle_breakpoint", { generation: this.generation, doc, line });
  }

  /** A document's diagnostics, for the core revision named in the reply. */
  diagnostics(doc: string): Promise<DiagnosticsReply> {
    return this.transport.call("document_diagnostics", { generation: this.generation, doc });
  }

  /** Ask the core for completion, hover or signature help at a confirmed
   * revision; the answer arrives as `semanticChanged`. */
  semanticRequest(doc: string, revision: string, request: WireSemanticRequest): Promise<SemanticReply> {
    return this.transport.call("semantic_request", { generation: this.generation, doc, revision, request });
  }

  /** Move, accept or close the core's completion, hover or signature popup. */
  async semanticAction(doc: string, action: WireSemanticAction): Promise<void> {
    await this.transport.call("semantic_action", { generation: this.generation, doc, action });
  }

  /** What the core's popups show for a document (UTF-16, at `revision`). */
  semanticTokens(doc: string, fromLine: number, toLine: number): Promise<WireTokens | null> {
    return this.transport.call("semantic_tokens", { generation: this.generation, doc, fromLine, toLine });
  }

  /** Change how an inspection rule is shown (saved to settings). */
  async inspection(action: WireInspectionAction): Promise<void> {
    await this.transport.call("inspection", { generation: this.generation, action });
  }

  semanticTemplates(doc: string): Promise<WireTemplate[]> {
    return this.transport.call("semantic_templates", { generation: this.generation, doc });
  }

  semanticOutline(doc: string): Promise<WireOutline | null> {
    return this.transport.call("semantic_outline", { generation: this.generation, doc });
  }

  semanticState(doc: string): Promise<SemanticState> {
    return this.transport.call("semantic_state", { generation: this.generation, doc });
  }

  /** The definition or reference list, if one is open. */
  locations(): Promise<LocationsReply | null> {
    return this.transport.call("locations", { generation: this.generation });
  }

  /** Go to a listed location (a `navigate` event follows), or close the list. */
  async locationAction(action: WireLocationAction): Promise<void> {
    await this.transport.call("location_action", { generation: this.generation, action });
  }

  /** Another view of a document the core has open (after `navigate`). */
  attach(doc: string): Promise<OpenedDocument> {
    return this.transport.call("attach_document", { generation: this.generation, doc });
  }

  /** The change waiting for review, if any. */
  reviewState(): Promise<WireReview | null> {
    return this.transport.call("review_state", { generation: this.generation });
  }

  /** Apply the reviewed change but the `rejected` `[file, edit]` pairs, or cancel. */
  reviewAnswer(apply: boolean, rejected: [number, number][]): Promise<ReviewOutcome> {
    return this.transport.call("review_answer", { generation: this.generation, apply, rejected });
  }

  /** Problems in the folder, grouped by file (bounded). */
  problems(): Promise<ProblemsReply> {
    return this.transport.call("problems", { generation: this.generation });
  }

  /** Unsaved changes kept from earlier sessions, newest first. */
  listRecoverable(): Promise<RecoverableBuffer[]> {
    return this.transport.call("list_recoverable", { generation: this.generation });
  }

  /** Open a snapshot as unsaved changes (the file on disk is not written). */
  recover(key: string): Promise<OpenedDocument> {
    return this.transport.call("recover_document", { generation: this.generation, key });
  }

  async discardRecovery(key: string): Promise<void> {
    await this.transport.call("discard_recovery", { generation: this.generation, key });
  }

  probe(doc: string, txn: string): Promise<TxnProbe> {
    return this.transport.call("probe_transaction", { generation: this.generation, doc, txn });
  }

  digest(doc: string): Promise<Digest> {
    return this.transport.call("document_digest", { generation: this.generation, doc });
  }

  snapshot(doc: string): Promise<{ text: string; state: WireState }> {
    return this.transport.call("document_snapshot", { generation: this.generation, doc });
  }

  state(doc: string): Promise<WireState> {
    return this.transport.call("document_state", { generation: this.generation, doc });
  }

  spans(doc: string, fromLine: number, toLine: number, signal?: AbortSignal): Promise<SpansReply> {
    return cancellable(this.transport.call("syntax_spans", { generation: this.generation, doc, fromLine, toLine }), signal);
  }

  async perfMark(name: string): Promise<void> {
    await this.transport.call("perf_mark", { name });
  }

  /** The one-time WebGL renderer probe result (ADR 0028). */
  rendererReport(renderer: string): Promise<{ software: boolean }> {
    return this.transport.call("renderer_report", { renderer });
  }

  /** Perf and self-test modes only: print a JSON report and exit. */
  async report(report: unknown): Promise<void> {
    await this.transport.call("selftest_report", { report });
  }

  /** Self-test only: a malformed request, to check the host's validation. */
  raw<T>(command: string, args: Record<string, unknown>): Promise<T> {
    if (!this.transport.unchecked) return Promise.reject({ kind: "refused", detail: "transport has no unchecked calls" });
    return this.transport.unchecked(command, args) as Promise<T>;
  }

  quit(force: boolean, saveAll = false): Promise<QuitReply> {
    return this.transport.call("quit", { generation: this.generation, force, saveAll });
  }
}
