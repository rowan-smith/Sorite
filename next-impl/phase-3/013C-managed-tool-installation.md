# 013C — Sorite-managed tool installations with verified acquisition

**Task identifier:** 013C. **Phase:** Phase 3 (amendment). **Priority:** P0.

## Objective

Let the user approve, download, verify, install, update, repair and remove user-local tools managed by Sorite, safely and resumably, without touching system state.

## Relevant architectural context

The target experience is: open a project, see what is missing, approve the downloads, start working. Not every tool may be redistributed or even downloaded by a third party. The provisioning and licensing evaluation in docs/docs/architecture/toolchains.md is a starting point that this package must verify against current official terms.

## Dependencies and prerequisites

013A, 013B. Owner decision required before any real network source is enabled by default (see risks).

## Existing implementation to inspect or reuse

ide-process supervision and redaction; ide-core resource transactions and recovery records (resources.rs, recovery); network consent used by VCS operations (vcs_ops.rs); src-tauri native confirmation dialogs; deny.toml and docs/docs/development/dependencies.md.

## Functional requirements

- A tool catalogue shipped with Sorite: tool, versions, platforms and architectures, official source URL, SHA-256, signature scheme where the vendor provides one, licence, and a redistribution class (bundle allowed, download from vendor allowed, discover only).
- Install flow: plan (what, from where, size, licence, destination) shown in a native confirmation; download to a content-addressed cache with resume; verify checksum and signature; unpack to a staging directory; atomic rename into `<user data>/toolchains/<tool>/<version>-<arch>/`; write an install manifest with provenance.
- Update, repair (re-verify and replace), removal (refused while in use, with the users listed) and rediscovery.
- Progress, cancellation at every stage and recovery after a crash or power loss from a journal; partial downloads and staging directories are cleaned or resumed.
- Offline: everything already installed keeps working; catalogue refresh and downloads report offline clearly.
- Lazy acquisition: nothing is fetched until a project or a user action needs it and the user approves.
- Per-tool policy: where a vendor installer or licence acceptance is required, Sorite guides the user to it and then rediscovers, without automating the acceptance.

## Architectural and integration requirements

- Installer lives in the proposed `ide-toolchains` crate behind a trait so tests use a local HTTP fixture and a synthetic catalogue.
- One install lock per tool-version across windows and processes.
- Archive unpacking reuses the bounded, traversal-safe unpacker required by Phase 3 021 if it exists; otherwise this package provides it for 021 to reuse.
- Catalogue updates are data, versioned and verified; a workspace can never add catalogue entries, URLs or scripts.

## Performance and resource requirements

- Downloads are streamed to disk with bounded memory and at most two concurrent transfers.
- Unpacking is bounded in expansion ratio, entry count, path length and total size.
- Record install time and disk use for two representative tools.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- HTTPS only, fixed host allowlist from the catalogue, no redirects to other hosts, no credential forwarding.
- Verification failure deletes the artefact and reports it; there is no override.
- No installer scripts are executed; archives are unpacked, never run. Tools that only ship as scripts or system installers are class discover-only.
- No system-wide install, no elevation prompt, no change to `PATH`, shell profiles, registry or system configuration.
- Every network operation needs explicit consent that names the host; consent can be remembered per source and revoked.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Windows: long paths, file locking during replace, Mark-of-the-Web, antivirus delays.
- macOS: quarantine attributes and notarised vendor archives; arm64 versus x64 selection.
- Linux: glibc versus musl builds; executable bits; no setuid files are ever created.
- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No bundling of third-party tools inside Sorite's own archives (decided per tool in Phase 5 018 with the owner).
- No automatic background updates.
- No package-manager operations for project dependencies (029).

## Required automated and manual tests

- Local HTTP fixture: success, checksum mismatch, signature mismatch, truncated transfer and resume, redirect to another host, stall and cancel.
- Archive fixtures: traversal, bomb, symlink escape, oversized entry.
- Crash injection at each stage followed by recovery.
- Two windows installing the same tool.
- Offline run.
- One real install per redistribution class in the extended tier, with the tool then found by 013A.
- Manual: install, repair and remove on each OS.

## Measurable acceptance criteria

- An interrupted install never leaves a tool that 013A reports as healthy.
- No file is written outside the Sorite data and cache directories.
- Every installed tool has a manifest with source, hash, licence and time.
- The catalogue has a recorded licence review for each entry, checked against the vendor's current terms on a stated date.

## Required documentation and ADR updates

- Proposed ADR: managed installation layout, catalogue, verification and consent.
- docs/docs/architecture/toolchains.md provisioning table updated with verified licence findings.
- docs/docs/development/dependencies.md.
- docs/docs/architecture/security.md.

## Known risks and limitations

- Licences forbid redistribution or third-party download for some tools (for example proprietary debuggers and vendor compilers); those stay discover-only.
- Vendors do not always publish signatures; then only the pinned hash protects the download, which must be stated in the plan dialog.
- Owner decision: which sources are enabled by default and who maintains the catalogue.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-3.md. Load only the skills named here: security, rust-engineering, integration-testing, fuzz-testing, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for 013C to the ledger /docs/docs/roadmap/phase-3-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase3(013C): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
