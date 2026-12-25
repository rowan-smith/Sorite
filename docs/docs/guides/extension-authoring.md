---
title: Write an extension
---

# Write an extension

An extension is a folder with one file, `extension.toml`. It can add file types, decorations, commands, settings, editor themes, keymaps and [adapters for tools you installed](../architecture/extensions.md#declared-adapters). It is data: nothing in it runs.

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

Every key is listed in the [manifest reference](../architecture/extensions.md#manifest-reference-format-5). Ask only for permissions you need. Each one needs a reason, and people read it before they allow it.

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

A package holds at most 512 files, 4 MiB each and 16 MiB together. File names use letters, digits, spaces and `-_+@.`, so that they are stored alike on Linux, macOS and Windows. Links are not allowed.

## 5. Try it

[Install the package](./extensions.md#installing-from-a-file) in Sorite, open a `.notes` file and look for the mark. To try a change, raise the version, pack and install again. Sorite does not need a restart.

## Versions

- `manifest_version` is the shape of the file. Sorite reads formats 1 to 5. Use the newest one your readers' Sorite knows.
- `host.api` says which versions of Sorite's extension interface you support. `^0.1` means 0.1 and its fixes. Another range is refused with a message that names both.
- `version` is yours. Extensions that need yours can ask for a range, such as `requires = [{ id = "example.release-notes", version = "^1" }]`.

What Sorite promises about these numbers is in [ADR 0113](../adr/0113-local-extension-packages.md).
