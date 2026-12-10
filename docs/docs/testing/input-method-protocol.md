---
title: Input-method protocol (native editor)
---

# Input-method protocol (native editor)

A manual run of real input methods and keyboard layouts against the native application. Automated tests inject composition events (`apps/desktop/src/editor_tests.rs`) and drive a real X11 window with XTEST (`tools/native-frontend/keyboard_check.py`); neither uses a real CJK input method, its candidate window or a platform emoji picker. Every run is recorded in the [validation ledger](../roadmap/native-frontend-validation.md); a platform without a run keeps its pending verification row.

:::info[When]
At every checkpoint where a tester and machine are available, and mandatory before the native default switch (NF-027).
:::

## Set-up

| Platform | Input methods | Layouts |
|---|---|---|
| Windows 11 | Microsoft Japanese IME, Microsoft Pinyin, Microsoft Korean IME | US-International (dead keys), German (AltGr) |
| macOS (current and previous) | Japanese (Romaji), Pinyin – Simplified, 2-Set Korean | ABC – Extended (dead keys), German |
| Linux X11 | IBus (Anthy or Mozc, libpinyin, Hangul) and Fcitx 5 (Mozc, Pinyin, Hangul) | us intl, de; a Compose key |
| Linux Wayland (GNOME, KDE) | IBus and Fcitx 5 through the compositor's text-input protocol | as X11 |

Record the build, operating system and version, input method and version, whether the machine is physical, the display scale, and the winit version from the [dependency review](../development/dependencies.md).

## Steps

For each input method, in a scratch file. Note what was shown and inserted, where the candidate window was, and any key that did something else.

1. **Composition.** Type a word that needs conversion (Japanese `nihongo`, Pinyin `zhongguo`, Korean `hangug`). Expect underlined pre-edit text at the caret, the candidate window next to the caret, and nothing in the document until you confirm.
2. **Commit and undo.** Confirm the candidate. Expect the converted text once; one Ctrl+Z (⌘Z) removes it.
3. **Cancel.** Start a composition and press Escape. Expect no text and an unmodified document.
4. **Over a selection.** Select a word and compose. Expect the selection to stay visible while composing and to be replaced on commit.
5. **Several carets.** Add carets on three lines (Ctrl+Alt+Down) and compose. Expect the pre-edit at each caret and the commit inserted at each.
6. **Caret rectangle.** Compose at the end of a long line and near the bottom of the window. Expect the candidate window to follow the caret.
7. **Dead keys and Compose.** With US-International (or ABC – Extended): `´` then `e` gives é; `´` then space gives ´. On Linux, Compose `o` `"` gives ö.
8. **AltGr.** With German: AltGr+Q gives @ and AltGr+E gives €, and no Ctrl+Alt shortcut runs.
9. **Emoji picker.** Windows Win+. , macOS Ctrl+⌘+Space, GNOME Ctrl+. : pick an emoji. Expect it inserted at the caret as one character.
10. **Shortcuts with an input method on.** With the input method active but not composing, Ctrl+S (⌘S) saves and Ctrl+Shift+P (⌘⇧P) opens the palette.
11. **Text fields.** Repeat steps 1 and 7 in the find bar and the command palette.

## Recording

One row per platform and input method in the ledger: steps passed, steps failed with what happened, versions, physical or virtual.
