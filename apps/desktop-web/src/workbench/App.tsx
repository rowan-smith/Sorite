// The workbench shell (task 006): toolbar, activity bar, resizable sidebar,
// editor tabs, resizable bottom panel and status bar. Commands, their titles
// and shortcuts come from the core's registry; the layout and recent folders
// are kept by the host (`workbench.toml`). React holds presentation state
// only: document text lives in the core and in each editor's replica.
import { inspectionChoices } from "./problemsModel";
import { setStickyScroll, stickyScrollOn } from "../editor/sticky";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { EditorView } from "@codemirror/view";
import { selectAll } from "@codemirror/commands";
import { Host } from "../bridge/host";
import {
  isBridgeError,
  type Appearance,
  type BridgeEvent,
  type FileOpReply,
  type WireDiskState,
  type WireLanguageStatus,
  type WireTaskDraft,
  type WireEntry,
  type OpenedDocument,
  type RecoverableBuffer,
  type WireState,
  type WorkspaceInfo,
  type WireMerge,
} from "../bridge/protocol";
import type { CommandInfo, WireMenu, LocationsReply, ProblemsReply, WireReview, RecentFolder, WireEditorSettings, WireLayout } from "../bridge/generated/contract";
import type { Transport } from "../bridge/transport";
import type { WireChangeAction, WireDiffSide, WireHierarchy, WireActionScope, WireSelection, WireHistoryEntry } from "../bridge/protocol";
import { gotoChange } from "../editor/changes";
import type { AiStart, RootInfo, RootsReply, WireVcsState, AiStateReply, DebugStateReply, WireAiCommand, WireDebugAction, WireTargetOption } from "../bridge/protocol";
import { type DisplayOptions, Editor, SplitPane, editorLifecycle, type EditorHandle } from "../editor/Editor";
import { MarkdownPreview } from "./MarkdownPreview";
import { Breadcrumbs, OutlineView } from "./Outline";
import type { ConvenienceOptions } from "../editor/conveniences";
import type { DebugMarks } from "../editor/debugView";
import { diffBlock, type DiffBlock } from "../editor/reconcile";
import { SyncRegistry } from "../editor/registry";
import { SemanticEvents } from "../editor/semantics";
import type { Conflict, SyncObserver, SyncStatus } from "../editor/sync";
import { CommandPalette } from "./CommandPalette";
import { enabledIn, invocationOf, listedIn, localCommand, type CommandScene } from "./commandModel";
import { moveTab, orderTabs, rememberClosed, takeClosed } from "./tabsModel";
import { copyLineDown, deleteLine, moveLineDown, moveLineUp } from "@codemirror/commands";
import { activeIn, dockVisible, hideView, isShown, moveView, reorderView, resetLayout, setViews, showView, toggleDock, toggleView, viewDef, viewsIn, type Dock } from "./dock";
import { DeclarativeView, type ViewDataTick } from "./DeclarativeView";
import { ContextMenu, menuAt, type MenuItem, type MenuState } from "./ContextMenu";
import { FindBar } from "./FindBar";
import { LocationsView } from "./Locations";
import { ProblemsView } from "./Problems";
import { toolProblems, type ToolProblem } from "./toolchainsModel";
import { ReviewDialog } from "./Review";
import { type DiffSource, DiffView } from "./DiffView";
import { matches } from "./keys";
import { ConflictCompare, PromptBanner, type Prompt } from "./Prompts";
import { Explorer, parentOf } from "./Explorer";
import { HistoryPanel } from "./HistoryPanel";
import { ToolchainsView } from "./Toolchains";
import { QuickOpen } from "./QuickOpen";
import { SearchView } from "./SearchView";
import { Splitter } from "./Splitter";
import { editingBadge, generatedBadge, languageBadge, schemaBadge } from "./languageStatus";
import { canIgnore, explainIgnore, owningRepository, repositorySummary } from "./vcs";
import { TasksPanel } from "./TasksPanel";
import { DebugPanel } from "./DebugPanel";
import { debugMarks, startOrContinue, stopKey } from "./debugModel";
import { TerminalPanel } from "./TerminalPanel";
import { AiPanel } from "./AiPanel";
import { AiPreviewDialog } from "./AiPreview";
import { AI_REQUESTS, nextAfterStart } from "./aiModel";
import { ExtensionsDialog } from "./Extensions";
import { type HistoryRequest, type HistoryTick, VcsHistoryView } from "./VcsHistory";
import { VcsOperationsDialog } from "./VcsOperations";
import { MergePane } from "./MergePane";
import { currentBlock, stepBlock } from "./mergeModel";
import { NEW_COMMAND, TaskEditor } from "./TaskEditor";
import { applyAppearance, toggledTheme } from "./theme";
import { refresher } from "../bridge/refresh";
import { countRender, meter } from "../bridge/metering";
import { liveViewLimit, viewLru } from "../editor/lifecycle";
import { isMultiRoot, isRootRow, rootBadge, rootMenu, rootOfPath, workspaceTitle } from "./roots";

interface Notice {
  level: string;
  text: string;
  at: number;
  /** Buttons beside the text (a missing tool: Install, Open). */
  actions?: { label: string; run(): void }[];
}

/** What the workbench shows about one document's replica. */
interface DocUi {
  status: SyncStatus;
  conflict: Conflict | null;
  journalOk: boolean;
  core: WireState | null;
}

const EMPTY_UI: DocUi = { status: { kind: "synced" }, conflict: null, journalOk: true, core: null };

/** A document's sync observer. Built outside the workbench component on
 * purpose (H08): a closure made during a render keeps that render's whole
 * scope alive, including the tabs of that moment and so the full text of
 * documents closed long ago. This one holds only the document id and two
 * stable functions. */
function syncObserver(
  doc: string,
  setDocUi: (f: (all: Record<string, DocUi>) => Record<string, DocUi>) => void,
  say: (level: "error", text: string) => void,
): SyncObserver {
  const patch = (p: Partial<DocUi>) => setDocUi((all) => ({ ...all, [doc]: { ...(all[doc] ?? EMPTY_UI), ...p } }));
  return {
    status: (status) => patch({ status }),
    state: (core) => patch({ core }),
    conflict: (conflict) => patch({ conflict }),
    journal: (journalOk) => patch({ journalOk }),
    refused: (reason) => say("error", `Edit refused: ${reason}`),
  };
}

/** How long closing, switching and quitting wait for unconfirmed edits. */
const FLUSH_TIMEOUT_MS = 5000;
/** Key of `tasksChanged` in the workbench's event fan-out. */
const TASKS = "tasks";
/** Notices kept in the Output panel. */
const MAX_OUTPUT = 200;

const DEFAULT_LAYOUT: WireLayout = {
  sidebarVisible: true,
  sidebarWidth: 240,
  panelVisible: false,
  panelHeight: 200,
  activity: "explorer",
  rightVisible: false,
  rightWidth: 320,
  rightActivity: "ai",
  panelActivity: "output",
  docks: {},
  order: [],
  zen: false,
};

const VIEW_ICONS: Record<string, React.ReactNode> = {
  explorer: <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"> <path d="M4 4h7l2 2h7v14H4z" fill="none" stroke="currentColor" strokeWidth="1.6" /> </svg>,
  search: <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"> <circle cx="10.5" cy="10.5" r="6" fill="none" stroke="currentColor" strokeWidth="1.6" /> <path d="M15 15l5 5" stroke="currentColor" strokeWidth="1.6" /> </svg>,
  debug: <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"> <path d="M7 5v14l11-7z" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round" /> </svg>,
  outline: <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"> <path d="M5 6h14M8 11h11M8 16h11M5 11v0M5 16v0" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /> </svg>,
  history: <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"> <circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" strokeWidth="1.6" /> <path d="M12 7v5l3 2" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" /> </svg>,
  ai: <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"> <path d="M4 5h16v11H9l-5 4z" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round" /> </svg>,
};

const DOCK_NAMES: Record<Dock, string> = { left: "Left Side", right: "Right Side", bottom: "Bottom Panel" };

/** `transport` reaches the session host; main.tsx picks the adapter. */
export function App({ transport }: { transport: Transport }) {
  countRender("App");
  const renderStart = performance.now();
  useLayoutEffect(() => {
    meter.renderMs += performance.now() - renderStart;
  });
  const [host, setHost] = useState<Host | null>(null);
  // Moves on explorerChanged: the explorer re-reads the folders it shows.
  const [explorerTick, setExplorerTick] = useState(0);
  // Moves on searchChanged (find in files, quick-open list).
  const [searchTick, setSearchTick] = useState(0);
  // Moves on historyChanged: the history panel re-reads what it shows.
  const [historyTick, setHistoryTick] = useState(0);
  // Moves when the core's view list is read (PF-010); views come from it.
  const [, setPresentationTick] = useState(0);
  // Per declarative view: moves on `viewDataChanged`.
  const [viewDataTicks, setViewDataTicks] = useState<Record<string, ViewDataTick>>({});
  // Move on toolchainsChanged / managedToolchainsChanged (Toolchains view).
  const [toolchainsTick, setToolchainsTick] = useState(0);
  const [managedTick, setManagedTick] = useState(0);
  // Version control: the state, re-read on vcsChanged.
  const [vcs, setVcs] = useState<WireVcsState | null>(null);
  const [vcsTick, setVcsTick] = useState(0);
  const [languageTick, setLanguageTick] = useState(0);
  const languageCache = useRef(new Map<string, WireLanguageStatus>()).current;
  // Moves per document on languageChanged, so an answer asked before the
  // change is not cached.
  const languageEpoch = useRef(new Map<string, number>()).current;
  // Moves on tasksChanged; the run the Tasks panel shows.
  const [tasksTick, setTasksTick] = useState(0);
  // Moves on debugChanged; the state the Debug view and editors show.
  const [debugTick, setDebugTick] = useState(0);
  const [debugState, setDebugState] = useState<DebugStateReply | null>(null);
  const debugStateRef = useRef<DebugStateReply | null>(null);
  const [debugTarget, setDebugTarget] = useState(0);
  const lastStop = useRef<string | null>(null);
  // Moves on aiChanged; the chat, preview and agent the AI view shows.
  const [aiTick, setAiTick] = useState(0);
  const [aiState, setAiState] = useState<AiStateReply | null>(null);
  const [aiTab, setAiTab] = useState<"chat" | "agent">("chat");
  const [extensionsOpen, setExtensionsOpen] = useState(false);
  // Version control operations: the dialog's path, and a tick moved on
  // `vcsOperationsChanged`.
  const [operationsFor, setOperationsFor] = useState<string | null>(null);
  const [operationsTick, setOperationsTick] = useState(0);
  const [historyRequest, setHistoryRequest] = useState<HistoryRequest | null>(null);
  const [vcsHistoryTick, setVcsHistoryTick] = useState<HistoryTick>({ views: [], annotations: [], details: 0 });
  // The merge editor: one conflicted file at a time, shown above its tab.
  const [mergePath, setMergePath] = useState<string | null>(null);
  const [merge, setMerge] = useState<WireMerge | null>(null);
  const mergePathRef = useRef<string | null>(null);
  mergePathRef.current = mergePath;
  const mergeReload = useRef<() => void>(() => undefined);
  const [profile, setProfile] = useState<string | null>(null);
  const [taskRun, setTaskRun] = useState<string | null>(null);
  const [taskPicker, setTaskPicker] = useState<CommandInfo[] | null>(null);
  const [taskSelected, setTaskSelected] = useState<string | null>(null);
  // Terminals: the list moves on terminalsChanged, each screen on terminalChanged.
  const [terminalsTick, setTerminalsTick] = useState(0);
  const [terminalTicks, setTerminalTicks] = useState<Readonly<Record<string, number>>>({});
  const [terminal, setTerminal] = useState<string | null>(null);
  const [taskEditor, setTaskEditor] = useState<WireTaskDraft | null>(null);
  const [language, setLanguage] = useState<{ doc: string; status: WireLanguageStatus } | null>(null);
  const [quickOpen, setQuickOpen] = useState(false);
  /** What Go to File starts with (`#` for workspace symbols). */
  const [quickOpenInitial, setQuickOpenInitial] = useState("");
  const [searchFocus, setSearchFocus] = useState({ key: 0, initial: "" });
  // Documents whose file changed, vanished or was replaced on disk.
  const [disk, setDisk] = useState<Readonly<Record<string, WireDiskState>>>({});
  const [tabs, setTabs] = useState<OpenedDocument[]>([]);
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const [active, setActive] = useState<string | null>(null);
  const [docUi, setDocUi] = useState<Record<string, DocUi>>({});
  const [notice, setNotice] = useState<Notice | null>(null);
  const [output, setOutput] = useState<Notice[]>([]);
  const [caret, setCaret] = useState<[number, number]>([1, 1]);
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  useEffect(() => {
    if (!host || !workspace || !host.has("versionControl")) {
      setVcs(null);
      return;
    }
    let live = true;
    const read = () => void host.vcsState().then((s) => live && setVcs(s), () => live && setVcs(null));
    // The first read turns version control on (discovery and status run in
    // the core's background): after startup work, when the page is idle.
    const idle = (window as { requestIdleCallback?: (cb: () => void, options?: { timeout: number }) => number }).requestIdleCallback;
    const handle = vcsTick === 0 && idle ? idle(read, { timeout: 2000 }) : (read(), undefined);
    return () => {
      live = false;
      if (handle !== undefined) (window as { cancelIdleCallback?: (h: number) => void }).cancelIdleCallback?.(handle);
    };
  }, [host, workspace, vcsTick]);
  const [recoverable, setRecoverable] = useState<RecoverableBuffer[]>([]);
  const [recent, setRecent] = useState<RecentFolder[]>([]);
  // Diagnostics: a tick the editors watch, and the folder's problems.
  const [diagnosticsTick, setDiagnosticsTick] = useState(0);
  const [problems, setProblems] = useState<ProblemsReply | null>(null);
  // Problems are asked only while the panel shows them (H02): a change
  // while hidden marks them stale and opening the panel asks once.
  const problemsShown = useRef(false);
  const problemsStale = useRef(true);
  const problemsRefresh = useMemo(
    () =>
      refresher(async () => {
        problemsStale.current = false;
        const reply = await hostRef.current?.problems();
        if (reply !== undefined) setProblems(reply);
      }),
    [],
  );
  // Missing or incompatible tools (013D): shown in Problems and, once per
  // project and tool, as a notice with the same text and actions.
  const [toolIssues, setToolIssues] = useState<ToolProblem[]>([]);
  const toolIssuesSeen = useRef(new Set<string>());
  const pendingReveal = useRef<{ path: string; line: number; character: number; codePoints?: boolean } | null>(null);
  useEffect(() => {
    if (!host?.has("developmentEnvironment") || !workspace) {
      setToolIssues([]);
      return;
    }
    let live = true;
    const managed = host.has("managedToolchains") ? host.toolchainManaged().catch(() => null) : Promise.resolve(null);
    Promise.all([host.toolchainRequirements(), managed]).then(
      ([reqs, m]) => {
        if (!live) return;
        const issues = toolProblems(reqs.projects, m);
        setToolIssues(issues);
        for (const issue of issues) {
          const key = `${issue.project}\u0000${issue.tool}\u0000${issue.state}`;
          if (toolIssuesSeen.current.has(key)) continue;
          toolIssuesSeen.current.add(key);
          toolNoticeRef.current(issue);
        }
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [host, workspace, toolchainsTick, managedTick]);
  const toolNoticeRef = useRef<(issue: ToolProblem) => void>(() => undefined);
  const [find, setFind] = useState<{ replace: boolean; initial: string; key: number } | null>(null);
  // The user's [editor] settings; the editors read them on each key.
  const editorSettings = useRef<WireEditorSettings | null>(null);
  // The active document's indentation (EditorConfig or settings).
  const indentUnit = useRef<string | undefined>(undefined);
  const typingSettings = useCallback(() => {
    const e = editorSettings.current;
    return { autoIndent: e?.autoIndent ?? true, autoClose: e?.autoClose ?? true, indentUnit: indentUnit.current };
  }, []);
  const displaySettings = useCallback(() => {
    const e = editorSettings.current;
    return { indentGuides: e?.indentGuides ?? true };
  }, []);
  // The core's theme (CSS variables on the root) and the theme picker.
  const [appearance, setAppearance] = useState<Appearance | null>(null);
  const [themePicker, setThemePicker] = useState(false);
  const [surroundPicker, setSurroundPicker] = useState<CommandInfo[] | null>(null);
  const breakpointEvents = useRef(new SemanticEvents()).current;
  const debugEvents = useRef(new SemanticEvents()).current;
  // Change marks: `vcsDiffChanged` names the documents read again.
  const changeEvents = useRef(new SemanticEvents()).current;
  const annotationEvents = useRef(new SemanticEvents()).current;
  // The open version control comparison, if the diff view shows one.
  const comparisonRef = useRef<{ id: string; title: string } | null>(null);
  const comparisonReload = useRef<(id: string) => void>(() => undefined);
  const inlineEvents = useRef(new SemanticEvents()).current;
  const tasksEvents = useRef(new SemanticEvents()).current;
  const [layout, setLayout] = useState<WireLayout>(DEFAULT_LAYOUT);
  const [commands, setCommands] = useState<CommandInfo[]>([]);
  const [palette, setPalette] = useState(false);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [pinned, setPinned] = useState<ReadonlySet<string>>(new Set());
  const closedFiles = useRef<string[]>([]);
  const dragTab = useRef<string | null>(null);
  const layoutNow = useRef(layout);
  layoutNow.current = layout;
  /** Views this session can offer (a capability, an open folder). */
  const viewAvailable = (id: string): boolean => {
    switch (id) {
      case "search":
        return !!workspace && !!host?.has("searchFiles");
      case "debug":
        return !!workspace && !!host?.has("debugger");
      case "history":
        return !!workspace && !!host?.has("localHistory");
      case "toolchains":
        return !!host?.has("toolchains") && !!host?.has("managedToolchains");
      case "outline":
        return !!host;
      case "preview":
        return !!host?.has("markdownPreview");
      case "ai":
        return !!host?.has("ai");
      case "tasks":
        return !!workspace && !!host?.has("tasks");
      case "terminal":
        return !!workspace && !!host?.has("terminal");
      // Drawn by the native workbench only (Phase 3 030, 031, 034, P4E-007, P4E-009, P4E-035, P4E-061, P4E-014);
      // this page has nothing to show for them.
      case "resources":
      case "profiler":
      case "http":
      case "documentation":
      case "sorite.todo-highlights.explorer":
      case "sorite.data-tools.tools":
      case "sorite.bookmarks-plus.list":
      case "sorite.regex.playground":
      case "sorite.injection.explorer":
      case "sorite.test-lab.results":
        return false;
      default: {
        // Only views in the core's list; contributed ones by their own
        // conditions (built-ins keep the checks above).
        const def = viewDef(id);
        if (!def) return false;
        // A built-in view with a frontend capability (Tests, Dependencies)
        // is offered only when this page reports it, which it never does.
        if (!def.kind || def.kind === "builtIn") return (def.capabilities ?? []).every((c) => !!host?.has(c));
        return (!def.requiresWorkspace || !!workspace) && (def.capabilities ?? []).every((c) => !!host?.has(c));
      }
    }
  };
  const viewShown = (id: string) => isShown(layout, id, viewAvailable);
  const panelTab = activeIn(layout, "bottom", viewAvailable);
  const [locations, setLocations] = useState<LocationsReply | null>(null);
  const [review, setReview] = useState<WireReview | null>(null);
  const [splits, setSplits] = useState<ReadonlySet<string>>(new Set());
  const [diff, setDiff] = useState<DiffSource | null>(null);
  const navigateRef = useRef<(doc: string, line: number, character: number) => void>(() => undefined);
  const layoutRef = useRef<(patch: Partial<WireLayout>) => void>(() => undefined);
  useEffect(() => {
    problemsShown.current = viewShown("problems");
    if (problemsShown.current && problemsStale.current) problemsRefresh.request();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [layout, problemsRefresh]);
  useEffect(() => () => problemsRefresh.dispose(), [problemsRefresh]);
  const [compare, setCompare] = useState<DiffBlock | null>(null);
  const handles = useRef(new Map<string, EditorHandle>()).current;
  // One sync observer per open document; dropped with its tab.
  const observers = useRef(new Map<string, SyncObserver>()).current;
  const registry = useRef(new SyncRegistry()).current;
  const semanticEvents = useRef(new SemanticEvents()).current;
  const hostRef = useRef<Host | null>(null);
  const activeRef = useRef<string | null>(null);
  activeRef.current = active;
  /** The shown editor, for actions on "the" document. */
  const editor = { get current() { return activeRef.current ? handles.get(activeRef.current) ?? null : null; } };

  const say = useCallback((level: string, text: string) => {
    const n = { level, text, at: Date.now() };
    setNotice(n);
    setOutput((o) => [...o.slice(-(MAX_OUTPUT - 1)), n]);
  }, []);
  /** Download the active file's schema (the host confirms natively). */
  const downloadSchema = () => {
    const doc = activeRef.current;
    const h = hostRef.current;
    if (!doc || !h) return;
    h.schemaDownload(doc)
      .then((url) => say("info", `Downloading schema ${url}…`))
      .catch((err) => {
        if (!(isBridgeError(err) && "detail" in err && String(err.detail).endsWith("cancelled"))) fail("Download schema", err);
      });
  };
  const fail = (what: string, err: unknown) =>
    say("error", `${what}: ${isBridgeError(err) && "detail" in err ? String(err.detail) : JSON.stringify(err)}`);

  /** The actions for a missing or incompatible tool: the same in the
   * notice, the Problems view and the Development Environment view. */
  const toolActions = (issue: ToolProblem): { label: string; run(): void }[] => {
    const h = hostRef.current;
    if (!h) return [];
    const items: { label: string; run(): void }[] = [];
    if (issue.installable) {
      items.push({
        label: `Install ${issue.tool}…`,
        run: () => void h.toolchainInstall(issue.tool, null, false, false).catch((err: unknown) => fail("Install", err)),
      });
    }
    items.push({
      label: "Override…",
      run: () => void h.toolchainOverride(issue.tool, false).catch((err: unknown) => fail("Override", err)),
    });
    items.push({ label: "Open Development Environment", run: () => changeLayout(showView(layout, "toolchains")) });
    return items;
  };
  toolNoticeRef.current = (issue) => {
    const n: Notice = { level: "warning", text: issue.text, at: Date.now(), actions: toolActions(issue) };
    setNotice(n);
    setOutput((o) => [...o.slice(-(MAX_OUTPUT - 1)), n]);
  };

  const ui = (doc: string | null): DocUi => (doc ? docUi[doc] ?? EMPTY_UI : EMPTY_UI);
  const patchUi = (doc: string, patch: Partial<DocUi>) =>
    setDocUi((all) => ({ ...all, [doc]: { ...(all[doc] ?? EMPTY_UI), ...patch } }));

  // ---- layout -------------------------------------------------------------

  const saveTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  layoutRef.current = (patch: Partial<WireLayout>) => changeLayout(patch);
  const changeLayout = (patch: Partial<WireLayout>, commit = true) => {
    setLayout((l) => {
      const next = { ...l, ...patch };
      if (commit) {
        if (saveTimer.current) clearTimeout(saveTimer.current);
        saveTimer.current = setTimeout(() => void hostRef.current?.saveLayout(next).catch(() => undefined), 300);
      }
      return next;
    });
  };

  // ---- documents ----------------------------------------------------------

  /** Show `doc` in a tab (a new one, or the tab it already has). */
  const showDoc = (doc: OpenedDocument) => {
    setTabs((t) => (t.some((x) => x.doc === doc.doc) ? t.map((x) => (x.doc === doc.doc ? doc : x)) : [...t, doc]));
    setDocUi((all) => ({ ...all, [doc.doc]: { ...(all[doc.doc] ?? EMPTY_UI), core: doc.state } }));
    setActive(doc.doc);
  };

  const dropTab = (doc: string) => {
    handles.delete(doc);
    observers.delete(doc);
    languageCache.delete(doc);
    setSplits((s) => (s.has(doc) ? new Set([...s].filter((d) => d !== doc)) : s));
    setTabs((t) => {
      const i = t.findIndex((x) => x.doc === doc);
      const rest = t.filter((x) => x.doc !== doc);
      if (activeRef.current === doc) setActive(rest[Math.min(i, rest.length - 1)]?.doc ?? null);
      return rest;
    });
    setDocUi((all) => {
      const { [doc]: _gone, ...rest } = all;
      return rest;
    });
  };

  const quit = useCallback(
    async (force: boolean, saveAll = false) => {
      const h = hostRef.current;
      if (!h) return;
      // Flush pending edits in every view so the core decides on the real
      // state. Edits the core never confirmed are not in its unsaved list:
      // ask before quitting without them.
      const flushed = await registry.settled(FLUSH_TIMEOUT_MS);
      if (!flushed && !force) {
        setPrompt({ kind: "quit", paths: [], unconfirmed: true });
        return;
      }
      try {
        const reply = await h.quit(force, saveAll);
        if (reply.status === "unsaved") setPrompt({ kind: "quit", paths: reply.paths, unconfirmed: false });
        else if (reply.status === "saveFailed") say("error", reply.messages.join("; "));
      } catch (err) {
        fail("Could not quit", err);
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [registry],
  );

  const resetForWorkspace = (info: WorkspaceInfo) => {
    setTaskRun(null);
    setTerminal(null);
    setTerminalTicks({});
    setTaskSelected(null);
    setTaskEditor(null);
    pendingOpen.current?.abort();
    handles.clear();
    setTabs([]);
    setPinned(new Set());
    closedFiles.current = [];
    setActive(null);
    setDocUi({});
    setPrompt(null);
    setProblems(null);
    languageCache.clear();
    problemsStale.current = true;
    if (problemsShown.current) problemsRefresh.request();
    setLocations(null);
    setReview(null);
    setWorkspace(info);
    const h = hostRef.current;
    setExplorerTick((t) => t + 1);
    void h?.listRecoverable().then(setRecoverable, () => setRecoverable([]));
    void h?.workbenchState().then((s) => setRecent(s.recent), () => undefined);
  };

  useEffect(() => {
    let cancelled = false;
    const onEvent = (event: BridgeEvent) => {
      switch (event.type) {
        case "notice":
          say(event.level, event.text);
          break;
        case "closeRequested":
          void quit(false);
          break;
        case "documentChanged":
          // Every view of the document pulls (each is its own replica).
          for (const sync of registry.forDoc(event.doc)) sync.backendChanged(event.revision);
          break;
        case "saved":
          for (const sync of registry.forDoc(event.doc)) sync.saveFinished();
          if (event.state) patchUi(event.doc, { core: event.state });
          break;
        case "saveFailed":
          for (const sync of registry.forDoc(event.doc)) sync.saveFinished();
          say("error", `Save failed: ${event.message}`);
          break;
        case "documentRenamed":
          setTabs((t) => t.map((x) => (x.doc === event.doc ? { ...x, path: event.path, language: event.language } : x)));
          break;
        case "documentClosed":
          // Its file or folder was deleted: the core has closed it.
          dropTab(event.doc);
          break;
        case "explorerChanged":
          setExplorerTick((t) => t + 1);
          break;
        case "historyChanged":
          setHistoryTick((t) => t + 1);
          break;
        case "presentationChanged":
          void hostRef.current?.presentation().then(
            (p) => {
              setViews(p.views);
              setPresentationTick((t) => t + 1);
            },
            () => undefined,
          );
          break;
        case "viewDataChanged": {
          const { view, stale } = event;
          setViewDataTicks((t) => ({ ...t, [view]: { n: (t[view]?.n ?? 0) + 1, stale } }));
          break;
        }
        case "toolchainsChanged":
          setToolchainsTick((t) => t + 1);
          break;
        case "managedToolchainsChanged":
          setManagedTick((t) => t + 1);
          break;
        case "vcsChanged":
          setVcsTick((t) => t + 1);
          break;
        case "vcsOperationsChanged":
          setOperationsTick((t) => t + 1);
          break;
        case "vcsHistoryChanged":
          for (const d of event.documents) annotationEvents.emit(d);
          if (event.views.length || event.annotations.length || event.details)
            setVcsHistoryTick((t) => ({ views: event.views, annotations: event.annotations, details: t.details + (event.details ? 1 : 0) }));
          break;
        case "vcsMergeChanged":
          // This handler outlives renders: read the merge through a ref.
          if (mergePathRef.current && event.paths.includes(mergePathRef.current)) mergeReload.current();
          break;
        case "vcsDiffChanged":
          for (const d of event.documents) changeEvents.emit(d);
          // This handler outlives renders: read the comparison through a ref.
          if (comparisonRef.current && event.comparisons.includes(comparisonRef.current.id)) comparisonReload.current(comparisonRef.current.id);
          break;
        case "diskChanged":
          // The core's notice about it (just shown, kept in Output) gives
          // way to the banner with the choices.
          if (event.state !== "inSync") setNotice((n) => (n && Date.now() - n.at < 2000 ? null : n));
          setDisk((d) => {
            const { [event.doc]: _old, ...rest } = d;
            return event.state === "inSync" ? rest : { ...rest, [event.doc]: event.state };
          });
          break;
        case "terminalsChanged":
          setTerminalsTick((t) => t + 1);
          break;
        case "terminalChanged":
          setTerminalTicks((t) => ({ ...t, [event.id]: (t[event.id] ?? 0) + 1 }));
          break;
        case "tasksChanged":
          setTasksTick((t) => t + 1);
          tasksEvents.emit(TASKS);
          break;
        case "debugChanged":
          setDebugTick((t) => t + 1);
          break;
        case "aiChanged":
          setAiTick((t) => t + 1);
          for (const t of tabsRef.current) inlineEvents.emit(t.doc);
          break;
        case "languageChanged":
          // Per document (H06): only the shown one is asked again now.
          languageCache.delete(event.doc);
          languageEpoch.set(event.doc, (languageEpoch.get(event.doc) ?? 0) + 1);
          if (event.doc === activeRef.current) setLanguageTick((t) => t + 1);
          break;
        case "searchChanged":
          setSearchTick((t) => t + 1);
          break;
        case "permissionsChanged":
          setWorkspace(event.workspace);
          break;
        case "rootsChanged":
          // Folders added, removed or reordered: the top level changed.
          setWorkspace(event.workspace);
          setExplorerTick((t) => t + 1);
          break;
        case "workspaceChanged":
          // Every document of the old folder is closed on the host.
          resetForWorkspace(event.workspace);
          // Each workspace keeps its own layout (the core stores it).
          if (hostRef.current?.has("workbenchState")) {
            void hostRef.current.workbenchState().then((st) => setLayout(st.layout), () => undefined);
          }
          break;
        case "diagnosticsChanged":
          // Leading edge: the host already sends at most one per turn, and
          // each editor and the problems list coalesce their own fetches
          // while one is in flight (src/bridge/refresh.ts).
          setDiagnosticsTick((t) => t + 1);
          if (problemsShown.current) problemsRefresh.request();
          else problemsStale.current = true;
          break;
        case "semanticChanged":
          semanticEvents.emit(event.doc);
          break;
        case "navigate":
          navigateRef.current(event.doc, event.line, event.character);
          break;
        case "locationsChanged":
          void hostRef.current?.locations().then((list) => {
            setLocations(list);
            if (list) {
              layoutRef.current(showView(layoutNow.current, "locations"));
            }
          }, () => undefined);
          break;
        case "appearanceChanged":
          void hostRef.current?.appearance().then(showAppearance, () => undefined);
          break;
        case "breakpointsChanged":
          breakpointEvents.emit(event.doc);
          break;
        case "reviewRequested":
          void hostRef.current?.reviewState().then(setReview, () => undefined);
          break;
        case "changed":
          break;
      }
    };
    Host.connect(onEvent, transport).then(
      async (h) => {
        if (cancelled) return;
        hostRef.current = h;
        viewLru.limit = liveViewLimit(h.hello.diag);
        setHost(h);
        setWorkspace(h.hello.workspace);
        for (const n of h.hello.notices) say("warning", n);
        if (h.has("appearance")) void h.appearance().then(showAppearance, () => undefined);
        if (h.has("commands")) void h.listCommands().then((c) => setCommands(c), () => undefined);
        if (h.has("presentation")) {
          void h.presentation().then(
            (p) => {
              setViews(p.views);
              setPresentationTick((t) => t + 1);
            },
            () => undefined,
          );
        }
        if (h.has("workbenchState")) {
          void h.workbenchState().then(
            (s) => {
              setLayout(s.layout);
              setRecent(s.recent);
              editorSettings.current = s.editor;
            },
            () => undefined,
          );
        }
        if (h.has("extensions")) void h.extensionsState().then((x) => setProfile(x.profile), () => undefined);
        if (h.has("recovery")) void h.listRecoverable().then(setRecoverable, () => undefined);
        // Diagnostic, self-test and benchmark modes load their code only
        // when asked for, so normal startup never parses it.
        if (h.hello.selftest) {
          void import("../perf/selftest").then(({ runSelftest }) => runSelftest(h));
          return;
        }
        if (h.hello.compat) {
          void import("../perf/compat").then(async ({ runCompat }) => h.report({ metric: "compat", ...(await runCompat()) }));
          return;
        }
        if (h.hello.perfCycles) {
          const cycles = h.hello.perfCycles;
          const mount = h.hello.diag.includes("cycles-bridge") ? null : editorMount();
          void import("../perf/bridge").then(({ runPerfCycles }) => runPerfCycles(h, cycles, mount));
          return;
        }
        if (h.hello.perfBridge) {
          void import("../perf/bridge").then(({ runPerfBridge }) => runPerfBridge(h));
          return;
        }
        if (h.hello.perfWorkload) {
          const name = h.hello.perfWorkload;
          void import("../perf/workloads").then(({ runWorkload }) => runWorkload(workloadDriver(h), name));
          return;
        }

        // `--diag no-editor` / `blank` (004K): workbench without CodeMirror,
        // or an empty page, for the startup and idle CPU breakdowns.
        const noEditor = h.hello.diag.includes("no-editor") || h.hello.diag.includes("blank") || h.hello.diag.includes("blank-input");
        if (h.hello.initialFile && !noEditor) showDoc(await h.open(h.hello.initialFile));
        else markReady(h);
      },
      (err: unknown) => say("error", `Could not connect to the core: ${JSON.stringify(err)}`),
    );
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [quit, registry, transport]);

  // The shown editor gets the focus and reports its caret.
  useEffect(() => {
    const handle = active ? handles.get(active) : undefined;
    if (!handle) return;
    const head = handle.view.state.selection.main.head;
    const line = handle.view.state.doc.lineAt(head);
    setCaret([line.number, head - line.from + 1]);
    handle.view.requestMeasure();
    setCompare(null);
  }, [active, handles]);

  // A newer open supersedes one still loading: the older is cancelled on
  // the host too, so a slow large file is not opened behind the user's back.
  const pendingOpen = useRef<AbortController | null>(null);
  const open = async (path: string) => {
    if (!host) return;
    const existing = tabs.find((t) => t.path === path);
    if (existing) {
      setActive(existing.doc);
      handles.get(existing.doc)?.view.focus();
      return;
    }
    pendingOpen.current?.abort();
    const controller = new AbortController();
    pendingOpen.current = controller;
    try {
      const doc = await host.open(path, controller.signal);
      if (controller.signal.aborted) return;
      showDoc(doc);
    } catch (err) {
      if (isBridgeError(err) && err.kind === "cancelled") return;
      fail(`Could not open ${path}`, err);
    } finally {
      if (pendingOpen.current === controller) pendingOpen.current = null;
    }
  };

  /** Open `path` with the caret at a zero-based line and UTF-16 column. */
  /** `character` is UTF-16, or Unicode code points with `codePoints`
   * (the core's search columns). */
  const reveal = async (path: string, line: number, character: number, codePoints = false) => {
    const existing = tabs.find((t) => t.path === path);
    const handle = existing ? handles.get(existing.doc) : undefined;
    if (handle) {
      setActive(existing!.doc);
      revealIn(handle, line, character, codePoints);
      return;
    }
    pendingReveal.current = { path, line, character, codePoints };
    await open(path);
  };

  /** Show a document the core navigated to (definition, a chosen
   * location), attaching a view when no tab shows it yet. */
  navigateRef.current = (doc: string, line: number, character: number) => {
    const existing = tabsRef.current.find((t) => t.doc === doc);
    const handle = existing ? handles.get(doc) : undefined;
    if (existing && handle) {
      setActive(doc);
      revealIn(handle, line, character);
      return;
    }
    if (existing) {
      // Shown but not mounted yet: reveal once it is.
      pendingReveal.current = { path: existing.path, line, character };
      setActive(doc);
      return;
    }
    if (!host) return;
    void host.attach(doc).then((opened) => {
      pendingReveal.current = { path: opened.path, line, character };
      showDoc(opened);
    }, (err) => fail("Could not show the location", err));
  };

  const answerReview = (apply: boolean, rejected: [number, number][]) => {
    setReview(null);
    void host?.reviewAnswer(apply, rejected).then((outcome) => {
      if (outcome.status === "conflicts") say("warning", `Nothing was changed: ${outcome.messages.join("; ")}`);
    }, (err) => fail("Could not apply the change", err));
    editor.current?.view.focus();
  };

  /** Open a snapshot from an earlier session in a new tab. */
  const recover = async (key: string) => {
    if (!host) return;
    try {
      showDoc(await host.recover(key));
    } catch (err) {
      fail("Could not recover", err);
    }
    setRecoverable(await host.listRecoverable().catch(() => []));
  };

  const discardRecovery = async (key: string) => {
    if (!host) return;
    await host.discardRecovery(key).catch((err: unknown) => fail("Could not discard", err));
    setRecoverable(await host.listRecoverable().catch(() => []));
  };

  /** Trust or sharing: a grant is confirmed natively by the host; a
   * revocation applies at once. */
  const setPermission = async (permission: "trust" | "sharing", granted: boolean) => {
    if (!host) return;
    try {
      const reply = await host.setPermission(permission, granted);
      if (reply.status === "changed") setWorkspace(reply.workspace);
    } catch (err) {
      fail(granted ? "Could not grant" : "Could not revoke", err);
    }
  };

  /** Trust or sharing of one folder of a multi-root workspace. */
  const setRootPermission = async (root: RootInfo, permission: "trust" | "sharing", granted: boolean) => {
    if (!host) return;
    try {
      const reply = await host.setRootPermission(root.id, permission, granted);
      if (reply.status === "changed") setWorkspace(reply.workspace);
    } catch (err) {
      fail(granted ? "Could not grant" : "Could not revoke", err);
    }
  };

  /** Add, remove or reorder folders, or open or save a workspace file. */
  const changeRoots = async (what: "add" | "remove" | "move" | "open" | "save", run: (h: Host) => Promise<RootsReply>, force = false) => {
    if (!host) return;
    if (!(await registry.settled(FLUSH_TIMEOUT_MS)) && !force) {
      say("error", "Some edits are not confirmed by the core yet; try again shortly.");
      return;
    }
    try {
      const reply = await run(host);
      if (reply.status === "unsaved") {
        if (what === "open") setPrompt({ kind: "switch", paths: reply.paths, recent: null, file: true });
        else say("error", `Save or close ${reply.paths.join(", ")} first: the removed folder's documents close.`);
        return;
      }
      if (reply.status === "changed") setWorkspace(reply.workspace);
      if (reply.status !== "cancelled") setPrompt(null);
    } catch (err) {
      fail(what === "open" ? "Could not open the workspace" : "Could not change the workspace's folders", err);
    }
  };

  /** Close a tab. Unsaved changes ask first. */
  const closeTab = async (doc: string, force: boolean) => {
    const tab = tabs.find((t) => t.doc === doc);
    if (!host || !tab) return;
    const flushed = await Promise.race([
      Promise.all(registry.forDoc(doc).map((s) => s.settled())).then(() => true),
      new Promise<boolean>((r) => setTimeout(() => r(false), FLUSH_TIMEOUT_MS)),
    ]);
    if (!flushed && !force) {
      say("error", "Some edits are not confirmed by the core yet; try again shortly.");
      return;
    }
    try {
      await host.close(doc, force);
      closedFiles.current = rememberClosed(closedFiles.current, tab.path);
      setPinned((p) => (p.has(doc) ? new Set([...p].filter((d) => d !== doc)) : p));
      dropTab(doc);
      setPrompt(null);
    } catch (err) {
      if (isBridgeError(err) && err.kind === "refused") setPrompt({ kind: "close", doc, path: tab.path });
      else fail("Could not close", err);
    }
  };

  const togglePin = (doc: string) => setPinned((p) => (p.has(doc) ? new Set([...p].filter((d) => d !== doc)) : new Set([...p, doc])));

  const reopenClosed = () => {
    const [path, rest] = takeClosed(closedFiles.current, new Set(tabs.map((t) => t.path)));
    closedFiles.current = rest;
    if (path) void open(path);
    else say("info", "No closed editor to reopen");
  };

  const lineCommand = (run: (view: EditorView) => boolean) => () => {
    const view = editor.current?.view;
    if (view) {
      run(view);
      view.focus();
    }
  };

  const saveAndClose = async (doc: string) => {
    const handle = handles.get(doc);
    if (!host || !handle) return;
    await handle.sync.saveAndWait();
    const state = await host.state(doc).catch(() => null);
    if (state && !state.dirty) await closeTab(doc, false);
    else say("error", "The document was not saved, so it stays open.");
  };

  /** Replace the text with the file on disk. Unsaved changes ask first. */
  const reloadDocument = async (force: boolean) => {
    const current = editor.current;
    const tab = tabs.find((t) => t.doc === active);
    if (!host || !current || !tab) return;
    await registry.settled(FLUSH_TIMEOUT_MS);
    try {
      await host.reload(current.sync.doc, force);
      setPrompt(null);
    } catch (err) {
      if (isBridgeError(err) && err.kind === "refused" && !force) {
        setPrompt({ kind: "reload", doc: current.sync.doc, path: tab.path });
      } else fail("Could not reload", err);
    }
  };

  const saveAs = async (path: string) => {
    const current = editor.current;
    if (!current) return;
    const result = await current.sync.saveAs(path);
    if (result.ok) setPrompt(null);
    else fail(`Could not save as ${path}`, result.error);
  };

  /** Open another folder: the host's native chooser, or a recent folder by
   * its place in the host's list. */
  const switchWorkspace = async (force: boolean, recentIndex: number | null = null) => {
    if (!host) return;
    if (!(await registry.settled(FLUSH_TIMEOUT_MS)) && !force) {
      say("error", "Some edits are not confirmed by the core yet; try again shortly.");
      return;
    }
    try {
      const reply = recentIndex === null ? await host.switchWorkspace(force) : await host.openRecent(recentIndex, force);
      if (reply.status === "unsaved") setPrompt({ kind: "switch", paths: reply.paths, recent: recentIndex });
      else setPrompt(null);
      // "opened" arrives as the workspaceChanged event too.
    } catch (err) {
      fail("Could not open the folder", err);
    }
  };

  const cycleTab = (delta: number) => {
    if (tabs.length === 0) return;
    const i = tabs.findIndex((t) => t.doc === active);
    const next = tabs[(i + delta + tabs.length) % tabs.length];
    if (next) setActive(next.doc);
  };

  // ---- commands -----------------------------------------------------------

  /** Commands the workbench carries out itself (the rest that it lists are
   * run by the core: `core` in the registry). */
  const workbenchCommands: Record<string, (() => void) | undefined> = {
    "file.openFolder": () => void switchWorkspace(false),
    "file.save": active ? () => editor.current?.sync.save() : undefined,
    "file.saveAll": tabs.length ? () => registry.all().forEach((s) => s.save()) : undefined,
    "file.saveAs": active ? () => setPrompt({ kind: "saveAs", path: tabs.find((t) => t.doc === active)?.path ?? "" }) : undefined,
    "file.close": active ? () => void closeTab(active, false) : undefined,
    "file.recover": () => void host?.listRecoverable().then((r) => {
      setRecoverable(r);
      if (r.length === 0) say("info", "There are no unsaved changes to recover");
    }),
    "edit.undo": active ? () => editor.current?.sync.undo() : undefined,
    "edit.redo": active ? () => editor.current?.sync.redo() : undefined,
    "edit.selectAll": active ? () => { const v = editor.current?.view; if (v) selectAll(v); } : undefined,
    "edit.find": active ? () => openFind(false) : undefined,
    "edit.replace": active ? () => openFind(true) : undefined,
    "view.commandPalette": () => setPalette(true),
    "go.quickOpen":
      workspace && host?.has("quickOpen")
        ? () => {
            setQuickOpenInitial("");
            setQuickOpen(true);
          }
        : undefined,
    "go.workspaceSymbol":
      workspace && host?.has("workspaceSymbols")
        ? () => {
            setQuickOpenInitial("#");
            setQuickOpen(true);
          }
        : undefined,
    "search.findInFiles": workspace && host?.has("searchFiles") ? () => openSearch() : undefined,
    "go.toLine": active ? () => setPrompt({ kind: "goToLine" }) : undefined,
    "view.toggleTheme": appearance && host?.has("appearance") ? () => void chooseTheme(toggledTheme(appearance)) : undefined,
    "view.selectTheme": appearance && host?.has("appearance") ? () => setThemePicker(true) : undefined,
    "view.splitEditor": active ? () => toggleSplit(active) : undefined,
    "file.compareWithSaved": active && host?.has("compare") ? () => void compareWithSaved(active) : undefined,
    // Language features: the editor asks the core at a confirmed revision.
    "editor.triggerSuggest": semanticCommand("completion"),
    "editor.signatureHelp": semanticCommand("signatureHelp"),
    "language.gotoDefinition": semanticCommand("definition"),
    "language.findReferences": semanticCommand("references"),
    "language.goToImplementations": semanticCommand("implementations"),
    "language.formatSelection":
      active && host?.has("semantics")
        ? () => {
            const sel = editor.current?.view.state.selection.main;
            if (sel && !sel.empty) editor.current?.semantic?.request({ kind: "formatRange", from: sel.from, to: sel.to });
          }
        : undefined,
    "schema.download":
      active && host?.has("languageStatus") && language?.doc === active && language.status.schema?.downloadable
        ? () => downloadSchema()
        : undefined,
    "view.toggleStickyScroll": active
      ? () => {
          const view = editor.current?.view;
          if (view) setStickyScroll(view, !stickyScrollOn(view));
        }
      : undefined,
    "editor.surroundWith":
      active && host?.has("semantics")
        ? () => {
            const semantic = editor.current?.semantic;
            if (!semantic || editor.current?.view.state.selection.main.empty) return;
            const list = semantic.templates().filter((t) => t.surround);
            if (list.length === 0) {
              say("info", "No surround templates for this language");
              return;
            }
            setSurroundPicker(list.map((t) => localCommand(String(t.index), t.description || t.prefix, "Templates")));
          }
        : undefined,
    "language.showIncomingCalls": hierarchyCommand("incomingCalls"),
    "language.showOutgoingCalls": hierarchyCommand("outgoingCalls"),
    "language.showSupertypes": hierarchyCommand("supertypes"),
    "language.showSubtypes": hierarchyCommand("subtypes"),
    "language.quickFix": semanticCommand("codeActions"),
    "language.refactor": actionsCommand("refactor"),
    "language.extract": actionsCommand("extract"),
    "language.move": actionsCommand("move"),
    "language.organizeImports": actionsCommand("organizeImports"),
    "language.removeUnusedImports": actionsCommand("removeUnusedImports"),
    "language.fixAll": actionsCommand("fixAll"),
    "view.toggleTasks": workspace && host?.has("tasks") ? () => showTasks(!viewShown("tasks")) : undefined,
    "tasks.build": workspace && host?.has("tasks") ? () => void runTaskAction("build") : undefined,
    "tasks.test": workspace && host?.has("tasks") ? () => void runTaskAction("test") : undefined,
    "view.outline": host ? () => changeLayout(showView(layout, "outline")) : undefined,
    "markdown.preview":
      active && host?.has("markdownPreview") && language?.doc === active && language.status.language === "markdown"
        ? () => changeLayout(showView(layout, "preview"))
        : undefined,
    "view.localHistory": workspace && host?.has("localHistory") ? () => changeLayout(showView(layout, "history")) : undefined,
    "view.toolchains": host?.has("managedToolchains") ? () => changeLayout(showView(layout, "toolchains")) : undefined,
    "vcs.openChanges": active && host?.has("versionControlDiff") ? () => void openChanges(tabs.find((t) => t.doc === active)?.path ?? "") : undefined,
    "vcs.compareWithRevision": active && host?.has("versionControlDiff") ? () => setPrompt({ kind: "compareRevision", path: tabs.find((t) => t.doc === active)?.path ?? "" }) : undefined,
    "vcs.history":
      workspace && host?.has("versionControlHistory")
        ? () => {
            const path = tabs.find((t) => t.doc === active)?.path ?? null;
            const repo = owningRepository(vcs, path) ?? vcs?.repositories.find((r) => r.capabilities.includes("history")) ?? null;
            if (repo) setHistoryRequest({ repository: repo.id, path: null, isDir: true });
            else say("info", "No repository with history is open");
          }
        : undefined,
    "vcs.fileHistory":
      active && host?.has("versionControlHistory")
        ? () => {
            const path = tabs.find((t) => t.doc === active)?.path;
            if (path) setHistoryRequest({ repository: null, path, isDir: false });
          }
        : undefined,
    "vcs.merge":
      active && host?.has("versionControlMerge")
        ? () => {
            const path = tabs.find((t) => t.doc === active)?.path;
            if (path) void openMerge(path);
          }
        : undefined,
    "vcs.nextConflict": merge?.state === "ready" ? () => stepConflict(1) : undefined,
    "vcs.previousConflict": merge?.state === "ready" ? () => stepConflict(-1) : undefined,
    "vcs.annotate": active && host?.has("versionControlHistory") ? () => void toggleAnnotations(active) : undefined,
    "vcs.nextChange": active && host?.has("versionControlDiff") ? () => editor.current && gotoChange(editor.current.view, true) : undefined,
    "vcs.previousChange": active && host?.has("versionControlDiff") ? () => editor.current && gotoChange(editor.current.view, false) : undefined,
    "vcs.operations": workspace && host?.has("versionControlOperations") ? () => setOperationsFor(tabs.find((t) => t.doc === active)?.path ?? "") : undefined,
    "view.toggleLeftSideBar": () => changeLayout(toggleDock(layout, "left")),
    "view.toggleRightSideBar": () => changeLayout(toggleDock(layout, "right")),
    "view.togglePanel": () => changeLayout(toggleDock(layout, "bottom")),
    "view.distractionFree": () => changeLayout({ zen: !layout.zen }),
    "view.resetLayout": () => changeLayout(resetLayout()),
    "view.reopenClosedEditor": host ? reopenClosed : undefined,
    "view.togglePinEditor": active ? () => togglePin(active) : undefined,
    "editor.duplicateLine": active ? lineCommand(copyLineDown) : undefined,
    "editor.moveLineUp": active ? lineCommand(moveLineUp) : undefined,
    "editor.moveLineDown": active ? lineCommand(moveLineDown) : undefined,
    "editor.deleteLine": active ? lineCommand(deleteLine) : undefined,
    "vcs.refresh": workspace && host?.has("versionControl") ? () => void host.vcsRefresh().catch((err: unknown) => fail("Could not refresh version control", err)) : undefined,
    "view.toggleDebug": workspace && host?.has("debugger") ? () => showDebug(!viewShown("debug")) : undefined,
    "debug.startOrContinue":
      workspace && host?.has("debugger")
        ? () => {
            const next = startOrContinue(debugStateRef.current);
            if (next === "continue") debugAction("continue")();
            else if (next === "start") void startDebugging();
          }
        : undefined,
    "debug.stop": debugState?.session?.live ? debugAction("stop") : undefined,
    "debug.pause": debugState?.session?.live ? debugAction("pause") : undefined,
    "debug.stepOver": debugState?.session?.state.state === "stopped" ? debugAction("stepOver") : undefined,
    "debug.stepInto": debugState?.session?.state.state === "stopped" ? debugAction("stepIn") : undefined,
    "debug.stepOut": debugState?.session?.state.state === "stopped" ? debugAction("stepOut") : undefined,
    "debug.toggleBreakpoint": active && host?.has("breakpoints") ? () => void toggleBreakpointAtCaret() : undefined,
    "terminal.new": workspace && host?.has("terminal") ? () => void newTerminal() : undefined,
    "tasks.configure": workspace && host?.has("tasks") ? () => void editTask(taskSelected) : undefined,
    "tasks.runTask": workspace && host?.has("tasks") ? () => void pickTask() : undefined,
    "view.toggleProblems": () => changeLayout(toggleView(layout, "problems", viewAvailable)),
    "view.focusEditor": active ? () => editor.current?.view.focus() : undefined,
    "app.nextTab": tabs.length > 1 ? () => cycleTab(1) : undefined,
    "app.previousTab": tabs.length > 1 ? () => cycleTab(-1) : undefined,
    "ai.toggleChat": host?.has("ai") ? () => showAi("chat") : undefined,
    "ai.toggleAgent": host?.has("ai") ? () => showAi("agent") : undefined,
    "ai.editSelection": active && host?.has("ai") ? () => setPrompt({ kind: "aiInstruction", doc: active }) : undefined,
    "ai.inlineSuggest": active && host?.has("ai") ? () => void inlineSuggest(active) : undefined,
    "ai.allowInline": host?.has("ai") && !aiState?.inlineAllowed ? () => void allowInline() : undefined,
    "ai.stopInline": host?.has("ai") && aiState?.inlineAllowed ? () => void host.aiStopInline().catch((e) => fail("AI", e)) : undefined,
    "ai.allowDebuggerSharing": host?.has("ai") && !aiState?.debuggerShared ? () => void allowDebugger() : undefined,
    "ai.stopDebuggerSharing": host?.has("ai") && aiState?.debuggerShared ? () => void host.aiStopDebugger().catch((e) => fail("AI", e)) : undefined,
    ...Object.fromEntries(
      Object.entries(AI_REQUESTS).map(([id, command]) => [id, host?.has("ai") ? () => void aiRequest(command) : undefined]),
    ),
    "extensions.manage": host?.has("extensions") ? () => setExtensionsOpen(true) : undefined,
    "workspace.addFolder": workspace && host?.has("workspaceRoots") ? () => void changeRoots("add", (h) => h.addFolder()) : undefined,
    "workspace.openFile": host?.has("workspaceRoots") ? () => void changeRoots("open", (h) => h.openWorkspaceFile(false)) : undefined,
    "workspace.saveAs": workspace && host?.has("workspaceRoots") ? () => void changeRoots("save", (h) => h.saveWorkspaceFile()) : undefined,
    "workspace.trust": workspace && !workspace.trusted ? () => void setPermission("trust", true) : undefined,
    "workspace.restrict": workspace?.trusted ? () => void setPermission("trust", false) : undefined,
    "workspace.allowSharing": workspace && !workspace.sharing ? () => void setPermission("sharing", true) : undefined,
    "workspace.denySharing": workspace?.sharing ? () => void setPermission("sharing", false) : undefined,
  };

  // The debug state: read on each debugChanged, drawn by the Debug view and
  // the editors; a new stop shows its line.
  useEffect(() => {
    if (!host?.has("debugger") || !workspace) return;
    let current = true;
    host.debugState().then((state) => {
      if (!current) return;
      debugStateRef.current = state;
      setDebugState(state);
      for (const t of tabsRef.current) debugEvents.emit(t.doc);
      const key = stopKey(state);
      const position = state.session?.position;
      if (key && key !== lastStop.current && position) void reveal(position.path, position.line - 1, 0);
      lastStop.current = key;
    }, () => undefined);
    return () => {
      current = false;
    };
    // reveal reads current tabs through refs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [host, workspace, debugTick]);

  // ---- AI -----------------------------------------------------------------

  // The AI state: read on each aiChanged (it never holds provider settings).
  useEffect(() => {
    if (!host?.has("ai")) return;
    let current = true;
    host.aiState().then((state) => current && setAiState(state), () => undefined);
    return () => {
      current = false;
    };
  }, [host, workspace, aiTick]);

  function showAi(tab: "chat" | "agent") {
    const shown = viewShown("ai") && aiTab === tab;
    setAiTab(tab);
    changeLayout(shown ? hideView(layout, "ai") : showView(layout, "ai"));
  }

  /** Lets the core see the active editor's edits and selection first. */
  async function aiDocument(): Promise<string | null> {
    const doc = activeRef.current;
    const handle = doc ? handles.get(doc) : undefined;
    if (handle) await handle.sync.settled();
    return doc;
  }

  /** A prepared request: its preview arrives with the state; debugger
   * requests may need the native consent first, then run again. */
  async function aiStarted(start: AiStart, again?: () => Promise<AiStart>) {
    setAiTick((t) => t + 1);
    const next = nextAfterStart(start);
    if ("refused" in next) say("warning", next.refused);
    else if ("consent" in next && again && host && (await host.aiAllowDebugger())) await aiStarted(await again());
  }

  async function aiRequest(command: WireAiCommand) {
    if (!host) return;
    try {
      const doc = await aiDocument();
      const run = () => host.aiCommand(command, doc);
      await aiStarted(await run(), run);
    } catch (e) {
      fail("AI", e);
    }
  }

  async function editSelection(doc: string, instruction: string) {
    setPrompt(null);
    if (!host) return;
    try {
      await aiDocument();
      await aiStarted(await host.aiEditSelection(instruction, doc));
    } catch (e) {
      fail("AI", e);
    }
  }

  async function allowInline() {
    try {
      if (host && (await host.aiAllowInline())) say("info", "Inline suggestions are allowed in this folder");
    } catch (e) {
      fail("AI", e);
    }
  }

  async function inlineSuggest(doc: string) {
    if (!host) return;
    try {
      await aiDocument();
      let reply = await host.aiInlineRequest(doc);
      if (reply.kind === "needsOptIn" && (await host.aiAllowInline())) reply = await host.aiInlineRequest(doc);
      if (reply.kind === "refused") say("info", reply.message);
    } catch (e) {
      fail("AI", e);
    }
    // A native dialog took the focus: Tab and Escape answer the suggestion.
    handles.get(doc)?.view.focus();
  }

  async function allowDebugger() {
    try {
      await host?.aiAllowDebugger();
    } catch (e) {
      fail("AI", e);
    }
  }

  async function sendPreview(id: string) {
    try {
      await host?.aiSend(id);
    } catch (e) {
      fail("AI", e);
    }
    setAiTick((t) => t + 1);
  }

  function showDebug(visible = true) {
    changeLayout(visible ? showView(layout, "debug") : hideView(layout, "debug"));
  }

  async function startDebugging(target?: WireTargetOption) {
    if (!host) return;
    showDebug();
    try {
      const list = target ? [] : await host.debugTargets(active);
      const chosen = target ?? list[debugTarget] ?? list[0];
      if (!chosen) {
        say("info", "Nothing to debug: open a Python file, or build a program first");
        return;
      }
      await registry.settled(FLUSH_TIMEOUT_MS);
      await host.debugStart(chosen.target);
    } catch (err) {
      fail("Could not start debugging", err);
    }
  }

  function debugAction(action: WireDebugAction) {
    return () => void host?.debugAction(action).catch((err) => fail("Debugger", err));
  }

  async function toggleBreakpointAtCaret() {
    const handle = editor.current;
    if (!host || !active || !handle) return;
    await handle.sync.settled();
    const { state } = handle.view;
    const line = state.doc.lineAt(state.selection.main.head).number;
    try {
      await host.toggleBreakpoint(active, line);
    } catch (err) {
      fail("Could not set the breakpoint", err);
    }
  }

  function showTasks(visible = true) {
    changeLayout(visible ? showView(layout, "tasks") : hideView(layout, "tasks"));
  }

  async function runTaskAction(action: "build" | "test") {
    if (!host) return;
    try {
      // Tasks come from project discovery: let a first discovery finish
      // (woken by tasksChanged, at most 10 s; listening before asking so
      // a change between the answer and the wait is not missed).
      const deadline = performance.now() + 10_000;
      for (;;) {
        let off = () => {};
        const changed = new Promise<void>((r) => (off = tasksEvents.on(TASKS, r)));
        const remaining = deadline - performance.now();
        if ((await host.taskList()).discovery.state !== "discovering" || remaining <= 0) {
          off();
          break;
        }
        let timer: ReturnType<typeof setTimeout> | undefined;
        await Promise.race([changed, new Promise<void>((r) => (timer = setTimeout(r, remaining)))]);
        clearTimeout(timer);
        off();
      }
      setTaskRun(await host.runTaskAction(action, active));
      showTasks();
    } catch (err) {
      fail(`Could not run the ${action} task`, err);
      showTasks();
    }
  }

  async function newTerminal() {
    if (!host) return;
    changeLayout(showView(layout, "terminal"));
    try {
      setTerminal((await host.openTerminal(24, 80)).id);
      // The panel fits it to its size and takes the keyboard.
      setTimeout(() => document.querySelector<HTMLTextAreaElement>(".terminal-input")?.focus(), 50);
    } catch (err) {
      fail("Could not open a terminal", err);
    }
  }

  async function editTask(task: string | null) {
    if (!host) return;
    showTasks();
    try {
      setTaskEditor(task ? await host.taskDraft(task) : NEW_COMMAND);
    } catch (err) {
      fail("Could not open the task", err);
    }
  }

  async function pickTask() {
    if (!host) return;
    try {
      const list = await host.taskList();
      if (list.tasks.length === 0) {
        say("info", list.discovery.state === "discovering" ? "Still finding projects; try again in a moment" : "No tasks yet");
        showTasks();
        return;
      }
      setTaskPicker(list.tasks.map((t) => localCommand(t.id, `${t.label} (${t.action})`, "Tasks")));
    } catch (err) {
      fail("Could not list tasks", err);
    }
  }

  function showAppearance(a: Appearance) {
    applyAppearance(a);
    setAppearance(a);
  }

  async function chooseTheme(id: string | null) {
    if (!host || !id) return;
    try {
      // Every window repaints on appearanceChanged.
      showAppearance(await host.setTheme(id));
    } catch (err) {
      fail("Could not change the theme", err);
    }
  }

  function openSearch() {
    const view = editor.current?.view;
    const sel = view?.state.selection.main;
    const picked = view && sel && !sel.empty && sel.to - sel.from <= 200 ? view.state.sliceDoc(sel.from, sel.to) : "";
    changeLayout(showView(layout, "search"));
    setSearchFocus((f) => ({ key: f.key + 1, initial: picked.includes("\n") ? "" : picked }));
  }

  /** "12" or "12:5" (one-based line and column). */
  function goToLine(text: string) {
    const handle = editor.current;
    const m = /^\s*(\d+)\s*(?::\s*(\d+))?\s*$/.exec(text);
    if (!handle || !m) return;
    setPrompt(null);
    revealIn(handle, Math.max(Number(m[1]) - 1, 0), Math.max(Number(m[2] ?? 1) - 1, 0), true);
  }

  function toggleSplit(doc: string) {
    setSplits((s) => {
      const next = new Set(s);
      if (!next.delete(doc)) next.add(doc);
      return next;
    });
  }

  /** Show a version control comparison of `path` (the core reads both
   * sides and computes the changes; `vcsDiffChanged` says when). */
  async function openComparison(path: string, left: WireDiffSide, right: WireDiffSide, title: string) {
    if (!host) return;
    try {
      const old = comparisonRef.current;
      if (old) void host.vcsCloseComparison(old.id).catch(() => undefined);
      comparisonRef.current = null;
      const id = await host.vcsCompare(path, left, right);
      await showComparison(id, title);
    } catch (err) {
      fail("Could not compare", err);
    }
  }

  /** Show a comparison the core already started. */
  async function showComparison(id: string, title: string) {
    const old = comparisonRef.current;
    if (old && old.id !== id && host) void host.vcsCloseComparison(old.id).catch(() => undefined);
    comparisonRef.current = { id, title };
    await loadComparison(id);
  }

  /** Turn a document's line annotations on or off. */
  async function toggleAnnotations(doc: string) {
    if (!host) return;
    try {
      const on = (await host.vcsAnnotation(doc)).state === "off";
      await host.vcsAnnotate(doc, on);
      annotationEvents.emit(doc);
    } catch (err) {
      fail("Could not annotate", err);
    }
  }

  async function loadComparison(id: string) {
    if (!host) return;
    try {
      const c = await host.vcsComparison(id);
      const open = comparisonRef.current;
      if (open?.id !== id) return;
      if (c.state === "ready") setDiff({ kind: "vcs", title: open.title, comparison: c });
      else if (c.state === "failed") {
        comparisonRef.current = null;
        fail("Could not compare", c.message);
      }
    } catch (err) {
      fail("Could not compare", err);
    }
  }

  comparisonReload.current = (id) => void loadComparison(id);

  mergeReload.current = () => {
    const path = mergePathRef.current;
    if (!host || !path) return;
    host
      .vcsMerge(path)
      .then((m) => {
        if (mergePathRef.current !== path) return;
        if (m.state === "off") {
          // The core ended the session (the file was marked resolved).
          mergePathRef.current = null;
          setMergePath(null);
          setMerge(null);
        } else setMerge(m);
      })
      .catch((err: unknown) => fail("Could not read the conflict", err));
  };

  async function openMerge(path: string) {
    if (!host) return;
    try {
      await open(path);
      await host.vcsOpenMerge(path);
      setMergePath(path);
      mergePathRef.current = path;
      setMerge({ state: "loading" });
      mergeReload.current();
    } catch (err) {
      fail("Could not open the merge editor", err);
    }
  }

  function closeMerge() {
    const path = mergePathRef.current;
    setMergePath(null);
    setMerge(null);
    if (host && path) void host.vcsCloseMerge(path).catch((err: unknown) => fail("Could not close the merge editor", err));
    editor.current?.view.focus();
  }

  function stepConflict(dir: 1 | -1) {
    if (merge?.state !== "ready" || !mergePath) return;
    const i = stepBlock(merge.blocks, caret[0] - 1, dir);
    const b = i === null ? undefined : merge.blocks[i];
    if (b) void reveal(mergePath, b.lines[0], 0);
  }

  function closeDiff() {
    const open = comparisonRef.current;
    comparisonRef.current = null;
    if (open && host) void host.vcsCloseComparison(open.id).catch(() => undefined);
    setDiff(null);
    editor.current?.view.focus();
  }

  /** The provider's first comparison for a file (Git: unstaged changes). */
  async function openChanges(path: string) {
    if (!host) return;
    try {
      const offer = await host.vcsFileOffer(path);
      const first = offer?.comparisons[0];
      if (!offer || !first) {
        say("info", "No version control comparison for this file");
        return;
      }
      await openComparison(path, first.left, first.right, `${path}: ${first.label}`);
    } catch (err) {
      fail("Could not compare", err);
    }
  }

  async function applyChange(path: string, action: WireChangeAction, selection: WireSelection | null) {
    if (!host) return;
    try {
      await host.vcsApplyChange(path, action.id, selection ? (comparisonRef.current?.id ?? null) : null, selection);
    } catch (err) {
      fail(`Could not ${action.label.toLowerCase()}`, err);
    }
  }

  async function compareWithSaved(doc: string) {
    if (!host) return;
    const tab = tabs.find((t) => t.doc === doc);
    try {
      await handles.get(doc)?.sync.settled();
      // The core computes the changes (NF-028: no second diff in the page);
      // a file it can't compare is shown as the two texts side by side.
      if (tab?.path) {
        const started = await host.vcsCompare(tab.path, { kind: "disk" }, { kind: "buffer" }).catch(() => null);
        if (started !== null) {
          await showComparison(started, `${tab.path}: saved ↔ editor`);
          return;
        }
      }
      const reply = await host.compareWithDisk(doc);
      setDiff({ title: `${tab?.path ?? "Document"}: compare with saved`, disk: reply.disk, buffer: reply.buffer });
    } catch (err) {
      fail("Could not compare with the file", err);
    }
  }

  /** A local history copy beside the editor: the core's hunks (NF-028),
   * or the two texts when the core can't compare them. */
  async function compareWithCopy(entry: WireHistoryEntry, text: string) {
    const path = tabs.find((t) => t.doc === active)?.path;
    if (host && path && active) {
      await handles.get(active)?.sync.settled();
      const started = await host.vcsCompare(path, { kind: "localCopy", id: entry.id }, { kind: "buffer" }).catch(() => null);
      if (started !== null) {
        await showComparison(started, `${path}: copy “${entry.label}” ↔ editor`).catch((err: unknown) => fail("Could not compare", err));
        return;
      }
    }
    setDiff({
      title: `${path ?? "File"}: compare with ${entry.label}`,
      disk: text,
      buffer: editor.current?.view.state.doc.toString() ?? "",
      labels: [`copy “${entry.label}”`, "this editor"],
    });
  }

  function semanticCommand(
    kind: "completion" | "signatureHelp" | "definition" | "references" | "codeActions" | "implementations",
  ) {
    // The view may mount after this list is built: look it up when run.
    return active && host?.has("semantics") ? () => editor.current?.semantic?.request({ kind }) : undefined;
  }

  function actionsCommand(scope: WireActionScope) {
    return active && host?.has("semantics") ? () => editor.current?.semantic?.request({ kind: "actions", scope }) : undefined;
  }

  function hierarchyCommand(of: WireHierarchy) {
    return active && host?.has("semantics") ? () => editor.current?.semantic?.request({ kind: "hierarchy", of }) : undefined;
  }

  function openFind(replace: boolean) {
    const view = editor.current?.view;
    const sel = view?.state.selection.main;
    const picked = view && sel && !sel.empty && sel.to - sel.from <= 200 ? view.state.sliceDoc(sel.from, sel.to) : "";
    const initial = picked.includes("\n") ? "" : picked;
    // An open bar keeps what was typed unless the selection gives new text.
    setFind((f) => (f && !initial ? { ...f, replace } : { replace, initial, key: (f?.key ?? 0) + 1 }));
  }

  const keyMenuAt = useRef(0);
  /** Where a command is invoked from, as far as the page can tell. */
  const sceneOf = (from: Partial<CommandScene> = {}): CommandScene => {
    const sel = editor.current?.view?.state.selection.main;
    return {
      workspace: workspace !== null,
      editor: active !== null,
      selection: active !== null && !!sel && !sel.empty,
      explorerFile: false,
      explorerFolder: false,
      ...from,
    };
  };

  // One path for every surface: palette, keys, toolbar and context menus.
  const runCommand = async (id: string, from: Partial<CommandScene> = {}) => {
    const own = workbenchCommands[id];
    if (own) return own();
    const info = commands.find((c) => c.id === id);
    if (!host || !info?.core) return;
    const scene = sceneOf(from);
    if (!enabledIn(info, scene)) {
      say("info", `${info.title} is not available here`);
      return;
    }
    // The core acts on its own copy: let it see every edit first.
    await editor.current?.sync.settled();
    try {
      await host.executeCommand(id, active, invocationOf(scene));
    } catch (err) {
      fail(info.title, err);
    }
  };

  /** Menu items for registry commands an extension placed on `menu`
   * (built-in ones already have their own items there). */
  const contributedItems = (menu: WireMenu, from: Partial<CommandScene> = {}): MenuItem[] => {
    const scene = sceneOf(from);
    return listedIn(available, menu)
      .filter((c) => c.extension !== null)
      .map((c) => ({ label: c.title, run: () => void runCommand(c.id, from), disabled: !enabledIn(c, scene) }));
  };
  const runRef = useRef(runCommand);
  runRef.current = runCommand;

  const available = useMemo(
    () => commands.filter((c) => c.core || workbenchCommands[c.id]),
    // workbenchCommands changes with the state it depends on.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [commands, active, tabs.length, workspace, appearance, debugState, merge?.state, language],
  );
  const availableRef = useRef(available);
  availableRef.current = available;

  // Shortcuts from the registry. Editing commands stay with the editor
  // (it handles them in its own keymap); text fields keep their keys,
  // except for opening the palette.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const command = availableRef.current.find((c) => c.chord && matches(c.chord, e));
      // Find and replace open the find bar; other editing commands stay
      // with the editor's own keymap.
      if (!command || (command.id.startsWith("edit.") && command.id !== "edit.find" && command.id !== "edit.replace")) return;
      const target = e.target as HTMLElement | null;
      const typing = target?.tagName === "INPUT" || target?.tagName === "TEXTAREA";
      const findKeys = (command.id === "edit.find" || command.id === "edit.replace") && !!target?.closest(".find-bar");
      if (typing && command.id !== "view.commandPalette" && !findKeys) return;
      e.preventDefault();
      e.stopPropagation();
      void runRef.current(command.id);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  // ---- perf hooks ---------------------------------------------------------

  // `--perf-cycles`: mount documents in the real editor and wait until the
  // view is ready, and later until it has been unmounted.
  const mounted = useRef<{ doc: string; done: () => void } | null>(null);
  const editorMount = () => ({
    show: (doc: OpenedDocument) =>
      new Promise<void>((resolve) => {
        mounted.current = { doc: doc.doc, done: resolve };
        showDoc(doc);
      }),
    hide: async () => {
      await editor.current?.sync.settled();
      // The same clean-up as closing a tab (H08: the cycle used to skip it).
      for (const t of tabsRef.current) dropTab(t.doc);
      handles.clear();
      setTabs([]);
      setActive(null);
      // Two frames: React commits the unmount (destroying the view) first.
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    },
    lifecycle: editorLifecycle,
  });

  // `--perf-workload` (task 013): the workbench as the workloads drive it.
  const showDocRef = useRef(showDoc);
  showDocRef.current = showDoc;
  const closeTabRef = useRef(closeTab);
  closeTabRef.current = closeTab;
  const switchWorkspaceRef = useRef(switchWorkspace);
  switchWorkspaceRef.current = switchWorkspace;
  const workspaceRef = useRef(workspace);
  workspaceRef.current = workspace;
  const workloadDriver = (h: Host) => ({
    host: h,
    open: async (path: string) => {
      const doc = await h.open(path);
      showDocRef.current(doc);
      const end = performance.now() + 120_000;
      while (!handles.has(doc.doc) || activeRef.current !== doc.doc) {
        if (performance.now() > end) throw new Error(`editor for ${path} never mounted`);
        await new Promise((r) => setTimeout(r, 2));
      }
      return handles.get(doc.doc)!;
    },
    command: async (id: string) => {
      // Commands become available as the workbench state arrives.
      const end = performance.now() + 30_000;
      while (!availableRef.current.some((c) => c.id === id)) {
        if (performance.now() > end) throw new Error(`command ${id} never became available`);
        await new Promise((r) => setTimeout(r, 10));
      }
      await runRef.current(id);
    },
    active: () => editor.current,
    toggleSplit,
    splitView: (doc: string) => {
      const slot = [...document.querySelectorAll(".editor-slot.split")].find((el) => !(el as HTMLElement).hidden);
      const views = slot ? [...slot.querySelectorAll(".cm-editor")] : [];
      const follower = views[1] as HTMLElement | undefined;
      const view = follower ? EditorView.findFromDOM(follower) : null;
      return view && handles.get(doc)?.view !== view ? view : null;
    },
    closeActive: async () => {
      const doc = activeRef.current;
      if (doc) await closeTabRef.current(doc, true);
    },
    activate: (doc: string) => setActive(doc),
    openRecent: (index: number) => switchWorkspaceRef.current(true, index),
    workspaceName: () => workspaceRef.current?.name ?? null,
  });

  const firstReady = useRef(true);
  const onReady = (handle: EditorHandle) => {
    handles.set(handle.sync.doc, handle);
    const want = pendingReveal.current;
    if (want && tabsRef.current.find((t) => t.doc === handle.sync.doc)?.path === want.path) {
      pendingReveal.current = null;
      revealIn(handle, want.line, want.character, want.codePoints);
    }
    const waiting = mounted.current;
    if (waiting && waiting.doc === handle.sync.doc) {
      mounted.current = null;
      // Scroll to the end so the viewport, gutter and spans really render.
      handle.view.dispatch({ effects: EditorView.scrollIntoView(handle.view.state.doc.length) });
      requestAnimationFrame(() => requestAnimationFrame(() => waiting.done()));
      return;
    }
    const h = hostRef.current;
    if (!h || !firstReady.current) return;
    firstReady.current = false;
    const typing = h.hello.perfTyping;
    if (typing) void import("../perf/typing").then(({ runPerfTyping }) => runPerfTyping(h, handle, typing));
    else markReady(h);
  };

  const observerFor = (doc: string): SyncObserver => {
    let o = observers.get(doc);
    if (!o) {
      o = syncObserver(doc, setDocUi, say);
      observers.set(doc, o);
    }
    return o;
  };

  // What every editor slot needs besides its own props (H03): read on the
  // slot's render, so a slot re-renders only when its own props change.
  const slotEnv = useRef<SlotEnv>(null!);
  slotEnv.current = {
    observerFor,
    onCaret: (doc, line, col) => activeRef.current === doc && setCaret([line, col]),
    onReady,
    registry,
    typingSettings,
    displaySettings,
    say,
    semanticEvents,
    breakpointEvents,
    debugEvents,
    changeEvents,
    annotationEvents,
    showRevision: (repository, revision) => setHistoryRequest({ repository, path: null, isDir: true, focus: { repository, revision } }),
    inlineEvents,
    debugMarks: (d) => debugMarks(debugStateRef.current, d),
    leader: (doc) => handles.get(doc),
  };

  // ---- render -------------------------------------------------------------

  // The active document's language server state, for the status bar.
  // Cached per document until its languageChanged (H06): switching tabs
  // asks nothing when the status is known.
  useEffect(() => {
    if (!host || !active) return;
    const known = languageCache.get(active);
    if (known) {
      setLanguage({ doc: active, status: known });
      return;
    }
    let live = true;
    const epoch = languageEpoch.get(active) ?? 0;
    host
      .languageStatus(active)
      .then((status) => {
        if ((languageEpoch.get(active) ?? 0) === epoch) languageCache.set(active, status);
        if (live) setLanguage({ doc: active, status });
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [host, active, languageTick]);

  // `blank-input` (H08): an empty page with one focused text field, to
  // separate WebKit's own caret from the editor's cursor at idle.
  // Focus restore: collapsing the dock that held the focus returns it to
  // the editor instead of leaving it on the page body.
  const docksShown = `${dockVisible(layout, "left")}${dockVisible(layout, "right")}${dockVisible(layout, "bottom")}`;
  useEffect(() => {
    const el = document.activeElement;
    if (!el || el === document.body) editor.current?.view.focus();
  }, [docksShown]);
  if (host?.hello.diag.includes("blank-input")) return <textarea autoFocus aria-label="probe" />;
  if (host?.hello.diag.includes("blank")) return <div />;
  const diagCss = [
    host?.hello.diag.includes("no-scrollbar") && ".cm-scroller{scrollbar-width:none}.cm-scroller::-webkit-scrollbar{display:none}",
    host?.hello.diag.includes("no-overflow") && ".cm-scroller{overflow:hidden!important}",
  ].filter(Boolean).join("");
  const tab = tabs.find((t) => t.doc === active) ?? null;
  const shown = ui(active);
  const isDirty = (doc: string) => (ui(doc).core?.dirty ?? false) || ui(doc).status.kind === "pending";
  const dirty = active ? isDirty(active) : false;
  const showMerge = mergePath !== null && merge !== null && tabs.some((t) => t.doc === active && t.path === mergePath);
  const conflict = shown.conflict;
  const diskState = active ? disk[active] : undefined;
  const badge = language && language.doc === active ? languageBadge(language.status) : null;
  const schema = language && language.doc === active ? schemaBadge(language.status) : null;
  const generated = language && language.doc === active ? generatedBadge(language.status) : null;
  const editing = language && language.doc === active ? editingBadge(language.status) : null;
  indentUnit.current = language && language.doc === active ? language.status.editing.indentUnit : undefined;
  const tabMenu = (doc: OpenedDocument): MenuItem[] => [
    { label: "Close", run: () => void closeTab(doc.doc, false) },
    {
      label: "Close Others",
      run: () => tabs.filter((t) => t.doc !== doc.doc && !pinned.has(t.doc)).forEach((t) => void closeTab(t.doc, false)),
      disabled: tabs.length < 2,
    },
    { label: pinned.has(doc.doc) ? "Unpin" : "Pin", run: () => togglePin(doc.doc) },
    { label: "Copy Path", run: () => void navigator.clipboard.writeText(doc.path) },
    ...(doc.doc === active ? contributedItems("tabContext") : []),
  ];
  const fileOps = host?.has("fileOps") ?? false;
  const transactions = host?.has("fileTransactions") ?? false;
  const entryMenu = (entry: WireEntry | null): MenuItem[] => {
    const dir = entry === null ? "" : entry.folder ? entry.path : parentOf(entry.path);
    const roots = host?.has("workspaceRoots") ?? false;
    const addFolder: MenuItem = { label: "Add Folder to Workspace…", run: () => void changeRoots("add", (h) => h.addFolder()), disabled: !roots };
    if (entry === null && isMultiRoot(workspace)) {
      // The workspace itself has no files of its own.
      return [addFolder, { label: "Save Workspace As…", run: () => void changeRoots("save", (h) => h.saveWorkspaceFile()), disabled: !roots }];
    }
    const root = entry && isRootRow(workspace, entry.path) ? rootOfPath(workspace, entry.path) : null;
    if (root && workspace) {
      return [
        { label: "New File…", run: () => setPrompt({ kind: "create", dir, folder: false }), disabled: !fileOps },
        { label: "New Folder…", run: () => setPrompt({ kind: "create", dir, folder: true }), disabled: !fileOps },
        ...rootMenu(workspace, root, {
          remove: (r) => void changeRoots("remove", (h) => h.removeFolder(r.id)),
          move: (r, index) => void changeRoots("move", (h) => h.moveFolder(r.id, index)),
          setPermission: (r, permission, granted) => void setRootPermission(r, permission, granted),
        }),
      ];
    }
    const items: MenuItem[] = [];
    if (entry && !entry.folder) items.push({ label: "Open", run: () => void open(entry.path) });
    items.push(
      { label: "New File…", run: () => setPrompt({ kind: "create", dir, folder: false }), disabled: !fileOps },
      { label: "New Folder…", run: () => setPrompt({ kind: "create", dir, folder: true }), disabled: !fileOps },
    );
    if (entry) {
      items.push(
        { label: "Rename…", run: () => setPrompt({ kind: "rename", path: entry.path, name: entry.name }), disabled: !fileOps },
        { label: "Duplicate", run: () => void fileOp((h) => h.fileOperation(`Duplicate ${entry.name}`, [{ kind: "duplicate", path: entry.path }])), disabled: !transactions },
        { label: "Move To…", run: () => setPrompt({ kind: "moveTo", path: entry.path, copy: false }), disabled: !transactions },
        { label: "Copy To…", run: () => setPrompt({ kind: "moveTo", path: entry.path, copy: true }), disabled: !transactions },
        { label: "Delete…", run: () => setPrompt({ kind: "delete", path: entry.path, unsaved: null }), disabled: !fileOps },
        { label: "Copy Path", run: () => void navigator.clipboard.writeText(entry.path) },
      );
      if (!entry.folder && host?.has("versionControlDiff") && owningRepository(vcs, entry.path)?.capabilities.includes("content")) {
        items.push(
          { label: "Open Changes", run: () => void openChanges(entry.path) },
          { label: "Compare with Revision…", run: () => setPrompt({ kind: "compareRevision", path: entry.path }) },
        );
      }
      if (host?.has("versionControlOperations")) {
        items.push({ label: "Version Control…", run: () => setOperationsFor(entry.path) });
      }
      if (!entry.folder && entry.vcs?.change === "conflicted" && host?.has("versionControlMerge")) {
        items.push({ label: "Open in Merge Editor", run: () => void openMerge(entry.path) });
      }
      if (host?.has("versionControlHistory") && owningRepository(vcs, entry.path)?.capabilities.includes("history")) {
        items.push({ label: "Show History", run: () => setHistoryRequest({ repository: null, path: entry.path, isDir: entry.folder }) });
      }
      if (host?.has("versionControl") && canIgnore(vcs, entry.path)) {
        items.push(
          { label: "Why Is This Ignored?", run: () => void whyIgnored(entry.path) },
          { label: "Ignore in Version Control", run: () => void host.vcsIgnore(entry.path).catch((err: unknown) => fail("Could not ignore it", err)), disabled: entry.ignored },
        );
      }
    }
    if (entry === null) items.push(addFolder);
    if (entry) items.push(...contributedItems("explorerContext", { explorerFile: !entry.folder, explorerFolder: entry.folder }));
    return items;
  };

  /** Say which rule decides whether an entry is ignored, and open it. */
  const whyIgnored = async (path: string) => {
    if (!host) return;
    try {
      const why = await host.vcsExplainIgnore(path);
      say("info", explainIgnore(path, why));
      if (why?.source) void reveal(why.source, Math.max(0, why.line - 1), 0, true);
    } catch (err) {
      fail("Could not explain it", err);
    }
  };

  /** Create, rename or delete in the explorer. The core checks names and
   * paths; edits are settled first so its unsaved check sees them. */
  const fileOp = async (run: (h: Host) => Promise<FileOpReply>, onUnsaved?: (name: string) => void) => {
    if (!host) return;
    if (!(await registry.settled(FLUSH_TIMEOUT_MS))) {
      say("error", "Some edits are not confirmed by the core yet; try again shortly.");
      return;
    }
    try {
      const reply = await run(host);
      if (reply.status === "unsaved" && onUnsaved) onUnsaved(reply.name);
      else setPrompt(null);
    } catch (err) {
      fail("File operation failed", err);
    }
  };
  // ---- views and docks ------------------------------------------------------

  /** A view's contents, wherever it is docked. Only the view a dock shows is
   * rendered: a hidden view draws nothing and subscribes to nothing. */
  const renderView = (id: string): React.ReactNode => {
    const contributed = viewDef(id);
    if (contributed?.kind && contributed.kind !== "builtIn") {
      return host ? <DeclarativeView source={host} view={contributed} tick={viewDataTicks[id]} run={(command) => void runCommand(command)} fail={fail} /> : null;
    }
    if (id === "outline") return <OutlineView handle={editor.current} caret={caret} />;
    if (id === "toolchains" && host) {
      return <ToolchainsView source={host} tick={toolchainsTick} managedTick={managedTick} fail={fail} />;
    }
    if (id === "preview" && host) {
      return <MarkdownPreview source={host} doc={active} handle={editor.current} caret={caret} fail={fail} say={say} />;
    }
    if (id === "explorer" || id === "search" || id === "debug" || id === "history" || id === "ai") {
      return (
host && id === "ai" && host.has("ai") ? (
          <AiPanel
            source={host}
            state={aiState}
            tab={aiTab}
            setTab={setAiTab}
            active={aiDocument}
            started={(start) => void aiStarted(start)}
            fail={fail}
          />
        ) : host && workspace && id === "debug" && host.has("debugger") ? (
          <DebugPanel
            source={host}
            state={debugState}
            tick={debugTick}
            doc={active}
            target={debugTarget}
            selectTarget={setDebugTarget}
            start={(t) => void startDebugging(t)}
            fail={fail}
          />
        ) : host && workspace && id === "history" && host.has("localHistory") ? (
          <HistoryPanel
            source={host}
            tick={historyTick}
            path={tab?.path ?? null}
            compare={(entry, text) => void compareWithCopy(entry, text)}
            fail={fail}
          />
        ) : host && workspace && id === "search" && host.has("searchFiles") ? (
          <SearchView
            source={host}
            tick={searchTick}
            reveal={(path, line, column) => void reveal(path, line, column, true)}
            focusKey={searchFocus.key}
            initial={searchFocus.initial}
          />
        ) : host && workspace ? (
          <Explorer
            source={host}
            name={workspaceTitle(workspace)}
            badge={(path) => {
              const root = isRootRow(workspace, path) ? rootOfPath(workspace, path) : null;
              return root ? rootBadge(root) : "";
            }}
            tick={explorerTick}
            active={tab?.path ?? null}
            open={(path) => void open(path)}
            menu={(e, entry) => setMenu(menuAt(e, entryMenu(entry)))}
          />
        ) : (
          <h2>No folder</h2>
        )
    );
    }
    return (
id === "problems" ? (
                  <ProblemsView
                    problems={problems}
                    tools={toolIssues}
                    toolActions={toolActions}
                    trusted={!!workspace?.trusted}
                    reveal={(path, line, ch) => void reveal(path, line, ch)}
                    menu={(e, path, p) => {
                      if (!host) return;
                      const items = inspectionChoices(p, path).map((c) => ({
                        label: c.label,
                        run: () => void host.inspection(c.action).catch((err: unknown) => fail("Could not change the inspection", err)),
                      }));
                      if (items.length) setMenu(menuAt(e, items));
                    }}
                  />
                ) : id === "tasks" && host && workspace ? (
                  <TasksPanel source={host} tick={tasksTick} run={taskRun} selectRun={setTaskRun} task={taskSelected} selectTask={setTaskSelected} edit={(t) => void editTask(t)} fail={fail} />
                ) : id === "terminal" && host && workspace ? (
                  <TerminalPanel source={host} listTick={terminalsTick} screenTicks={terminalTicks} active={terminal} setActive={setTerminal} fail={fail} />
                ) : id === "locations" ? (
                  <LocationsView list={locations} open={(index) => void host?.locationAction({ kind: "open", index })} />
                ) : output.length === 0 ? (
                  <p className="muted">No messages.</p>
                ) : (
                  <ol className="output">
                    {output.map((n, i) => (
                      <li key={i} className={n.level}>
                        <time>{new Date(n.at).toLocaleTimeString()}</time> {n.text}
                      </li>
                    ))}
                  </ol>
                )
    );
  };

  const viewMenu = (e: React.MouseEvent | React.KeyboardEvent, id: string) => {
    const dock = dockOfView(id);
    const items = (["left", "right", "bottom"] as const)
      .filter((d) => d !== dock)
      .map((d) => ({ label: `Move to ${DOCK_NAMES[d]}`, run: () => changeLayout(moveView(layout, id, d)) }));
    items.push(
      { label: "Move Up", run: () => changeLayout(reorderView(layout, id, -1, viewAvailable)) },
      { label: "Move Down", run: () => changeLayout(reorderView(layout, id, 1, viewAvailable)) },
      { label: "Hide", run: () => changeLayout(hideView(layout, id)) },
    );
    setMenu(menuAt(e, items));
  };
  const dockOfView = (id: string): Dock => (viewsIn(layout, "right", viewAvailable).some((v) => v.id === id) ? "right" : viewsIn(layout, "bottom", viewAvailable).some((v) => v.id === id) ? "bottom" : "left");

  const rail = (dock: "left" | "right") => (
    <nav className={dock === "left" ? "activitybar" : "activitybar right"} aria-label={dock === "left" ? "Views" : "Right views"} hidden={layout.zen}>
      {viewsIn(layout, dock, viewAvailable).map((v) => (
        <button
          key={v.id}
          type="button"
          aria-label={v.title}
          title={v.title}
          aria-pressed={viewShown(v.id)}
          onClick={() => (v.id === "debug" && !viewShown("debug") ? showDebug() : changeLayout(toggleView(layout, v.id, viewAvailable)))}
          onContextMenu={(e) => {
            e.preventDefault();
            viewMenu(e, v.id);
          }}
          onKeyDown={(e) => {
            if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
              e.preventDefault();
              viewMenu(e, v.id);
            }
          }}
        >
          {VIEW_ICONS[v.id] ?? <span className="view-letter" aria-hidden="true">{v.title.slice(0, 1)}</span>}
        </button>
      ))}
    </nav>
  );

  const leftView = activeIn(layout, "left", viewAvailable);
  const rightView = activeIn(layout, "right", viewAvailable);
  const leftShown = dockVisible(layout, "left") && leftView !== null;
  const rightShown = dockVisible(layout, "right") && rightView !== null;
  const panelShown = dockVisible(layout, "bottom") && panelTab !== null;
  const hasRightRail = !layout.zen && viewsIn(layout, "right", viewAvailable).length > 0;

  const style = {
    gridTemplateColumns: `${layout.zen ? 0 : 44}px ${leftShown ? layout.sidebarWidth : 0}px ${leftShown ? 4 : 0}px minmax(0, 1fr) ${rightShown ? 4 : 0}px ${rightShown ? layout.rightWidth : 0}px ${hasRightRail ? 44 : 0}px`,
    "--panel-height": `${panelShown ? layout.panelHeight : 0}px`,
  } as React.CSSProperties;

  return (
    <div className={layout.zen ? "workbench zen" : "workbench"} style={style}>
      {diagCss && <style>{diagCss}</style>}
      <header className="toolbar" role="toolbar" aria-label="Workbench">
        <span className="title">{workspace?.name ?? "Sorite"}</span>
        <button type="button" onClick={() => void switchWorkspace(false)}>Open Folder…</button>
        <button type="button" disabled={!active} onClick={() => editor.current?.sync.save()}>Save</button>
        <button type="button" disabled={!active} onClick={() => tab && setPrompt({ kind: "saveAs", path: tab.path })}>
          Save As…
        </button>
        <button type="button" disabled={!active} onClick={() => void reloadDocument(false)}>Reload</button>
        <span className="spacer" />
        {/* Execution toolbar (foundation; run profiles arrive in 018): each
            button runs a registry command, so it does exactly what the
            palette and shortcuts do, and is disabled when they would be. */}
        <div className="run-toolbar" role="group" aria-label="Run">
          {(
            [
              ["tasks.build", "Build"],
              ["tasks.test", "Test"],
              ["debug.startOrContinue", "Debug"],
              ["debug.stop", "Stop"],
            ] as const
          ).map(([id, label]) => {
            const info = available.find((c) => c.id === id);
            return (
              <button key={id} type="button" disabled={!info} title={info?.shortcut ? `${label} (${info.shortcut})` : label} onClick={() => void runCommand(id)}>
                {label}
              </button>
            );
          })}
        </div>
        <button type="button" onClick={() => setPalette(true)}>Commands…</button>
        {contributedItems("toolbar").map((item) => (
          <button key={item.label} type="button" disabled={item.disabled} onClick={item.run}>
            {item.label}
          </button>
        ))}
        <button
          type="button"
          aria-pressed={panelShown}
          onClick={() => changeLayout(toggleDock(layout, "bottom"))}
        >
          Panel
        </button>
      </header>
      {rail("left")}
      <aside className="sidebar" aria-label={leftView ? (viewDef(leftView)?.title ?? leftView) : "Side bar"} hidden={!leftShown}>
        {leftShown && leftView && renderView(leftView)}
        {host && leftView === "explorer" && (
          <button type="button" className="open-folder" onClick={() => void switchWorkspace(false)}>
            Open Folder…
          </button>
        )}
      </aside>
      {leftShown ? (
        <Splitter
          label="Resize sidebar"
          orientation="vertical"
          value={layout.sidebarWidth}
          min={120}
          max={800}
          direction={1}
          onChange={(v) => changeLayout({ sidebarWidth: v }, false)}
          onCommit={(v) => changeLayout({ sidebarWidth: v })}
        />
      ) : (
        <div />
      )}
      <main className="main">
        <div className="tabs" role="tablist" aria-label="Open editors">
          {orderTabs(tabs, pinned).map((t) => (
            <div
              key={t.doc}
              className={pinned.has(t.doc) ? "tab pinned" : "tab"}
              draggable
              onDragStart={(e) => {
                dragTab.current = t.doc;
                e.dataTransfer.effectAllowed = "move";
              }}
              onDragOver={(e) => {
                if (dragTab.current && dragTab.current !== t.doc) e.preventDefault();
              }}
              onDrop={(e) => {
                e.preventDefault();
                const from = dragTab.current;
                dragTab.current = null;
                if (from) setTabs((all) => moveTab(all, pinned, from, t.doc));
              }}
              onDragEnd={() => (dragTab.current = null)}
              role="tab"
              aria-selected={t.doc === active}
              tabIndex={t.doc === active ? 0 : -1}
              title={t.path}
              onClick={() => setActive(t.doc)}
              onAuxClick={(e) => e.button === 1 && void closeTab(t.doc, false)}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu(menuAt(e, tabMenu(t)));
              }}
              onKeyDown={(e) => {
                if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
                  e.preventDefault();
                  setMenu(menuAt(e, tabMenu(t)));
                }
              }}
            >
              {pinned.has(t.doc) && <span className="pin-mark" aria-label="pinned">📌</span>}
              <span>{t.path.split("/").pop()}</span>
              {isDirty(t.doc) && <span className="dirty-dot" aria-label="modified"> •</span>}
              <button
                type="button"
                className="tab-close"
                aria-label={`Close ${t.path}`}
                onClick={(e) => {
                  e.stopPropagation();
                  void closeTab(t.doc, false);
                }}
              >
                ×
              </button>
            </div>
          ))}
        </div>
        {notice && (
          <div className={`banner ${notice.level === "error" ? "error" : ""}`} role="status">
            {notice.text}{" "}
            {notice.actions?.map((a) => (
              <button
                key={a.label}
                type="button"
                onClick={() => {
                  setNotice(null);
                  a.run();
                }}
              >
                {a.label}
              </button>
            ))}{" "}
            <button type="button" onClick={() => setNotice(null)}>Dismiss</button>
          </div>
        )}
        {recoverable.length > 0 && (
          <div className="banner" role="region" aria-label="Unsaved changes from an earlier session">
            Unsaved changes from an earlier session:
            <ul className="recoverable">
              {recoverable.slice(0, 5).map((r) => (
                <li key={r.key}>
                  {r.path} ({new Date(r.savedAt * 1000).toLocaleString()}){" "}
                  <button type="button" onClick={() => void recover(r.key)}>Recover</button>{" "}
                  <button type="button" onClick={() => void discardRecovery(r.key)}>Discard</button>
                </li>
              ))}
            </ul>
            {recoverable.length > 5 && <span>{recoverable.length - 5} more after these.</span>}
          </div>
        )}
        {prompt && (
          <PromptBanner
            prompt={prompt}
            cancel={() => setPrompt(null)}
            actions={{
              saveAndClose: () => prompt.kind === "close" && void saveAndClose(prompt.doc),
              closeWithoutSaving: () => prompt.kind === "close" && void closeTab(prompt.doc, true),
              reloadDiscarding: () => void reloadDocument(true),
              switchDiscarding: () =>
                prompt.kind === "switch" &&
                (prompt.file ? void changeRoots("open", (h) => h.openWorkspaceFile(true), true) : void switchWorkspace(true, prompt.recent)),
              saveAllAndQuit: () => void quit(false, true),
              quitWithoutSaving: () => void quit(true),
              saveAs: (path) => void saveAs(path),
              goToLine: (text) => goToLine(text),
              compareRevision: (revision) =>
                prompt.kind === "compareRevision" &&
                void openComparison(prompt.path, { kind: "revision", revision }, { kind: "disk" }, `${prompt.path}: ${revision} ↔ on disk`),
              editSelection: (instruction) => prompt.kind === "aiInstruction" && void editSelection(prompt.doc, instruction),
              create: (name) => prompt.kind === "create" && void fileOp((h) => h.createEntry(prompt.dir, name, prompt.folder)),
              rename: (name) => prompt.kind === "rename" && void fileOp((h) => h.renameEntry(prompt.path, name)),
              moveTo: (target) =>
                prompt.kind === "moveTo" &&
                void fileOp((h) =>
                  h.fileOperation(`${prompt.copy ? "Copy" : "Move"} ${prompt.path}`, [
                    prompt.copy ? { kind: "copy", from: prompt.path, to: target } : { kind: "move", from: prompt.path, to: target },
                  ]),
                ),
              delete: (discard) =>
                prompt.kind === "delete" &&
                void fileOp(
                  (h) => h.deleteEntry(prompt.path, discard),
                  (name) => setPrompt({ kind: "delete", path: prompt.path, unsaved: name }),
                ),
            }}
          />
        )}
        {active && tab && diskState && (
          <div className="banner" role="alert" aria-label="Changed on disk">
            {diskState === "modifiedOnDisk" && (
              <>
                {tab.path} changed on disk and has unsaved changes here.{" "}
                <button type="button" onClick={() => setPrompt({ kind: "reload", doc: active, path: tab.path })}>Reload</button>{" "}
                {host?.has("compare") && (
                  <>
                    <button type="button" onClick={() => void compareWithSaved(active)}>Compare</button>{" "}
                  </>
                )}
                <button type="button" onClick={() => void host?.keepBuffer(active).catch((e: unknown) => fail("Could not keep your version", e))}>
                  Keep mine
                </button>
              </>
            )}
            {diskState === "deletedOnDisk" && (
              <>
                {tab.path} was deleted on disk; saving will create it again.{" "}
                <button type="button" onClick={() => void host?.keepBuffer(active).catch(() => undefined)}>Keep editing</button>{" "}
                <button type="button" onClick={() => void closeTab(active, false)}>Close</button>
              </>
            )}
            {diskState === "replacedOnDisk" && <>{tab.path} was replaced by a link, folder or special file; saving there is refused. Use Save As.</>}
            {diskState === "inaccessible" && <>{tab.path} cannot be read on disk any more.</>}
          </div>
        )}
        {conflict && (
          <div className="banner error" role="alert">
            Some of your edits could not be merged with the core's copy ({conflict.reason}). Your version
            is kept until you decide:{" "}
            {conflict.reason === "resync" && (
              <>
                <button
                  type="button"
                  aria-expanded={compare !== null}
                  onClick={() =>
                    setCompare(compare ? null : diffBlock(editor.current?.view.state.doc.toString() ?? "", conflict.localText))
                  }
                >
                  Compare
                </button>{" "}
                <button
                  type="button"
                  onClick={() => {
                    if (editor.current?.sync.keepLocalVersion()) setCompare(null);
                  }}
                >
                  Keep my version
                </button>{" "}
              </>
            )}
            <button type="button" onClick={() => void navigator.clipboard.writeText(conflict.localText)}>Copy my version</button>{" "}
            <button
              type="button"
              onClick={() => {
                editor.current?.sync.resolveConflict();
                setCompare(null);
              }}
            >
              Discard it
            </button>
            {compare && <ConflictCompare block={compare} />}
          </div>
        )}
        {!shown.journalOk && (
          <div className="banner" role="status">
            Unconfirmed edits are too large to keep across a reload; they are still in the editor.
          </div>
        )}
        {shown.status.kind === "stalled" && <div className="banner">Waiting for the core: {shown.status.reason}</div>}
        {active && host && <Breadcrumbs handle={editor.current} caret={caret} />}
        {find && active && host && (
          <FindBar
            key={`${active}:${find.key}`}
            host={host}
            doc={active}
            handle={editor.current}
            revision={ui(active).core?.revision}
            replace={find.replace}
            initial={find.initial}
            close={() => setFind(null)}
            fail={fail}
          />
        )}
        <div
          className={showMerge ? "editors merging" : "editors"}
          onKeyDown={(e) => {
            // The keyboard's menu key lists the editor's registry commands;
            // a right-click keeps the platform's own menu (cut, copy, paste).
            if (!active || !(e.key === "ContextMenu" || (e.shiftKey && e.key === "F10"))) return;
            e.preventDefault();
            keyMenuAt.current = performance.now();
            const scene = sceneOf();
            const items = listedIn(available, "editorContext").map((c) => ({
              label: c.title,
              run: () => void runCommand(c.id),
              disabled: !enabledIn(c, scene),
            }));
            const view = editor.current?.view;
            const at = view?.coordsAtPos(view.state.selection.main.head);
            if (items.length === 0) return;
            setMenu(at ? { x: at.left, y: at.bottom, items, returnFocus: view?.contentDOM ?? null } : menuAt(e, items));
          }}
          onContextMenu={(e) => {
            // The same key press also raises a context menu event.
            if (performance.now() - keyMenuAt.current < 500) e.preventDefault();
          }}
        >
          {showMerge && merge?.state === "ready" && (
            <MergePane
              merge={merge}
              block={currentBlock(merge.blocks, caret[0] - 1)}
              dirty={dirty}
              act={{
                take: (block, take) => {
                  if (host && mergePath) void host.vcsMergeTake(mergePath, block, take, merge.revision).catch((err: unknown) => fail("Could not take that side", err));
                },
                step: stepConflict,
                reset: () => {
                  if (host && mergePath) void host.vcsMergeReset(mergePath).catch((err: unknown) => fail("Could not merge automatically", err));
                },
                resolve: () => {
                  if (host && mergePath) void host.vcsMergeResolve(mergePath).catch((err: unknown) => fail("Could not mark it resolved", err));
                },
                close: closeMerge,
              }}
            />
          )}
          {showMerge && merge && merge.state !== "ready" && (
            <div className="merge-pane" role="region" aria-label="Merge conflict">
              <div className="merge-bar">
                <span className="merge-title">{merge.state === "failed" ? `No merge: ${merge.message}` : "Reading the conflict…"}</span>
                <button type="button" onClick={closeMerge} aria-label="Close merge editor">
                  ×
                </button>
              </div>
            </div>
          )}
          {host &&
            tabs.map((t) => (
              <EditorSlot
                key={t.doc}
                tab={t}
                host={host}
                visible={t.doc === active}
                split={splits.has(t.doc)}
                diagnosticsTick={diagnosticsTick}
                env={slotEnv}
              />
            ))}
          {historyRequest && host && (
            <VcsHistoryView
              source={host}
              request={historyRequest}
              repositories={(vcs?.repositories ?? []).filter((r) => r.capabilities.includes("history")).map((r) => ({ id: r.id, name: r.path || r.name }))}
              tick={vcsHistoryTick}
              close={() => {
                setHistoryRequest(null);
                editor.current?.view.focus();
              }}
              fail={fail}
              showComparison={(id, title) => void showComparison(id, title).catch((err: unknown) => fail("Could not compare", err))}
              compareWithCurrent={(path, revision, title) => {
                const open = tabs.some((t) => t.path === path);
                void openComparison(path, { kind: "revision", revision }, open ? { kind: "buffer" } : { kind: "disk" }, title);
              }}
            />
          )}
          {diff && (
            <DiffView
              source={diff}
              close={closeDiff}
              {...(diff.kind === "vcs" ? { act: (action: WireChangeAction, selection: WireSelection | null) => void applyChange(diff.comparison.path, action, selection) } : {})}
            />
          )}
          {tabs.length === 0 && host && !workspace && (
            <Launcher recent={recent} openFolder={() => void switchWorkspace(false)} openRecent={(i) => void switchWorkspace(false, i)} />
          )}
          {tabs.length === 0 && workspace && (
            <div className="empty">
              Open a file from the Explorer.
              <br />
              {paletteHint(commands)}
            </div>
          )}
        </div>
        {panelShown && panelTab && (
          <>
            <Splitter
              label="Resize panel"
              orientation="horizontal"
              value={layout.panelHeight}
              min={60}
              max={1200}
              direction={-1}
              onChange={(v) => changeLayout({ panelHeight: v }, false)}
              onCommit={(v) => changeLayout({ panelHeight: v })}
            />
            <section className="panel" aria-label="Panel">
              <div className="panel-tabs" role="tablist">
                {viewsIn(layout, "bottom", viewAvailable).map((v) => (
                  <button
                    key={v.id}
                    type="button"
                    role="tab"
                    aria-selected={panelTab === v.id}
                    onClick={() => changeLayout(showView(layout, v.id))}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      viewMenu(e, v.id);
                    }}
                  >
                    {v.title}
                  </button>
                ))}
                <button type="button" className="panel-close" aria-label="Close panel" onClick={() => changeLayout({ panelVisible: false })}>
                  ×
                </button>
              </div>
              <div className="panel-body" role="tabpanel">
                {renderView(panelTab)}
              </div>
            </section>
          </>
        )}
      </main>
      {rightShown ? (
        <div className="rsplit">
          <Splitter
            label="Resize right side bar"
            orientation="vertical"
            value={layout.rightWidth}
            min={120}
            max={800}
            direction={-1}
            onChange={(v) => changeLayout({ rightWidth: v }, false)}
            onCommit={(v) => changeLayout({ rightWidth: v })}
          />
        </div>
      ) : null}
      <aside className="sidebar right" aria-label={rightView ? (viewDef(rightView)?.title ?? rightView) : "Right side bar"} hidden={!rightShown}>
        {rightShown && rightView && renderView(rightView)}
      </aside>
      {hasRightRail && rail("right")}
      <footer className="status">
        {workspace && <PermissionButtons root={isMultiRoot(workspace) ? (rootOfPath(workspace, tab?.path ?? "") ?? workspace.roots[0] ?? null) : null} workspace={workspace} set={(root, permission, granted) => void (root ? setRootPermission(root, permission, granted) : setPermission(permission, granted))} />}
        {profile && <span title="Active profile">Profile: {profile}</span>}
        {(() => {
          const repo = owningRepository(vcs, tab?.path ?? "");
          if (!repo || !host) return null;
          const summary = repositorySummary(repo);
          return (
            <button type="button" className="status-button vcs-status" title={summary.title} onClick={() => void host.vcsRefresh().catch((err: unknown) => fail("Could not refresh version control", err))}>
              {summary.text}
            </button>
          );
        })()}
        {tab && (
          <>
            <span>
              Ln {caret[0]}, Col {caret[1]}
            </span>
            <span>{tab.language}</span>
            {badge && (
              <span className={badge.problem ? "dirty" : ""} title={badge.title}>
                {badge.text}
              </span>
            )}
            {generated && <span title={generated.title}>{generated.text}</span>}
            {editing && (
              <span className={editing.problem ? "dirty" : ""} title={editing.title}>
                {editing.text}
              </span>
            )}
            {schema &&
              (schema.download ? (
                <button type="button" className="status-button" title={schema.title} onClick={() => downloadSchema()}>
                  {schema.text}
                </button>
              ) : (
                <span className={schema.problem ? "dirty" : ""} title={schema.title}>
                  {schema.text}
                </span>
              ))}
            <span className={dirty ? "dirty" : ""}>{dirty ? "Modified" : "Saved"}</span>
            <span title="Core revision">r{shown.core?.revision ?? tab.state.revision}</span>
            <span>{shown.status.kind === "pending" ? `syncing ${shown.status.updates}` : shown.status.kind}</span>
          </>
        )}
      </footer>
      {palette && <CommandPalette commands={listedIn(available, "palette")} run={(id) => void runCommand(id)} close={() => setPalette(false)} />}
      {quickOpen && host && <QuickOpen source={host} tick={searchTick} initial={quickOpenInitial} open={(p) => void open(p)} close={() => setQuickOpen(false)} />}
      {taskEditor && host && (
        <TaskEditor
          initial={taskEditor}
          save={async (d) => {
            setTaskSelected(await host.saveTask(d));
            setTasksTick((t) => t + 1);
          }}
          remove={async (id) => {
            await host.removeTask(id);
            setTaskSelected(null);
            setTasksTick((t) => t + 1);
          }}
          close={() => setTaskEditor(null)}
        />
      )}
      {taskPicker && host && (
        <CommandPalette
          label="Run task"
          placeholder="Select a task to run"
          commands={taskPicker}
          run={(id) =>
            void host.runTask(id).then(
              (r) => {
                setTaskRun(r);
                showTasks();
              },
              (err: unknown) => fail("Could not run the task", err),
            )
          }
          close={() => setTaskPicker(null)}
        />
      )}
      {surroundPicker && (
        <CommandPalette
          label="Surround with"
          placeholder="Select a template"
          commands={surroundPicker}
          run={(id) => editor.current?.semantic?.surround(Number(id))}
          close={() => setSurroundPicker(null)}
        />
      )}
      {themePicker && appearance && (
        <CommandPalette
          label="Color theme"
          placeholder="Select a color theme"
          commands={appearance.themes.map((t) =>
            localCommand(t.id, t.id === appearance.theme.id ? `${t.label} (current)` : t.label),
          )}
          run={(id) => void chooseTheme(id)}
          close={() => setThemePicker(false)}
        />
      )}
      {menu && <ContextMenu menu={menu} close={() => setMenu(null)} />}
      {review && <ReviewDialog review={review} answer={answerReview} />}
      {!review && aiState?.preview && host && (
        <AiPreviewDialog
          preview={aiState.preview}
          send={(id) => void sendPreview(id)}
          dismiss={(id) => void host.aiDismiss(id).then(() => setAiTick((t) => t + 1), (e) => fail("AI", e))}
        />
      )}
      {operationsFor !== null && host && (
        <VcsOperationsDialog
            source={host}
            path={operationsFor}
            tick={operationsTick}
            close={() => setOperationsFor(null)}
            fail={fail}
            {...(host.has("versionControlMerge")
              ? {
                  openMerge: (path: string) => {
                    setOperationsFor(null);
                    void openMerge(path);
                  },
                }
              : {})}
            {...(host.has("versionControlHistory")
              ? {
                  showHistory: (path: string) => {
                    setOperationsFor(null);
                    setHistoryRequest({ repository: null, path, isDir: true });
                  },
                }
              : {})}
            openFolder={(folder: string) => {
              const at = operationsFor;
              void host.vcsOpenFolder(at, folder).catch((err: unknown) => fail("Could not add the worktree", err));
            }}
          />
      )}
      {extensionsOpen && host && (
        <ExtensionsDialog
          source={host}
          close={() => setExtensionsOpen(false)}
          changed={() => {
            void host.listCommands().then((c) => setCommands(c), () => undefined);
            void host.extensionsState().then((x) => setProfile(x.profile), () => undefined);
          }}
          fail={fail}
        />
      )}
    </div>
  );
}

/** Put the caret at a zero-based line and UTF-16 column (clamped). */
function revealIn(handle: EditorHandle, line: number, character: number, codePoints = false): void {
  const { doc } = handle.view.state;
  const l = doc.line(Math.min(line + 1, doc.lines));
  const units = codePoints ? Array.from(l.text).slice(0, character).join("").length : character;
  const pos = Math.min(l.from + units, l.to);
  handle.view.dispatch({ selection: { anchor: pos }, scrollIntoView: true });
  handle.view.focus();
}

/** No folder open: open one, or one opened before. */
function Launcher({ recent, openFolder, openRecent }: { recent: RecentFolder[]; openFolder(): void; openRecent(index: number): void }) {
  return (
    <section className="launcher" aria-label="Start">
      <h1>Sorite</h1>
      <button type="button" onClick={openFolder}>Open Folder…</button>
      {recent.length > 0 && (
        <>
          <h2>Recent</h2>
          <ul>
            {recent.map((r, i) => (
              <li key={r.path}>
                <button type="button" title={r.path} onClick={() => openRecent(i)}>
                  {r.name} <span className="muted">{r.path}</span>
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function paletteHint(commands: CommandInfo[]): string {
  const palette = commands.find((c) => c.id === "view.commandPalette");
  return palette?.shortcut ? `All commands: ${palette.shortcut}` : "";
}

interface SlotEnv {
  observerFor(doc: string): SyncObserver;
  onCaret(doc: string, line: number, column: number): unknown;
  onReady(handle: EditorHandle): void;
  registry: SyncRegistry;
  typingSettings: () => ConvenienceOptions;
  displaySettings: () => DisplayOptions;
  say(kind: "info" | "warning" | "error", message: string): void;
  semanticEvents: SemanticEvents;
  breakpointEvents: SemanticEvents;
  debugEvents: SemanticEvents;
  changeEvents: SemanticEvents;
  annotationEvents: SemanticEvents;
  showRevision(repository: string, revision: string): void;
  inlineEvents: SemanticEvents;
  debugMarks(doc: string): DebugMarks | null;
  leader(doc: string): EditorHandle | undefined;
}

/** One open document's editor (and split). Memoised: switching tabs or
 * any other workbench state change re-renders only the slots whose own
 * props changed (H03); everything else comes from `env`, read here. */
const EditorSlot = memo(function EditorSlot({
  tab: t,
  host,
  visible,
  split,
  diagnosticsTick,
  env,
}: {
  tab: OpenedDocument;
  host: Host;
  visible: boolean;
  split: boolean;
  diagnosticsTick: number;
  env: { readonly current: SlotEnv };
}) {
  const e = env.current;
  countRender("EditorSlot");
  return (
    <div data-doc={t.doc} className={split ? "editor-slot split" : "editor-slot"} hidden={!visible}>
      <Editor
        opened={t}
        transport={host}
        observer={e.observerFor(t.doc)}
        onCaret={(line, col) => void env.current.onCaret(t.doc, line, col)}
        onReady={(h) => env.current.onReady(h)}
        diag={host.hello.diag}
        journal={{ store: sessionJournal, prefix: `sorite.journal.${host.generation}.`, generation: host.generation }}
        registry={e.registry}
        settings={e.typingSettings}
        diagnostics={host.has("diagnostics") ? (d) => host.diagnostics(d) : undefined}
        diagnosticsTick={diagnosticsTick}
        visible={visible}
        semantics={host.has("semantics") ? { source: host, events: e.semanticEvents, unavailable: (m) => env.current.say("info", m) } : undefined}
        decorations={host.has("decorations") ? (d, from, to) => host.decorations(d, from, to) : undefined}
        breakpoints={
          host.has("breakpoints")
            ? { list: (d) => host.breakpoints(d), toggle: (d, line) => host.toggleBreakpoint(d, line), events: e.breakpointEvents }
            : undefined
        }
        debug={host.has("debugger") ? { marks: (d) => env.current.debugMarks(d), events: e.debugEvents } : undefined}
        changes={host.has("versionControlDiff") ? { get: (d) => host.vcsDocumentChanges(d), events: e.changeEvents } : undefined}
        annotations={
          host.has("versionControlHistory")
            ? { get: (d) => host.vcsAnnotation(d), events: e.annotationEvents, open: (r, rev) => env.current.showRevision(r, rev) }
            : undefined
        }
        inline={
          host.has("ai")
            ? {
                source: {
                  ghost: (d) => host.aiGhost(d),
                  accept: (d) => host.aiAcceptGhost(d),
                  dismiss: () => void host.aiDismissGhost().catch(() => undefined),
                },
                events: e.inlineEvents,
              }
            : undefined
        }
        display={e.displaySettings}
      />
      {split && <SplitPane leader={() => env.current.leader(t.doc)} transport={host} settings={e.typingSettings} />}
    </div>
  );
});

const sessionJournal = {
  get: (k: string) => sessionStorage.getItem(k),
  set: (k: string, v: string) => sessionStorage.setItem(k, v),
  remove: (k: string) => sessionStorage.removeItem(k),
};

function markReady(h: Host) {
  requestAnimationFrame(() => requestAnimationFrame(() => void h.perfMark("ready").catch(() => undefined)));
  if (h.hello.engine.renderer.probe) {
    // Off the startup path: once the page is idle.
    const probe = () =>
      void import("../platform/rendererProbe").then(({ webglRenderer }) => {
        const renderer = webglRenderer();
        if (renderer !== null) void h.rendererReport(renderer).catch(() => undefined);
      });
    if ("requestIdleCallback" in window) window.requestIdleCallback(probe, { timeout: 5000 });
    else setTimeout(probe, 2000);
  }
}

/** Trust and sharing in the status bar: the folder's own decisions, or
 * with several folders those of the active document's folder (else the
 * first). Each folder decides for itself. */
function PermissionButtons({
  workspace,
  root,
  set,
}: {
  workspace: WorkspaceInfo;
  root: RootInfo | null;
  set(root: RootInfo | null, permission: "trust" | "sharing", granted: boolean): void;
}) {
  const state = root ?? workspace;
  const which = root ? ` ${root.label}` : " this folder";
  return (
    <>
      <button
        type="button"
        className="status-button"
        title={state.trusted ? `Trusted: click to restrict${which}` : `Restricted: click to trust${which}`}
        onClick={() => set(root, "trust", !state.trusted)}
      >
        {root ? `${root.label}: ` : ""}
        {state.trusted ? "Trusted" : "Restricted"}
      </button>
      <button
        type="button"
        className="status-button"
        title={state.sharing ? `Sharing${which} with external services is allowed: click to turn it off` : `Sharing${which} with external services is off: click to allow it`}
        onClick={() => set(root, "sharing", !state.sharing)}
      >
        {state.sharing ? "Sharing on" : "Sharing off"}
      </button>
    </>
  );
}
