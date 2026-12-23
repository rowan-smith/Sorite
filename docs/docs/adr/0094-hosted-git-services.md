# 0094: Hosted Git services as a layer above version control providers

- Status: Accepted with decisions (2026-12-16)
- Date: 2026-12-16
- Builds on [0034](./0034-provider-neutral-version-control.md) (provider-neutral VCS), [0037](./0037-shared-vcs-operation-framework.md) (VCS operations), [0051](./0051-contribution-registries.md) (contracts and registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0054](./0054-subsystem-ownership.md) (subsystems), [0089](./0089-http-client-documentation.md) (outbound HTTP), [0091](./0091-credential-store.md) (credentials). Design: [Hosted Git services](../architecture/hosted-git.md).

## Context

Phase 3 037 asks for GitHub pull requests and GitLab merge requests: browsing, reviewable diffs and changed files, review comments and status checks, explicitly authorised operations, shared credentials and network policy, and no implicit publishing, pushing, merging or remote mutation. ADR 0034 keeps the VCS provider contract free of hosting concepts, so this needs its own layer.

## Decision

### 1. A separate contract above the VCS provider

- New contract `sorite.vcs.hosting` 1.0 in the crate `ide-hosting`, with a provider trait (`HostingProvider`) and a registry (ADR 0051). GitHub (`ide-hosting-github`) and GitLab (`ide-hosting-gitlab`) are built-in providers in their own extension crates; a synthetic second registrant is tested.
- A provider only **describes**: it builds API requests and parses answers. It never opens a connection, reads a token or touches the workspace. The core's `hosting` subsystem (ADR 0054) sends every request.
- The VCS provider contract is unchanged. Hosting reads a repository's remotes through the existing VCS choices mechanism (the Git provider's `git.remote-urls` list, with credentials removed from addresses).

### 2. Nothing is sent until the person asks

- Finding hosted repositories is local: remote addresses are matched to known instances (github.com, gitlab.com) and instances the person configured (`hosting.instance` in settings).
- Reads (lists, one change request, changed files with patches, comments, review comments, checks) start only from a person's action. There is no background polling, prefetch or refresh timer.
- A configured instance must be `https`, or `http` only on loopback; its API address must be on the same origin. A request for any other instance is refused, whatever the repository claims.

### 3. One network path and one credential store

- Every request goes through `ide-process` outbound (`Purpose::Hosting`): endpoint checks, timeouts, cancellation, at most 4 MiB per answer, and **redirects are never followed** (a redirect could carry the token elsewhere).
- Providers may not set credential headers; only the core adds the token.
- Tokens are kept only in the OS credential store (ADR 0091) as `hosting/<host>`. The person pastes a token they created; Sorite never creates, displays or logs one. Reads without a token are anonymous. While the store has not loaded, reads wait rather than going out anonymously by mistake.
- Every error and preview is passed through the token's redactor.

### 4. Comments are the only remote change, and only as previewed

- The only action is a comment: on a change request, or on a line of its diff. There is **no** push, merge, close, approve, request-changes, label or delete action in the contract.
- An action is prepared first: the core returns a preview with the exact method, URL and body. Sending takes that preview back, must match it exactly, re-derives the request, and works once. Signing in is required.
- Outcomes are kept for the session and reported through the notification service.

### 5. Registered surfaces

- View `changerequests` (Pull and Merge Requests), shown as a section of the version-control tool window (unified UI U10); commands `vcs.findHostedRepositories`, `vcs.showChangeRequests`, `vcs.signInToHost`, `vcs.signOutOfHost`, `vcs.commentOnChangeRequest`; setting `hosting.enabled` and `hosting.instance`; invalidation `Hosting` (vocabulary 1.18).
- A changed file can be compared locally with the existing diff view when both revisions are in the local repository, without a network read.

## Owner decisions (2026-12-16)

Accepted at the Phase 3 037 final approval. Explicit reads, outbound restrictions, credential redaction and reviewed operations are kept.

- **D1 Authentication:** personal access tokens for Phase 3, kept in the OS credential store. OAuth is scheduled for Phase 4, subject to a separate authentication design, application registration, minimum scopes, token expiry and revocation.
- **D2 Review operations:** review submission, approve and request-changes actions, and thread resolution are approved for Phase 4, each through an explicit single-use preview and confirmation bound to the exact repository, account, change request and revision. No automatic remote change. Merge, close and push stay separately governed.
- **D3 Filters:** provider-neutral states Open, Merged, Closed without merge and All, keeping provider-specific state information, pagination, ordering and incomplete-result reporting. In the hosted Git follow-up.
- **D4 Checks:** both GitHub legacy commit statuses and check runs, with distinct result identities, revision association and incomplete-result reporting, and no background polling. In the hosted Git follow-up.

The follow-up (D2 to D4, and D1 after its design) is carried by [P4-032](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/032-code-evolution-context.md). D2 to D4 were delivered in P4-032 ([ledger](../roadmap/phase-4-validation.md#p4-032-hosted)); D1 still needs its authentication design.

## Alternatives considered

- **Hosting inside the Git provider.** Rejected: ADR 0034 keeps hosting out of the VCS contract, and the same Git repository can have remotes on several services.
- **A full hosting client** (issues, releases, CI logs, repository settings). Out of Phase 3 scope.
- **Providers that send their own requests.** Would scatter network policy and token handling across crates.

## Consequences

- Hosted reads and comments share the endpoint checks, redaction and cancellation of other outbound traffic, and tokens never leave the credential store except as a request header.
- New services (Bitbucket, Gitea, Azure DevOps) are new providers, not core changes.
- The native workbench builds the view from `Ide::hosting_*`; the WebView is not extended.
