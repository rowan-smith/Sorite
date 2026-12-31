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
python3 tools/perf/corpus.py setup --perf target/release/sorite-perf  # what each one needs
```

`setup` compares [what Sorite says a repository needs](../guides/setup-and-capabilities.md#folder-needs) with `tools/perf/corpus-setup.toml`. That file was written by hand from each repository's own files. When the two differ, find out which one is wrong; do not copy Sorite's answer into the file. It opens the repositories restricted, uses no network and does not depend on what the machine has installed.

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

## Using Sorite from Claude Code (P4-034A) {#claude-mcp}

The development adapter lets an MCP client (Claude Code, or the adapter's own CLI) use Sorite's agent tools on a disposable copy of a folder. It is for development only: it is not shipped, opens no network port and never attaches to your normal Sorite.

**Build** the app with the bridge feature, and the adapter:

```sh
cargo build -p sorite-desktop --features dev-agent-bridge -p sorite-dev-mcp
```

**Try it without a client** (the same path Claude would use):

```sh
target/debug/sorite-dev-mcp --sorite target/debug/sorite \
    --fixture fixtures/docs-workspaces/rust --share cli list
target/debug/sorite-dev-mcp --sorite target/debug/sorite \
    --fixture fixtures/docs-workspaces/rust --share \
    cli call sorite__read_range__v1 '{"path":"src/lib.rs","start_line":1,"end_line":10}'
```

`cli script <file>` runs several `<tool> <json>` lines in one instance, so language services and indexes warm once.

### Keep one session open between commands {#persistent-cli}

An agent that cannot use MCP runs one shell command at a time and should read an answer before it asks the next question. `tools/dev-mcp/dogfood.py` keeps one Sorite open for that, on a disposable copy of this repository:

```sh
tools/dev-mcp/dogfood.py start /tmp/sorite-self --trust     # copy the tracked files, start
tools/dev-mcp/dogfood.py ask /tmp/sorite-self list
tools/dev-mcp/dogfood.py ask /tmp/sorite-self call project_info '{"summary":true}'
tools/dev-mcp/dogfood.py ask /tmp/sorite-self call indexed_symbols '{"query":"Tokens"}'
tools/dev-mcp/dogfood.py ask /tmp/sorite-self call open_for_analysis '{"path":"crates/ide-core/src/theme.rs","wait":true}'
tools/dev-mcp/dogfood.py sync /tmp/sorite-self              # after you edited the checkout
tools/dev-mcp/dogfood.py stop /tmp/sorite-self              # summary, copy removed
```

- Only files Git tracks are copied, so a local secret or build output stays out. Nothing is copied back. Links are left out.
- `--trust` lets language servers run the build scripts of the copy. Leave it out for code you would not build; then there are no definitions, references or language diagnostics.
- The script starts `sorite-dev-mcp cli session <folder>`, which you can also use directly with any `--fixture`. It holds the one Sorite process and its private pipes. `cli ask` puts a request file into the session's folder and prints the answer. The folder belongs to your user alone; there is no socket or port. Calls run one at a time, at most eight wait, and a request holds at most 60 KiB.
- The session has the same tools, access checks and limits as MCP: 120 calls and 30 minutes at most. It also ends after 15 minutes without a call. After a crash the folder's lock is free again, so `ask` says that no session is running.
- `<folder>/session/calls.jsonl` records every call with its time and size; `stop` keeps it.
- A language server needs time on a large project (about 100 seconds for this repository on the development machine) and builds into a temporary folder that needs several gigabytes.

**Register it with Claude Code**, locally and only on your machine. On Linux without a display, wrap it in `xvfb-run`, and send the adapter's log to a file: `xvfb-run` merges its command's standard error into standard output, which would corrupt the MCP stream. Save as, say, `~/sorite-mcp.sh` and `chmod +x` it:

```sh
#!/bin/sh
REPO=/path/to/sorite
exec xvfb-run -a sh -c "exec $REPO/target/debug/sorite-dev-mcp \
  --sorite $REPO/target/debug/sorite \
  --fixture $REPO/fixtures/docs-workspaces/rust --share 2>>/tmp/sorite-mcp.log"
```

```sh
claude mcp add --scope local sorite-dev -- ~/sorite-mcp.sh
claude mcp get sorite-dev        # Status: Connected
claude mcp remove sorite-dev     # when you are done
```

With a desktop session, call the adapter directly instead of through `xvfb-run`. Do not commit an MCP configuration that launches it automatically.

**What the flags mean.** `--share` is your decision to let the external agent read the copy: without it Sorite refuses the run, because an external agent's reads have no request preview. `--trust` trusts the copy, so language servers may start and run its build scripts; use it only for fixtures you trust. Both apply only to the disposable workspace, never to another folder.

**What it can do.** Sorite's Query-class agent tools: project information, file listing, text search, indexed symbols, read ranges, diagnostics, definitions and references (after `open_for_analysis`, which needs `--trust`), framework facts, affected tests, task results and debugger snapshots. It cannot propose or apply changes, run tasks or commands, approve anything or change trust and sharing. A run may make 24 tool calls and last 10 minutes (Sorite's limit for external agents); after that the client gets the reason and the adapter exits. Reconnect for a new run, or start it with `--calls <N>` (at most 120) and `--minutes <N>` (at most 30) for work that needs more. These apply only to the disposable copy of a development session; Sorite's own limits do not change.

**Watching it.** The Sorite window opens the Agents window, where the run's card shows its origin, what it is doing, its tool calls and **Stop**. Closing the client, **Stop**, turning AI off or the run's limit each end the run; the adapter then stops Sorite and deletes the copy.

**Sharing one folder with the agent.** A benchmark trial needs the agent and Sorite to work on the same files. Its runner makes a disposable folder outside any checkout, writes `sorite-trial/1 <name>` into `.sorite-dogfood-fixture` there, and starts the adapter with `--workspace <folder> --trial <name>` instead of `--fixture`. Sorite then answers about what the agent has just written. The runner keeps the folder and removes it. With `--caches <folder>`, a second folder of the runner's, Sorite's index and its language servers' build output stay there for the next instance on the same workspace. `tools/agent-bench` does this for you.

**Asking about projects.** In a large workspace ask `project_info` with `"summary": true` first, one line for each project, then with `"project"`: an id, or any path in the project.

**Which tool first.** The cheapest one that can answer: project summary, indexes, outline, and a language server when the answer must be right by meaning ([the order and why](../architecture/ai.md#cheapest-source)).

**After changing files yourself.** Ask with `"wait": true`: `project_info` then reads the project files again, and `diagnostics` answers once the language server and its check (`cargo check` for Rust) have seen the current text.
