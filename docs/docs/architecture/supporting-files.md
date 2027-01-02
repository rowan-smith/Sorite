---
title: Supporting files
---

# Supporting files, schemas and EditorConfig

Supporting files are the files around the code: configuration (JSON, JSONC, YAML, TOML), documentation (Markdown), lockfiles, Git files (`.gitignore`, `.gitattributes`, `.gitmodules`, Git config) and `.editorconfig`. Sorite understands them in the shared Rust core. No language server, toolchain or AI is involved, so they work in any workspace, even an untrusted one. Design decisions: [ADR 0043](../adr/0043-supporting-files-in-the-core.md).

```mermaid
flowchart LR
  E[Edit] --> C[Core: document revision]
  C -->|post text + schema| W[Structured worker]
  W -->|analysis + problems| C
  C --> P[Page: diagnostics, outline, folds, completion, preview]
  S[Schema registry] -->|association + loaded set| C
```

The core owns all of it; the page only shows results.

## Detection

`ide-languages` `formats.rs` classifies a file in this order:

1. The user's `[files.associations]` glob → language id (settings).
2. The exact file name (`Cargo.lock`, `.gitignore`, `tsconfig.json`, …).
3. Conventions (`*.code-workspace` and `tsconfig.*.json` are JSONC; `.github/workflows/*.yml`; `.git/config`; `*.gradle.lockfile`).
4. The extension.
5. The first 1,024 bytes, for files without a known name or extension (a JSON object, a YAML document marker, a TOML table).

Anything else is plain text.

## Structured analysis

`ide-languages` `structured/` parses each format into one shape, `Analysis`, which holds nodes with char ranges, keys, parent and children, plus problems. The parsers are:

| Format | Parser | Notes |
|---|---|---|
| JSON, JSONC | own bounded recursive descent | strict JSON refuses comments and trailing commas; JSONC allows them |
| YAML | `saphyr-parser` events | anchors, aliases (one node each, never expanded), tags, several documents, `%YAML` version; no objects are constructed |
| TOML | `toml_edit` spans | tables, array tables, dotted keys, inline tables; types kept (integer, float, boolean, date-time); key and table conflicts |
| Markdown | `pulldown-cmark` offset iterator | headings with GitHub anchors, links, images, fences, YAML or TOML front matter (analysed as that format) |
| Line formats | own line parser (`lines.rs`) | ignore files, `.gitattributes`, Git config and `.gitmodules` (INI), `.editorconfig`, `yarn.lock`, `gradle.lockfile` |

Analysis runs on a worker thread (`StructuredService`), and results are tied to the document revision. The core drops stale results and posts edits again at the next poll. Diagnostics, outline and folding come from the analysis only when no language server serves the document. A JSON or YAML server, if the user installs one, takes over.

Bounds (`Limits`): depth 128, 250,000 nodes, 200 problems, 4,096 chars per kept scalar, 10,000 YAML aliases. Mutated-input and alias-bomb tests run these bounds.

### Features per format

- **Diagnostics:** syntax errors, duplicate keys (a warning in JSON; an error in YAML, except the `<<` merge key), TOML conflicts, schema problems (code `schema`, kept apart from `syntax`), and Markdown lint (heading increments, empty links, missing anchors, broken local links).
- **Outline, breadcrumbs, folding:** from the analysis. Markdown uses headings and sections; lockfiles use their packages; line formats use their sections.
- **Completion and hover:** schema keys and values, Markdown link paths and heading anchors, Git attribute names, EditorConfig keys and values, `.gitmodules` keys, and paths for ignore patterns.
- **Navigation:** YAML alias → anchor (*Go to Definition*) and anchor → aliases (*Find References*); Markdown links open their file (and heading) inside the workspace; ignore patterns list the files they match.
- **Names and paths in data files:** which values name a key of the same file, or another file, comes from extensions as [references](./extensions.md#project-data). `structured/references.rs` matches them on the analysed tree, `ide-core` `file_references.rs` finds the files. It opens only files inside the workspace, and a relative path begins at the folder of the file it is in.
- **Formatting:** JSON and JSONC are formatted in the core (comments and trailing commas are kept, and the indentation comes from EditorConfig or settings). Formatting is refused while there are syntax errors.
- **Quick fixes:** a value the schema rejects can be changed to one the schema allows (enum, const, boolean, default, examples). These are ordinary code actions, reviewed before applying.
- **Highlighting:** tree-sitter grammars for JSON, YAML, TOML and Markdown. Markdown injects fenced code (by info string), inline runs and front matter, with bounded caches. Line formats are highlighted by their own parser.

## Markdown preview

`markdown_preview` renders the document in the core (`render_preview`, at most 4 MiB of HTML). The HTML is escaped. Raw HTML is shown as code, images are placeholders (nothing remote is fetched), and links carry `data-href` instead of `href`. Blocks carry their source offsets: the preview highlights the block at the caret, and a click moves the caret. A click on a link asks the core, which opens only files inside the workspace. The page's CSP forbids scripts in any case.

## Lockfiles

`lockfile.rs` reads each format by its actual syntax and version:

- **TOML:** `Cargo.lock`, `uv.lock`, `poetry.lock`
- **JSON:** `package-lock.json` and `npm-shrinkwrap.json` (v1 and v2/3), `Pipfile.lock`, `packages.lock.json`, `conan.lock`
- **YAML:** `pnpm-lock.yaml`
- **Own dialects:** `yarn.lock` (classic and Berry) and `gradle.lockfile`

The packages (name, version, source) feed the outline and `Ide::locked_packages` / `locked_package_at`, the hook dependency navigation (task 028) uses.

The status bar marks the file as generated. The first edit warns that the tool will overwrite it. Sorite never runs the regenerate command.

## Git files

- Ignore files use the same matcher as Git (`ignore` crate, one pattern at a time). *Explain pattern* lists what a line matches, bounded to 20,000 visited entries and 200 matches; a matched folder stands for its contents. A test compares the matches with `git ls-files --others --ignored` for nested `.gitignore` files with negations.
- Patterns are never flagged as invalid or redundant: Git accepts them all, and redundancy depends on files that change.
- `.gitattributes` hovers and completions document Git's built-in attributes. `.gitmodules` completes keys, and paths navigate.

## EditorConfig

`ide-core` `editorconfig.rs` resolves a file's settings by walking up from its folder to the first `root = true`, at most 64 levels. It reads files of up to 256 KiB, applies sections in file order with the nearer file winning, and honours `unset`. Globs are converted by Sorite's own code, because EditorConfig globs differ from shell globs: `**`, `{a,b}`, `{1..9}` and `[!x]` are supported, and a pattern without `/` matches at any depth.

| Property | Applied to |
|---|---|
| `indent_style`, `indent_size`, `tab_width` | typing (Tab, Enter auto-indent), formatting options sent to servers, core JSON formatting |
| `end_of_line` | saving (the document's line ending is set) |
| `trim_trailing_whitespace`, `insert_final_newline` | saving, as one undo step before the write |
| `max_line_length` | shown in the status bar only |
| `charset`, `end_of_line = cr` | reported as unsupported in the status bar, never applied silently |

Settings come from EditorConfig first, then `[language.<id>]`, then `[editor]`.

## Schemas

`ide-schemas` holds the schema registry.

**Association order.** The first match wins:

1. a reference in the document: `$schema` (JSON), a `yaml-language-server: $schema=` modeline (YAML), `#:schema` (TOML); front matter uses its own format
2. the user's `[schemas.associations]` glob → schema
3. the project's `.sorite/schemas.toml` `[associations]` (paths relative to the project folder)
4. a bundled file pattern
5. content (`openapi`; Kubernetes `apiVersion` and `kind`)

For OpenAPI, content comes before the bundled file pattern.

The status bar shows the schema and why it applies.

**Loading.** Bundled schemas are compiled in. Local files must be inside a workspace folder and at most 4 MiB. Remote schemas are only ever read from the download cache. Downloading needs a native confirmation: `schema_download` asks the user. Downloads are HTTPS only (or HTTP to loopback) and refuse private, link-local and unresolvable destinations. A download follows at most 3 redirects and 16 referenced documents, at most 4 MiB each, with a 20 s timeout. Document text is never sent anywhere.

**Validation** is JSON Schema, by the draft that the schema names: 4, 6, 7, 2019-09 or 2020-12. The differences are in `schema/index.rs` of `ide-languages`: which keywords a draft has, that words beside a `$ref` do nothing up to Draft 7, and that `1.0` is a whole number from Draft 6 on. A schema that names no draft is read with every keyword. It runs on the worker with bounds: 500,000 steps, `$ref` depth 64, 200 problems and 250 ms. Recursive references are cut off and reported as `schema-incomplete`. YAML and TOML values are validated with their own types.

**References.** A `$ref` is resolved by address (RFC 3986), with `$id`, `$anchor`, `$dynamicRef` and `$recursiveRef`. A local schema brings the local files that it refers to, inside the workspace, and schemas on the web that were downloaded before. When one of those files changes, the schema is read again.

**Writing schemas** is the bundled extension [JSON Schema Studio](../guides/json-schema.md). While it is on, a schema is checked with the schema of its draft, and `schema/outline.rs` says which keywords do nothing and which references lead nowhere.

`crates/ide-schemas/tests/standards.rs` runs the cases of the OpenAPI Initiative and of the JSON Schema Test Suite, which are downloaded by hand. All 117 OpenAPI documents are judged as their authors do, but for four whose rules are newer than the published schemas. Of the required JSON Schema cases, all of every draft are judged right but those of `format`, which the specification makes a note, and of `$vocabulary`. The optional cases were not run. Patterns that only JavaScript has are not checked, and a check says so.

### Bundled schemas and notices

Each third-party schema is the unmodified upstream file, only minified. `bundled.rs` records its source URL, licence and the SHA-256 of the downloaded bytes. A bundled schema may reference another bundled schema by URL; nothing is downloaded for it.

**OpenAPI.** A document is checked by the schema of the version in its own `openapi` field, whatever the file is called: 3.0, 3.1 or 3.2. In 3.1 and 3.2 the schemas inside the document are checked too, as JSON Schema 2020-12 with the OpenAPI words, unless `jsonSchemaDialect` names another dialect. Swagger 2.0 documents are not checked. A file named like an OpenAPI document (`openapi.yaml`, `*.openapi.json`) that has no version yet gets completion for `openapi`.

| Schema | Upstream | Licence |
|---|---|---|
| GitHub workflow, GitHub action, Dependabot, Cargo, Cargo config, rust-toolchain, pyproject, package.json, tsconfig, jsconfig, global.json, launchSettings.json, appsettings.json, clangd | SchemaStore (schemastore.org) | Apache-2.0 |
| Docker Compose | compose-spec / compose-go | Apache-2.0 |
| CMake presets | Kitware CMake | BSD-3-Clause |
| vcpkg | microsoft/vcpkg-tool | MIT |
| Kubernetes Service, ConfigMap (v1.31) | yannh/kubernetes-json-schema, from the Kubernetes OpenAPI | Apache-2.0 |
| OpenAPI 3.0 (2024-10-18), 3.1 and 3.2 (2025-11-23, each in four parts) | OpenAPI Initiative (spec.openapis.org) | Apache-2.0 |
| JSON Schema Draft 4, 6, 7, 2019-09 (seven parts) and 2020-12 (eight parts) | json-schema.org | BSD-3-Clause |
| Sorite settings, Sorite extension manifest, OpenAPI selectors | written for Sorite | Sorite's licence |

Grammars and parsers: tree-sitter-json 0.24, tree-sitter-yaml 0.7, tree-sitter-toml-ng 0.7 and tree-sitter-md 0.5 (all MIT); saphyr-parser 0.4 (MIT OR Apache-2.0); toml_edit 0.25 (MIT OR Apache-2.0); pulldown-cmark 0.13 (MIT). `cargo deny` checks every licence.

The files Sorite recognises without a bundled schema (`compile_commands.json`, for example) still get syntax checks, outline and folding. No schema was invented for them.

## Bridge

The page reaches this through these commands:

- `language_status`: schema, generated file, EditorConfig;
- `schema_download`;
- `markdown_preview` and `markdown_follow_link`;
- the existing semantic requests (completion, hover, outline, folding, code actions, definition, references, formatting).

The page holds no format logic of its own, apart from mapping preview offsets between chars and UTF-16.

## Limitations

- YAML and TOML are not reformatted. A formatter that keeps comments and TOML types needs a lossless tree, which the parsers here do not give. JSON and JSONC are formatted.
- The CodeMirror indentation facets are not reconfigured per document. Typing, conveniences and formatting do follow EditorConfig through the core.
- Dependency navigation from lockfiles and manifests is completed in task 028. Schema cache accounting in the resource monitor is task 030.
