---
title: Extension runtime prototypes (measured)
sidebar_label: Extension runtime prototypes
---

# Executable extension runtime: measured prototypes

:::info[Status]

Phase 4 package P4-036, 2026-12-25. **Nothing here is in the product.** The prototypes follow the measurement plan of the [written evaluation](./extension-runtime-evaluation.md#measurement-plan-for-p4-036). The owner accepted the recommended direction on 2026-12-26 ([ADR 0116](../adr/0116-executable-extension-runtime.md#owner-decision-2026-12-26)); what it still needs is in the [plan](./extension-runtime-plan.md), which also measures an interpreter.

:::

## Answer first

- **Recommended for third-party code: a WebAssembly component in a process of its own.** The runtime keeps files and network away on every platform, and the process gives back all memory and survives a fault in the runtime. Sorite's own program does not grow.
- **A process alone is faster and smaller, but it is not a sandbox.** In the test it read a file it was never given, wrote one, and opened connections. Only Linux has a restriction that was tried here.
- **A component inside Sorite's process is not recommended.** It adds about 15 MiB to the program for everyone, keeps 40 to 55 MiB after its extensions are turned off, and puts a compiler into the process that holds the person's documents.
- **It needs three owner decisions first**: the licence, how `unsafe` in generated bindings is treated, and which limits count as good enough. See [ADR 0116](../adr/0116-executable-extension-runtime.md#questions-put-to-the-owner).

## What was built

`experiments/extension-runtime/` is a Cargo workspace of its own. It is not built with the product and not in its lockfile.

```mermaid
flowchart LR
  O[Owner thread<br/>ask, poll] --> W[Worker for each extension<br/>deadline, limits, grants]
  W --> C{Carrier}
  C --> P[Process]
  C --> A[Component<br/>in Sorite's process]
  C --> B[wasm-host process<br/>with the component]
  P -. Linux .-> L[Landlock + seccomp]
  B -. Linux .-> L
```

One Rust program is the extension. It is compiled for the machine and for `wasm32-wasip2`, and reads and writes the same framed messages both times ([ADR 0013](../adr/0013-bounded-transports.md)). A second one in JavaScript runs on Node.js. Each offers a command, a query over a file, and decorations.

What a caller relies on is in one place, the host, and holds for every carrier: a deadline and a cancellation for each call, at most 16 waiting calls, messages of at most 1 MiB, one host call (`read_text`) checked against the granted folder with links followed, at most 1,000 host calls for one call, 128 MiB of memory, three starts a minute, and a version check at the start. The process itself is owned by the product's `ide-process`.

## Hostile suite {#hostile}

`host/tests/runtimes.rs`, 13 tests. Each asks every carrier; the restricted ones exist on Linux only.

| Case | Process | Component in Sorite | Component in a process |
|---|---|---|---|
| Endless loop | Ended at the deadline | Interrupted at the deadline | Ended at the deadline |
| Memory growth | Ended when the host sees more than 128 MiB (every 20 ms) | The runtime refuses to grow it | Either, whichever is first |
| Crash; three crashes | An error; then it stays off | The same | The same |
| Broken header, impossible length, broken JSON, too long | Refused, ended | The same | The same |
| 100,000 host calls | Ended after 1,000 | The same | The same |
| Answers, then never reads again | Its caller waits no longer than the deadline | The same | The same |
| 26 calls at once | 9 or 10 refused, nobody waits, all others end when cancelled | The same | The same |
| Turned off in the middle, five times | No process left, late answers dropped | The same | The same |
| Asks the host for a file outside its folder, also by a link | Refused | Refused | Refused |
| **Opens a file, a TCP or UDP socket, or writes, by itself** | **It can.** With the restriction: refused | Refused: it has none of these | Refused: it has none of these |

The memory of a process is looked at and not limited by the system, so a fast one can go past the limit for a moment. Windows job objects and Linux control groups can limit it; the product has both for agents ([ADR 0102](../adr/0102-agent-process-containment.md)).

**Found while building it.** The first version wrote to the extension from the worker. An extension that stops reading would have held the worker for ever, past every deadline. Writing has its own thread now, and there is a test.

Platforms: all pass on the Linux VM, and on hosted Linux, Windows and macOS runners in [run 51796030056](https://github.com/rowan-smith/Sorite/actions/runs/51796030056) (12 tests; the version check came later and ran on the Linux VM only).

## Measurements

Linux VM, 4 CPUs, optimised builds, 5 runs, each carrier in a new program. Median, with the smallest and largest run in brackets. Command: `./build.sh --release && NODE=$(which node) target/release/bench`.

### Memory (M-1, M-2)

Proportional share (PSS) of the host and everything it started, above the empty host. All ten are the same extension; ten different ones would share less.

| Carrier | One active, MiB | Ten active, MiB | Ten turned off, MiB |
|---|---|---|---|
| Process | 1.7 (1.5 to 1.8) | 4.9 (4.9 to 5.1) | 2.0 (2.0 to 2.2) |
| Process, restricted | 1.6 (1.5 to 1.6) | 4.7 (4.7 to 4.8) | 1.9 (1.9 to 2.0) |
| JavaScript process | 35.3 (34.2 to 35.4) | 98.7 (98.0 to 98.9) | 2.2 (1.9 to 2.3) |
| Component in Sorite, no cache | 22.5 (22.1 to 23.2) | 150.3 (150.1 to 151.0) | 43.0 (39.1 to 44.1) |
| Component in Sorite | 23.5 (23.1 to 23.9) | 65.1 (64.7 to 67.7) | 54.5 (54.1 to 57.0) |
| Component in a process | 25.7 (25.5 to 26.6) | 31.1 (31.0 to 32.5) | 2.1 (2.1 to 2.1) |
| Component in a restricted process, no cache | 24.9 (24.8 to 25.8) | 26.1 (25.8 to 27.1) | 2.3 (2.1 to 2.4) |

An installed extension that was never used takes at most 48 KiB, most of it noise of the allocator; no thread, process or runtime exists for it. The budget B-4 is 64 KiB.

In Sorite's process each extension had a runtime engine of its own, and the compiled code stays while it is idle. Sharing the engine would lower the middle column. It would not change the last one much, because that is what stays when everything has been let go.

### Time (M-3, M-4)

| Carrier | First ever, ms | A new one, ms | After being idle, ms | Small call, µs | 64 KiB, µs |
|---|---|---|---|---|---|
| Process | 1.4 (1.3 to 2.2) | 1.1 (1.1 to 1.2) | 1.6 (1.6 to 1.6) | 73, p95 104 | 203, p95 241 |
| Process, restricted | 2.4 (2.3 to 3.1) | 2.1 (2.0 to 2.1) | 2.5 (2.5 to 2.6) | 72, p95 106 | 195, p95 229 |
| JavaScript process | 21.9 (18.5 to 56.2) | 17.4 (16.9 to 17.9) | 18.3 (18.0 to 20.0) | 85, p95 123 | 263, p95 373 |
| Component in Sorite, no cache | 309.5 (308.3 to 321.2) | 303.1 (302.6 to 304.3) | 1.0 (0.9 to 1.0) | 156, p95 213 | 381, p95 446 |
| Component in Sorite | 314.6 (313.8 to 315.4) | 2.5 (2.5 to 2.5) | 1.0 (0.9 to 1.1) | 158, p95 193 | 378, p95 431 |
| Component in a process | 314.4 (312.5 to 328.8) | 4.5 (4.4 to 4.6) | 5.4 (5.4 to 5.5) | 90, p95 122 | 328, p95 398 |
| Component in a restricted process, no cache | 310.5 (309.0 to 310.6) | 308.7 (308.1 to 310.3) | 309.4 (307.9 to 309.9) | 89, p95 126 | 316, p95 374 |

- Compiling the component takes about 300 ms. The runtime can keep the result in a folder; then a new one takes a few milliseconds.
- **The restricted process may not write that folder**, so it compiles each time. A product would compile once outside, when the extension is installed, and give the result to read.
- **That file is machine code.** Whoever can change it runs in the process that loads it. For the same reason, loading one by hand is an `unsafe` function. In a process of its own, less depends on it.
- A round trip is mostly the two thread changes and the JSON. A typed interface might be faster and was not measured.

### Typing (M-5)

60 times a second for 5 s, the owner asks for the decorations of 60 lines and takes what has arrived. This costs the owner's thread 12 to 20 µs (median), at most 33 µs at the 95th percentile and 167 µs once, with no difference between carriers. The answer was there for the next frame every time.

This is a model of typing, not typing in Sorite's editor, because the prototypes are not in the product.

### Size and dependencies (M-6, M-7)

| | Without the runtime | With it |
|---|---|---|
| A small host program, stripped | 2.9 MiB | 17.8 MiB |
| Crates in the tree | 39 | 168 |

- `wasm-host` alone is 17.5 MiB. The extension is 0.5 MiB as a program and 0.3 MiB as a component.
- **Licences:** 27 crates have only Apache-2.0 WITH LLVM-exception. One has MPL-2.0 (`option-ext`, through the runtime's cache). *Corrected on 2026-12-26:* this page said that the first is not on the allow list. `deny.toml` has had it since the first commit, and it has an exception for `option-ext` from another use.
- Wasmtime 51.0.2 was used, the last that Rust 1.97 of this repository builds. 52 needs Rust 1.98.

## What it does not show {#limits}

- **Nothing is called sandboxed.** The component is limited by the runtime. A fault in the runtime would leave the process, and then the user's rights, unless the system restricts it too. That was tried on Linux only (Landlock from kernel 6.7 on, and seccomp); older kernels refuse, and the extension does not start. macOS and Windows have mechanisms that were not tried.
- **Generated bindings are not measured.** The usual way to write a component (`wit-bindgen`) puts `unsafe` code into the extension's own crate, which the [unsafe policy](../adr/0064-unsafe-rust-exception-policy.md) forbids here. The prototype is therefore an ordinary program that talks over standard input and output.
- A component still has a clock and random numbers.
- The JavaScript extension was measured but is not in the hostile suite.
- No second language was compiled to a component, and no debugger was used on one.
- No physical machine. Memory figures are from Linux only.
- The Services contract was offered as a workload. It was reviewed against the host interface, not run: a provider's request to run a declared program is one more checked host call, like `read_text`.
- Web panels of extensions on Windows and macOS stay refused (PV-13). No containment for them is proposed here.
