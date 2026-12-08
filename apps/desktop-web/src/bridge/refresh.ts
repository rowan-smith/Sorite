// Leading-edge refresh with in-flight coalescing (Phase 2.5H, H02).
//
// A "something changed, ask again" notification runs its fetch at once
// when none is running. Notifications that arrive while a fetch is in
// flight collapse into exactly one follow-up fetch, started when the
// current one settles. So there is no fixed delay, at most one fetch is
// in flight and at most one is queued (bounded under any burst), and the
// last notification is always followed by a fetch that started after it
// (no starvation, no lost update). Answers that belong to an older
// revision are still rejected by the caller, as before.

export interface Refresher {
  /** Ask for a fetch (now, or once the running one settles). */
  request(): void;
  /** Stop: pending and future requests do nothing. */
  dispose(): void;
  /** Whether a fetch is running (tests). */
  readonly running: boolean;
}

export function refresher(fetch: () => Promise<unknown>): Refresher {
  let running = false;
  let again = false;
  let disposed = false;
  const run = () => {
    running = true;
    again = false;
    let done: Promise<unknown>;
    try {
      done = fetch();
    } catch (e) {
      done = Promise.reject(e);
    }
    void done
      .catch(() => undefined)
      .finally(() => {
        running = false;
        if (again && !disposed) run();
      });
  };
  return {
    request() {
      if (disposed) return;
      if (running) again = true;
      else run();
    },
    dispose() {
      disposed = true;
      again = false;
    },
    get running() {
      return running;
    },
  };
}
