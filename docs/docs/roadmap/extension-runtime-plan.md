---
title: Extension runtime plan and exceptions
sidebar_label: Extension runtime plan
---

# Extensions with code of their own: plan and exceptions

:::info[Status]

Package EM-016A, 2026-12-26. **A plan; no product build contains any of it.** No extension can run code there. The host program and the worker were built with EM-016B, off in product builds ([ledger](./extension-management-validation.md#em-016b)). It builds on the accepted direction of [ADR 0116](../adr/0116-executable-extension-runtime.md). **The owner chose route A, the interpreter, on 2026-12-27** ([amendment](../adr/0116-executable-extension-runtime.md#owner-decision-2026-12-27)); no exception was granted.

:::

## Answer first

- **An interpreter avoids every exception.** `wasmi` runs the same extension in the same separate process. It needs no licence exception, no `unsafe` code in Sorite or in extensions, and never makes, keeps or loads compiled code.
- **It is small and starts fast, and calculates slowly.** The host program is 2 MB instead of 18 MB and one active extension takes about 4 MiB instead of 26. Pure calculation takes about 3.5 times as long.
- **Recommended: start with the interpreter**, and ask for Wasmtime's exceptions only if a real extension proves too slow. The protocol and the permissions are the same for both, so an extension author would notice only the speed.
- **It departs from one point of the direction.** The owner accepted WebAssembly *components* with Wasmtime preferred. The interpreter runs plain WebAssembly *modules* that exchange messages. That is why this needs an answer.
- **A correction.** Earlier pages said that Wasmtime's licence is not on Sorite's allow list. It has been there since the first commit. See [exceptions](#exceptions).

## Two routes {#routes}

Both run each extension in a supervised process of its own, with the same messages, limits, permissions and hostile tests.

| | A: interpreter (`wasmi` 2.0.6) | B: compiler (Wasmtime) |
|---|---|---|
| Host program, release | 2.0 MB | 18.3 MB; 4.8 MB if a separate program compiles |
| Other people's crates it adds | 7 | 129; 77 without the compiler |
| One active extension | 3.8 MiB | 25.6 MiB |
| Ten active | 15.7 MiB | 30.9 MiB |
| First start ever | 5.4 ms | 327 ms, it compiles |
| Later start | 4.6 ms | 5.1 ms with kept code, 316 ms without |
| Small call, median and p95 | 101 and 140 µs | 90 and 135 µs |
| 64 KiB both ways, median and p95 | 0.84 and 0.93 ms | 0.35 and 0.47 ms |
| Symbols of a 530 KB text | 16 ms | 6 ms |
| 50 million rounds of arithmetic | 271 to 289 ms | 79 ms |
| Exceptions needed | None | Two for `unsafe`; see below |
| What an author builds | A module for `wasm32-wasip1` | A component for `wasm32-wasip2` |

Linux VM with 4 CPUs, release builds, medians of 3 runs, memory as proportional share above the empty host. Both meet the advisory figures of ADR 0116 (32 MiB, 10 ms, 1 ms at the 95th percentile for 64 KiB); the interpreter is close to the last one. All ten extensions are the same one, which flatters the compiler, because its code is shared.

### Known faults of each {#advisories}

Looked up on 2026-12-26 in RustSec and OSV.

| | `wasmi` | Wasmtime |
|---|---|---|
| Advisories so far | 2: an out-of-bounds write (2024) and a critical use after free (December 2025), both fixed | 94, of them 71 in 2026; several let an extension corrupt the host's memory in some configuration |
| Open for the version tried | None (2.0.6) | None (51.0.2) |
| Support | No written policy found | Two months for a release, 24 for every twelfth. 48 is such a release and builds with this repository's Rust; 51 would have to be replaced within weeks |

The counts do not say which is safer. Wasmtime is examined far more, does far more, and answers in public. They do say two things: a fault in the runtime has to be expected with either, so the process around it matters, and **Wasmtime would mean security updates several times a year**. `wasmi` has a smaller team, which is its main risk.

## What would be built {#plan}

The same for both routes, except where it says so.

```mermaid
flowchart LR
  M[Extension manager<br/>grants, lifecycle] --> S[Extension worker<br/>queue, deadlines, limits]
  S -->|framed messages| H[Host program<br/>one process for each active extension]
  H --> X[The extension]
  X -->|asks for something| H
  H -->|checked request| S
  S --> Q[Existing queries, proposals,<br/>outbound client, secrets]
```

### Host program

- **One small program ships beside Sorite.** It reads one module, runs it, and passes messages. It has no window, settings, network code or knowledge of Sorite's files.
- **Sorite reads the module** from the installed extension, checks its recorded digest, and sends the bytes over the pipe. The process opens no file, so the system can refuse it all of them.
- **`ide-process` starts and ends it**, as it does language servers. The existing service policy decides about restarts: three, 2, 4 and 6 seconds apart, a new allowance after two minutes of good behaviour, none without demand.
- **It starts with the first activation event** and ends 30 seconds after the last call, unless a view of it is shown. Installed and unused, an extension costs a row in a table. `onStartup` stays refused.
- **The interface has a version.** Sorite and the program exchange it first and refuse another major version, naming both. The program ships with Sorite, so a mismatch means a broken installation.

### Limits, and what happens beyond them {#limits}

| What | Limit | Beyond it |
|---|---|---|
| One message | 1 MiB | The extension is ended: protocol error |
| Waiting calls for each extension | 16 | The new call is refused as busy; nobody waits |
| Length of a call | 5 s, or less if the caller says so | The process is ended; it cannot be trusted to stop itself |
| Requests to Sorite during one call | 1,000 | The extension is ended |
| Memory of the extension | 128 MiB; a manifest may ask for less | The runtime refuses more; the whole process is watched as well |
| Processor time | One core, and 10 s in any minute | Told once, then stopped until the next start |
| Items in an answer | 10,000 | Cut, and the answer says so |
| Text about its own faults | 64 KiB, the latest | Older text goes |
| Active extensions | 8 processes, counted in the one process limit of Sorite | The one idle longest ends first; if none is idle, the new one waits for its deadline |

All of them are enforced and tested since EM-016B. The figures are first proposals; what they cost was measured again in the [ledger](./extension-management-validation.md#em-016b).

### Permissions and lifecycle

- **Nothing new is invented.** A request from an extension becomes one of the existing calls, with the extension as the caller. The [permissions](../architecture/platform/extension-platform.md#permissions), workspace trust and their epochs decide, as for any other caller.
- **A file's content leaves the core only where the folder may share it**, as for every other caller: the sharing permission and the ignore rules hold for an extension too (EM-016B).
- **The first version offers four things**: read a file or document in the granted folders, project structure and symbols, return a proposal, and log a line. Commands, the network, secrets, tools and AI come later, one at a time, each with tests of its own.
- **An extension cannot change a file.** It returns a proposal that is reviewed like every other.
- **Turning it off, withdrawing a permission or losing trust** ends the process, cancels what is waiting and drops late answers. An answer for an older revision of a document is dropped too.
- **The shared contracts do not name the runtime.** The manifest says `kind = "module"` and names a file with its digest. Which program runs it is known to one crate.
- **A second host for other formats** (P4-036A) would use the same worker, limits and calls. None is planned.

### Compiled code (route B only) {#compiled}

- A separate program, itself without rights to files or network, compiles the module once when it is installed. Its input and output are bytes.
- The result is kept in a private folder of Sorite, never with the extension. Beside it: the digests of module and result, the runtime's version, its settings and the processor's features.
- Each load reads the file once into memory, compares the digest, and passes exactly those bytes on. Anything different is thrown away and compiled again.
- The digest finds damage and mix-ups. It does not stop somebody who can already write to the person's private folder, and who could change Sorite itself.
- **Compiled code inside an extension is never used**, whatever it is called. The manifest has no field for it.

### Containment on each platform {#containment}

There are two layers. The runtime gives the extension no way to reach anything. The operating system then restricts the process, in case the runtime has a fault.

| Platform | First layer | Second layer |
|---|---|---|
| Linux | Hostile suite passed with both routes | **Built and tried without the first** ([EM-016C](./extension-management-validation.md#em-016c)). If the kernel cannot do it, the extension does not start |
| Windows | Suite passed with Wasmtime (P4-036). Interpreter: see [the ledger](./extension-management-validation.md#em-016a-platforms) | **Missing.** AppContainer needs calls that are `unsafe`, so an exception of its own |
| macOS | As Windows | **Missing.** Needs a signed program with the App Sandbox; signing is a decision of the owner |

- **No third-party code runs on a platform until its row is complete and the owner has switched it on.** With today's evidence that would be Linux at most.
- Whether the first layer alone is enough on Windows and macOS is a separate question for that moment. This plan does not assume it.
- Until then the product says "Extensions with code are not available on this system". It does not say "sandboxed" for one layer.
- **How it is verified:** the hostile suite becomes a required check on all three systems. It gains a test that skips the first layer on purpose, to show that the second holds by itself.

### Requests for Windows and macOS {#containment-requests}

Prepared with EM-016C, **not asked for yet and not granted**. Nothing below was tried.

**Windows: an exception for `unsafe`.** An AppContainer without capabilities takes away files, network and other people's programs. The process has to be *started* in it, so the calls belong to Sorite's side.

| | |
|---|---|
| Calls | Make and remove a container profile; start the program with its security attributes and with rules against machine code made at run time and against child programs; a job object for memory |
| Where | One registered module beside the job objects that exist (E-02), under [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md) |
| Alternative | The library [`rappct`](https://docs.rs/crate/rappct/latest) (MIT, last release 2025-10-23) wraps these calls. It has one maintainer's project behind it and no audit that it names. It moves the `unsafe` code, it does not remove it |
| To be shown | The test without the first layer, on a real Windows system |

**macOS: a signed program.** The App Sandbox is switched on by an entitlement in the program's signature. Sorite itself is not sandboxed, so the program needs a sandbox of its own and must not claim to inherit one ([Apple](https://developer.apple.com/forums/thread/706390)).

| | |
|---|---|
| Needed | Signing of the extension host with that entitlement, as part of the owner's open decision about signing |
| Open | Whether a signature without an Apple account is enough for people who build Sorite themselves; whether the program needs a bundle |
| To be shown | The same test, on a real Mac |

### What the installation grows by

Route A: about 2 MB. Route B: about 18 MB, or about 5 MB and a compiling program of about 18 MB that runs only during an installation. Sorite's own program grows by the worker only.

## The exceptions, one by one {#exceptions}

Each is separate, and none is granted by accepting the plan.

| # | Exception | Route A | Route B | Scope if granted | Alternative |
|---|---|---|---|---|---|
| E1 | Licence of the runtime: Apache-2.0 WITH LLVM-exception | Not needed | **No change to the rules needed.** The licence is on the list in `deny.toml` and always was; the earlier pages were wrong. The owner kept this open as a decision, so it is still asked | Wasmtime's crates, in the host program only | Route A, all MIT or Apache-2.0 |
| E2 | `option-ext`, MPL-2.0, of Wasmtime's own cache | Not needed | **Not needed.** The plan keeps compiled code itself, and the tree without that cache has no such crate. An exception for this crate exists already, for another use | None | – |
| E3 | `unsafe` in generated bindings | Not needed | **Not asked.** Extensions exchange messages, as in the prototype. Generated bindings would be a request of their own, with a measured gain | None | Messages |
| E4 | Loading compiled code, an `unsafe` call | Not needed | **Needed: one call**, `Component::deserialize`, in one function of the host program, for bytes that Sorite compiled and whose digest it just compared | One registered module under [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md), outside Sorite's own process | Compile at each start, about 0.3 s, no exception; or route A |

A fifth would come with Windows: calls that put the process into an AppContainer. It is needed for both routes and will be asked when that work starts.

## Order of work, once a route is chosen {#order}

1. Host program and worker in the product, behind a switch that release builds do not have; the hostile suite in required CI on all three systems. **Built with EM-016B.**
2. The four first calls, bound to permissions (**built with EM-016B**); accounting for each extension in the manager (**built with EM-017**).
3. The second layer: Linux first (**built with EM-016C**), then the request for Windows, then macOS with signing.
4. An independent security review (**for Linux with EM-016C**).
5. **Owner decision** to switch it on, for each platform.

First-party providers stay compiled in. Signing, a registry and publication keep their own gates.

## What this does not show

- Only Rust was tried as an author's language. Other languages can build for `wasm32-wasip1`; none was tested here.
- No typed interface was measured, and no debugger was used on an extension.
- One extension of 0.3 MB was measured. A large one costs an interpreter more at the start.
- The interpreter's own shim for standard input and output is about 200 lines of ordinary Rust, written for the prototype. It would be reviewed with the rest.
