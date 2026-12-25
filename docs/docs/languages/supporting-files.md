---
title: Supporting files
---

# Supporting files

The files around your code (configuration, documentation, lock files, Git files and `.editorconfig`) get diagnostics, outline, completion and formatting from Sorite itself. No language server or tool is needed, and they work in restricted folders too.

| Files | What you get |
|---|---|
| JSON, JSONC, YAML, TOML | syntax and duplicate-key problems, schema checks, completion and hover from the schema, outline, folding; JSON and JSONC formatting that keeps comments |
| Markdown | outline by heading, link and anchor completion, links that open their file, lint (heading levels, empty links), a live preview in its own window |
| Lock files (`Cargo.lock`, `package-lock.json`, `yarn.lock`, `poetry.lock`, …) | an outline of their packages |
| `.gitignore`, `.gitattributes`, `.gitmodules`, Git config | completion of attribute names and keys; ignore patterns list the files they match |
| `.editorconfig` | completion of keys and values; the settings are applied while you type and save |

## Schemas {#schemas}

Common files are checked against bundled schemas (GitHub workflows, Cargo, `pyproject.toml`, `package.json`, `tsconfig.json`, `global.json`, Docker Compose, development containers, CMake presets, vcpkg, Kubernetes, OpenAPI and Sorite's own settings). A value the schema rejects offers a quick fix to an allowed one, which you review before it is applied. The status bar shows which schema applies and why. A file can name its own schema (`$schema` in JSON, a `yaml-language-server: $schema=` comment in YAML, `#:schema` in TOML); a project can map files in `.sorite/schemas.toml`; you can add your own associations in `settings.toml`:

```toml
[schemas]
associations = { "deploy/*.yaml" = "kubernetes-service" }
```

## EditorConfig

| Property | Effect |
|---|---|
| `indent_style`, `indent_size`, `tab_width` | Tab and Enter indentation, and formatting |
| `end_of_line` | line endings when saving |
| `trim_trailing_whitespace`, `insert_final_newline` | applied when saving, as one undo step |
| `max_line_length` | shown in the status bar |

`charset` and `end_of_line = cr` are reported as unsupported rather than applied.

Detail: [Supporting files architecture](../architecture/supporting-files.md).
