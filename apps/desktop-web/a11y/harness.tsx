// Browser harness for the accessibility audit (task 012): the real
// workbench on an in-memory session host with a folder, a document, a
// chat with a preview, an agent and extensions, so every view renders.
// Bundled by scripts/a11y-browser.mjs; never part of the app.
import { createRoot } from "react-dom/client";
import { App } from "../src/workbench/App";
import { MemoryTransport, type Handlers } from "../src/bridge/memory";
import { auditAccessibility } from "../src/perf/a11y";
import { localCommand } from "../src/workbench/commandModel";

const state = { revision: "1", lenUtf16: 13, dirty: false, selection: [0, 0] as [number, number], secondary: [] };
const commands = [
  ["view.commandPalette", "Show All Commands", "Ctrl+Shift+P"],
  ["ai.toggleChat", "AI: Toggle Chat", null],
  ["extensions.manage", "Manage Extensions", null],
  ["go.quickOpen", "Go to File…", "Ctrl+P"],
] as const;

const handlers = {
  hello: () => ({
    protocol: 1,
    capabilities: ["documents", "syntaxSpans", "commands", "workbenchState", "explorer", "fileOps", "searchFiles", "quickOpen", "debugger", "tasks", "terminal", "ai", "extensions", "permissions", "diagnostics", "presentation"],
    generation: "g1",
    workspace: { name: "ws", trusted: false, sharing: true, roots: [{ id: "r1", label: "ws", name: "ws", trusted: false, sharing: true }], definition: null, pending: false },
    notices: [],
    initialFile: "main.rs",
    perfStartup: false,
    perfTyping: null,
    selftest: false,
    compat: false,
    perfBridge: false,
    perfCycles: null,
    perfWorkload: null,
    diag: [],
    engine: { sandbox: "notApplicable", renderer: { software: false, reason: "", probe: false } },
    contract: null,
    contracts: [],
  }),
  list_commands: () =>
    commands.map(([id, title, shortcut]) => ({ ...localCommand(id, title), shortcut })),
  // PF-010: the built-in views plus a test-only contributed tree.
  presentation: () => ({
    views: [
      ...[
        ["explorer", "Explorer", "left"],
        ["search", "Search", "left"],
        ["debug", "Run and Debug", "left"],
        ["history", "Local History", "left"],
        ["outline", "Outline", "left"],
        ["toolchains", "Development Environment", "left"],
        ["ai", "AI", "right"],
        ["preview", "Markdown Preview", "right"],
        ["problems", "Problems", "bottom"],
        ["locations", "References", "bottom"],
        ["tasks", "Tasks", "bottom"],
        ["terminal", "Terminal", "bottom"],
        ["output", "Output", "bottom"],
      ].map(([id, title, dock]) => ({ id, title, icon: id, dock, requiresWorkspace: false, capabilities: [], kind: "builtIn", attribution: "built-in" })),
      { id: "acme.views/items", title: "Acme Items", icon: "list-tree", dock: "bottom", requiresWorkspace: false, capabilities: [], kind: "tree", attribution: "extension acme.views" },
    ],
    activities: [],
    status: [],
  }),
  view_data_request: () => ({
    state: "ready",
    page: {
      rows: [
        { id: "a", label: "<b>Alpha</b>", cells: [{ kind: "badge", value: "2" }], actions: [], children: [{ id: "a1", label: "One", cells: [], actions: [], children: [] }] },
        { id: "b", label: "Beta", cells: [], actions: [{ title: "Open", command: "go.quickOpen", args: null }], children: [] },
      ],
      next: "2",
      truncated: true,
      attribution: "extension acme.views",
    },
  }),
  view_data: () => ({ state: "idle" }),
  view_data_release: () => null,
  workbench_state: () => ({
    layout: { sidebarVisible: true, sidebarWidth: 260, panelVisible: true, panelHeight: 180, activity: "explorer", rightVisible: false, rightWidth: 320, rightActivity: "ai", panelActivity: "problems", docks: {}, order: [], zen: false },
    recent: [],
    editor: { autoIndent: true, autoClose: true, autoCompletion: true, completionDelayMs: 100, indentGuides: true, rainbowBrackets: false },
  }),
  list_folder: () => ({
    status: "listed",
    entries: [
      { name: "src", path: "src", folder: true, symlink: false },
      { name: "main.rs", path: "main.rs", folder: false, symlink: false },
    ],
    truncated: 0,
  }),
  open_document: () => ({ doc: "1", path: "main.rs", language: "rust", text: "fn main() {}\n", state }),
  document_state: () => state,
  syntax_spans: () => ({ revision: "1", spans: [] }),
  extensions_state: () => ({
    folder: "/home/user/.config/sorite/extensions",
    profile: "Generic",
    items: [
      { id: "sorite.rust", name: "Rust", version: "0.3.0", bundled: true, state: { state: "enabled" } },
      { id: "me.hello", name: "Hello", version: "1.0.0", bundled: false, state: { state: "waiting", reason: "needs me.base" } },
      { id: "me.broken", name: "Broken", version: "", bundled: false, state: { state: "broken", reason: "invalid manifest" } },
    ],
  }),
  ai_state: () => ({
    setup: { state: "ready" },
    chat: {
      turns: [
        { role: "user", text: "Explain selection" },
        { role: "assistant", text: "It prints a greeting." },
      ],
      dropped: 0,
      attachments: ["main.rs"],
      sentTo: "Sent to local",
      status: "Done",
      usage: null,
      debuggerNote: null,
      busy: false,
      canRetry: true,
    },
    preview: null,
    inlineAllowed: false,
    debuggerShared: false,
    agent: {
      objective: "Rename",
      destination: "local",
      step: { state: "needsApproval", label: "cargo test", details: ["in /ws"] },
      terminal: false,
      progress: "Steps 1/20",
      activity: [{ seconds: 1, kind: "model", text: "plan" }],
      files: ["main.rs"],
    },
    agentCostKnown: true,
    agentLimits: "Limits: 20 steps",
  }),
  debug_state: () => ({ session: null, prediction: { state: "hidden" }, settings: { enabled: true, language: null } }),
  debug_targets: () => [],
  problems: () => ({ files: [], total: 0, truncated: false }),
  task_list: () => ({ projects: [], tasks: [] }),
  terminal_list: () => [],
  search_state: () => null,
} as unknown as Handlers;

const transport = new MemoryTransport(handlers);
const root = document.getElementById("root")!;
createRoot(root).render(<App transport={transport} />);
(window as unknown as { __audit: () => string[] }).__audit = () => auditAccessibility(document);
// Unanswered refusals are reported with their detail.
window.addEventListener("unhandledrejection", (e) => {
  console.error(`unhandled: ${JSON.stringify(e.reason)}`);
});
