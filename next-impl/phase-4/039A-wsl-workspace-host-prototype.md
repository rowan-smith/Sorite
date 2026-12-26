# P4-039A — Experimental workspace host in WSL

**Task identifier:** P4-039A. **Queue:** Phase 4. **Priority:** P2. **Experimental: never described as production-ready.**

## Objective

Show that the shared core can work where the files are: open a folder inside a WSL distribution from the native window, run one real task and use one language server there.

## Relevant architectural context

ADR 0117 and its owner decision of 2026-12-26, ADR 0057, ADR 0012; /docs/docs/roadmap/remote-development-assessment.md; ledger /docs/docs/roadmap/phase-4-validation.md#p4-039.

## Placement

After DS-010, worked while an owner checkpoint is open. It never holds up P4-040 to P4-043: what is unfinished when P4-040 can start moves behind P4-043.

## Functional requirements

- A separate program without a window that holds the existing core. No second implementation of any part of it.
- One versioned protocol over the input and output of a started program, which knows nothing of WSL, so that SSH and containers can use it unchanged.
- Version negotiation; a clear refusal when the versions do not match.
- Unsaved text stays local and is sent as edits against a revision; a save names its revision, and a file that changed there asks.
- Cancellation, and recovery after a lost connection without losing unsaved text.
- Trust asked for each target. A target is added by the person, never by a file of a folder.
- One task and one language server run in the distribution.
- Everything else is refused with the reason and never runs here instead.

## Security and data-integrity requirements

- Settings, consent, credentials and AI provider calls stay on the person's machine and never cross.
- Everything the host sends is untrusted: bounded in size, depth, rate and time.
- No listener, no authentication of Sorite's own, no debugger attach to other computers, no remote Docker connection.

## Required tests

- The protocol over a loopback target on all three systems: revisions, conflicts, cancellation, cut connections, wrong versions, hostile messages.
- WSL itself on a CI runner if one offers it; otherwise recorded as not verified. Physical machines stay with FINAL-000 (ADR 0098).

## Completion

- Checks of the queue README, a ledger section, commit `phase4(039A): …`, this file deleted. The new program is outside release packages unless the owner decides otherwise.
