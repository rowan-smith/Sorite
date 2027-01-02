---
title: Supporting files
---

# Supporting files

The files around your code (configuration, documentation, lock files, Git files and `.editorconfig`) get diagnostics, outline, completion and formatting from Sorite itself. No language server or tool is needed, and they work in restricted folders too.

| Files | What you get |
|---|---|
| JSON, JSONC, YAML, TOML | syntax and duplicate-key problems, schema checks, completion and hover from the schema, outline, folding; JSON and JSONC formatting that keeps comments |
| Dockerfiles (`Dockerfile`, `Containerfile`, `api.Dockerfile`, `Dockerfile.dev`, …) | mistakes with quick fixes, outline by stage, completion, colours, going to stages and variables ([below](#dockerfiles)) |
| Compose files | the schema checks of YAML, and going to services, networks, volumes and files ([below](#compose)) |
| Markdown | outline by heading, link and anchor completion, links that open their file, lint (heading levels, empty links), a live preview in its own window |
| Lock files (`Cargo.lock`, `package-lock.json`, `yarn.lock`, `poetry.lock`, …) | an outline of their packages |
| `.gitignore`, `.gitattributes`, `.gitmodules`, Git config | completion of attribute names and keys; ignore patterns list the files they match |
| `.editorconfig` | completion of keys and values; the settings are applied while you type and save |

## Schemas {#schemas}

Common files are checked against bundled schemas (GitHub workflows, Cargo, `pyproject.toml`, `package.json`, `tsconfig.json`, `global.json`, Docker Compose, development containers, CMake presets, vcpkg, Kubernetes, OpenAPI and Sorite's own settings). A value the schema rejects offers a quick fix to an allowed one, which you review before it is applied. The status bar shows which schema applies and why. A file can name its own schema (`$schema` in JSON, a `yaml-language-server: $schema=` comment in YAML, `#:schema` in TOML); a project can map files in `.sorite/schemas.toml`; you can add your own associations in `settings.toml`. An OpenAPI document is checked by the version in its `openapi` field (3.0, 3.1 or 3.2), whatever the file is called; the [OpenAPI extension](../guides/openapi.md) adds more:

```toml
[schemas]
associations = { "deploy/*.yaml" = "kubernetes-service" }
```

## Dockerfiles {#dockerfiles}

![A Dockerfile with two stages. Problems says that MAINTAINER is deprecated, and Quick Fix offers to change it to a label.](/img/docs/guides/editor/image-recipe-dark.png)

- **Mistakes** appear while you type: a word that is no instruction, `FROM` with a variable nobody defines, two stages with one name, `RUN` text that never ends, a password in `ARG` or `ENV`, and older ways of writing things. Where one change settles it, **Quick Fix** offers it.
- **Go to Definition** and **Find References** work on the names of stages (`FROM build`, `COPY --from=build`) and on variables of `ARG` and `ENV`.
- **Completion** offers instructions, their options, the stages above, and the variables that can be used at that place.
- **Templates:** `stages`, `cache`, `secret`, `user` and `healthcheck`, then **Tab**.

A file without problems still can fail to build: Sorite reads the text and does not look at images. To check it with Docker, build it ([Docker guide](../guides/docker.md#build-an-image)) or use [Docker's language server](../guides/docker.md#language-server).

Docker Bake files (`docker-bake.hcl`) are recognised and can be commented and edited; anything more needs that language server.

## Compose files {#compose}

![A Compose file: under depends_on, completion offers the services db, web and worker.](/img/docs/guides/editor/compose-names-dark.png)

Press **F12** on a name or a path, or hold Ctrl and click:

| On | Goes to |
|---|---|
| a service in `depends_on`, `extends`, `links`, `volumes_from` or `network_mode: service:…` | the service |
| a network, volume, secret or config of a service | where it is defined |
| `build`, `context` and `dockerfile` | the Dockerfile |
| `env_file`, `include`, the `file` of `extends`, of a secret or a config, and a mounted file | the file |

**Find References** on a definition lists the services that use it. Completion offers the names that fit. A name that is not in the file is not marked as wrong, because another file of the project can define it.

**Templates:** `service`, `database` and `depends`, then **Tab**. `database` uses a password from a secret, not one written into the file; Sorite does not create the secret or its file for you.

Paths that begin with `/` and paths with variables are not followed.

## EditorConfig

| Property | Effect |
|---|---|
| `indent_style`, `indent_size`, `tab_width` | Tab and Enter indentation, and formatting |
| `end_of_line` | line endings when saving |
| `trim_trailing_whitespace`, `insert_final_newline` | applied when saving, as one undo step |
| `max_line_length` | shown in the status bar |

`charset` and `end_of_line = cr` are reported as unsupported rather than applied.

Detail: [Supporting files architecture](../architecture/supporting-files.md).
