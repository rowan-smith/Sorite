---
title: Screen-reader protocol (native editor)
---

# Screen-reader protocol (native editor)

A manual run of real screen readers against the native application. Automated checks read the platform accessibility tree (`tools/native-frontend/a11y_tree_check.py` in CI); only a person with a screen reader can say what is announced and whether it is usable. Every run is recorded in the [validation ledger](../roadmap/native-frontend-validation.md), and each platform without a run keeps its pending verification row.

:::info[When]
At every checkpoint where a tester and machine are available, and mandatory before the native default switch (NF-027).
:::

## Set-up

| Platform | Screen readers | Notes |
|---|---|---|
| Windows 11 | NVDA (current release), Narrator | NVDA in browse and focus mode; Narrator scan mode off |
| macOS (current and previous) | VoiceOver | Accessibility permission is not needed for VoiceOver itself |
| Linux (GNOME on Wayland and X11) | Orca | `gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled true` |

Build: the checkpoint's artifact, or `cargo build --release -p sorite-desktop`. Record the build, the operating system version, the screen reader version, the display scale and whether the machine is physical.

Files: a small source file with tabs, a line of Hebrew or Arabic, an emoji sequence and an inlay hint (any Rust file with rust-analyzer installed); a file of 20,000 lines; a file with one line of 300 KB.

## Steps

Each step names what the reader should announce. Note anything else it says, anything it misses, and any delay over a second.

1. **Focus.** Open the small file and tab into the editor. Expect "Editor: *file*", an edit or document role, and the current line.
2. **By line.** Up and Down through 20 lines. Expect each line's text, without inlay hints; tabs as white space.
3. **By word and character.** Ctrl+Left and Ctrl+Right (Option on macOS), Left and Right, across the mixed-script line and the emoji. Expect one stop per word and per visible character; an emoji sequence is one character.
4. **Continuous reading.** Start "say all" (NVDA+Down, VoiceOver VO+A, Orca Insert+;) at the top of the 20,000-line file and let it read past the first screen. Expect it to continue in order without repeating or skipping lines. Note where it stops.
5. **Jumps.** Ctrl+End, then read the line; Ctrl+Home, then read the line. Expect the last and first lines.
6. **Selection.** Shift+Down twice, Shift+Ctrl+Right. Expect the selected text announced. Then select with the screen reader's own command where it has one.
7. **Typing.** Type a word and delete it. Expect each character echoed and the deletion announced.
8. **Long line.** In the 300 KB line, read by word for a while, then press End and read the character before it.
9. **Find.** Ctrl+F, type a word, Enter. Expect the field announced, then the line of the match.
10. **Completion.** Trigger completion (Ctrl+Space) in the Rust file. Expect the list and the selected item; arrow through it; Escape closes it.
11. **Notices.** Cause an error notice (save a read-only file). Expect it announced without moving focus.
12. **Dialogs.** Close a modified file. Expect the dialog's title, its message and the default button (Cancel), and focus back in the editor afterwards.

## Recording

One row per platform and screen reader in the ledger: steps passed, steps failed with what was heard, versions, physical or virtual. A failure in steps 2 to 5 on a large file is the evidence that decides whether that platform needs a [platform text provider](../architecture/native-frontend.md#a-platform-text-provider).
