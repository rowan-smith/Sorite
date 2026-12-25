---
title: Write an extension
---

# Write an extension

An extension is a folder with one file, `extension.toml`. It can add file types, decorations, commands, settings, [colour themes](#colour-themes), [fonts and bundles](#fonts-and-bundles), keymaps, [icon packs](#icon-packs) and [adapters for tools you installed](../architecture/extensions.md#declared-adapters). It is data: nothing in it runs.

This guide builds a small one that recognises release note files and marks breaking changes. The finished folder is in the repository under `fixtures/docs-workspaces/extension`.

## 1. Describe it

Make a folder and put this in `extension.toml`:

```toml
manifest_version = 5
id = "example.release-notes"
name = "Release Notes"
version = "1.0.0"
publisher = "Example"
description = "Highlights release note files and marks breaking changes."
categories = ["languages", "editor"]
license = "MIT"

[host]
api = "^0.1"
```

Choose an `id` of your own, as `publisher.name` in lowercase. Ids that start with `sorite.` belong to Sorite. Open the folder in Sorite while you write: the editor completes the keys and marks mistakes.

## 2. Add something

A file type, a mark for the word `BREAKING`, and a command:

```toml
[[contributes.languages]]
id = "release-notes"
name = "Release Notes"
extensions = ["notes"]
comments = { line = "#" }
icon = { badge = "RN", tone = "teal" }

[[contributes.decorations]]
id = "breaking"
pattern = "\\bBREAKING\\b"
style = "warning"
languages = ["release-notes"]

[[contributes.commands]]
id = "insert-breaking"
title = "Insert Breaking Change"
description = "Start a line that describes a breaking change"
category = "Edit"
action = { insert_text = "BREAKING: " }
when = ["editor"]
menus = ["palette", "editorContext"]
```

Every key is listed in the [manifest reference](../architecture/extensions.md#manifest-reference). Ask only for permissions you need. Each one needs a reason, and people read it before they allow it.

## 3. Check it

```sh
sorite --check-extension path/to/folder
```

This opens no window. It lists every problem with its line and column, or what the extension adds:

```text
example.release-notes 1.0.0 (Release Notes), 3 files, 1293 bytes
  languages: Release Notes
  commands: Insert Breaking Change
  decorations: breaking
```

The command ends with an error code when something is wrong, so a build can use it.

## 4. Pack it

```sh
sorite --pack-extension path/to/folder
```

This checks the folder again and writes `example.release-notes-1.0.0.sorite-extension` into the current folder. Hidden files are left out. An existing package is never replaced, so raise `version` for each one you give away. The same files always make the same package.

A package holds at most 2,560 files, 4 MiB each and 16 MiB together. File names use letters, digits, spaces and `-_+@.`, so that they are stored alike on Linux, macOS and Windows. Links are not allowed.

## 5. Try it

[Install the package](./extensions.md#installing-from-a-file) in Sorite, open a `.notes` file and look for the mark. To try a change, raise the version, pack and install again. Sorite does not need a restart.

## Colour themes {#colour-themes}

`[[contributes.themes]]` colours the editor. With format 6, `[[contributes.color_themes]]` colours the window too:

```toml
[[contributes.color_themes]]
id = "night"
label = "Harbour Night"
kind = "dark"            # also light, high-contrast-dark, high-contrast-light

[contributes.color_themes.editor]
background = "#0f1f2b"
foreground = "#d6e4ec"

[contributes.color_themes.syntax]
keyword = "#ffb86b"

[contributes.color_themes.workbench]
panel = "#132836"
text = "#d6e4ec"
accent = "#ffb86b"
on_accent = "#1c1206"
```

- **What you leave out** comes from Sorite's theme of the same `kind`. The editor and syntax keys are in [theming](../architecture/theming.md#two-theme-layers), the `workbench` roles and their meaning on the [design tokens](../development/design-tokens.md#colour-roles) page. The `tone_…` roles colour the file badges.
- **Readable, or replaced.** Sorite checks each text and icon colour on the surfaces it is drawn on. One that fails is replaced by Sorite's own; if your text is fine and the surface is the problem, the surface is replaced. High contrast kinds need 7:1 for text.
- **The editor's `background`** also colours the active tab.
- **Only `hover`** and the editor's selection, current line and highlights may be see-through.
- **Not yours to colour:** questions, trust, sharing, approvals and banners.

`sorite --check-extension` lists the colours that would be replaced as warnings, with the contrast they have and need. A complete example is in `fixtures/docs-workspaces/color-themes` in Sorite's source.

## Fonts and bundles {#fonts-and-bundles}

Both need format 6:

```toml
[[contributes.typography]]
id = "deck"
label = "Harbour Deck"
interface = { family = "Inter", size = 14 }
editor = { family = "DejaVu Sans Mono", size = 15, line_height = 1.6, ligatures = false }

[[contributes.appearance_bundles]]
id = "harbour"
label = "Harbour"
color-theme = "night"          # your own, by its id
typography = "deck"
file-icons = "example.paper-icons/files"   # another extension's
```

- Everything but `id` and `label` is optional. What you leave out stays Sorite's own in a font profile, and as it was in a bundle.
- `family` is one installed family, not a list and not a file. The editor's must have a fixed width.
- Sizes: `interface.size` 11 to 18, `editor.size` 6 to 72, `line_height` 1 to 2.5.
- A bundle may also set `project-icons`, `workbench-icons` and `symbol-icons`. If it needs another extension, name that one in `requires`.

## Icon packs {#icon-packs}

An icon pack is SVG files and one mapping file that says what each icon stands for. The finished example is in the repository under `fixtures/docs-workspaces/icon-pack`.

```toml
manifest_version = 6
# id, name, version, publisher and [host] as above

[[contributes.icon_packs]]
id = "files"
label = "Paper"
slots = ["file-icons"]            # also project-icons, workbench-icons, symbol-icons
mapping = "icons/files.toml"
registry = 1
license = "MIT"
attribution = "Drawn for Sorite's documentation"
```

The mapping file names the icons once, then uses the names:

```toml
[defaults]
file = "file"
folder = "folder"
folder_open = "folder-open"

[assets]
file = { svg = "icons/svg/file.svg" }
rust = { svg = "icons/svg/rust.svg", light = "icons/svg/rust-light.svg" }
folder = { svg = "icons/svg/folder.svg" }
folder-open = { svg = "icons/svg/folder-open.svg" }
folder-src = { svg = "icons/svg/folder-src.svg" }
notes = { glyph = "file", badge = "RN", tint = "teal" }   # one of Sorite's own shapes

[names]
"CHANGELOG" = "notes"

[extensions]
"notes" = "notes"

[folders]
"src" = "folder-src"

[map]
"language.rust" = "rust"
```

- **From specific to general.** Sorite asks for the name, then the role, the extension, the language and at last the default. `[map]` uses what Sorite knows about a file: `role.test` is a test in every language, so you need no list of test names. The keys are in the [specification](../architecture/appearance-packs.md#3-semantic-keys).
- **What you leave out** stays Sorite's own. With `extends = "publisher.extension/id"`, another pack is asked first.
- **Variants.** `light`, `dark` and `high_contrast` are optional files beside `svg`. With high contrast on, an icon without a `high_contrast` file is replaced by Sorite's.
- **Colour.** SVG files keep their colours. `tint = "text"` draws them in the text colour instead.
- **SVG files** hold shapes, gradients and clip paths, up to 64 KiB each. Scripts, text, embedded images, CSS, filters, `use` and links to anything outside the file are refused.
- **Limits.** One mapping file has at most 8,192 entries, 2,048 icons and 1 MiB.

`sorite --check-extension` reads the mapping file and checks every SVG file, so a mistake shows before anyone installs the pack.

Try a pack by packing and installing it. A folder copied into Sorite's configuration by hand has no list of file digests, so its icons are refused unless each `[assets]` entry has a `sha256` key.

## Versions

- `manifest_version` is the shape of the file. Sorite reads formats 1 to 6. Format 5 is enough for everything except icon packs, colour themes of the whole window, font profiles and bundles, which need 6. An older Sorite refuses a newer format and says so.
- `host.api` says which versions of Sorite's extension interface you support. `^0.1` means 0.1 and its fixes. Another range is refused with a message that names both.
- `version` is yours. Extensions that need yours can ask for a range, such as `requires = [{ id = "example.release-notes", version = "^1" }]`.

What Sorite promises about these numbers is in [ADR 0113](../adr/0113-local-extension-packages.md).
