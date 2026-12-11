---
title: Extension management
---

# Extension management

:::info[Status]
**Proposed, not implemented.** Specification for ADRs 0070, 0071 and 0072, awaiting the owner's review. Plan, audit and placement: [Extension management and modularity](../../roadmap/extension-management.md). Nothing here is implemented.
:::

Sorite is the platform; languages, version control systems, services, themes and other specialised capabilities are extensions to it, including Sorite's own. This page defines what an extension tells the manager about itself, what the manager derives from trusted data, how the user finds and filters extensions, what "disabled" guarantees and what the manager can honestly measure.

It builds on the [extension platform](./extension-platform.md) (tiers, format 4, activation, permissions, identity) and changes none of its rules: everything here is data and bookkeeping; no extension code runs.

## Metadata (manifest format 5)

Format 5 adds metadata fields to format 4. Formats 1 to 4 keep loading unchanged; they are upgraded in memory with derived categories and empty optional fields.

```toml
manifest_version = 5
id = "sorite.rust"
name = "Rust"
version = "0.4.0"
publisher = "sorite"
description = "Rust files, Cargo projects, rust-analyzer and lldb-dap."
categories = ["languages", "debuggers", "build-tools"]
tags = ["rust", "cargo", "rust-analyzer"]
license = "AGPL-3.0-or-later"
repository = "https://github.com/rowan-smith/sorite"
homepage = "https://sorite.dev"

[[authors]]
name = "Sorite"
kind = "organisation"   # or "person"
url = "https://sorite.dev"

[compatibility]
platforms = ["linux", "macos", "windows"]   # omitted: all
```

| Field | Rule | Existing equivalent |
|---|---|---|
| `authors` | 0 to 16 entries; `name` ≤ 128 bytes; `kind` person or organisation; optional https `url`. No e-mail addresses. | none |
| `publisher` | unchanged: the id namespace. Never a trust signal on its own. | existing |
| `categories` | 0 to 4 ids from the vocabulary below; unknown id is a warning and ignored | none (command `category` is unrelated and stays) |
| `tags` | 0 to 16; `[a-z0-9-]`, ≤ 32 bytes; deduplicated | none |
| `license` | SPDX expression, ≤ 128 bytes, checked by a small built-in parser (no new dependency); `NOASSERTION` allowed | none |
| `repository`, `homepage` | https URLs, ≤ 512 bytes; shown, never fetched | none |
| `[compatibility] platforms` | subset of linux, macos, windows; a mismatch makes the extension Incompatible with the reason | `host.api` covers API compatibility |
| `description`, `version`, `requires`, `conflicts` | unchanged | existing |

**Never in the manifest:** bundled, official, verified, install origin, install time, digest or signer. Those come from the host (below).

## Trusted classification

```mermaid
flowchart LR
  P[Provenance from the host] --> T{Trust}
  B[Build's bundled list] --> T
  S[Signer, once signing exists] -.-> T
  T --> Bundled
  T --> Official
  T --> ThirdParty[Third party]
  T -.-> Verified
```

- **Bundled**: `Provenance::BuiltIn`, i.e. the manifest is in this build's `BUNDLED_EXTENSIONS`.
- **Official**: bundled, or (later) signed by a Sorite trust anchor. Today official = bundled.
- **Verified**: reserved. Requires the signing and registry work the owner has deferred; the filter exists but matches nothing and the UI does not show the badge.
- **Third party**: everything else. A `sorite` publisher in a user folder is refused by the existing id rule.

Origin and provenance shown in details: source (built in, or folder path), content digest, first-seen and last-changed time (new fields on `InstallRecord`), signer (none), grants per workspace.

## Categories

`languages`, `services`, `version-control`, `themes`, `icon-packs`, `databases`, `frameworks`, `build-tools`, `debuggers`, `testing`, `code-quality`, `formatters`, `ai`, `remote-development`, `productivity`, `keymaps`, and `other`.

Categories are for discovery only and never grant or restrict a capability. The vocabulary is versioned with the host API. When a manifest declares none, the registry derives them from contributions: languages → `languages`, themes → `themes`, `sorite.vcs.*` binding → `version-control`, debug role → `debuggers`, `sorite.files.format` → `formatters`, and so on; else `other`.

## Finding extensions

One pure, bounded query in `ide-extensions` (`ExtensionQuery`): the core parses it, matches records and sorts; frontends only render.

| Term | Matches |
|---|---|
| free text | case-insensitive substring of name, id, description, author, publisher, category or tag |
| `@bundled`, `@official`, `@verified`, `@thirdparty` | trust |
| `@installed`, `@enabled`, `@disabled`, `@active`, `@inactive`, `@failed`, `@incompatible`, `@permissions` | status (below); `@installed` matches every local record and exists for a future catalogue |
| `@category:x`, `@tag:x` | category or tag id; `@tag:` also matches categories, so `@tag:languages` works |
| `@author:x`, `@publisher:x` | substring of an author name or publisher id |
| `@sort:name\|author\|category\|status\|version\|memory\|cpu\|activation` | ordering; resource sorts only where measured |

Different keys combine with AND; repeated values of the same key combine with OR (`@category:languages @category:themes`). Unknown terms are reported in the view and ignored. Bounds: 256 bytes, 16 terms.

Selectable chips in the view write the same terms into the query, so the text and the chips are one state. Clear filters empties both.

## Status

The display status is derived from the existing `ExtensionState` and `Lifecycle`; nothing new is stored.

| Status | Derived from |
|---|---|
| Disabled | `ExtensionState::Disabled` (user, workspace override or profile) |
| Incompatible | `Incompatible` (host API, platform) |
| Failed | `Invalid`, `Conflict`, `MissingDependency`, `Lifecycle::Failed` (reason shown) |
| Awaiting permissions | `NeedsConsent` |
| Inactive | `Enabled` and `Lifecycle::Inactive` (resolved, waiting for an activation event) |
| Active | `Lifecycle::Active` (or Activating/Deactivating, shown as transient) |

"Installed" and "Enabled" are filters over these, not statuses: every record is installed; enabled = Inactive or Active.

### Activation events

Existing: `onStartup`, `onLanguage`, `onCommand`, `onView`, `onWorkspaceContains`. Added: `onProject:<kind>` (project model kind detected, after P4-007 or the current discovery) and `onServiceKind:<id>` (Services, ADR 0067). Bundled extensions drop `onStartup`.

## Disable contract

Disabling an extension (globally, for a workspace or through a profile) goes through one **disable plan** before anything changes:

1. **Dependents**: enabled extensions that require it are listed; the user disables them too or cancels.
2. **Active operations owned by it**: running tasks, debug sessions, refactorings, Services operations. The user stops them, or disabling waits for them to end. Unsaved documents are never closed; they switch to plain text or a supporting-file language.
3. **Apply** in this order: refuse new activations, cancel outstanding extension-owned operations, terminate exclusively owned subprocesses (shared ones stay until their last owner goes), remove watchers, release provider caches, unregister contributions and capabilities, mark the invalidations. User configuration and grants are kept.

Every core subsystem that holds per-extension state implements the deactivation step for what it owns (ADR 0054); the registry knows owners by the qualified provider id prefix (`sorite.rust/…`) already carried by `ide-process` `Owner.provider`.

**Fallbacks** that cannot be disabled: plain text, supporting-file languages (ADR 0043), the minimal core theme, the procedural icon family, the default keymap.

**Compiled in is not loaded.** A disabled bundled extension leaves its code in the binary and nothing else: no registrations, no state, no work. Removing code is a build option (Cargo features); unloading code exists only with a runtime (Stage D).

## Enablement scopes

| Scope | Stored in | Rule |
|---|---|---|
| Global | user settings `disabled_extensions` (existing) | default |
| Workspace | user configuration keyed by workspace identity, never the workspace's files | may disable anything; may enable only what is installed, globally permitted and trusted for that workspace |
| Profile | profile extension defaults (existing) | applied below user choices |

Resolution order: workspace override, then global, then profile. Dependencies resolve after scopes are applied.

## Diagnostics and resources

| Measure | Source | Honesty rule |
|---|---|---|
| Activation reason and duration | registry, timed around registration | exact |
| Errors and failures | registry notes, provider errors | exact |
| Permission grants | `Grants` | exact |
| Owned subprocesses, memory, CPU | `ide-process` owners + OS (Linux `/proc`; macOS and Windows when implemented in safe code) | per process; a process shared by several extensions is marked **shared** with its owners listed |
| Background tasks and operations | owner-tagged jobs | count and kind |
| In-process memory | bounded caches that report their size | otherwise **shared** (core) or **unavailable**; never estimated |
| In-process CPU | none | **unavailable** until a runtime accounts it |

Resource sampling runs only while the Extensions view or a details page shows it, at most once a second, and stops when it closes.
