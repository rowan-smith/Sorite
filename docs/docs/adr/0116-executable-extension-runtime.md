# 0116: Executable extension runtime

- Status: **Accepted as the direction** by the owner on 2026-12-26 ([decision](#owner-decision-2026-12-26)): WebAssembly components in a process of their own, with Wasmtime as the preferred candidate. Nothing is adopted in the product. The licence and `unsafe` exceptions still need separate approval; the [plan](../roadmap/extension-runtime-plan.md) (EM-016A) presents them, and an interpreter that needs none of them.
- Date: 2026-12-25
- Builds on [0005](./0005-extension-execution-model.md), [0055](./0055-extension-platform.md), [0064](./0064-unsafe-rust-exception-policy.md), [0069](./0069-hosting-first-party-executable-providers.md) and [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md). Evidence: [measured prototypes](../roadmap/extension-runtime-prototypes.md); comparison: [written evaluation](../roadmap/extension-runtime-evaluation.md).

## Context

Extensions can declare data and adapters. Code of their own (Tier 2) has no runtime. The owner approved three candidates for a prototype on 2026-12-11: WebAssembly in Sorite's process, supervised processes, and WebAssembly in a process of its own. All three were built behind one host interface and given the same hostile extension.

## Decision

1. **Third-party code runs as a WebAssembly component in a supervised process of its own**, one process for each active extension. The process is a small program that ships beside Sorite and holds the runtime. It starts with the first use and ends when idle.
2. **Extensions reach Sorite only through checked host calls.** They get no file, socket, variable or process. Each call has a deadline, a cancellation and stated bounds, and the host drops what arrives after an extension was turned off.
3. **The operating system restricts the process as well where that was verified.** Until then the product says exactly what limits it: the runtime, not the system. The word "sandboxed" is used only for a platform where both hold and were tested.
4. **Native processes are not offered to third parties as extension code.** Without a restriction by the system they have the person's rights. Declared adapters (Tier 1) keep their own rules and consent.
5. **Compiled code is made by Sorite when an extension is installed**, kept outside the extension's reach and only read by the process.
6. **First-party providers stay compiled in** ([ADR 0069](./0069-hosting-first-party-executable-providers.md)). Moving one is a later, separate choice (DS-023).

## Alternatives considered

| Alternative | For | Against |
|---|---|---|
| Component in Sorite's process | Fastest after being idle (1 ms) | About 15 MiB more program for everyone; 40 to 55 MiB stay after turning off; a fault in the runtime is a fault in Sorite |
| Native process | 1 ms to start, under 2 MiB, any language, ordinary debuggers | Not a sandbox: it read, wrote and connected as it liked. One program for each platform |
| Native process, restricted by the system | As above, and contained on Linux | Not possible on older kernels; macOS needs signing, Windows needs an `unsafe` exception; neither was tried |
| JavaScript process | The most authors | About 35 MiB for one; as open as any process |
| No runtime | Nothing to maintain | Extensions stay data and adapters; EM Stage D stays blocked |

## Consequences

- A first use costs about 5 ms and 26 MiB, against 1 ms and 2 MiB for a plain process.
- Sorite ships one more program (about 18 MiB) and follows the runtime's releases, which also raise the Rust version.
- Authors need a language that compiles to a component. Only Rust was tried.
- Extension management can show memory and time for each extension as measured, because each is a process.

## Questions put to the owner

1. **Direction**: accept points 1 to 6, choose another, or leave Tier 2 closed for now.
2. **Licence**: an exception for Apache-2.0 WITH LLVM-exception. (*Correction, 2026-12-26: it is on the allow list already, so only the decision is open.*) The runtime's cache also brings one MPL-2.0 crate; point 5 can avoid it.
3. **`unsafe` in generated bindings.** An SDK with typed bindings expands `unsafe` code into each extension. Allow that for code that runs only inside a component, or keep the message protocol of the prototype.
4. **Loading compiled code is an `unsafe` call** in the runtime's interface. Point 5 needs a registered exception for it, or it uses the runtime's own cache.
5. **Pass criteria.** Proposed: at most 32 MiB for one active extension, 10 ms to start one that is already compiled, 1 ms at the 95th percentile for 64 KiB, no change to typing, nothing kept after turning off.
6. **Platforms**: where the restriction by the system must be shown before third-party code may run at all.

The seven licensing questions of the security model stay open.

## Validation

P4-036: 13 tests, 12 of them against every carrier, and five measurements, in `experiments/extension-runtime/`. Adoption would add the suite to required CI on all three systems, the shipping program, restrictions for each platform, and a review by the owner.

## Owner decision (2026-12-26) {#owner-decision-2026-12-26}

Points 1 to 6 are accepted for third-party extensions with code of their own. Detailed planning and preparation may proceed (EM-016A). Required:

- Start on first use, and give everything back afterwards. No process and no runtime cost for a feature nobody uses, beyond the space on disk that can be justified.
- One supervised process for each active third-party extension.
- The existing typed host capabilities, permissions, lifecycle and cancellation. No direct file, network, environment or process access.
- Containment that can be enforced, and bounds on messages, memory, processor time, concurrency and output. The end of a hostile or stalled extension is verified.
- Compiled code is made by a trusted step and its integrity is checked when it is read. **Compiled code that an extension brings is never loaded** without a security design of its own that was reviewed independently.
- **No third-party code runs unrestricted, and none runs on a platform whose containment was not verified.**

| Question | Answer |
|---|---|
| 1 Direction | Accepted |
| 2 Licence | **Open.** Each exception is presented for separate approval |
| 3 and 4 `unsafe` in bindings, loading compiled code | **Open.** Each is presented narrowly for separate approval; no blanket exception |
| 5 Pass criteria | Advisory, as every performance figure. The tests of resource safety, correctness and containment are mandatory |
| 6 Platforms | Containment is verified on a platform before third-party code runs there |

First-party providers, Docker among them, stay compiled in until a separate decision. The shared extension contracts must not depend on this runtime more than necessary: a host for other extension formats, if one is ever approved, uses the same checked capabilities and lifecycle (P4-036A).
