# Hosted Git services

Sorite shows GitHub pull requests and GitLab merge requests for the repositories you have open. It reads them only when you ask, and it changes nothing on the service except a comment you have seen and confirmed. Decision: [ADR 0094](../adr/0094-hosted-git-services.md) (accepted with decisions D1 to D4; follow-up in P4-032).

## How it fits

```mermaid
flowchart LR
  Git[Git provider] -->|remote addresses| H[hosting subsystem]
  H -->|describe request| P[GitHub / GitLab provider]
  H -->|send| O[outbound client]
  C[(credential store)] -->|token header| H
  H -->|Invalidation::Hosting| UI[Version control tool window]
```

- **Providers describe, the core sends.** A provider (`sorite.vcs.hosting` 1.0) turns a query into an API request and an answer into the shared model. The core adds the token, sends through the outbound client and reads the bounded answer.
- **Above version control, not inside it.** Remotes come from the Git provider's `git.remote-urls` list; the VCS provider contract has no hosting concepts.

## What you can do

| Step | API | Network |
|---|---|---|
| Find hosted repositories | `Ide::hosting_detect`, `hosting_repositories` | None: remote addresses are matched locally |
| Sign in or out | `set_hosting_token(web, Some(token) / None)` | None: stored as `hosting/<host>` in the OS store |
| List pull or merge requests (open, closed, all; paged) | `hosting_fetch(repo, Query::ChangeRequests { .. })` | One read |
| Open one, its changed files and patches, comments, review comments, checks | `Query::ChangeRequest`, `Files`, `Comments`, `ReviewComments`, `Checks` | One read each |
| Compare a changed file locally | `hosting_compare_locally` | None, when both revisions are local |
| Comment, or comment on a diff line | `hosting_prepare_action`, then `hosting_run_action(preview)` | One write, after confirmation |

Reads run off the owner thread, at most four at once, and can be cancelled (`cancel_hosting_fetch`). Results and outcomes stay for the session only.

:::info Nothing runs in the background
There is no polling or refresh timer. Turning `hosting.enabled` off stops detection and reads.
:::

## Services and instances

- github.com and gitlab.com are known. Self-hosted GitLab or GitHub Enterprise instances are added in settings:

```toml
[[hosting.instance]]
provider = "gitlab"
url = "https://git.example.org"
# api = "https://git.example.org/api/v4"   # optional, same origin
```

- An instance must use `https` (`http` only on loopback). A request for an instance that is neither known nor configured is refused.

## Safety rules

:::warning Tokens
Tokens live only in the OS credential store and are sent only as the `Authorization` header to the instance they belong to. Redirects are never followed. Every error and preview passes through the token's redactor. Without a token, reads are anonymous.
:::

- **Comments only.** No push, merge, close, approve, label or delete action exists. A comment is sent only from a preview that shows the exact method, URL and body, only once, and only when signed in. Its outcome is reported as a notification.
- **Bounds:** 4 MiB per answer, 100 items per page, 20 pages, 64 KiB per comment, 20,000 patch lines per file (a longer patch is marked cut), 32 configured instances at most in the registry and 16 read from settings, 64 repositories.
- **Remote addresses** are shown without user names or passwords.

## Native workbench

The view `changerequests` (Pull and Merge Requests) is a section of the version-control tool window (unified UI U10). It is built natively from the APIs above; the WebView is not extended.

## Limitations

- GitLab's "closed" filter excludes merged requests (as GitLab defines it); GitHub's includes them. Provider-neutral filters (Open, Merged, Closed without merge, All) follow in P4-032 (D3).
- GitHub checks come from check runs; legacy commit statuses follow in P4-032 (D4).
- GitLab has no separate review-comment list; diff comments arrive with the notes.
- Sign-in is by pasted personal access token; OAuth is planned for Phase 4 after its own design (D1). Review actions (approve, request changes, resolve threads) follow in P4-032 (D2).
