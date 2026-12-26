---
title: Debug and predict
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Debug and predict

Sorite debugs through the Debug Adapter Protocol with the adapter you install:

| Language | Adapter |
|---|---|
| Rust, C and C++ | lldb-dap (GDB 14+ for C and C++ as a fallback) |
| C# and .NET | netcoredbg (none for macOS on Apple silicon) |
| Python | debugpy, in the chosen environment |
| JavaScript and TypeScript (Node.js, and pages in a browser) | js-debug |
| Java | not yet: planned in Phase 4 ([why](../languages/java.md)) |

Which adapters were found is shown in [Setup and capabilities](./setup-and-capabilities.md). Platform results: [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix).

![A Rust program paused at a breakpoint on line 11. The Debug tab shows the call stack, local variables and the prediction "prediction stops at line 11: calls are not followed".](/img/docs/guides/debugging/stopped-debugger-dark.png)

## Start

1. Set breakpoints: click the gutter or press **F9** on a line.
2. Compiled languages: build first (**Ctrl+Shift+B**); each executable the build reports becomes a target. Python and JavaScript: open the file or pick the run configuration.
3. Pick the run configuration on the [toolbar](./toolbar.md) and press **F5**. The Debugger opens in the bottom dock (**Ctrl+Shift+D**).

While paused: **F5** continue, **F10** step over, **F11** step into, **Shift+F11** step out, **F6** pause, **Shift+F5** stop. Open **Variables** to see values; watch expressions run only when you press **Evaluate**.

:::warning

Evaluating a watch runs code in your program and can change it. Opening a value marked "opening runs code" calls a getter.

:::

![The Run/Debug Configurations dialog for "cargo run --bin shop": name, where it is stored, project, target, program, module, arguments, working folder, environment, runtime, build configuration, launch profile, console, page and steps before launch.](/img/docs/guides/debugging/run-configurations-dark.png)

## Predictions

When the program pauses, Sorite predicts the next few statements of the current function from the source and the values the debugger reported. Nothing runs to make a prediction.

```mermaid
flowchart LR
  P[Paused at a line] --> V[Observed values]
  V --> A[Sorite evaluates the next statements]
  A --> R[Notes: predicted values, branch, return or failure]
  R -->|resume, step, edit, frame change| H[Hidden]
```

- Notes in the editor say **predicted** (for example `predicted: c = 16`), and a branch that will not run is struck through.
- The prediction stops at the first thing it does not model (a call, a loop), says why and suggests a breakpoint there.
- When the language's analyser warns about a line the program is about to run (for example Pyright: a value may be `None`) and a value at this stop makes it real, the Debug panel says that line may fail.
- For Python and C#, open **Locals** first: listing their values can run program code, so Sorite waits until you do.
- Turn it off with **Predict next steps** in the Debug panel, or per language in `settings.toml` under `[prediction]`.

Details and the subset each language models: [predictive debugging](../architecture/prediction.md).

![Paused in discounted() at line 16: the editor shows "predicted: rounding = 50" and "predicted return: 3941", and the Debug tab says the prediction stops at line 17.](/img/docs/guides/debugging/predictions-dark.png)

## The native Debugger

In the native workbench the Debugger sits in the bottom dock (bug icon in the left bar's bottom group, or **Ctrl+Shift+D**). One debugger state drives the editor's gutter, the toolbar's **Stop** and **Restart**, and the dock, so they always agree.

- **Toolbar:** Start, Continue, Pause, Step Over, Step Into, Step Out, Restart and Stop, with their keys in the tooltips. With several sessions, a **Session** chooser focuses one.
- **Variables:** the call stack beside the variables tree. Arrow keys move, **Right** opens a value, **Left** closes it.
- **Watches**, **Console** (type an expression and press **Enter** while paused), **Breakpoints** and **Threads** tabs.
- **Breakpoints** lists each breakpoint with its kind (breakpoint, conditional, logpoint) and what the debugger said about it. You can switch one off without removing it. In the gutter a dot is a breakpoint, a ring is switched off or not set, **?** is conditional and **»** is a logpoint.
- **Break on exceptions** (in **Breakpoints**) lists the exception filters the running debugger offers. **Add Function Breakpoint** breaks when a function of that name is entered; the list says whether the debugger could set it.
- **Data breakpoints:** while paused, right-click a variable and pick **Break When Value Changes**, **Is Read** or **Is Accessed**. They last for the session, and only some debuggers offer them. **View Memory** in the same menu shows where the variable lives (native code).
- **Loaded Sources** lists the scripts and modules the program loaded, when its debugger reports them. A source with a file opens in the editor; one the debugger serves (generated code) is shown read-only.
- **Disassembly** shows the machine code from the paused instruction, with the source lines between instructions, and **Step Instruction** and **Step Into Instruction** when the debugger can step by instruction. **Memory** reads 256 bytes at an address you type (read only).
- Each of these appears only when the running debugger supports it, and says so otherwise.
- **Prediction details** keeps three things apart: what the paused program reported (observed), what the source alone says (which lines run), and what was predicted without running anything. It also lists each prediction's inputs as observed, static or speculative, the predicted state of the variables, hazards the language's analyser reported on the predicted lines, and a **Set Suggested Breakpoint** button where the prediction stops ([why it predicts that](../architecture/prediction.md#why-it-predicts-that-p4-027)).

Closing the dock does not end a session.

### See a value as a table {#value-view}

While paused, select a variable and choose **View Value** beside **Variables**, or in the variable's right-click menu. The **Value** tab lays it out:

- A list of objects is a table with a column for each field (up to 20 columns).
- A list of plain values is a table of positions and values, and one object is a table of its fields.
- Text that holds JSON or XML is indented; other text is shown by lines.

![Paused in a Python program with the Value tab open: a table of four orders with the columns customer, number, paid and total.](/img/docs/guides/debugging/value-table-dark.png)

Rows are read 40 at a time. A debugger may run your program's code to show an object, for example Python's `__repr__`, so Sorite reads the rows only after you press **Read Rows**. For C, C++ and Rust they are read at once, because those debuggers read memory only. A value the debugger marks as lazy is never opened here. The tab shows the current stop only and closes when the program continues.

### See what threads and tasks wait for {#threads-and-tasks}

The **Threads** tab shows the function and line each thread is in. Click a thread to see its whole call stack.

For C, C++ and Rust it also says what a blocked thread waits for: a lock, a condition, a message, another thread, time or input. Sorite works this out from the functions on the call stack. It cannot say which thread holds a lock, because debuggers don't report it.

For Rust on Windows, Sorite reads a thread's call stack only when you click the thread, because LLDB can crash on a blocked Rust thread there. If that happens, debugging ends and you need to start it again.

![A paused Rust program with the Threads tab open: "reprice" and "restock" wait for a lock, "orders" waits for a message and "cleanup" waits for time to pass.](/img/docs/guides/debugging/threads-dark.png)

For Python programs that use asyncio, press **Read Tasks** to list the unfinished tasks: where each one is suspended and which task it waits for. This runs asyncio's own functions in the paused program, so it happens only when you press the button. Click a task to go to its line. If tasks wait for each other in a circle, the tab says so.

![A paused Python program with its asyncio tasks: "notify 1041" waits for "deliver 1041", which waits for sleep.](/img/docs/guides/debugging/tasks-dark.png)

What a blocked thread waits for is not shown for Python, .NET, JavaScript and Java. Tasks of other languages and runtimes, such as .NET's `Task` and Rust's tokio, are not listed.

## Debug a web page

Breakpoints in your JavaScript and TypeScript files stop the page in a real browser.

1. Start your development server, for example with **Run** on the project's `dev` script.
2. Add a **Web Page** configuration: choose the JavaScript or TypeScript project and set **Page** to the server's address, for example `http://localhost:5173`.
3. Set a breakpoint in a file the page loads and press **Debug**. A browser window opens with the page.

![The Run/Debug Configurations dialog for a Web Page configuration: project, page http://localhost:5173/, served folder and steps before. Below, "What Debug starts" says that a Chromium-based browser starts with an empty temporary profile.](/img/docs/guides/debugging/web-page-dark.png)

- **Browser:** the first Chrome, Chromium, Edge or Brave that Sorite finds. To choose one, set the environment variable `CHROME_PATH` to its program. Firefox and Safari are not supported.
- **Its own profile:** the browser does not see your sign-ins, extensions or history. Everything it stores is deleted when the session ends. Ending the session closes it.
- **Only pages of this computer:** `localhost`, `127.0.0.1` or `[::1]`.
- **Served folder:** set it when the server serves files from another folder than the project's, for example `public`.
- **Server and page together:** put both in a **Compound** configuration, with the page after the server.

You need js-debug, as for Node.js. Agents cannot open a page.

## Tracepoints, modules and attaching to a listening program

- **Tracepoints.** A logpoint writes its message to the Console without stopping. When the debugger says which line wrote the message, **Breakpoints** also counts the logpoint's hits ("set, logged 3 times") and shows its latest three messages under it; the last 50 are kept for the session. debugpy (1.8) does not say which line wrote a message, so Python logpoints show no count.
- **Python modules.** In a Launch configuration, set **Module** (for example `shop.cli`) instead of a program or target. Run starts `python -m shop.cli` and Debug starts the same module under debugpy, from the project's folder, with `src` on the import path for a src-layout package. Only dotted module names are accepted.
- **Attach to a program that listens for a debugger.** Start it so that it listens, create an **Attach to Process** configuration with **Or endpoint** set to the address, and press **Debug**. Stopping the session detaches: the program goes on running.

  | Language | Start the program with | Endpoint |
  |---|---|---|
  | Python | `python -m debugpy --listen 127.0.0.1:5678 --wait-for-client app.py` | `127.0.0.1:5678` |
  | Node.js | `node --inspect=127.0.0.1:9229 app.js` (`--inspect-brk` waits at the first line) | `127.0.0.1:9229` |

  For Node.js, processes the program starts are not followed: that would change the environment they get.

:::warning

The debugger connects to whatever program listens at the endpoint and can run code in it, and any program on this computer can listen on a port. Attach only to a program you started.

:::

Endpoints on this computer only: Sorite refuses other hosts, a port that also listens beyond loopback (other computers could control that program), and on Linux a port opened by another user. An endpoint written in a shared configuration file is used only after you press **Allow Attaching to …** in the configuration's Debug preview; the permission lasts until Sorite closes or the endpoint changes. Agents never attach.

A frame whose source is not your own says so in the call stack: `(npm package)`, `(Python package)`, `(generated)`, `(outside the workspace)`, or `(from the debugger, not a file)` for code the debugger serves itself (generated or decompiled). Async boundaries the debugger reports appear as separators that cannot be selected.

<ThemedImage
  alt="The debugger stopped at a breakpoint, with the Console showing the messages a logpoint wrote on the way (&quot;net is 1999&quot;) between the program's own output."
  sources={{
    light: useBaseUrl('/img/docs/guides/debugging/logpoints-light.png'),
    dark: useBaseUrl('/img/docs/guides/debugging/logpoints-dark.png'),
  }}
/>

## Ask AI about the paused program

**AI: Explain Debugger State**, **AI: Explain Prediction** and **AI: Suggest Fix from Debugger** (AI menu or command palette) send the paused state to your AI provider, but only after a separate permission that names where it goes (**AI: Allow Sharing Debugger State…**). The request labels what was observed and what Sorite predicted; answers must mark their own guesses as hypotheses. Resuming makes an answer out of date, and the chat says so. **AI: Stop Sharing Debugger State** withdraws the permission.
