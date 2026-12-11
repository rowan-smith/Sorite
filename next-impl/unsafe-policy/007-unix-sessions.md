# UP-007: Unix session ownership without `unsafe`

**Approved as an investigation 2026-12-11.** E-04 stays unapproved; safe alternatives are preferred. Review section 4.

## Requirements

- Measure first (Linux): how often tasks and supervised tools leave the process group in practice (job-control shells, build tools), using the existing session sweep counters; record in the ledger.
- If the gain is shown: a safe helper mode (a tiny first-party binary or a hidden mode of the app executable, found next to the executable, never on `PATH`) that calls `rustix::process::setsid()` and then `CommandExt::exec` into the real program; supervised tasks get a new session and the Linux session sweep. Measure the added spawn cost (advisory).
- If not shown: no change; the limitation stays documented, with the trigger to revisit when `std` stabilises `process_setsid` (tracking issue 105376), which becomes a one-line change.
- Register E-04 stays Candidate, not recommended, unless both routes fail; then ask the owner.

## Tests (if adopted)

A task whose child changes process group is still removed on stop (Linux); no process outside the session is ever signalled; helper missing or not executable fails closed with a clear error.
