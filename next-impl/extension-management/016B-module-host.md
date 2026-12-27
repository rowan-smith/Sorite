# EM-016B — Host program for WebAssembly modules

**Task identifier:** EM-016B. **Queue:** extension management, Stage D. **Priority:** P2.

## Objective

Bring the interpreter-first route of the plan into the product's code, off in product builds: one small host program with Wasmi, and the worker that starts, limits and ends it.

## Binding sources

- /docs/docs/adr/0116-executable-extension-runtime.md, amendment of 2026-12-27.
- /docs/docs/roadmap/extension-runtime-plan.md: host program, limits, permissions, order of work (points 1 and 2).
- Prototype and hostile suite: experiments/extension-runtime.

## Requirements

- One process for each active extension, started by its first use, ended when idle. Nothing is started for an extension nobody uses.
- Sorite reads the module, checks its digest and passes the bytes. The host program opens no file.
- Messages with a version; every limit of the plan enforced; cancellation, and everything given back at the end.
- First capabilities, through the existing registry and permissions: read a granted file or document, project structure and symbols, return a proposal, log a line.
- **No type of Wasmi in a shared crate.** The SDK, messages and contracts name no runtime.
- A dependency review of `wasmi` and what it brings, in the host program only. No `unsafe`, no licence exception.
- The hostile suite is a required check on Linux, Windows and macOS.
- Absent from product builds; `release_features.py` checks it.

## Not part of it

Activation on any platform, the network, commands, secrets, AI, WebAssembly components, compiled code.

## Completion

Ledger section #em-016b, commit `em(016B): …`, delete this file and its README line.
