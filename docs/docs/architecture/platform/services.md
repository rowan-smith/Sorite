---
title: Services and service connections
sidebar_label: Services
---

# Services and service connections

:::info[Status]

**Partly built.** DS-002 built resources, actions, filters, details and the tool window ([as built](#as-built)), and DS-003 streams and measurements ([below](#streams)). DS-004 stored the connections and built the [permission for each](#access). DS-005 added the [one way a provider runs a program](#programs), [terminals](#terminals) and [run configurations](#runs). DS-007 added the first product extension, [Docker](../../guides/docker.md), and DS-008 what its engine has. The owner accepted [ADR 0067](../../adr/0067-services-contribution-contracts.md) (Services contracts), [ADR 0068](../../adr/0068-service-connections-and-privileged-service-permissions.md) (connections and permissions) and [ADR 0069](../../adr/0069-hosting-first-party-executable-providers.md) (interim hosting) on 2026-12-11 with amendments, which this page includes. Plan and gap assessment: [Docker services extension](../../roadmap/docker-services.md).

:::

The Services tool window shows resources that live outside the workspace and that the person manages from the IDE: containers and images first, later database servers, clusters or cloud resources. The core owns the window, the connections, the permission checks and every bound. A **service provider** supplies the resources and carries out operations. Docker (`sorite.docker`) is the first provider.

This page fixes the minimum shapes. It adds only what the Docker use cases need and what a second provider could reuse; nothing here names a Docker concept.

## Roles

```mermaid
flowchart LR
  F[Frontend<br/>Services tool window] -- pages, actions --> C[Core: Services subsystem<br/>connections, grants, bounds]
  C -- typed calls with a connection and a class --> P[Service provider<br/>sorite.docker]
  P -- structured argv --> X[ide-process]
  X --> E[(Engine on the connection's target)]
  C -- invalidations --> F
```

- **Frontend.** Draws pages of data with first-party components and sends action requests. It never sees a socket path, a credential or provider markup. A browser frontend is the same: it talks to the authoritative host, never to an engine.
- **Core (the authoritative host).** The `services` subsystem (ADR 0054) keeps connections, grants, subscriptions, streams and caches, validates every request and every reply, and cancels work when a grant or the trust of a root goes away.
- **Provider.** Answers typed calls for one connection at a time. It never starts a program itself: it asks the host, through a narrow **execution interface**, to run an engine command for a connection (below), and the host runs it through `ide-process` on the connection's execution target. It holds no state the core needs to stay correct.

Services reuses what exists: views and commands through the presentation and command registries, logs through output channels, progress and outcomes through notifications, terminals and runs through the task runner, and grants through the access check. It adds only the shapes below.

## Model

```mermaid
flowchart TD
  K[Service kind: Docker] --> C1[Connection: Local Docker]
  K --> C2[Connection: Development server]
  C1 --> G1[Group: Containers]
  C1 --> G2[Group: Compose projects]
  G1 --> N1[Resource: api-1<br/>status running]
  G2 --> N2[Resource: shop<br/>project] --> N3[Resource: web<br/>service]
```

| Term | Meaning |
|---|---|
| **Service kind** | A registered provider family (`sorite.docker/engine`). Declares its connection kinds, resource kinds and actions as data. |
| **Connection** | One configured endpoint of a kind, with its own id, configuration, state, execution target and grants ([ADR 0068](../../adr/0068-service-connections-and-privileged-service-permissions.md)). |
| **Resource node** | One row: an opaque, provider-chosen `NodeId` stable across refreshes, a resource kind, a label, optional description, icon, status and up to eight cells. Groups are nodes too. |
| **Resource kind** | Declared by the provider (`container`, `image`, `compose-service`…). Decides the icon, which actions apply and which detail view opens. The core treats it as an opaque id. |
| **Action** | Declared data: id, title, icon, the kinds it applies to, where it appears (toolbar, context menu, inline), its **service class** (inspect, operate, destroy, execute), whether it needs confirmation and with what text, and how many nodes it accepts at once. |
| **Detail view** | Sections drawn by host components: key-value form, table, text, Markdown. Fields may be marked sensitive. |
| **Stream** | A bounded, line-oriented output tied to a node: logs, build output, progress. |
| **Metric series** | A bounded ring of numeric samples tied to a node: CPU, memory, network. |

## Contract `sorite.services.resources` 1.8

Data shapes live in `ide_contracts::wire::service`; the provider trait is a runtime type in `ide_contracts::services`, so a provider crate depends on contract crates only (ADR 0069).

### As built {#as-built}

```rust
pub struct NodeId(..);                 // opaque, 1 to 256 bytes, stable for the resource's life

pub struct ResourceNode {
    pub id: NodeId,
    pub kind: String,                  // a declared resource kind; it decides the icon
    pub label: String,
    pub description: Option<String>,
    pub status: Option<Status>,
    pub cells: Vec<Cell>,              // at most 8
    pub has_children: bool,            // children are fetched lazily
    pub file: Option<String>,          // 1.5: the workspace file that describes it
}

/// A semantic tone, never a colour: themes colour it.
pub struct Status { pub label: String, pub tone: Tone }  // Neutral | Active | Success | Warning | Error | Busy

pub struct ServiceFilter { pub text: String, pub facets: BTreeMap<String, String> }
pub struct ChildrenRequest { pub parent: Option<NodeId>, pub filter: ServiceFilter, pub page: Option<String> }
pub struct ChildrenPage { pub nodes: Vec<ResourceNode>, pub next: Option<String>, pub total: Option<u64> }

pub enum ServiceClass { Inspect, Operate, Destroy, Execute }

pub enum DetailSection {
    Fields { title: String, rows: Vec<DetailField> },     // DetailField { key, value, sensitive }
    Table  { title: String, columns: Vec<String>, rows: Vec<Vec<Cell>> },
    Text   { title: String, text: String },
    Markdown { title: String, text: String },             // text only: no HTML, links or images
}

pub enum ServiceChange { Nodes { ids }, Subtree { root }, All }
pub enum OperationEnd { Completed { message }, CancelledLocally, CancelRequested, Uncertain { reason } }

/// Every method is called on a worker, with a deadline and cancellation.
pub trait ServiceProvider: Send + Sync {
    fn test_connection(&self, cx: &CallContext, c: &ConnectionContext) -> Result<ConnectionInfo, ContractError>;
    fn children(&self, cx: &CallContext, c: &ConnectionContext, r: &ChildrenRequest) -> Result<ChildrenPage, ContractError>;
    fn nodes(&self, cx: &CallContext, c: &ConnectionContext, ids: &[NodeId]) -> Result<Vec<ResourceNode>, ContractError>;
    fn detail(&self, cx: &CallContext, c: &ConnectionContext, node: &NodeId) -> Result<Detail, ContractError>;
    fn invoke(&self, cx: &CallContext, c: &ConnectionContext, action: &str, nodes: &[NodeId], progress: &OperationSink) -> Result<OperationEnd, ContractError>;
    fn watch(&self, cx: &CallContext, c: &ConnectionContext, changes: &ChangeSink) -> Result<(), ContractError>;
    // 1.2, optional: without `endpoint` a connection can only be read
    fn endpoint(&self, cx: &CallContext, c: &ConnectionContext) -> Result<String, ContractError>;
    fn needs(&self, cx: &CallContext, c: &ConnectionContext, action: &str, nodes: &[NodeId]) -> Result<ActionNeeds, ContractError>;
    // 1.5, optional: which service answers at the address
    fn identity(&self, cx: &CallContext, c: &ConnectionContext) -> Result<Option<String>, ContractError>;
    // 1.3, optional: for a kind that declares terminals or run types
    fn terminal(&self, cx: &CallContext, c: &ConnectionContext, action: &str, node: &NodeId) -> Result<TerminalPlan, ContractError>;
    fn plan_run(&self, cx: &CallContext, c: &ConnectionContext, r: &RunRequest) -> Result<RunPlan, ContractError>;
    fn created_by(&self, cx: &CallContext, c: &ConnectionContext, mark: &str) -> Result<Vec<ResourceNode>, ContractError>;
    fn clean_up(&self, cx: &CallContext, c: &ConnectionContext, mark: &str, nodes: &[NodeId]) -> Result<OperationEnd, ContractError>;
    // 1.1, optional: a provider that declares none is never asked
    fn stream(&self, cx: &CallContext, c: &ConnectionContext, node: &NodeId, stream: &str, lines: &LineSink) -> Result<(), ContractError>;
    fn sample(&self, cx: &CallContext, c: &ConnectionContext, nodes: &[NodeId], samples: &SampleSink) -> Result<(), ContractError>;
}
```

What differs from the first sketch, and why:

- **No `describe()`.** The kinds, actions and filters come from the manifest, `[[contributes.services]]`, so they are known before any code runs. See [the manifest reference](../extensions.md#services).
- **`nodes()` is new.** A change names a few resources; the core reads those and not their whole group.
- **`invoke` and `watch` block** on their worker and end with the call. A handle would have been a second way to cancel.
- **An action may name several classes**, because the owner's amendment of 2026-12-11 classifies by effect.
- **Streams and metrics** joined as version 1.1 ([below](#streams)). `stream` and `sample` block on a thread of their own, like `watch`, and end when told to.

- **Connections** became part of the contract in version 1.2 ([below](#access)): typed fields for each way to reach a service, `endpoint`, and `needs` for actions whose effect depends on the resource.

### The tool window {#window}

![The Services window with a test service named Build farm: four workers with their status, one selected, and its details beside the tree with a hidden access key and a table of queues.](/img/docs/architecture/services/services-dark.png)

The window is offered while an extension declares a service. The pictures show the test service; no product has one yet.

| Part | Behaviour |
|---|---|
| Tree | Reads a group when it is opened, 500 at a time. **Read More** asks for the next page. Statuses are words with a coloured dot |
| Selection | Click, **Ctrl** or **Command** click, **Shift** click; arrows, **Home**, **End**, **Enter** and **Space** on the keyboard |
| Actions | Buttons above the tree, beside the chosen row and in the context menu show what applies to everything selected. One that is not allowed is greyed out and says why |
| Filter | The service filters when it can. Otherwise Sorite filters what was already read, and says so |
| Details | Of the one selected resource. A sensitive value stays hidden until the person asks to see it, and is hidden again when another resource is chosen |
| Tabs | **Details**, each declared stream, and **Measurements** when the kind of the resource has any. Only the shown tab is read |
| Hidden window | Reads nothing, except a log the person pinned. A question that was open is taken back |

Before something is removed or run, Sorite asks. The title, the list of what is affected and the consequence are Sorite's own words; the provider's sentence is quoted under its name. **Cancel** has the focus. If anything the person was told about changed before they agreed, nothing is done.

![Sorite asks before removing two workers. It lists both, says they are removed for good, quotes the service, and Cancel has the focus.](/img/docs/architecture/services/confirm-dark.png)

`ConnectionContext` is built by the core: the connection id, how it is reached, the non-secret settings, the endpoint the person allowed, and ways to obtain a named secret and to run the declared program **for this call only**. A provider that keeps the context gets nothing from it once the call has ended.

![The log of a worker: times, lines, and one in red that was written as error output. Above it are buttons to follow, pause, show times, keep reading and copy, and a search field.](/img/docs/architecture/services/log-dark.png)

A log follows its newest line until the person scrolls up. **Pause** stops taking lines in and counts what waits. Search shows only the lines that hold the text. Times are the service's own, in UTC. The arrows, **Page Up**, **Page Down**, **Home** and **End** move through it. The pin keeps a log open while something else is shown; a line above the tree then names it, with **Stop Reading**.

![Two charts of a worker, processor and memory. Each has a sentence above it with the value now and the range.](/img/docs/architecture/services/measurements-dark.png)

### The one way to run a program {#programs}

A provider starts nothing itself. Its extension declares one program and the commands it needs; a call then names a command and adds arguments.

```rust
pub struct ProgramCall { pub command: String, pub args: Vec<String> }
pub struct ExecRequest { pub call: ProgramCall, pub input: Option<String>, pub output: ExecOutput }
// connection.program.run(request) -> Result<ExecEnd, ContractError>
```

```mermaid
flowchart LR
  P[Provider<br/>command + arguments] --> L{Declared?<br/>Allowed for this call?<br/>No other address?}
  L -- no --> R[Refused, nothing runs]
  L -- yes --> A[Program found by Sorite<br/>+ allowed address<br/>+ command + arguments] --> X[ide-process]
  C[Call cancelled or<br/>permission ended] --> X
```

- **The program** is found by the [toolchain service](../toolchains.md), but never through a workspace: a program inside an open folder is passed over, and so is one that a folder's `.sorite/toolchains.toml` names, even when the folder is trusted. The person's own override counts. The program runs beside itself, so no folder of a project can influence it.
- **The address** the person allowed goes in front, as the declaration's `endpoint_args` say. Arguments that would name another one (`refuse`) are refused in every spelling: apart, with `=`, or attached to a short option.
- **Its settings** (since 1.4). A program that reads settings of the person declares `settings_args`. Sorite then puts an empty folder of its own there, which only the person can open and which is deleted with the session: settings can name plugins to run and other places to go. If the folder cannot be made, the command is refused.
- **Local commands** (since 1.4). A command with `local = true` only reads the person's own installation, to find out where a connection leads (a Docker context, for example). It gets neither an address nor the settings folder, may only inspect, and is the only kind that runs before the person has allowed the connection.
- **Effects.** Each command declares its classes. A call may only use a command whose classes it was made for: reading a list cannot run a command that changes something.
- **The environment** is a clean one: only what programs need to start. Nothing Sorite was started with is passed on, so a variable cannot redirect the program.
- **Secrets** go to the program's input. The provider names the field and never puts the value in an argument.
- **Bounds.** 512 arguments, 24 KiB in all; 8 MiB of kept output, beyond which the call fails rather than answer with half; 4 programs for one call. Over all connections together, at most 12 programs that read and 8 that change something run at once and further ones wait, within the time of their call; at most 48 follow changes, logs and measurements, and further ones are refused. A program ends with its call: asked first, stopped after 5 seconds. Terminals and runs have limits of their own.
- **Ending one program and not the call** (since 1.8). `ExecRequest::stop` lets a provider that follows something start its program again with other arguments, for example when a container joined the ones it measures. The run then answers `Cancelled`.
- **There is no shell**, and a program that ends with an error is an answer for the provider to read.

The same interface can be served by another extension runtime later (ADR 0069).

### Other programs, options and input {#tools}

Since 1.5, for services whose tools are more than one program:

- **Tools.** A declaration may name other programs with the variables that tell them where to go (`tools`). They are found by the same rules, get only those variables besides the clean environment, and count towards the same limits.
- **Options.** `ProgramCall::options` go between a command's fixed words (`words` and `then`), for programs that take options before the command. The same options are refused there.
- **`ExecBody`** is input that may hold secrets, up to 8 MiB. It has no printed form.

- **`ends_options`** (since 1.7) marks a command that starts another program, such as one in a container. What follows `--` belongs to that program, so `refuse` does not count there. Before it every argument has the form `--name=value`: none can take the `--` for its value and turn what follows back into options.

### Files that describe resources {#files}

A service may declare names of files (`files`). The core looks for them in open folders that may run programs, three folders deep, and hands a provider at most 32 of them as opaque ids. Nothing is read before a call opens one (`ConnectionContext::files`).

- **The person's choices** for a file, such as further files, are fields the service declares. They are kept in `service-files.toml` in the configuration folder, never in the workspace. Paths have to stay inside the folder.
- **A call that opened a file ends with the folder's permission.** An operation is then uncertain, like any other that was interrupted.
- **What a file says is data.** Its text never reaches the core.
- **More than one file in a folder** (since 1.6). `names` finds the first that is there; `every` finds each file that fits a pattern with one `*`. A field of kind `path` names a folder or a file from the workspace folder.

### Signing in elsewhere {#sign-ins}

Since 1.6. A service may itself go to places that ask who one is, such as registries. Its extension declares what these are called (`sign_ins`) and one command that signs in (`signs_in = true`).

```mermaid
sequenceDiagram
  actor P as Person
  participant S as Sorite
  participant C as Credential store
  participant T as Program
  P->>S: place, user, password
  S->>C: password
  Note over S: Later, in an action the person agreed to
  S->>S: a settings folder for this call
  C->>S: password
  S->>T: the command that signs in, password as its input
  S->>T: further commands of the call, same folder
  S->>S: the folder is deleted
```

- **The provider sees places and users**, never a password. It asks for a sign-in by the place's name.
- **The folder ends with the call**, whatever happened. While a call runs, Sorite holds a file in its folder locked, and the system gives the lock back however Sorite ends. So a folder that a crash left behind is deleted at the next start, whatever project is opened then, and one that another window uses stays.
- **Nothing is contacted when the person saves it.** A wrong password shows with the first action that uses it.
- **The person's own settings** can be used instead by a command with `own_settings = true`. It gets no folder of Sorite and reads what the program always reads, which may start further programs. The provider has to say so in the question.
- **Asking for a plan every time** (`plans = true`): an action whose effect depends on what is there, without needing further permissions.

### What the person agrees to {#plan}

`needs` may answer with `changes`, a list of what the action would do, and `plan`, a short text only the provider understands. The core shows the list, keeps the plan, and asks the provider again just before the action starts. **If any part of the answer is different, nothing is done.** The provider gets the agreed plan (`ConnectionContext::agreed`) and compares it once more with what it is about to carry out.

An action may ask for `fields` first. What was filled in is part of the question, and changes it.

### Terminals {#terminals}

![A terminal inside a worker of the test service. Its tab says "mailer · Build farm".](/img/docs/architecture/services/terminal-dark.png)

An action declared with `terminal = true` opens a terminal in one resource. It needs Execute, so Sorite asks each time.

![Sorite asks before it opens the terminal: which resource, that it runs code in the service, and where the connection leads. Cancel has the focus.](/img/docs/architecture/services/terminal-question-dark.png)

- The provider names the command; Sorite runs it by the rules above and names the tab after the resource and the connection.
- It closes when the permission ends, the connection is removed or the extension is turned off. It belongs to no folder, so closing a folder leaves it open.
- **Ctrl+click** on a file does nothing but say why: the file is in the service, and one here with the same path is another file.

### Run configurations {#runs}

A [run configuration](../run-configurations.md#services) can start something in a service, or carry out one of its actions. The extension declares **run types** with typed fields; the provider turns the fields into a command, and the task runner runs it.

```mermaid
sequenceDiagram
  participant S as Run session
  participant C as Core
  participant P as Provider
  S->>C: start
  C->>C: folder trusted, permission, fields
  C->>P: plan_run(fields, mark)
  P-->>C: declared command, what it does, terms
  C->>C: agreed to exactly these terms?
  opt something has to come first
    C->>P: begin_run(fields, mark, agreed)
    P-->>C: how it ended
  end
  C->>C: run it as a task
  loop once a second, until well
    C->>P: created_by(mark)
  end
  Note over S,C: Stop, or it ends
  C->>P: created_by(mark), then clean_up(those)
```

- **The mark** is random and made for each run. The provider puts it on everything the run creates. Afterwards the core asks which resources carry it and has exactly those removed. Whatever existed before does not carry it.
- **More than usual.** When the provider says that a run can do more than usual, it starts only once the person agreed to those words in the preview. The agreement ends with Sorite, or when the configuration, the address or the words change.
- **Terms** (since 1.7). Words cannot say everything. `RunPlan::terms` is a short text only the provider understands; when it is another one, the person is asked again although the words are the same. `changes` are the lines the preview shows.
- **What comes first** (since 1.7). `begins` says that something has to be done before the command. The core then calls `begin_run` once, as an operation the person sees, with the plan they agreed to. The command starts only when that ended well. Stopping the run stops it too, and what was made is cleaned up in every case.
- **Well at the end.** `begin_run` can name resources the run is about. When one of them is broken as the command ends, the run failed, whatever the command says.
- **Input and folders.** A plan can give the command its input, and say which folder inside is which here, for paths in its output.
- **When cleaning up is not possible**, because the permission ended or the service does not answer, a notification says that something may be left.
- **Agents** cannot start one, nor a configuration with such a step before it.

#### What a run leaves when Sorite ends {#left}

A container outlives Sorite when Sorite is closed or crashes before it could clean up.

```mermaid
sequenceDiagram
  participant A as Sorite
  participant D as service-runs/
  participant P as Service
  participant B as The next Sorite
  A->>D: a record of the run, held locked
  A->>P: start it, with its mark
  Note over A: ends before cleaning up
  B->>D: which records does nobody hold?
  B->>P: created_by(mark), once
  B->>B: offers to remove what is there
  Note over B: only when the person says so
  B->>P: created_by(mark), then clean_up(those)
  B->>D: the record goes
```

- **The record is on disk before anything is created.** It is one small file in the configuration folder: the mark, the name of the configuration, the connection, where it led and what was started. No settings, variables or secrets.
- **Another window's runs are not touched.** Their records are locked.
- **The project does not have to be open.** The service is asked once, and only where the connection still leads to the same place and may still be used. Otherwise the record waits until that is so.
- **Nothing in a record says what may be done.** The mark has a fixed form, and the permissions come from the connection and the kind, as for every run.
- **Remove** is an operation like the usual clean-up. When it fails, the offer comes back with the reason. **Keep** forgets the record.
- **No service, no cost.** Without records it is one look for a folder.

### What the core does with each call

| Step | Rule |
|---|---|
| Before the call | Check the connection's grant for **every class the operation's effects need** (below), the trust of any workspace root the request reads or runs, any other permission it needs (network, secret), the caller's authority (ADR 0053) and the action's node limit. Destroy and elevated Execute are confirmed natively first. AI callers are refused anything beyond Inspect. |
| During | Deadline and cancellation from the request; one in-flight `children` call per node, coalesced; per-connection concurrency limit (8). |
| After | Bound and clean the reply before any frontend sees it (same limits and control-character removal as PF-010 pages), drop actions that are not declared, mask sensitive fields, then cache. |
| Revocation | Withdrawing a grant, disabling the provider, losing trust or deleting the connection cancels every call, watch, stream and sampler of that connection and clears its cache. |

### Permissions by effect

An operation is classified by what it does, and may need several classes (ADR 0068 as amended):

| Effect | Classes |
|---|---|
| List, inspect, read logs and metrics | Inspect |
| Start, stop, restart, pause an existing resource; connect a network; tag | Operate |
| Pull or push an image | Operate, plus network consent for the registry host |
| Remove, prune, or a Compose change that removes or recreates containers, volumes or networks | Destroy (plus Operate or Execute for the rest of the change) |
| Run code: exec, terminal, build, create and start from workspace content | Execute, plus execution trust for that root |
| Elevated run: privileged, host path mounts, devices, added capabilities, host network or process namespaces, a mounted Docker socket | Execute, flagged as elevated in the confirmation |

The provider declares each operation's possible effects; the host derives the classes from the actual request (for Compose, from the resolved configuration) and refuses when the declaration and the request disagree.

### Endpoint integrity

- Before any privileged operation, the host resolves the **effective endpoint** (the context's endpoint, host and TLS material) and compares it with the endpoint recorded in the grant; a difference, for example a Docker context edited outside Sorite, withdraws the grant and asks again.
- Every command names the endpoint explicitly, and Docker's gets an empty configuration folder (`--config`), because with the person's own even `docker info` starts the plugins in it. The child environment drops `DOCKER_HOST`, `DOCKER_CONTEXT`, `DOCKER_CONFIG`, `DOCKER_TLS_VERIFY`, `DOCKER_CERT_PATH` and similar variables, so neither the IDE's environment nor CLI configuration can redirect an authorised call. The CLI itself, and Compose, are resolved by the toolchain service and never from a workspace.
- A destructive confirmation records the exact resource ids, the operation and the endpoint; just before execution the host checks they are unchanged and asks again if not.

### Cancellation, rollback and outcomes

| What | Meaning | Promise |
|---|---|---|
| Cancel the local process | Stop the CLI process Sorite started | Always possible |
| Cancel the operation | Ask the engine to stop what it is doing | Only where the engine supports it; otherwise the record says it may continue |
| Roll back | Undo a completed action | Never promised; removal is final |

An operation whose result is unknown (the process was killed, the connection dropped) is recorded as **uncertain**, and the connection is reconciled with a fresh read of the affected resources before anything else is assumed. Stopping a Sorite run configuration stops or removes only resources that run created; resources that already existed or were created independently are never touched.

### Incremental updates

- A shown connection has **one watch** (for Docker, one `docker events` process). A change names nodes; the core invalidates those cache entries and marks `Invalidation::Services { connection }` with the set of changed node ids (coalesced, at most 256, else the subtree or the whole connection).
- **A change can overtake a list.** While a list is being read, the core remembers which nodes changed (at most 256, else the list is read again) and reads those once more when the list is there. A list narrowed by a facet is read again as a whole, because a change can add a row to it or take one away.
- **A provider may keep the list whose pages are being read**, so that every page does not ask for everything. Docker's keeps one, for at most 30 seconds and until anything changes.
- Frontends re-request only expanded nodes that changed. A reconnection or an overflowing event queue is treated as `All` for that connection and advances its epoch, the same way a target resynchronises (ADR 0057).
- With no Services view shown for a connection, its watch stops after a grace period (30 s). Nothing polls while hidden.

### Streams and metrics {#streams}

A **stream** is lines of text from one resource, such as a log. A **metric** is a number measured again and again. Both are declared in the manifest with the kinds they belong to; the core refuses any other.

```mermaid
flowchart LR
  P[Provider thread] -- lines --> K[Sink<br/>2,000 lines, 512 KiB]
  K -- 10 times a second --> C[Clean, hide known secrets] --> O[Output channel<br/>same bounds]
  O -- by number --> V[Log in the window]
```

- **Bounded from the start.** The sink holds as much as a channel does. When the provider writes faster than the session reads, the oldest lines go. They keep their numbers, so a reader sees that lines are missing. The provider is never held up, and never fills memory.
- **Output channels.** Each stream is the channel `services/<connection>/<stream>`, so it can also be read in the Output window.
- **Open only while used.** A stream nobody shows stops after 5 seconds. What was read stays, and showing it again starts over. A pinned stream goes on, and keeps its connection.
- **Measured only while shown.** One call for each connection measures the resources whose charts are on screen. Hiding them ends it at once and forgets the samples. Nothing is sampled for a hidden window. What stays on screen when something is added keeps its past.
- **What is on screen** is the chosen resource and, in the tree, the rows directly under it that have metrics: at most 128 series for one connection, 120 samples each.
- **Gone with the connection.** Removing or disconnecting it, or disabling its extension, ends every stream and drops the text.
- **Cleaned before it is kept.** Terminal codes, control characters and private key blocks are removed, and the secrets Sorite knows or recognises are replaced.

:::warning

Hiding secrets is not a guarantee. A program can print a password in a form that nothing recognises. Treat every log as possibly sensitive, above all before copying or sharing it. AI is not given streams or measurements.

:::

### Bounds

| What | Bound | Overflow |
|---|---|---|
| Nodes per page | 500 (as PF-010) | `next` cursor |
| Cached nodes per connection | 20,000 | Least recently shown subtrees dropped |
| Pending change ids | 256 per connection | Collapses to `All` |
| Detail size | 256 KiB, 64 sections, 1,000 rows | Cut and marked truncated |
| Concurrent calls | 8 per connection, 32 overall | Queued, then refused with a typed error |
| Streams | 16 per connection, 32 overall | The oldest that is neither shown nor pinned is closed, else refused |
| A stream | 2,000 lines, 512 KiB, 2,000 bytes a line | Oldest lines dropped, long lines cut |
| Series | 32 per connection, 120 samples each | Further series ignored, oldest samples dropped |
| Operation history | 100 per connection | Oldest finished dropped |
| Runs in services | 32 at once, 16 previews kept | Refused; the first preview dropped |
| Fields of a run type | 32, 4 KiB each | Refused |

Global limits apply on top, across every connection and provider: at most 8 connected connections, 32 concurrent calls, 32 open streams (the core has 64 output channels for everything), 256 metric series, 128 pending jobs and 100,000 cached nodes. When a global limit is reached, the least recently shown work is released first, and new requests beyond it are refused with a typed error rather than queued without bound.

## Connections

Connections are host state, not provider state ([ADR 0068](../../adr/0068-service-connections-and-privileged-service-permissions.md)).

```mermaid
stateDiagram-v2
  [*] --> Configured
  Configured --> NeedsGrant: not allowed, or it leads elsewhere
  NeedsGrant --> Configured: person grants
  Configured --> Connecting: shown or used
  Connecting --> Connected
  Connecting --> Unavailable: engine not reachable
  Connected --> Unavailable: lost
  Unavailable --> Connecting: retry with backoff, or person asks
  Connected --> Idle: nothing shown past grace
  Connected --> NeedsGrant: taken back, or it leads elsewhere
  Connected --> Disconnected: person disconnects
  Disconnected --> Connecting: person connects
  Idle --> Connecting: shown again
  Configured --> [*]: removed
```

- **Identity.** A `ConnectionId` assigned by the host, a display name, the service kind, the **connection kind** (declared by the provider: for Docker `engine`, whose address is a socket or a named pipe, `desktop` and `context`, and later `ssh`, `tcp-tls`, `wsl`), the execution target that reaches it, and the provider's non-secret configuration validated against the kind's declared fields.
- **Where it is stored.** User configuration, never the workspace. A workspace may *suggest* a connection (for example a Compose file); suggestions are shown, never applied.
- **Execution target.** Each connection names the target from which the engine is reached. It defaults to `Local`. It is independent of the workspace's target, so a local workspace may use a remote engine and the reverse.
- **Secrets.** Referenced by name; stored in the platform credential store (Phase 3 036). The provider receives a secret only inside one call's context.
- **Several at once.** Each connection has its own state, cache, watch, grants and limits.

### What a person allows {#access}

![Sorite asks whether to allow access to a service. It names the service, where it leads and which computer reaches it. Look is always allowed; Change is ticked; Remove and Run code are not. Cancel has the focus.](/img/docs/architecture/services/allow-dark.png)

Nothing is reached before the person allows it. To ask, the core lets the provider say where the connection leads; a provider must do that without contacting the service. The question is Sorite's own, no theme changes it, and only **Look** or what was allowed before is ticked.

| Class | In the window | Asked again each time |
|---|---|---|
| Inspect | Look | No. Part of every permission |
| Operate | Change | When the action asks for it |
| Destroy | Remove | Always |
| Execute | Run code | Always |

A permission belongs to one installation of the extension, one connection, one execution target and one endpoint. It ends, with a reason the person can read, when any of them is another one:

![A connection that Sorite stopped using. It says that it leads to another address now, and which address was allowed.](/img/docs/architecture/services/moved-dark.png)

- **The endpoint is compared** when the connection is made, before each operation, and again on the worker just before the provider acts. A provider that cannot say where a connection leads gets Look at most. Text with control or direction-changing characters, and text over 1,024 bytes, is refused rather than cut.
- **The service is compared too** (since 1.5). A provider that can tell which service answers says so with `identity`. It is recorded with the permission. Another answer withdraws the permission, as another address does. It is read when the connection is made and before each operation, never for a mere list.
- **A question names what it is about.** Just before a confirmed action runs, the core reads the resources again. If a kind or name, the endpoint, or what the provider says the action needs is different, nothing is done.
- **`needs`** is asked for actions that declare `may_need`. An answer beyond the declaration is refused. An elevated answer is always confirmed, with the provider's reason.
- **Ending a permission** refuses new calls at once. In the same turn it cancels calls, watches, logs, measurements and operations, and drops everything read. An operation that already reached the service may still finish there; its record says so.
- **AI callers** may hold Inspect at most in `access::service_use`. No tool or context source offers even that.

### Stored connections {#stored}

![A connection's own page: buttons to disconnect, test, edit and remove it, where it leads, and which of the four classes are allowed.](/img/docs/architecture/services/connection-dark.png)

Connections are in `service-connections.toml` in the configuration folder: name, service, way to reach it, settings, names of secrets, and the permission. At most 64 connections. The file is read up to 512 KiB, changed under a lock and replaced as a whole. A file that is damaged or from a newer Sorite is reported and never overwritten.

- **Several windows** share it. A window follows the others when Services is shown and before each operation, so a permission taken back in one window ends in all before anything is done. A window that only reads goes on reading until then.
- **If a withdrawal cannot be saved**, it still counts in that window, which tries to save it again.
- **Secrets** are in the credential store under `services/<number>.<field>`. Numbers are never used again.
- **A failed connection** is tried again after 2 seconds, then twice as long each time up to 60, and only while the window is shown.
- **Other computers.** A kind with `remote = true` can be declared, and is refused until remote connections are approved (P4-039).

### What a project can suggest {#suggestions}

![The Services window before anything was added: it says that the project suggests a service, with a button to look and add.](/img/docs/architecture/services/suggested-dark.png)

`.sorite/services.toml` can suggest connections. The window lists them; adding one opens the form with the values filled in, and the permission question follows as for any other. Suggestions need no workspace trust, because nothing in them runs or is contacted.

```toml
[[suggest]]
name = "Team farm"
service = "example.farm/farm"
kind = "address"
settings = { address = "farm.example:7000" }
```

![The form for a new service, filled in from the suggestion: service, name, address, transport and a token that is kept in the credential store. It says that nothing is contacted until the person allows it.](/img/docs/architecture/services/add-dark.png)

The file is read through the anchored reader, up to 64 KiB and 16 suggestions. A secret in it is refused.

## Sensitive data

Logs, labels, image metadata, build output and inspect results are treated as potentially sensitive. Values Sorite knows to be secret (connection and registry credentials, values from the credential store, environment values the person marked secret) are masked everywhere; environment values in details are masked by default. Redaction of **known** secrets is not a guarantee about arbitrary application output: the documentation and the consent text say so, and that output is never sent to AI context without the existing AI grants.

Compose configurations resolved by `docker compose config` are cached against all their inputs (every Compose file, override, environment file, profile, included file and the execution context and endpoint) and only after redaction; an unredacted secret is never cached.

Credentials use the shared credential store (Phase 3 036) and Docker's own credential helpers; Sorite adds no secrets subsystem of its own.

## Second consumer: databases

Database tooling (P4-028, P4-029, still separately gated) builds on these foundations: database connections are Services connections, schemas and objects are resource trees, query output uses streams, and the same classes apply (Inspect reads, Operate changes data, Destroy drops or truncates, Execute runs arbitrary statements). Database semantics stay in the database provider.

Two things are missing for it, and are added with their first consumer: an action takes **no input** of its own (a statement, a new name), and a stream carries **lines only**, not a table of results.

## Lifecycle and cost

- Registering the provider is data: no process, thread or connection starts at IDE start-up (budget B-4: 64 KiB per inactive extension).
- The provider activates on `onView:sorite.services/services`, on one of its commands, or on a workspace containing a file it declares (bounded name check, not a scan), and only then can a connection connect.
- With no view shown, no follow open and no operation running, connections go Idle after the grace period and the provider deactivates after the extension idle grace, releasing processes and caches.

## Deployment modes

| Mode | Authoritative host | Engine reached from |
|---|---|---|
| Local | The desktop process | The local machine (`Local` target) |
| Remote | The platform host keeps connections and grants; calls run on the connection's target | That target (after P4-039) |
| Web | A backend that hosts the core; the browser renders pages | The backend's targets; never the browser |
| Cloud | As Web, with only connections the operator permits | Permitted infrastructure; host sockets are never exposed to cloud workspaces |

The same contract serves all four: frontends see only pages, details, streams and invalidations, and the provider sees only a `ConnectionContext`.

## Docker mapping (first consumer)

| Proposal item | Kind or action | Class | CLI (structured argv, JSON output) |
|---|---|---|---|
| Discovery (built) | groups `projects`, `containers`, `images`, `volumes`, `networks` | Inspect | `docker container ls --all --no-trunc --format …`, likewise `image ls`, `volume ls`, `network ls`. The format names the fields that are shown, one JSON record on each line, so that other labels and the command line of a container are never read. Projects come from the labels Compose puts on its containers, without its plugin |
| Updates (built) | watch | Inspect | `docker events --since … --format …` (one process per shown connection) |
| Inspect | detail | Inspect | `docker inspect --type <kind> <id>`; environment values sensitive by default |
| Start, stop, restart, pause, resume | container actions | Operate | `docker container start <id>`, likewise `stop`, `restart`, `pause`, `unpause` |
| Remove container, image, volume, network; prune | actions | Destroy (confirmed) | `docker container rm`, `docker image rm`, … |
| Logs | stream `logs` | Inspect | `docker container logs --follow --tail <n> --timestamps <id>` |
| Terminal | action | Execute | `docker container exec --interactive --tty <id> <shell>` in a provider terminal (DS-005) |
| Create or run with elevated options | action | Execute, elevated | Flags derived from the request (privileged, mounts, devices, host network) |
| Statistics | metrics | Inspect | `docker container stats` for the containers on screen, by their ids (only while shown). Without an id it would measure all of them, so none is started then |
| Compose (built) | project and service kinds | as above | Docker Compose as a program of its own, not as a plugin: `config --format json` resolves the files once; that text goes to `up --dry-run` for the plan and to `up` through its input. `stop`, `start`, `restart`, `down` and `logs` get a project made of the containers that are there |
| Build (built) | `dockerfile` | Operate and Execute | Docker Buildx as a program of its own: `build --progress=rawjson --file=- …` with the text the person agreed to as its input, on the engine's own builder. `BUILDX_GIT_INFO=false`, or it would start `git` in the folder |
| Pull, tag, push, remove (built) | image actions | Operate; Destroy (remove) | `docker image pull`, `tag`, `push`, `rm`. The question names the registry and who is signed in. `docker login --password-stdin` before it, in the folder of the call |
| Run configurations (built) | run types `container`, `dockerfile`, `compose` | Operate, Execute and Destroy | `docker container run --rm --pull=never …` as the command. For Compose, `up --no-recreate` first and `logs --follow` as the command. Everything made carries the label `dev.sorite.run`; an image is named `sorite-run:<mark>` |

Docker Engine 29 accepts API 1.44 and newer by default (Docker, 2025-11-11), so DS-007 supports the Docker CLI and engine from version 25 (API 1.44) and reports anything older as unsupported rather than guessing. The two rows marked as built and a detail made from the same lists exist; the rest of the table is DS-009 onward. The provider is `ide-svc-docker` (`extensions/services/docker`), composed in `ide-services`, so that the core names no product.
