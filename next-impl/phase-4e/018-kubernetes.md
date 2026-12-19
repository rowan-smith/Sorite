# P4E-018 — Sorite Kubernetes (`sorite.kubernetes`)

**Task identifier:** P4E-018. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** "Sorite Kubernetes — Extension Specification", supplied by the owner on 2026-12-19 03:43 UTC in the thread "Plan first-party extensions phase". This brings Kubernetes tooling forward from the post-Phase 5 backlog. The requirements below are the owner's specification, condensed without dropping any item; wording marked *Proposed* is the planner's.

## Owner decision 2026-12-19: remote Kubernetes API connections approved

Decided by the owner on 2026-12-19 04:01 UTC in the thread "Plan first-party extensions phase" (message `cmsg_01AYJaKXm7FVygk5jomo2sHpXoVziLhNcPHnnPDB1xCg6Q`).

- **Approved:** remote Kubernetes cluster connections through explicitly selected and authorised kubeconfig configurations, as part of this package. Local, remote, self-hosted and managed clusters through supported authentication mechanisms.
- **Remote service connectivity is not remote development.** Connecting to a Kubernetes API is not hosting a remote workspace, running remote language services or a general-purpose remote transport.
- **Requirements:** explicit connection approval and verification of the effective cluster identity; kubeconfig provenance validation and separate approval for executable credential plugins; TLS certificate validation and Kubernetes RBAC enforcement; separate permissions for resource inspection, logs, terminals, port forwarding and mutations; additional safeguards for production and unclassified clusters; no automatic cluster connections, credential execution or deployment operations; bounded watches, connection limits, cancellation and resource reclamation; reuse of the approved Services infrastructure and credential management contracts; no agent-driven cluster mutations.
- **Scope of the approval:** Kubernetes API connectivity and the operations this package scopes. It does **not** authorise general-purpose remote development, remote workspace hosting, SSH infrastructure or the previously gated remote Docker connections, which stay with P4-039.
- **P4-039** is removed as a prerequisite for ordinary remote Kubernetes API connections and kept for capabilities that genuinely depend on the remote development architecture.
- The owner acceptance checkpoint at the end of this package is preserved.

## Objective

Kubernetes manifest intelligence, cluster exploration and controlled development workflows.

## Extension identity

- Id: `sorite.kubernetes`. Display name: Sorite Kubernetes. Category (ADR 0070): *Proposed* the same category as `sorite.docker`. Directory (ADR 0078): `/extensions/services/kubernetes/` (*Proposed*, next to the Docker extension).
- Distribution: bundled first-party extension. Default enablement: *Proposed* enabled with no connection (owner did not state). Workspace enablement: yes.
- Activation: lazy and connection-driven; manifest intelligence activates on Kubernetes YAML.
- Dependencies (owner): shared Services infrastructure, process supervision, credential management and workspace trust.

## Relevant architectural context (reuse, never duplicate)

- **Services infrastructure** (ADRs 0067 to 0069, DS queue): the generic Services tool window, connection model, effect-based permissions, endpoint validation and grant invalidation, brokered execution, honest cancellation and uncertain-outcome reconciliation, global limits, credential helpers. Kubernetes is the second consumer the Services design anticipated; Kubernetes-specific logic stays in this extension, the core gains only generic shapes a second consumer needs.
- Docker extension (DS-009 logs and terminals) patterns for logs, terminals and port handling; shared terminals, streams and resource monitoring (Phase 3 030).
- Shared YAML schema engine (P4-023) for manifests; CRD schemas registered through it.
- Credential store (ADR 0091); AI isolation (ADR 0092) and agentic rules (no agent mutation).
- Sorite Architecture (P4E-002) for relationship projections; Observability (P4E-011) may consume pod logs through host contracts.
- **Remote connections:** decided by the owner on 2026-12-19 (see "Owner decision 2026-12-19" below): remote Kubernetes API connections are approved in this package and do not wait for P4-039.
- *Proposed:* clusters are reached through the official Kubernetes API with a reviewed Rust client (for example `kube-rs`) or through `kubectl` under process supervision; decided in slice 1 with licence, maintenance and credential-plugin handling compared. Helm and Kustomize through their CLIs.

## Owner requirements

### 1. Cluster connections

Explicitly selected kubeconfig files; contexts; local and remote clusters; namespace selection; multiple independently managed connections; connection diagnostics; cluster version and capability discovery. Validate configuration provenance; **approval before executing credential plugins** (exec auth). Show the effective cluster, user and namespace prominently. **Never connect automatically** to discovered clusters.

### 2. Resource Explorer

Lazy hierarchical tree: namespaces and nodes; Deployments and ReplicaSets; Pods and containers; StatefulSets and DaemonSets; Jobs and CronJobs; Services and Ingresses; ConfigMaps; persistent volumes and claims; Events; custom resources where supported. **Secrets are sensitive: values not fetched by default.** Resource details, conditions, ownership relationships, navigation to associated manifests.

### 3. Manifest intelligence

Through existing schema and language services: completion and validation; resource references; API version awareness; namespace-aware relationships; container image references; Service selectors and matching workloads; ConfigMap and Secret references; requests and limits; CRD-derived schemas. **Distinguish static manifest information from observed cluster state.**

### 4. Workload investigation

Pod and container logs; bounded log streaming; events; workload status and conditions; restart information; resource statistics where available; **explicit** container terminal access; **supervised** port forwarding; navigation from stack traces to workspace source where supported. Reuse shared terminals, streams and resource monitoring.

### 5. Deployment operations (each explicitly approved)

Manifest validation and server-side dry runs; resource diffs; apply; scaling; rollout restart; rollout history and rollback where supported; resource deletion. A review shows **target cluster, namespace, resource identity and intended changes**. Never silently force conflicts, prune resources or widen scope. Revalidate the target and detect stale previews before execution where supported. A dry-run preview does not guarantee identical execution.

### 6. Helm and Kustomize

Chart and overlay discovery; values inspection; rendered manifest previews; template validation; release status and history; reviewed install and upgrade; rollback where supported. **Explicit permission for dependency retrieval, plugins, post-renderers and other executable hooks.** Reuse the Kubernetes resource model; no separate cluster backend.

### 7. Architecture integration

Contribute observed and declared relationships to Sorite Architecture: Deployment-to-Pod ownership, Service-to-workload, Ingress routing, storage dependencies, configuration references. **No claimed network-traffic relationships without evidence.**

### 8. Workbench integration

Kubernetes connection and resource trees within Services; resource detail tabs; manifest diff views; log and terminal panels; deployment review dialogs; contextual manifest actions; Kubernetes settings (ADR 0074). Reuse the Docker Services infrastructure where applicable.

### 9. Security

Workspace trust, Kubernetes authorisation and local operation permissions. **Separate read, log, terminal, port-forward and mutation permissions** (maps onto the Services effect classes). Extra safeguards for production and unclassified targets (*Proposed:* classification shared with Dev Environments P4E-006 where enabled). Never bypass TLS validation or RBAC automatically. Forwarded ports bound to **loopback by default**. Credentials, Secret values and sensitive logs kept out of persistent storage and AI context. **No agent-driven cluster mutation is authorised.**

### 10. Performance and lifecycle

Lazy discovery, paginated listings, bounded watches; disconnected watches, stale resource versions and reconnection backoff handled; no continuous polling of hidden views; extension-owned streams, terminals and port-forwards cancelled on disable; **never terminate user-owned workloads during cleanup**.

## Implementation sequence (*Proposed*)

1. Client choice (API library vs `kubectl`), connection model on Services, kubeconfig provenance and credential-plugin approval; fake provider.
2. Resource Explorer and details (read-only).
3. Manifest intelligence and CRD schemas.
4. Logs, events, terminals and port forwarding.
5. Dry runs, diffs and reviewed mutations.
6. Helm and Kustomize.
7. Architecture integration.
8. Validation.

## Dependencies and prerequisites

P4E-001; DS Stages A to C (Services foundations, permissions, brokered execution); P4-023; credential store; P4-039 is **not** a prerequisite for Kubernetes API connections (owner decision 2026-12-19), only for capabilities that genuinely need the remote development architecture; P4E-002 for architecture projections (optional at runtime).

## Required automated and manual tests (owner)

Disposable Kubernetes clusters (kind or k3d in the extended tier) and deterministic fake-provider tests: multi-context operation, namespace isolation, restricted RBAC, malicious configuration (hostile kubeconfig, exec plugins, redirecting server URLs), CRDs, logs, port forwarding, failed operations, reconnection, resource cleanup (user workloads untouched). Publish compatibility and performance evidence.

## Measurable acceptance criteria

- No connection, credential plugin, hook or mutation happens without an explicit, reviewed action showing the effective cluster, user and namespace.
- Restricted-RBAC fixtures show permitted views and refuse the rest with the cluster's own reason.
- Disabling stops extension-owned streams, terminals and forwards and leaves cluster workloads untouched.

## Required documentation and ADR updates

- Product guide "Kubernetes" with real screenshots, light and dark, from a disposable local cluster.
- Proposed ADR (next free number) for the Kubernetes connection model on Services and the client choice.
- Backlog: remove "Kubernetes and cloud resource tooling" from the post-Phase 5 list (Kubernetes part), note the move; Docker services docs: note that Kubernetes is now scoped here.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

**Stop for owner acceptance** (owner).

## Exclusions (owner)

Cluster provisioning; general-purpose cloud administration; automatic GitOps reconciliation; autonomous deployment or deletion; automatic production operations.

## Open owner decisions

- Client: Kubernetes API library or `kubectl`.
- Default enablement.
