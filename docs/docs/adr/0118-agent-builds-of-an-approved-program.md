# 0118: An agent rebuilds an approved program

- Status: **Accepted** by the owner on 2026-12-26 ([decision](../roadmap/agentic-operation-validation.md#ag-020-owner)), Rust first and in test builds only. **On 2026-12-27 the owner kept it out of product builds** and asked for a revised design about reused build results ([record](../roadmap/agentic-operation-validation.md#ag-020-activation)). **On 2026-12-29 the owner turned it on in product builds for Linux and Windows** ([decision](../roadmap/agentic-operation-validation.md#ag-020-on)). macOS product builds refuse it. An independent security review by a person is still required before the public release.
- Date: 2026-12-26
- Amends [0076](./0076-bounded-agent-sessions.md) and [0077](./0077-controlled-agentic-debugging.md), and builds on [0012](./0012-process-supervision.md), [0063](./0063-run-configurations.md) and [0102](./0102-agent-process-containment.md). Threat model: [additions](../roadmap/agentic-operation-security.md#proposed-builds). Owner request: [AG-019](../roadmap/agentic-operation-validation.md#ag-019-owner).

## Context

An agent can investigate, propose a reviewed change, run the tests of its charter and debug a program its charter names. It cannot rebuild that program. Once the person has applied its fix, it can debug only the program as it was before, unless the person builds.

What exists today, read from the code on 2026-12-26:

- `debug.launch` refuses every configuration with steps before it, every task, and every configuration that builds before it debugs (`agent_debug.rs`).
- The approval of a configuration is bound to its effective fingerprint: the configuration, project variables, folder, execution target and resolved toolchain (`agent_sessions.rs`). It does not cover the command a build would run, which the language provider makes later.
- Providers report the programs a build made (`BuildArtifact`). Nothing records which sources a program was built from, so Sorite cannot tell whether an existing program is up to date.
- `tests.run` already builds and runs workspace code. For Rust it passes neither `--locked` nor `--offline`, so an agent's test run may let Cargo download dependencies or change `Cargo.lock` ([finding](#finding-test-runs)).

## Decision

### 1. One operation, one class

`build.run` takes the id of a configuration and nothing else: no arguments, variables, target, profile or folder. It is offered only when the charter has a **build approval** for that id. There is no general "build" permission, and `debug.launch` never builds on its own.

A configuration can have a build approval only if it launches a program of a local, trusted project, has no steps before it, is not a compound, custom, attach, page, service or module configuration, names the program it launches, and its provider supports agent builds (section 4).

### 2. The approval is bound to a resolved build plan

The core resolves the plan before the person is asked, in the way a build of the person's is resolved, and binds the approval to a digest of it:

| Part | Content |
|---|---|
| Configuration | Its effective fingerprint, as today |
| Project | Id, root, and the trust and permission epochs of the folder |
| Execution target | Local only |
| Command | The program after resolution, every argument, the working folder, the names of the variables and a keyed digest of their values, and what the host prepares |
| Toolchain | The tools' paths, versions and file identities |
| Build definition | The content of the files that decide what a build runs: for Cargo every manifest and build script of the workspace, `Cargo.lock`, the `.cargo` configuration files that apply and the toolchain file |
| Intended program | Target name, kind and the path the configuration launches |

The digest is made again immediately before the process starts. If any part differs, the build is refused, that approval is withdrawn, and the person sees what changed and can approve the new plan. This also applies when the change to the build definition came from a reviewed proposal: the person approved the text, not a build that runs it.

Ordinary source files are not part of the digest. A changed source is the reason to build, and it reaches the disk only through the person or a reviewed proposal. A build lists the files changed since the approval in its record. **Source files can also run during a build** (procedural macros, code included by a build script), which the approval says.

The approval belongs to one agent run. It is never saved, copied to another run or offered as a default. It allows a number of builds, 5 by default and 10 at most, until the charter ends.

### 3. A build is running code

The approval dialog shows, in Sorite's own chrome: the command, the folder, the toolchain, the program it should make, the number and names of the build scripts and code generators the provider knows of, and this sentence: "Building runs code of this project and its dependencies with your rights. Sorite limits how long it runs and how much it uses. It does not limit what it can read, change or reach."

The build needs the folder's execution permission, is started by the process supervisor with the clean environment of an agent-owned process, and is contained as [ADR 0102](./0102-agent-process-containment.md) says. On a platform without that containment (macOS today) it is refused.

### 4. No dependency is installed

A provider supports agent builds only if it can state a form of the build in which **the build tool itself** neither downloads dependencies or tools nor rewrites the lock file, and that leaves no process behind. A missing dependency ends the build with a typed result, "restore the dependencies first", and the person restores them. This binds the build tool. A build script can still open a connection, so it is not described as working offline.

| Tool | Form | First slice |
|---|---|---|
| Cargo | `--frozen`, documented as [`--locked` and `--offline` together](https://doc.rust-lang.org/cargo/commands/cargo.html); the toolchain's own `cargo` rather than rustup's launcher, with [`RUSTUP_AUTO_INSTALL=0`](https://rust-lang.github.io/rustup/environment-variables.html) in case a script calls it | **Yes** |
| CMake | A build can configure the project again and fetch content while it does; the form that prevents both is to be verified | No |
| .NET, Java, JavaScript, Python | Agents cannot debug these programs yet, so a build has no use | No |

### 5. The program is checked before it is debugged

Each build Sorite runs, the person's included, leaves a **build record** in memory: plan digest, start and end, result, the program it reported, that file's identity and digest, and the inputs the tool named (for Cargo its dependency files) with their state when the build started.

A build succeeds for the agent only if the tool ended successfully, reported a program with the intended target name and kind, and that program is a regular file at the path the configuration launches, inside the project's output folder. Otherwise the result is "built, but not the program you approved" and names the difference. Cargo reports a program also when it was [already up to date](https://doc.rust-lang.org/cargo/reference/external-tools.html); the result says which of the two it was.

| State | When |
|---|---|
| **Current** | A build record exists, the file is still the one it recorded, and none of the recorded inputs changed since that build started |
| **Outdated** | The file or a recorded input changed, or an input changed while the build ran; without a record, a source of the project is newer than the program |
| **Unverifiable** | No record, or the tool did not name its inputs. Times alone never make a program current |

`debug.launch` checks the state right before it starts and puts it into its result and evidence. An outdated or unverifiable program can still be debugged, as today, and is labelled as such. Evidence counts as verification of a proposal only if the program was current and built after the proposal was applied. A program recorded as built by the agent whose file has changed since is not started: something else wrote it.

### 6. The person's work comes first

- Files are never saved for a build. If the project has unsaved files, the build is refused and names them, because its result would not match what the person sees.
- One build of a project's output folder runs at a time. An agent's build is refused while the person builds, tests, runs or debugs in that project, and does not queue behind them.
- If the person starts a build, run or test in that project, they are asked whether to stop the agent's build. Taking over a build is not offered: it can be stopped or left to end.
- While a build runs, no proposal is applied to the project without a notice that the build becomes outdated.

### 7. Ownership, ending and evidence

- The build's processes belong to the agent session. Interrupting, revoking, closing the folder, turning AI off or ending the session stops the whole tree. The files a stopped build wrote remain, as after the person's own cancelled build, and every record of that output folder becomes unverifiable.
- Limits on top of the charter's: one agent build at a time over all sessions, 10 minutes each (30 at most, set by the person in the dialog), and the memory and process limits of agent-owned processes. A build counts as a state-changing operation and as a launch.
- **One call, one answer.** The call stays in flight until the build ends, fails, is stopped or reaches its time limit. Nothing asks again and no model request is made meanwhile. A caller whose protocol cannot wait that long gets one handle and one wait on it.
- The answer has the result, the program and its state, and at most 32 diagnostics: severity, code, file, line and a message of at most 300 characters, with paths outside the workspace left out, after the existing redaction and under the existing consent for what is shared. If no diagnostic was recognised it has the last 4 KiB of error output on the same terms. The full output stays in the Tasks view.
- Diagnostics are data written by the project and are marked as such to the model. They are kept as observed evidence, with the plan digest and the build record's id.
- The audit records approval, refusal with its reason, start, end, digest, program state and counts. It records no output and no values.

### 8. What is reused

Resolution and output reading are those of the task runner, the approval is an entry of the charter, processes go through the supervisor, waiting through the tool waits, and results through the evidence records. New are the build approval, the plan digest, the build record and one provider capability: the agent form of a build, its definition files and its inputs. There is no second runner.

## Security amendments (continuing 1 to 7 of ADR 0076) {#security-amendments}

8. **Building is its own permission.** No other class, configuration or existing tool implies it.
9. **The approval covers the resolved plan**, checked again immediately before the start, never only the configuration's name.
10. **A changed build definition asks again**, whoever changed it.
11. **The build tool installs nothing** and changes no lock file. Without a verified form for that, the provider is refused.
12. **Only a program Sorite checked counts as current.** Not knowing is reported as not knowing.
13. **The person's output folder is shared property.** The agent never builds over a program the person is using.
14. **One call, one answer**, bounded, redacted and marked as data.

## Limits {#limits}

The approval says what a build runs as far as files show it. These cases it does not cover. They were found by the [independent review](../roadmap/agentic-operation-validation.md#ag-020-review-2). For builds the [amendment below](#reuse) of 2026-12-28 answers the first three, with [limits of its own](#reuse-open). For agent test runs they stay:

- **What lies in `target/`.** Cargo takes what an earlier build left there for its own. If another program exchanges a compiled build script or library there, the next build runs or links it, and Sorite reports the program as up to date. Whoever can write there has the person's rights already; agents have no tool that does, but a test they run could.
- **Paths a script works out.** A script started with `Command::new("sh").arg(format!(…))`, a file that a build script finds by looking through a folder, and code a procedural macro writes that names a file are not compared. The build script itself is, and the person approves it.
- **A library of the project that a build script links** (`cargo:rustc-link-search`). When it changes and the script does not say `rerun-if-changed`, Cargo finds nothing to do, and the program is reported as up to date with the old library in it.
- **The system's own programs, libraries and headers**, and downloaded packages in Cargo's cache.

## Amendment: every build starts from nothing {#reuse}

- Status: **Accepted** by the owner on 2026-12-29, proposed and built on 2026-12-28. It answers the first three [limits](#limits), which the owner asked for before another decision about activation.

### What went wrong {#reuse-cases}

Each case was built with a small real Cargo workspace (`experiments/agent-builds/try.py cases`). One thing changes between two builds, and the finished program says which version is in it. Cargo reported success every time.

| What changed | The project's own output folder (as built) | A build from nothing |
|---|---|---|
| A compiled build script was exchanged | **wrong program** | right |
| A compiled library was exchanged | **wrong** | right |
| A compiled macro was exchanged | **wrong** | right |
| What a script had written was exchanged | **wrong** | right |
| A program that a script starts by a worked-out path | **old one** | right |
| A library in the project that a script links | **old one** | right |
| A source file, with an old time | **old one** | right |
| An ordinary edit | right | right |

An output folder of its own stops none of these by itself: the first four happen in any folder that something else can write to, and the last three come from the project.

**Two designs that kept some of the earlier results were reviewed and were not ready** ([first](../roadmap/agentic-operation-validation.md#ag-020-reuse-review), [second](../roadmap/agentic-operation-validation.md#ag-020-reuse-review-2)). They compared every file of the folder and of the project and removed what a change could reach. Each review found more that such a rule has to know: what an older script left for the next one, a setting that a downloaded package's script reads, a package that Cargo looks at once, what Cargo writes down about a script. That list is Cargo's own business and has no end that could be shown. So the design below keeps nothing. A [third review](../roadmap/agentic-operation-validation.md#ag-020-reuse-review-3) of that design found ways around it, which are in the text below.

### Decision {#reuse-decision}

1. **A folder of the agent's own**, private to Sorite, for one project at one place. The person's output folder is neither read nor written, and a setting that puts Cargo's intermediate files elsewhere (`build.build-dir`) is overridden. When the agent starts the approved configuration after it built it, the program of that folder is started. Its working folder is the one the person's program would get, or the project's if that one is not inside the open folder. The approval shows its path.
2. **Emptied before each build**, and at once after one that was stopped or had errors. If something else is in the folder's place, a link for example, nothing is built and nothing is removed, also when the session ends.
3. **What is in it after the build must come from the build.** Every file has to belong to a step that Cargo said it carried out. The names that tell which step a file belongs to are Cargo's own; both layouts are known (up to 1.97 and as in 1.101). Sorite notes each file, and a script's whole folder, when Cargo says it is done; one that is another at the end counts as well. A message of Cargo's that is longer than 1 MiB is not read, and that counts too. Then the program is *not known*, never *current*. So it is, always, when the project's settings put another program around the compiler or in its place (`rustc-wrapper`, `rustc-workspace-wrapper`, `rustc`): such a program can answer with what it made earlier, as `sccache` does, and nothing in the folder shows it. The same holds for a linker that Sorite does not know by name or that lies in the project, and for a folder of incremental results that a compiler flag names.
4. **The project must stand still.** Every file of the project and of its packages elsewhere, vendored ones included, is read before the build. If one was written while the build ran, even with the same text, or a folder of them was exchanged for a while, the program is *not known*. A project with more than 50,000 files or 1 GiB is refused, because nothing could be said about its program.
   - **Not compared** are the folders of version control, `node_modules`, `.venv`, `__pycache__`, folders inside the project that call themselves a cache (a `CACHEDIR.TAG` with its agreed first line) and the person's own output folder, also through a link. A folder that is only called `target` is compared.
   - **When such a folder comes or goes**, the folder it is in has a new time. That does no harm as long as the folder around that one has no new time as well: then the folder may have been moved. So a program is *not known* when uncompared folders appear for the first time at two neighbouring levels during one build, `node_modules` in the project and in a member of it for example, or when the first `target/` appears and something else comes or goes beside the project. The message names the inner folder, although nothing else changed there.
   - **On Windows**, when such a folder appears or goes, a program that uses a file from another uncompared folder beside it is *not known*.
   - **Files that lie elsewhere.** The sources that Cargo names for the program are compared wherever they lie. For one in a place that was not compared, the folder it is in, each link on the way and the folder that link is in must be older than the build as well. That holds for a file that is not there too. So another program that writes beside such a file during a build leaves the program *not known*.
   - **One exception on Linux**, for a file that is there: a new time of a folder does no harm if neither what the way to the file goes through in it nor the folder around it has one. Then the folder was not moved, and only something beside the file came or went. So the lock that Git makes for a moment in `.git` does no harm to a script that names `.git/HEAD`, also in a repository around the project or a further working tree. It does if the script names a file in `.git` that is not there, or if something came or went in the folder around `.git` during the same build. On Windows there is no exception, and one new entry beside a link is enough.
   - **Links.** Only the real places on the way count, not how it is written. The same is asked of the links in a folder that a script names, and a link of the project itself is followed to its end. A place where a link leads and nothing is any more is one of them. So a package that is reached through a link can be in doubt although its files were compared, when something else came or went beside that link and in the folder around. A link of the project that leads nowhere puts the program in doubt when anything comes or goes in the nearest folder there, so one into `/tmp` can do so at every build. The message names the link.
5. **Looked at again before the program is debugged**: the project, because Cargo does not say what a script read, and everything the build made, because a program can load libraries of its own when it starts.
6. **By change time on Linux, by content on Windows.** macOS has the same change time, but this was tried on Linux only, and agent builds are refused on macOS anyway (section 3 of the decision above). The system sets the change time itself, and a program without administrator rights cannot set it. So a file that was exchanged by itself after Sorite noted it and put back shows, which a comparison of contents **missed** in the experiment. Windows lets a program set all its times, and there that case does not show.
7. **The person's own builds** take over what lies in their folder, and nobody compares that. An agent is told that such a program is *not known*, never that it is *current*. The person sees what they saw before, with one difference: when a build script names a whole folder, the program is *not known* and no longer *out of date*.
8. **The toolchain the project asks for, or none.** If its files name one that is not installed, that fits several installations equally, that it names by a folder other than the one in use, or that it names by the day of a build which the installation does not show, the build is refused and the person chooses.
9. **Bounds.** One folder for each project, at most two over all agent runs **of one Sorite**, and none larger than 8 GiB. The size is looked at every two seconds while a build runs, and a build that goes past it is stopped. A folder whose program is being debugged stays: another build that needs its place is refused until the debug session ends. The folder is removed when the agent session closes, also what a script made read-only. One that a crash left behind goes when the next agent build makes a folder, or after a week; one that a running Sorite uses never does. Incremental compilation is off in it.
10. **Four things are told apart** in the result, and none stands for another: the plan was approved; the compilation succeeded; the program is current, outdated or not known, and why; the reviewed changes whose files Cargo names for the program. A change counts only if every file of it is one that Cargo names by itself, is the manifest of a package that Cargo says it built, or is a setting that was in force: the lock file, the `.cargo` files and the toolchain file that apply where Cargo starts, not others further down. For the rest the answer names the files that Cargo **did not name** (`not_named`). That says nothing about whether they are in the program: a script can read a file without saying so, or name only the folder it is in. A removed file is always among them, unless its text went into another file that was read. That a file was read does not say that a line in it has an effect: it can be switched off by a feature.

### What it costs {#reuse-cost}

`try.py cost`, on this repository, development build, four processors:

| | `ide-text` | `ide-core` |
|---|---|---|
| A build from nothing, which is **every build** | 8 s | **232 s** |
| Files, size | 123, 54 MiB | 2,896, **2.4 GiB** |
| Looking at the folder again by change time | 1 ms | **12 ms** |
| Looking at it by content | 40 ms | 1.7 s |
| Emptying | 0.04 s | 0.6 s |

What the rejected designs would have saved was measured while the computer was busy with other work, so these figures compare only with each other. After a change in `ide-core`:

| `ide-core`, development build | Time | What it takes on trust |
|---|---|---|
| **From nothing** | **327 s** | no result of an earlier build that Sorite can recognise; what is left is in [what stays open](#reuse-open) |
| Packages from elsewhere kept, all of the project's built again | 79 s | that no downloaded package's script, macro or notes depend on anything that changed |
| Cargo decides by time | 49 s | everything in the [table above](#reuse-cases) |

**The price is time:** about four times that of the design which keeps downloaded packages. Five builds of `ide-core`, the most one approval allows by default, take about 20 minutes and as much processor time as five clean builds by hand. Small projects take seconds. The build runs with the existing limit of one at a time over all agent sessions. If this price is too high for a project, the way to lower it is a separate decision about what may be taken on trust, not a quiet exception.

### What stays open {#reuse-open}

- **A result exchanged in the moment between Cargo writing it and saying so**, and a folder that Cargo is still filling, exchanged as a whole and put back. For what is being built there is nothing to compare with until then. The same holds for a folder further up that holds finished results, moved away and back while other steps run: Cargo itself changes such folders all the time. All of this takes a program with the person's rights that waits for the right moment.
- **Something that imitates Cargo**: a program that writes, during the build, the marks of a script that ran.
- **A program with the person's rights** that attacks Sorite itself, or changes the program between the last look and its start.
- **The system's own programs, libraries and headers**, and packages in Cargo's download cache. Cargo checks a package when it unpacks it and trusts the folder afterwards.
- **A known tool that is not what its name says**: a program called `cc` or `clang` outside the project that hands back what it linked before. The approval shows its path, and a change to it asks again.
- **A script that reads something outside the project** or from the network. The approval says that it can. A C compiler that a script starts through `ccache` belongs here too.
- **Vendored packages**: Cargo does not name their files, so a change to its sources is always listed as not named. Its manifest counts like that of any package Cargo says it built.
- **A folder outside the project that was exchanged further up** than the one a file is in: its own time shows it, and that is looked at only for the nearest folder, for links and for folders that the way only passes through with `..`. On Windows the time of a folder that was moved does not change at all, and a folder that is not compared, such as `node_modules`, cannot be told from another in its place; inside the project a new time of the folder around it is taken for that.
- **A file of the project that nobody names and that appears for a moment**, while the person's output folder appears for the first time in the same folder. The folder has a new time, and the output folder explains it.
- **A file that a build script names and does not use**: Cargo names it, so a change to it counts as contained. A script says when it wants to run again, and Sorite cannot see what it did with the file.
- **A linker that a build script chooses** (`cargo:rustc-link-arg=-fuse-ld=…`): the check of linkers looks at settings only. The approval says that scripts run with the person's rights.
- **Several Sorites at once** share neither the limit of two folders nor that of one build at a time.
- **A library outside the project** that a build script links.
- **What a script reads in a folder that is not compared** (section 4), such as the version control's own files or the person's `target/`. A folder that a script names is compared, and not the tool folders inside it: with `node_modules` named, a `node_modules` further down is not.
- **Projects whose build, or anything else, writes into the project itself**, a log file for example, or beside Cargo's own files in the output folder: their program is never *current*. That includes `-Csave-temps` together with `--emit=asm`, whose files Cargo 1.97 does not name.
- **A debug session that the person takes over** keeps running after the agent's session ends, and the folder goes. On Linux the program goes on; a library it would load only later is no longer there.
- **Only the debugger** starts the program the agent built. Its read-only inspection takes programs in the open folders only, and says so.
- Agent **test runs** take over the person's results, in product builds as well, so a test run says nothing about where they come from. Building from nothing would protect them, at the price of a full build for each run (232 s for `ide-core`), and would change what product builds do today. The owner decided on 2026-12-29 to keep that for ordinary runs; a separate clean mode is examined in AG-021.

## Finding: agent test runs {#finding-test-runs}

`tests.run` compiles code already, with less protection than proposed here: its approval does not cover the build definition, and Cargo may download dependencies or change the lock file. With the acceptance of this record, amendments 10 and 11 apply to agent test runs as well. An agent test run is then refused where the dependencies were never fetched, which narrows something that was allowed before.

## Additions of the owner {#owner-additions}

Accepted on 2026-12-26 with these requirements:

1. Build scripts, procedural macros, compiler wrappers, local dependencies and generated code count as code that can run.
2. The fingerprint covers the identity of executables, the configuration that applies, the build definitions of local dependencies and the executable inputs of the build.
3. The time between checking a plan and starting its process is dealt with.
4. The protections of dependencies and build definitions apply to agent test runs.
5. Cargo's offline resolution is told apart from network isolation.
6. An outdated or unverifiable program never counts as verification of a reviewed fix.
7. The existing supervisor, task runner, evidence records and waiting are reused.

## As built {#as-built}

Differences from the text above, 2026-12-26:

- Section 3: besides Cargo and the compiler, the approval lists the linker, wrappers and the compiler's own library.
- Section 5: a program reached through a link is *unverifiable*. The person's settings and manifests count for the state of a program too, not only the inputs Cargo names.
- Section 6: a person who starts a build while an agent's runs is refused with a notification that leads to **Stop Build**, instead of a question. A proposal applied during a build gives no notice of its own; the result says that the program is out of date.
- Amendments 10 and 11 hold for the test runs of all six languages, not only Cargo's.

After the [independent review](../roadmap/agentic-operation-validation.md#ag-020-review):

- Section 3: programs named in compiler flags and in `[env]`, vendored packages and every file a build script is compiled from are part of the plan. Source text that includes code from a place Sorite cannot tell refuses the build.
- Section 5: a build that had nothing to do vouches only for a program Sorite saw being made.
- Section 6: debugging a program while an agent's build replaces it is refused like a build.

## Alternatives considered

| Alternative | For | Against |
|---|---|---|
| `debug.launch` builds when needed | One call | Hides that code runs at build time; a launch approval would silently become a build approval |
| Allow steps before a launch, or tasks in general | Little new code | Steps can be any command; this is the arbitrary execution the owner excluded |
| Ask the person before every build | Clearest consent | The same plan is asked again and again, which teaches people to click; kept as an option |
| Build in a separate output folder | Cannot disturb the person's program | Full second build of every dependency, and the approved configuration launches another path; worth another look if conflicts are common |
| Leave it as it is | No new risk | The person builds between a fix and its check |

## Consequences

- Building becomes the second way, after tests, in which an agent run executes project code. What that code can read or reach does not change.
- The first slice covers Rust only. C and C++ stay with builds by the person until CMake's form is verified.
- Program states help the person too: a debug session can say that it runs an outdated program.
- A new provider contract version, and a digest over the build definition at each approval and start. The files are few and bounded: 2,000 files and 16 MiB, beyond which the build is refused.

## Before it could be enabled

Met on 2026-12-29 ([record](../roadmap/agentic-operation-validation.md#ag-020-on)):

The [tests 19 to 30](../roadmap/agentic-operation-security.md#proposed-build-tests) pass on Linux and Windows, with a real Cargo project that has a build script and a procedural macro; an independent review of the change; and the owner's separate decision to turn it on. Until then the class existed in test builds only, as debugging did before AG-012.
