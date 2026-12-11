---
title: Extension management validation
sidebar_label: Extension management validation
---

# Extension management validation

:::info[Stage A in progress]

Evidence for the [extension management queue](./extension-management.md) (`/next-impl/extension-management/`). Stage A was cleared to start by the owner on 2026-12-12, after the Phase 3 025 checkpoint, and stops at EM-006 for review. A package is marked done only with the evidence in its section. Performance figures are advisory and never a CI, merge or release gate.

:::

| Package | Scope | Status |
|---|---|---|
| EM-001 | Reconcile the plan with the repository; baseline | Done |
| EM-002 | Manifest format 5 and trusted classification | Pending |
| EM-003 | Categories and the extension query | Pending |
| EM-004 | Extensions view model | Pending |
| EM-004A | Extension settings model | Pending |
| EM-005 | Native Extensions view (with NF-022) | Pending |
| EM-005A | Decoration provider contract v2 | Pending |
| EM-005B | Rainbow Brackets and Rainbow Indents | Pending |
| EM-005C | Provider-neutral VCS change markers | Pending |
| EM-006 | Checkpoint A | Pending |

## EM-001 — Reconciliation and baseline

**Result:** done. The audit was re-checked at `2ca4ba4` on `claude/project-thread-yyz7ay` and the plan was corrected where it was out of date. The baseline below is what Stage A and later stages are compared with.

### Inventory corrections

The participation and bypass tables in the [plan](./extension-management.md#3-what-bypasses-the-registry) now say:

- **Keymaps participate.** `contributes.keymaps` (format 4) and the bundled `sorite.keymap-intellij` landed on 2026-12-11, at the owner's request, ahead of EM-010. EM-002 carries the contribution into format 5 unchanged.
- **Artifact inspectors and listing providers bypass enablement.** Phase 3 021 to 025 register `sorite.csharp/assembly`, `sorite.java/bytecode`, `sorite.javascript/generated` and `sorite.python/bytecode` from the bundled language modules when the session starts. They stay registered when their language extension is disabled. This is recorded as a gap for EM-008 and EM-011. The `sorite.artifacts/*` providers (archive, native, compiler) are core built-ins.
- **Appearance classification participates.** The language modules' `classify` rules (NF-R13) are read from the language registry, which only holds active languages. The built-in appearance packs are core, as ADR 0065 requires.

### Toolchain probes of a disabled language

The question from the plan was whether a disabled language extension still lets its ecosystem's probes run. It was checked with a throwaway test (not committed) on a folder with `Cargo.toml` and `pyproject.toml`:

| Rust extension | Projects found | Ecosystems probed |
|---|---|---|
| enabled | python, rust | native-debug, python, rust |
| disabled | python | python |

Discovery only finds projects of active languages, so a disabled language's probes do not run from discovery. Two gaps remain, for EM-008 and EM-011:

- Opening the toolchain list (`Ide::toolchains_activate_all`, used by the WebView Development Environment view) probes every compiled-in ecosystem, including the disabled ones.
- An ecosystem activated before a disable stays active until the session ends.

### Baseline

Environment: Linux x86_64 VM (kernel 6.18, 4 vCPUs, 15 GiB), Xvfb with software rendering, Rust 1.97.0, release builds of `2ca4ba4` plus the new measurement mode. These are CI-class virtual machine numbers, not hardware. macOS and Windows were not measured; they are pending verification and do not block.

Commands:

```sh
cargo build --release -p axiom-perf -p axiom-desktop
target/release/axiom-perf --extension-baseline --iterations 20
AXIOM_CONFIG_DIR=$(mktemp -d) xvfb-run -a target/release/axiom --perf-startup FILE
AXIOM_CONFIG_DIR=$(mktemp -d) xvfb-run -a target/release/axiom --perf-idle-memory 10 FILE
```

`--extension-baseline` is a new mode of `axiom-perf` (`tools/perf/src/extension_baseline.rs`). It builds a corpus with one project per bundled language plus a Git repository, and drives the core as a frontend does. The app numbers come from the egui fallback, which runs the same core. The native workbench is on the native frontend branch and is measured there (NF-018).

**Core (owner thread), two runs, median and p95 in ms:**

| Measurement | Run 1 | Run 2 |
|---|---|---|
| New session and open the corpus | 4.8 / 9.5 | 4.7 / 6.3 |
| First file of each language, until its extension is active | 0.46 to 0.65 / up to 0.79 | 0.40 to 0.60 / up to 1.44 |
| First version control action until the repository is known | 1.8 (one sample) | 1.6 (one sample) |
| Disable `sorite.python` | 1.6 / 2.1 | 1.3 / 1.8 |
| Enable `sorite.python` | 1.3 / 1.8 | 1.4 / 2.3 |
| 100 enable and disable cycles (total) | 345 | 314 |
| Switch to a small folder / back to the corpus (owner-thread part) | 0.03 / 0.05 | 0.04 / 0.07 |
| Extension list data (the registry's records) | under 0.001 | under 0.001 |

- Filtering cannot be measured: no extension query exists yet (EM-003).
- Git cannot be disabled today; it is constructed in the session (EM-009).
- The bundled languages activate at start-up (`onStartup`), so their first-use time is only the file open. EM-007 moves them to lazy activation.
- Workspace switching hands discovery to background workers, so only the owner-thread part is timed here.

**Memory (whole process tree, the measurement process only):** 47.7 MiB RSS / 46.1 MiB PSS with the corpus and one file per language open. That was unchanged after 100 enable and disable cycles (47.8 / 46.1) and after the workspace switches. A second run gave 47.3 / 45.7 both before and after the cycles.

**Idle CPU:** 0.02 s over 10 s with a 100 ms poll loop (clock-tick resolution 0.01 s).

**App (egui fallback with one Rust file open):**

| Measurement | Result |
|---|---|
| Cold start (page cache dropped before each run), first frame | 244 ms and 221 ms; PSS 111 MiB |
| Warm start, first frame, 4 runs | 131 to 150 ms; PSS 117 to 118 MiB |
| First start after the build (binary not yet cached) | 2,603 ms |
| Idle process-tree memory after 10 s, 2 runs | PSS 117.6 and 117.8 MiB (RSS 142 MiB), one process |

### Tests

None beyond the existing suites, as the package specifies. `cargo clippy -p axiom-perf -- -D warnings` and `cargo fmt --check` pass; the docs build passes.
