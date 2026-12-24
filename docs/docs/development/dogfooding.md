---
title: Dogfooding corpus
---

# Dogfooding corpus

Phase 4 packages and checkpoints are checked against real public repositories, not only against Sorite's own fixtures. The corpus is a pinned list of repositories; a runner opens each one in a headless session and records what the IDE did and what it cost.

:::info[Advisory]

Every figure from the corpus is advisory. It records the machine it came from (virtual machine, CI runner or physical machine) and is never a CI, merge or release gate ([AGENTS.md](https://github.com/rowan-smith/sorite/blob/main/AGENTS.md)).

:::

## What is in it

The manifest is `tools/perf/corpus.toml`. Each entry has a URL, a pinned commit, its licence, a size class, the ecosystems it exercises, a tier, an alternate in case it disappears, and the workflow inputs (files to open, a search string, a quick-open query and a symbol that proves semantic readiness).

| Ecosystem | Small | Medium | Large (manual) |
|---|---|---|---|
| Rust | rust-lang/log | BurntSushi/ripgrep | rust-lang/rust-analyzer |
| .NET | jbogard/MediatR | JamesNK/Newtonsoft.Json | dotnet/runtime |
| Java | google/gson | apache/commons-lang | google/guava |
| JavaScript and TypeScript | sindresorhus/ky | expressjs/express | microsoft/TypeScript |
| Python | psf/requests | pallets/flask | django/django |
| C and C++ | fmtlib/fmt | nlohmann/json | opencv/opencv |

Also: **apache/arrow** as the polyglot monorepo (C++, Python, Java, JavaScript, C#, Rust), **Sorite itself** at the Phase 3 merge, and a **multi-root set** of ripgrep, Flask and Gson opened as one workspace.

Repositories are never copied into this repository. `corpus.py fetch` checks out each pinned commit, shallow, into a cache folder outside it.

## Running it

```sh
cargo build --locked --release -p sorite-perf
python3 tools/perf/corpus.py check                       # validate the manifest
python3 tools/perf/corpus.py fetch --allow-network       # CI tier; --tier all for the large ones
python3 tools/perf/corpus.py run --perf target/release/sorite-perf \
    --machine virtual --out corpus.json                  # restricted
python3 tools/perf/corpus.py run --perf target/release/sorite-perf \
    --machine virtual --trust --only rust-small --out trusted.json
```

`--only` takes entry names; `--tier` picks `ci`, `manual` or `all`.

## Workflows

For each entry the runner (`sorite-perf --corpus`) opens the workspace, lists its files, discovers projects, runs a quick-open query and a text search, opens the given files and waits for their syntax. With `--trust` it also waits for each file's language service and for a workspace-symbol answer that names the entry's symbol, which is how semantic readiness is measured. Both are also reported as `since_open_ms`, the time since the workspace was opened. It then measures idle CPU of the whole process tree for 10 seconds, closes the documents and measures memory 5 seconds later.

Each step reports its time; memory is the process tree's proportional set size (Linux) before opening, with files open, after semantic readiness, when idle and after closing.

## Safety

```mermaid
flowchart LR
  F[fetch: needs --allow-network] --> C[(cache outside the repo)]
  C --> R[run: restricted by default]
  R -- "--trust, isolated runner only" --> T[language services start]
```

- **Network.** Only `fetch` uses the network, only with `--allow-network`, and only for the hosts in the manifest. Git hooks are disabled and LFS smudging is off.
- **Untrusted code.** Corpus repositories are opened restricted: no language server, build or workspace program starts. Toolchain discovery still runs the machine's tools with `--version` (rustc, cmake, node and so on) from the temporary folder, never from the workspace, as it does for any restricted folder; the CI process lists show them (P4-001 R-17). `--trust` lets language services start (some, such as rust-analyzer, run build scripts), so use it only on an isolated machine: the extended CI tier or a throwaway VM.
- **Bounds.** Every wait has a limit (two minutes for a core step, five for a language service), a search keeps the core's limits (50,000 files, 5,000 matches), and the runner gives each entry 30 minutes.

## When it runs

Never on ordinary pushes. The runner's self-test (`corpus_runner_self_test`, a tiny local repository) and the manifest checks (`tools/ci/test_corpus.py`) run in the fast tier. Full runs happen on demand and at Phase 4 checkpoints, recorded in the [Phase 4 ledger](../roadmap/phase-4-validation.md).

## Limits

- Large repositories change or disappear: commits are pinned and each entry names an alternate.
- Hosted runners have limited time and disk; the large entries are manual.
- Semantic readiness needs the language server installed on the machine; an entry without one reports a note instead of a time.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

In addition to the existing deterministic corpus runner, use the optional [external-agent dogfooding pilot](../architecture/platform/external-agent-dogfooding.md) to exercise the real IDE during development. P4-034A proves the Claude client or records its environment blocker and exercises the same dispatch using a CLI fallback. Follow AGENTS.md and /.skills/ide-dogfooding/SKILL.md. Build the current revision, launch a disposable profile/workspace, obtain the normal host authorisation, exercise changed workflows through shared agent tools, observe actual UI where relevant, record results, resources and limitations, and clean up. Never send the person's private workspace or credential data to an external client without scoped consent. No automated approvals, host network listener or model-dependent CI gate. The corpus runner remains independent; P5-019 still tests the shipped product.
