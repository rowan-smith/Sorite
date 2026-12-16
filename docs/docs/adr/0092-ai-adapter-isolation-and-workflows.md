# 0092: AI adapters on their own threads; core-run workflows and checked tool schemas

- Status: Accepted with amendments (2026-12-16), Phase 3 036
- Date: 2026-12-15
- Builds on [0056](./0056-ai-platform-and-interoperability.md) (AI platform, interoperability seam) and the Phase 3A checkpoint decision F-2 ([ledger](../roadmap/phase-3a-validation.md#owner-decisions-2026-12-11)); design: [AI platform](../architecture/platform/ai-platform.md), [AI](../architecture/ai.md)

## Context

The interoperability seam (`ExternalAgent`, `ExternalToolSource`, PF-015) called adapters directly on the owner thread. The owner accepted F-2 at the Phase 3A checkpoint: before any real external adapter, blocking work must leave the owner thread, communication must be bounded and asynchronous, and stalls, floods and late results must be shown not to hurt editing. Phase 3 036 also adds version-control, coverage and profile workflows, and asks for provider-contributed tools with validated schemas.

## Decision

1. **Every registered adapter runs on its own thread.** The host wraps adapters in `ide_ai::isolation::{IsolatedAgent, IsolatedToolSource}`. The owner only does `try_send`/`try_recv` on bounded queues (64 commands, 64 outputs). The worker asks an agent for a request only while the queue to the owner has room. It polls a tool source only while calls are open, and it sleeps when it has nothing to do. Agent requests carry their run's epoch, so requests from cancelled or earlier runs are dropped. A full command queue is refused at once. Stalled runs end by cancellation or their wall-clock limit. Closing the AI session releases every adapter. The trait stays an internal seam. A thread stuck inside an adapter cannot be reclaimed in-process, so a real adapter still needs an out-of-process host, with its own ADR and approval.
2. **External tool schemas are untrusted data with a checked subset.**
   - Schema check:
     - the top level describes an object;
     - at most 16 KiB and 12 levels deep;
     - references are local (`#/…`) only;
     - no remote `$id`/`$anchor`;
     - schemas are never fetched.
   - Argument check, before anything is sent:
     - required properties are present;
     - primitive types match;
     - `additionalProperties: false` is honoured.
3. **New workflows are registry entries run by the core.**
   - The entries: Generate Commit Message, Explain Merge Conflict, Explain Coverage and Explain Profile.
   - They are core command handlers, so frontends add no code. A frontend only lists them.
   - They are read-only. None proposes edits, calls tools, commits or changes version control.
   - Each prepares the usual preview before anything is sent.
4. **Changes context includes bounded diffs of open files.** The diffs are the gutter's provider-neutral hunks against the provider base: shared files only, at most 600 lines. Files that are not open are listed by status only, and the context says so.

## Amendments after the 036 checkpoint review (2026-12-15)

The owner approved the bounded asynchronous adapter architecture for the internal interoperability seam, with these conditions:

1. **Not a sandbox.** Worker threads share the process, its memory, files and permissions. They keep a slow or flooding adapter from holding up the owner and bound what it can queue; they do not contain a hostile or crashing adapter. **Production external adapters must use a separately approved out-of-process host**; the in-process adapters are built-in and test adapters only.
2. **Bounds, enforced on the worker before anything is queued.**

   | What | Bound |
   |---|---|
   | Registered tool sources; registered agents | 8 each |
   | Commands to one adapter; outputs to the owner | 64 each |
   | Agent progress message, finish summary, error text | 4 KiB (cut) |
   | Agent tool call | name 256 bytes, arguments 16 KiB (refused to the agent, never queued) |
   | Agent proposal | 4 MiB as JSON (refused to the agent, never queued) |
   | Agent requests waiting for the owner | 4 MiB (or one larger proposal alone) |
   | Requests taken from one agent per owner turn | 16 |
   | Tool list | 64 tools, descriptions 1,024 characters, schemas 16 KiB |
   | Tool result | 32 KiB (cut, marked truncated), errors 4 KiB |
   | Open calls per tool source | 16 (more are refused at once) |

   Worst case queued memory is about 4 MiB per agent and 2 MiB per tool source (under 50 MiB for the 8 + 8 adapters allowed).
3. **The supported JSON Schema subset is explicit, and anything else is refused.** Every keyword in a tool's input schema, at every depth, must be either an annotation (`$schema`, `$id` (local), `$comment`, `title`, `description`, `default`, `examples`, `deprecated`, `readOnly`, `writeOnly`, `format`) or a constraint the host enforces on the arguments before sending: `type`, `enum`, `const`, `properties`, `required`, `additionalProperties` (true or false only), `items` (one schema), `minimum`, `maximum`, `exclusiveMinimum`, `exclusiveMaximum`, `minLength`, `maxLength` (characters), `minItems`, `maxItems`. A schema using any other keyword (for example `pattern`, `oneOf`/`anyOf`/`allOf`/`not`, `if`, `$ref`/`$defs`, `patternProperties`, `multipleOf`, `uniqueItems`, a schema under `additionalProperties`, or a vendor keyword) is refused and the tool is not offered, so accepting a schema never implies validation that does not happen. `format` stays an annotation, as JSON Schema 2020-12 defines it by default; it is never asserted. This replaces decision 2's list (local `$ref` is no longer accepted, because the host does not resolve it).
4. Cancellation, epoch checking, caller identity, permissions and reviewed transactions are unchanged. Debugger control and agent execution permissions are not expanded.

## Alternatives considered

- **Async trait methods with a runtime.** That would bring a runtime into the seam and still not stop a blocking adapter. Threads with bounded channels are simple, and each stall is confined to one adapter.
- **A full JSON Schema validator crate.** It would be a larger dependency with remote-reference features to turn off, and regular-expression dialects (`pattern`) that differ from ECMA-262. The enforced subset is small and every accepted keyword is checked; the source must still treat its input as untrusted.
- **Diffs for every changed file.** Reading bases for unopened files on the owner thread would block. A background diff pass per request is future work if needed.

## Consequences

- A hung, slow or flooding adapter can't delay typing. Regression tests demonstrate each F-2 property (`ai_interop`, `ide-ai` isolation tests, `foundations`), and the amendment bounds (`ide-ai` `oversized_requests_are_refused_or_cut_before_they_are_queued`, `queued_requests_are_bounded_in_bytes`, `a_tool_source_has_bounded_open_calls_results_and_listing`, `constraints_sorite_does_not_check_are_refused`, `every_supported_constraint_is_enforced_at_every_depth`).
- Tools whose schemas use unsupported constraints are not offered until the subset grows; the reason is shown.
- Every registered adapter costs one idle thread.
- Commit messages and reviews see real changed lines for open files. For unopened files they see status only.
