---
title: Terminal
---

# Terminal

The terminal runs your shell in the open folder. It needs the folder's [execution trust](../architecture/security.md): a restricted folder gets no terminal, and revoking trust closes the open ones.

## Open and switch

| To | Do |
|---|---|
| Open a terminal | **Ctrl+Shift+`**, or **+** (*New Terminal*) in the Terminal tool window |
| Switch terminals | Click its tab; each tab keeps its own selection and scroll position |
| Close the shown terminal | **×** (*Close Terminal*); the shell and its programs stop |
| Leave the terminal | **Ctrl+Shift** shortcuts and the platform's command key still reach the workbench; plain **Ctrl+letter** goes to the shell |

Hiding the Terminal tool window never stops a shell.

![The Terminal tab with a bash session after cargo run, showing a compiler warning and the program output "Total: 39.41".](/img/docs/guides/terminal/terminal-dark.png)

## Inside a service

A terminal can also open inside something a [service](../architecture/platform/services.md#terminals) runs. Sorite asks first. The tab names the resource and the connection, and it closes when you no longer allow the connection to run code.

## Native workbench

The native workbench draws the terminal with the editor's renderer, font and colours:

- **Colours.** Programs' 16 colours are the theme's (red is the theme's error red), and 256-colour and true-colour output is drawn exactly. Bold text uses the bright colour, dim text is faded, underline and inverse are drawn.
- **Select and copy.** Drag to select, double-click for a word. **Ctrl+Shift+C** copies; **Ctrl+C** copies when text is selected and interrupts the program otherwise. **Ctrl+V** or **Ctrl+Shift+V** pastes (as one bracketed paste when the program asks for it).
- **Links.** **Ctrl+click** (**Cmd+click** on macOS) opens a web address in the browser, or a `path:line[:column]` in the editor; relative paths are under the folder the terminal started in.
- **Input methods.** Composition is shown at the cursor and only the committed text reaches the shell.
- **Screen readers.** The screen's text is exposed as text, like the editor's.
- **Scrollback.** Scroll with the wheel; typing returns to the bottom.

What differs from other terminals is listed under [limitations](../roadmap/limitations.md#egui-fallback).
