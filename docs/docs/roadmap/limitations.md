---
title: Known limitations
---

# Known limitations

Sorite's default frontend is the WebView workbench (`apps/desktop-web`, [ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md)). The egui app is a lightweight fallback over the same core and does not receive new UI features; its own limits are listed separately below.

## Platform

- No result on this page comes from a physical machine. The WebView workbench runs under Xvfb with software rendering on Linux in development and CI; Windows and macOS run its bridge self-test and in-page checks on CI runners only. GPU compositing, WebView2 and WKWebView behaviour, IME candidate windows, screen readers, DPI changes and multiple monitors are unverified ([Phase 2.5H](./phase-2-5h.md#hardware-validation-still-outstanding)).
- The real Rust, C# and Python tools are verified on Linux x86_64 only (C# debugging in CI only).
- On Linux the WebView needs bubblewrap and xdg-dbus-proxy for its sandbox; without them it exits with a message instead of running unsandboxed.
- No installers, signed packages or releases; build from source or use an unsigned [development build](../development/web-dev-builds.md).

## Editing

- Multiple carets and selections, rectangular selection, bracket matching, folding and all-match find highlighting work in the WebView. Line operations (duplicate, move, delete) and reopening closed tabs are not complete yet (Phase 3 task 011).
- Auto-indent is one level after `(`, `[` or `{`; there is no language-aware indentation or reformatting.
- With several carets, the core applies the typing rules at each caret, while the WebView editor (CodeMirror) lets the main caret decide for all of them. For example, typing `)` when only a non-main caret is before a `)` steps over it in the core and inserts in the WebView. Backspace in leading blanks deletes one character in the core and back to the previous indentation column in the WebView. Both differences are checked case by case against the WebView's recorded behaviour.
- Text shaping, bidirectional text, IME composition and fonts come from the platform's web engine. Columns count Unicode scalar values in the core and UTF-16 units on the bridge.
- **Tab** inserts four spaces; tab width is not configurable.
- Only UTF-8. Mixed line endings are normalised on save.
- Files over 64 MiB do not open; files over 1 MiB open without syntax highlighting. Opening a very large file is slow because its text crosses the bridge as JSON (about 1.5 s for 50 MB on the development VM).
- A single request from the page is limited to 1 MiB (64 MiB for document edits, 4 MiB for terminal input); a larger paste is refused with a message.
- Screen-reader support is checked at the DOM and platform accessibility tree level (AT-SPI, UI Automation), not with a person using a screen reader.

### egui fallback

The egui app now edits through the native editor view (NF-003), so it has several carets (Ctrl+Alt+Up/Down), a split view, shaping of complex scripts, right-to-left text, emoji from system fonts and inline IME composition. Its accessibility tree exposes the text: the visible lines and 200 lines either side of the caret. What is still missing next to the WebView:

- With several carets, the core's typing rules apply at every caret, with the two differences from the WebView editor listed above. Line operations, folding, column selection, bracket matching, snippets and templates, and find highlighting of every match work as in the WebView ([editing guide](../guides/editor.md)).
- Code lenses are drawn at the end of their line, not above it (JetBrains' *right of the declaration* placement). The WebView draws them above the line.
- rust-analyzer's *Run* and *Debug* code lenses are not shown: the language client announces only the command behind its *implementations* and *references* lenses. Running from lenses is a separate Phase 3 package.
- Diagnostics are not marked in the gutter (neither workbench marks them); the text is underlined and the Problems view lists them.
- Find in Files replaces only matches within the first 400 characters of a line (the core keeps that much of each line); later matches on a long line are listed but left alone. The WebView has the same limit.
- Search results are marked out of date when an open file is edited after the search, but not when a file changes on disk; search again to refresh them.
- Problems does not list the development environment's missing or incompatible tools as the WebView does; they come with the Development Environment view (NF-023).
- Rainbow brackets (off by default) pass over lines longer than 4,096 characters, which are neither coloured nor counted. Strings and comments that start more than 64 lines above the screen are counted as code when the colours are worked out, so a bracket inside one can shift the colours below it.
- The References window shows a reference's line text only where the core has it; rust-analyzer gives none for files that are not open, so those rows show only the line number.
- Inline AI suggestions: the first line is drawn in the text, further lines in a box below it.
- No soft wrap toggle.
- The caret does not blink when the window is drawn in software (Linux without a GPU device), and elsewhere it blinks only for 10 s after input. Both editors blink for 10 s after input or a focus change; the WebView's also blinks with software rendering. Set `[native] caret = "blink"` or `"steady"` to choose ([native rendering](../architecture/native-rendering.md#caret)).
- The window renderer is glow (OpenGL) on Linux and wgpu on Windows and macOS, chosen before the window opens. These defaults are not yet measured on hardware ([ADR 0045](../adr/0045-initial-renderer-and-caret.md), proposed).
- The terminal (NF-016) is drawn by the editor view in the editor's font, size and background. Bold is drawn as the bright colour (no bold face) and italic is not drawn; a background colour past the end of a row's text (a cleared line, a full-screen program's status bar) is not filled; the cursor is always a bar (the terminal emulator does not report cursor shapes); cell widths of wide characters are approximated where the cursor stands past the text. Ctrl+click opens `http(s)` links in the browser and `path:line[:column]` in the editor; other link forms are not detected. The WebView's terminal has none of colours, selection or links.
- The Run window lists problems and test results with the toolkit's labels; only the output is drawn by the editor view. Its output shows the newest 200 KiB, as in the WebView.
- Fonts come from the system (`JetBrains Mono`, then Menlo, Consolas, DejaVu Sans Mono or Liberation Mono, then the system monospace font); there is no font family setting.

### Native workbench in progress

The native workbench ([ADR 0044](../adr/0044-native-workbench-and-editor.md)) is under construction and not yet usable as an application. The WebView workbench is the default. The egui app already edits through the native editor view (see above). The editor view lays long lines out in pieces that shape, order and wrap as the whole line. Wrapped lines of heavily nested mixed-direction text can still break one row differently (an open defect), and the [stated bounds](../architecture/native-frontend.md#long-lines) apply. Screen readers read a document over 5,000 lines or 256 KiB through a window around the caret and the screen, and lines off screen of such a document only up to their first 4,096 bytes ([accessibility bounds](../architecture/native-frontend.md#bounds)); inlay hints and inline suggestions are not read (in the WebView workbench they are page elements inside the editor, which a screen reader may read). No real screen reader has used the native editor yet. Input in the native editor: a line-wise paste leaves each caret at the start of its original line (the WebView editor keeps its column); no real CJK input method or emoji picker has been used with it, and its keyboard was checked in a real window on X11 only; the primary selection on Wayland needs the compositor's data-control support. The native shell (rails, three docks, editor groups, the command palette and quick open, the status bar and the run toolbar) is built on the workbench model, but differs from the WebView workbench: the native macOS menu bar has not been tried on a Mac yet (elsewhere the menu bar is drawn in the window); popups and the picker stay inside the window; status items whose text comes from an extension's capability are not shown yet; and the AI view inside the shell is still the egui application's own, drawing file names with the toolkit, which shows a box for characters its fonts lack. The native Debugger has no editor for a breakpoint's condition or log message yet (set them through the core or in the WebView workbench), does not list function, exception or data breakpoints beyond their names, and does not follow links in the debug console. The native Explorer and Local History follow the WebView's, except: times in Local History are relative (*5 min ago*) where the WebView shows the local time or date; the tree is not announced as a named *Files* tree, only its rows are tree items; Move To… and Copy To… preview on the interface thread (the core's preview reads the disk); after a change in a very large expanded tree (a million rows) the rows are flattened again, which takes about 70 ms; and a reviewed change that includes file operations does not list them yet. Remote workspaces are not supported; the native workbench only prepares for them ([workspace service boundary](../architecture/native-frontend.md#workspace-service-boundary)). Measurement of the native application from outside the process (start-up readiness, key-to-pixels) exists on X11 only; on Windows, macOS and Wayland only the application's own figures are available ([measurement kit](../development/native-benchmarks.md#native-application-and-the-measurement-kit)). Progress: [validation ledger](./native-frontend-validation.md).

## Workspace and files

- The [watcher](../architecture/files-and-search.md#watching) covers folders that are open or loaded; folders beyond its budgets (2048 watched, 256 polled), and polled folders between checks (5 s), are caught when the window regains focus. A change made while a file is being opened is caught by that focus check, not by the watcher. Saves still compare content.
- Saving replaces the file: hard links are split and ACLs or extended attributes are not copied. See [safe saving](../architecture/lifecycle.md#safe-saving).
- **Save As** never replaces an existing file.
- Renaming and moving are no-clobber only on Linux; elsewhere they check then rename. Moves and copies use *Move To…* / *Copy To…* (no drag and drop yet). There is no trash: **Delete** removes for good after confirmation; with [local history](../architecture/history-and-file-operations.md) on, the deleted files' copies can be restored.
- File operations run as transactions that are checked first but are not atomic across steps. For Explorer operations, a failure leaves the completed steps done, reported and undoable. A proposal's operations (a rename from a language server, a change from an agent) roll back on failure where safe, and report each operation. Undo and rollback leave alone a step whose result changed since. A deletion cannot be rolled back from disk.
- An interrupted change is listed at the next start with a notice. Choosing to roll it back or keep it is available in the core API, but neither workbench has a view for it yet.
- Local history is opt-in per folder and takes whole-file copies at open, save, reload, reviewed changes and delete, not every keystroke. A file deleted outside the IDE keeps only its earlier copies. The egui fallback takes copies; its history view arrives with the native workbench (NF-012).
- Find in Files: literal and regular-expression search, no search index. Workspace symbols come only from language servers that are already running (open a file of the language first).
- Ignore rules come from the version control provider (Git: `.gitignore`, `info/exclude`, global excludes); there is no editor-specific ignore file yet. Ignore decisions are not a security boundary.

## Version control

- Git is the only provider. Version control shows status (Explorer badges, status bar), explains or proposes ignore rules, shows change marks and comparisons, stages or unstages files, hunks and lines, and runs repository, remote, branch, stash, tag, rebase and bisect operations from the operations dialog; shows history with the commit graph and line annotations; merges conflicts in a three-way merge editor; manages submodules and linked worktrees.
- A history view keeps the newest 5,000 revisions; older ones need a narrower filter. Message and author filters show no graph. Annotations are refused for files over 8 MiB or 200,000 lines.
- Version control operations never ask for credentials: HTTPS remotes need a credential helper and SSH remotes an agent or key. Interactive rebase supports pick, reword, squash, fixup, drop and reordering (no `edit` or `exec`). Operations that may run repository hooks, filters or signing need the folder's execution permission.
- Diffs compare lines without their line endings, so a file that only changed line endings shows no marked lines (the view says line endings differ). Content over 8 MiB, binary files and very large change sets are summarised or shown as one change.
- Staging part of a file is refused for paths a `filter` (for example Git LFS) or `working-tree-encoding` attribute converts; stage those whole in a terminal. Unsaved editor changes are never staged: save first.
- Status needs Git, found by toolchain discovery (any `PATH` entry, the usual system locations or an override). Repositories are looked for up to 20,000 folders and 24 levels deep per workspace folder, and at most 10,000 changes are listed per repository; beyond that the list is marked incomplete.
- Changes in folders that are not expanded are picked up when the window regains focus, not immediately.
- A submodule that was never initialised owns its folder but has no status; a bare repository is listed for inspection only.
- The merge editor works on conflict marker blocks in the file. Git may join nearby conflicting changes into one block where Sorite's own merge sees two; then the sides are not highlighted per block. Non-textual conflicts (binary, deleted on one side) have no automatic merge: save or delete the file as wanted, then mark it resolved. At most 8 merge sessions are open at once.
- Submodule update and add contact remotes with the user's Git (network consent and execution permission); recursion is limited to 8 levels. Worktrees can be added to the workspace only from the worktree list.
- The native workbench has the version control views since NF-019 ([guide](../guides/version-control.md)). Differences from the WebView workbench:
  - The merge pane's sides and the read-only side of a comparison have no syntax colours.
  - A change mark's preview opens where the mark was clicked, in a small window, not inline under the line.
  - Line annotations are one *Line annotations* element to a screen reader, not a label per line; hover text is mouse only.
  - The results dialog cuts a long message instead of wrapping it.
  - None of it has been used with a real screen reader, on Windows or macOS, or at high DPI (the tests run on all three systems in CI).
- A multi-file change is atomic in memory; saving it is per file and can partly fail (the failures are listed).
- Multi-root workspaces: the AI agent's workspace tools and multi-file edit plans work in the first folder only; custom tasks run in the first folder unless they belong to a discovered project. Folder ownership on case-insensitive file systems relies on the platform's canonical paths, verified on Linux only. The egui application's Explorer shows every folder since NF-012; its other views are checked for several folders in their own packages (NF-013 to NF-017).
- Opening a file from the command line opens its nearest project folder: for a Cargo workspace member that is the member's folder, not the workspace root. Open the workspace folder itself to get workspace-wide tasks.
- The native file picker on Linux needs an XDG desktop portal; without one, type the path.

## Languages

- Semantic features are verified against real rust-analyzer, csharp-ls and Pyright (Linux) and the fake server. Server commands are never run, so code actions that need one are unavailable, and edits that create, rename or delete files are refused.
- Completion uses insert mode only. In the WebView workbench, range formatting, format on save, code lenses, inlay hints and semantic tokens are implemented. In the native editor, formatting, snippet tab stops, code lenses, inlay hints, semantic tokens and the Structure tool window are implemented ([editing guide](../guides/editor.md#language-features)).
- TypeScript has syntax highlighting but no server.
- Parsing runs on the syntax worker (opening a 900 KB file takes about 2 ms on the UI thread; [measured](../performance.md#hardening-spot-check-2026-12-06)) and predictions on their own worker. One parse remains on the UI thread: the AI's symbol context parses documents up to 256 KiB afresh (larger ones share the lines around the caret instead). Its time is not measured separately.

## Tasks and terminal

- Rust, .NET and Python provide tasks. Custom commands get raw output only.
- Rust discovery is static: targets that only `cargo metadata` knows (from build scripts) are missed, and `members` globs other than `*` are not matched. `cargo metadata` is never run.
- Debugging needs a user-installed `lldb-dap`, `netcoredbg` or debugpy. One session at a time; no attach, conditional breakpoints, logpoints or exception filter choice ([debugging](../architecture/debugging.md)). netcoredbg is verified in CI only.
- Predictive debugging covers a small subset per language and stops at the first call, loop or unmodelled operation. Build settings are not read, so Rust overflow and C# overflow outside `checked`/`unchecked` are unknown. For Python and C#, open **Locals** first ([predictive debugging](../architecture/prediction.md)).
- Managed tool installs (013C) download only from sources the user turned on, verify a pinned SHA-256 (and the vendor's list or SHA-512) but no vendor signature, and ship their catalogue with Sorite (no network refresh). Removal checks running language services only.
- Toolchain requirements (013B) are read from version files and resolved with an explanation; providers and tasks use them since 013D. Node `lts` aliases, conditional target frameworks, Gradle versions computed by the build, and CMake toolchain files stay unresolved.
- Toolchain discovery (013A) finds tools in version-manager, package-manager and system locations even after a desktop launch; since 013D providers, tasks, language servers and Git use only its results (a CI test forbids other `PATH` lookups). Users who relied on `PATH` order get the documented precedence instead (version files, choices, overrides, then version and package managers before system folders and `PATH`), so a language server earlier on `PATH` loses to the rustup component; system folders and `PATH` keep the terminal's order; an override restores any choice. The login-shell import is opt-in and Unix only. Discovery has been run on Linux only; macOS and Windows probes are exercised with synthetic trees and a fake registry, not on real machines.
- What each language supports, per dimension and with evidence, is in the [language compatibility](./language-compatibility.md) record (generated from data since 013E). Real-tool evidence comes from Linux x86_64 only (CI runners and a development VM); macOS and Windows run the fixture suites on CI runners; nothing has been checked on physical machines.
- Python interpreters are offered from toolchain discovery (pyenv, uv, conda, asdf, mise and system locations) and the project's environment folders; Poetry and pipenv environments outside the project are not listed. Project metadata from `setup.py` or a build backend is not read. pytest results need its JUnit report; unittest results come from its verbose output.
- .NET discovery never evaluates MSBuild: conditional or computed properties are shown as unresolved, `global.json` `paths` (SDK 10) is not read, and csharp-ls picks the solution in its root folder itself (several solutions in one folder are not chosen between). `dotnet test` results need the VSTest TRX logger; projects that switch to Microsoft.Testing.Platform get problems and raw output only.
- Task settings last for the session; they are not saved.
- The WebView workbench's terminal draws plain text and has no mouse selection (the native one draws colours and selects; see the native list above), and on macOS and other non-Linux Unix systems background jobs that leave the shell's process group and ignore the hang-up can outlive it ([terminal sessions](../architecture/process-supervision.md#terminal-sessions)).

## Extensions, profiles, AI

- Extensions are declarative only; no code-executing runtime, signing or marketplace.
- Capability contracts for later Phase 3 services (version control, testing, packages, artifacts, profiling, schemas, AI tools) are listed but Unsupported until their tasks land. Extension command actions are limited to inserting text and switching theme, so a command placed on the Explorer or tab menu still acts on the active editor. The WebView has no main menu bar yet; the editor's registry menu opens from the keyboard menu key or Shift+F10, and right-click keeps the platform menu. The egui fallback keeps its existing palette and menus and runs commands without the new context checks; trust for tasks, terminals and debugging is still enforced by those services.
- Changing profile requires a restart; profiles do not configure keybindings or layout.
- AI: adapters (OpenAI, Anthropic, compatible, local) and the desktop chat, edit proposals and inline suggestions are tested against local HTTP fixtures that follow the providers' documentation, not against the hosted services. Keys come from environment variables only. The model is chosen per purpose in `settings.toml` routes; the panel shows the route but has no model picker. The inline opt-in lasts for the session only. Chat links cover workspace files, not symbols. Edit proposals cannot create folders, rename or delete files.
- AI context: language-server definitions and references are not context sources yet (the enclosing definition comes from the syntax tree; for top-level code, such as a script, the ten lines either side are shared instead); version-control changes are not a context source yet (`VcsChanges` answers unavailable); secret redaction is a heuristic; the agent's tools are the built-in entries of the capability registry (PF-009) and extensions or adapters cannot register any yet (no runtime); language providers contribute no tools yet, and definitions and references work only for files open in the editor. The agent runs one tool at a time and its limits are fixed defaults, not settings. Gemini is not a supported provider kind. Background callers (agents, extensions) are held to 4 calls in flight and 120 a minute, fixed defaults with no setting yet; a background workspace-symbol query shares Quick Open's single slot and gives way to the person's search.

## Engineering

- WebView workbench behaviour is covered by Vitest, the in-page self-test and compatibility checks, real-window input checks under Xvfb and IPC fuzzing; the egui fallback by headless `egui_kittest` tests. Rendering is not compared with screenshots.
- Performance numbers come from one cloud VM without a GPU.
- Freed memory is not returned to the OS by glibc after closing large documents (the host keeps about 60 MiB of freed arena memory after large files; an allocator change is deferred).
- If the session owner thread fails, the window stays open but the session ends: the page shows an error and unsaved changes are offered back at the next start.
- The CLA is a draft; no signing workflow exists.
