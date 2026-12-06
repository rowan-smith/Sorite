# 007 — Process and PTY lifecycle (P0/P1)

Observed ide-terminal/src/lib.rs:233–373 spawns PTY child outside ide-process supervisor; :471–485 kills via ChildKiller and drops PTY. ide-core/terminals.rs clears handles on revoke. Docs admit background jobs may outlive terminal. ide-process/platform.rs documents Unix group/session escape and Windows race between spawn and job assignment. Review real guarantees.

- Unify ownership/accounting of terminal root and descendants with shared process lifecycle where PTY platform permits; do not pretend a shell kill or hangup guarantees tree termination. Ensure close/revoke/switch/shutdown stop owned jobs, reap roots and avoid stranded reader/writer/wait threads. Keep PTY semantics and bounded input/output; no UI-thread blocking kill/wait.
- On Windows investigate suspended spawn/job assignment or supported equivalent; on Unix validate group ownership and waitid error paths, never signal a potentially reused group ID. Handle process start/adopt/thread-spawn failure by cleaning up already-created resources. Explicitly document limits for daemonized/breakaway processes and avoid claiming malicious-code sandboxing.
- Audit LSP/DAP/task environment inheritance and secret filtering (names and explicit overrides); terminal shell environment is a distinct user-authorized surface, document behavior. Audit resource monitor accounting (Phase 3 UI not required).
- Verify cancellation and completion are exactly once and late events can't revive old owner generations.

Acceptance: shell with child/grandchild and background job, revoke/close/switch, normal exit, noisy process, stdin blockage, partial startup failure, repeated create/drop, unrelated process remains alive; run platform-specific real/fake tests as available. Report limitations and fail closed where a claimed security boundary cannot be met.
