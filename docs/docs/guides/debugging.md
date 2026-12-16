---
title: Debug and predict
---

# Debug and predict

Sorite debugs Rust (lldb-dap), C# (netcoredbg) and Python (debugpy) through the Debug Adapter Protocol. Install the adapter yourself; see [setup](./setup-and-capabilities.md).

## Start

1. Set breakpoints: click the gutter or press **F9** on a line.
2. Rust and C#: build first (**Ctrl+Shift+B**). The executable becomes a target. Python: open the file to run.
3. Open the Debug panel (**Ctrl+Shift+D**), check the **Target** and press **F5**.

While paused: **F5** continue, **F10** step over, **F11** step into, **Shift+F11** step out, **F6** pause, **Shift+F5** stop. Open **Locals** to see variables; watch expressions run only when you press **Evaluate**.

:::warning

Evaluating a watch runs code in your program and can change it. Opening a value marked "opening runs code" calls a getter.

:::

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
- The prediction stops at the first thing it does not model (a call, a loop), and says why.
- For Python and C#, open **Locals** first: listing their values can run program code, so Sorite waits until you do.
- Turn it off with **Predict next steps** in the Debug panel, or per language in `settings.toml` under `[prediction]`.

Details and the subset each language models: [predictive debugging](../architecture/prediction.md).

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
- **Prediction details** keeps three things apart: what the paused program reported (observed), what the source alone says (which lines run), and what was predicted without running anything.

Closing the dock does not end a session.

## Ask AI about the paused program

**AI: Explain Debugger State**, **AI: Explain Prediction** and **AI: Suggest Fix from Debugger** (AI menu or command palette) send the paused state to your AI provider, but only after a separate permission that names where it goes (**AI: Allow Sharing Debugger State…**). The request labels what was observed and what Sorite predicted; answers must mark their own guesses as hypotheses. Resuming makes an answer out of date, and the chat says so. **AI: Stop Sharing Debugger State** withdraws the permission.
