---
title: Common problems
---

# Common problems

## The app panics with `xkbcommon` or a GL error at startup

A runtime library is missing; see [prerequisites](./prerequisites.md#linux-system-libraries). In headless environments run under `xvfb-run`; Mesa's software renderer works but uses more memory and CPU than a GPU driver.

## The status bar says "Semantic: rust-analyzer off (restricted)"

The folder is not trusted. Use **Trust this folder**. Semantic features are disabled in untrusted folders because rust-analyzer runs build scripts and procedural macros; see [security](../architecture/security.md).

## "language server `rust-analyzer` was not found" or it crashes immediately

Install it with `rustup component add rust-analyzer`. A rustup proxy without the component exits at once; the IDE reports the first line of its error output and stops retrying after three crashes. Use **Workspace → Restart Language Servers** after fixing it.

## A tool is "not found" although it works in a terminal

Open the **Development Environment** view. Each project lists the tools it needs and what they resolved to; **Found on this machine** shows every installation discovery found and why one is unusable. If your tool lives somewhere Sorite does not look, use **Override…** on that tool (or `[[toolchains.override]]` in `settings.toml`), or turn on `import_login_shell` under `[toolchains]` to read `PATH` from your login shell once per session (Unix). Sorite no longer uses its own process's `PATH` order for tools: version files and your choices decide, and an override restores any choice.

## A language server needs a runtime that is missing

Pyright needs Node.js and csharp-ls needs the .NET runtime. Sorite resolves them like any other tool and passes them only to that server. Install the runtime (the view offers **Install…** for Node.js and the .NET SDK when their download source is enabled) or set an override; the server then starts without restarting Sorite.

## A file shows "Syntax: off (file over 1 MiB)"

Syntax highlighting is limited to files up to 1 MiB to bound memory and typing latency. The file is still fully editable. See [lazy loading and resources](../architecture/lazy-loading.md#syntax-analysis-limits).

## "changed on disk" banner

Another program modified the file while you had unsaved edits. Choose **Reload from disk** (discard yours) or **Keep mine** (the next save overwrites the disk version). Clean files reload automatically when the window regains focus.

## The window repaints when nothing changes

Set `SORITE_DEBUG_REPAINT=1` to print each frame's repaint causes to stderr. An idle window should draw no frames after the first ~0.5 s.

## The documentation build fails

Use Node.js 22 and `npm ci` in `docs/`. The site fails on broken links by design (`onBrokenLinks: 'throw'`).
