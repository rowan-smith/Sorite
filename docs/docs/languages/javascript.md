---
title: JavaScript and TypeScript
---

# JavaScript and TypeScript

Edit, build, run, test and debug Node.js projects with typescript-language-server, your package manager and js-debug.

## Install

| Tool | Needed for | How Sorite finds it |
|---|---|---|
| Node.js | everything | nvm, fnm, Volta, asdf, mise and PATH; `.nvmrc`, `.node-version` and `engines` say which version |
| npm, pnpm or Yarn | installs and scripts | `packageManager` in `package.json`, then the lock file. Bun is recognised but not run: [the folder's summary](../guides/setup-and-capabilities.md#folder-needs) says what is used instead |
| typescript-language-server and TypeScript | completion, diagnostics, navigation | PATH and npm prefixes; the workspace's own TypeScript is used when it has one |
| js-debug (VS Code's JavaScript debugger, standalone build) | debugging Node.js and web pages | `JS_DEBUG_HOME` |
| Vitest or Jest | tests | the project's `node_modules` |

## Work with a project

1. Open the folder and trust it. npm, pnpm and Yarn workspaces, packages, scripts, test targets and `tsconfig` references are read from the files. A `tsconfig` that `extends` another is read fully when you run **Evaluate Project Model** from the command palette: the project's own `tsc --showConfig` gives the effective options and path mappings. Nothing is compiled.
2. **Install** dependencies when Sorite asks: restoring needs your consent, and lifecycle scripts never run during a preview.
3. **Build** with **Ctrl+Shift+B** (`tsc -b`, or `tsc --noEmit` to type-check) using the project's own TypeScript.
4. **Run** a script, an entry file or a development server with **Ctrl+F5**.
5. **Test** from the Testing view: Vitest and Jest results with their locations.
6. **Debug** Node.js programs with **F9** and **F5**; source maps map compiled code back to TypeScript.

![A TypeScript file with typescript-language-server running and a "declared but never read" hint (typescript 6133) in Problems.](/img/docs/languages/javascript/editor-dark.png)

## More

- **Coverage** through Jest; **CPU profiles** from the V8 sampler, TypeScript profiled without compiling first.
- **Dependencies:** graphs checked against the lock file; changes are previewed in a copy; audits.
- **Generated JavaScript:** see what TypeScript emits for a file ([Compiled artifacts](../guides/artifacts.md)).

## Limits

- The evaluated model reads `tsconfig` files; conditional package exports and bundler settings are not evaluated.
- Attaching works for a program started with `node --inspect`, by its [address](../guides/debugging.md#tracepoints-modules-and-attaching-to-a-listening-program). Node.js accepts no debugger by process number alone.
- Pages are [debugged](../guides/debugging.md#debug-a-web-page) in Chrome, Chromium, Edge and Brave, not in Firefox or Safari.
- **TypeScript downloads type packages.** For JavaScript that uses packages without types, TypeScript's own server runs `npm install` for the matching `@types` packages, into its cache and not into your project. This gives more completions. It happens only in trusted folders, because no server runs elsewhere. Sorite has no switch for it yet.
- ESLint and `tsc` output become problems; rename and code actions come from the server.

Detail: [Language compatibility](../roadmap/language-compatibility.md), [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix).
