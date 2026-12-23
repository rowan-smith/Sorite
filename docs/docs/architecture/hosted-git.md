# Hosted Git services

Sorite shows GitHub pull requests and GitLab merge requests for the repositories you have open. It reads them only when you ask, and it changes nothing on the service except comments, reviews and thread resolution you have seen and confirmed. Decision: [ADR 0094](../adr/0094-hosted-git-services.md) (accepted with decisions D1 to D4; D2 to D4 delivered in P4-032, D1 OAuth waits for its own design).

## How it fits

```mermaid
flowchart LR
  Git[Git provider] -->|remote addresses| H[hosting subsystem]
  H -->|describe request| P[GitHub / GitLab provider]
  H -->|send| O[outbound client]
  C[(credential store)] -->|token header| H
  H -->|Invalidation::Hosting| UI[Version control tool window]
```

- **Providers describe, the core sends.** A provider (`sorite.vcs.hosting` 1.1) turns a query into an API request and an answer into the shared model. The core adds the token, sends through the outbound client and reads the bounded answer.
- **Above version control, not inside it.** Remotes come from the Git provider's `git.remote-urls` list; the VCS provider contract has no hosting concepts.

## What you can do

| Step | API | Network |
|---|---|---|
| Find hosted repositories | `Ide::hosting_detect`, `hosting_repositories` | None: remote addresses are matched locally |
| Sign in or out | `set_hosting_token(web, Some(token) / None)` | None: stored as `hosting/<host>` in the OS store |
| List pull or merge requests (Open, Merged, Closed without merge, All; paged) | `hosting_fetch(repo, Query::ChangeRequests { .. })` | One read |
| Open one, its changed files and patches, comments, review comments, checks | `Query::ChangeRequest`, `Files`, `Comments`, `ReviewComments`, `Checks`, `Statuses` | One read each |
| Compare a changed file locally | `hosting_compare_locally` | None, when both revisions are local |
| Comment, or comment on a diff line | `hosting_prepare_action`, then `hosting_run_action(preview)` | One write, after confirmation |
| Review (comment, approve, request changes), resolve or reopen a thread | the same, with `Action::Review` or `Action::ResolveThread`; `hosting_offers(repo, kind)` says what the provider offers | One read of the head, then one write, after confirmation |

### Contract 1.1 additions (P4-032)

- **Filters (D3):** `StateFilter` is `Open`, `Merged`, `ClosedUnmerged`, `All` on every provider. GitLab maps them to `opened`, `merged`, `closed`, `all`. GitHub has no merged filter: both closed filters read `state=closed` and keep the matching items. `Page::incomplete` says why a page may not hold everything (items filtered after reading, entries counted but not sent, entries that could not be read), and the section shows it.
- **Checks (D4):** `Check` carries its `kind` (`Run` or `Status`), the service's `id` and the `revision` it belongs to. GitHub's legacy statuses are a separate `Query::Statuses` (the combined status: the latest per context), read only when a change request is opened, beside its check runs. GitLab's statuses are its checks, so it does not offer the second query.
- **Review operations (D2):** `Action::Review { head, verdict, body }` and `Action::ResolveThread { head, thread, resolve }`; `HostingProvider::offers(kind)` returns why a kind is not offered. `Method::Put` is allowed for actions (GitLab thread resolution). GitLab comments are read through discussions, so each carries its thread and whether it is resolved.

```mermaid
sequenceDiagram
  participant P as Person
  participant C as Core
  participant S as Service
  P->>C: describe (approve at head H)
  C-->>P: preview: method, URL, body
  Note over C: keeps preview + account fingerprint
  P->>C: Send
  C->>C: same preview? same account?
  C->>S: GET the change request
  S-->>C: head
  alt head is H
    C->>S: POST the approval (once)
  else head moved
    C-->>P: nothing sent, describe again
  end
```

The account fingerprint is the saved token hashed with a random per-session key. It stays in memory and is never shown or stored.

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

- **Reviewed changes only.** Comments, reviews and thread resolution are the only writes. No push, merge, close, label or delete action exists. Each write is sent only from a preview that shows the exact method, URL and body, only once, and only when signed in. A preview is void when the signed-in account changed. A review or thread change is also void when the head read just before sending is not the one described (GitLab's approval names the head too, so GitLab refuses it as well). Outcomes are reported as notifications.
- **Bounds:** 4 MiB per answer, 100 items per page, 20 pages, 64 KiB per comment, 20,000 patch lines per file (a longer patch is marked cut), 32 configured instances at most in the registry and 16 read from settings, 64 repositories.
- **Remote addresses** are shown without user names or passwords.

## Native workbench

The view `changerequests` (Pull and Merge Requests) is a section of the version-control tool window (unified UI U10). It is built natively from the APIs above; the WebView is not extended.

## Limitations

- On GitHub, the Merged and Closed without merge lists are filtered after reading, so a page can hold fewer than 50 (reported as incomplete).
- GitHub resolves review threads only through GraphQL, which Sorite does not send: thread resolution is GitLab only. GitLab has no REST request for "request changes" and its reviews are published draft notes: those verdicts are GitHub only.
- The head check narrows, but cannot close, the gap between reading the head and the service receiving the write. GitHub's review names its commit; GitLab's approval is refused by GitLab when the head moved.
- The account fingerprint tells tokens apart, not people: a new token for the same person also voids a preview.
- GitLab has no separate review-comment list; diff comments arrive with the other comments.
- Sign-in is by pasted personal access token; OAuth needs its own owner-approved design first (D1).
