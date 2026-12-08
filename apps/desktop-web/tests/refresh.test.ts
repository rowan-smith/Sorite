import { describe, expect, it } from "vitest";
import { refresher } from "../src/bridge/refresh";

function deferred() {
  let resolve!: () => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<void>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("refresher", () => {
  it("fetches at once when idle (leading edge)", () => {
    let calls = 0;
    const r = refresher(async () => void calls++);
    r.request();
    expect(calls).toBe(1);
  });

  it("collapses a burst into one follow-up fetch", async () => {
    const pending: ReturnType<typeof deferred>[] = [];
    const r = refresher(() => {
      const d = deferred();
      pending.push(d);
      return d.promise;
    });
    r.request();
    for (let i = 0; i < 50; i++) r.request();
    expect(pending.length).toBe(1);
    pending[0]!.resolve();
    await flush();
    expect(pending.length).toBe(2);
    pending[1]!.resolve();
    await flush();
    expect(pending.length).toBe(2);
    expect(r.running).toBe(false);
  });

  it("never starves: a request during every fetch keeps fetching", async () => {
    const pending: ReturnType<typeof deferred>[] = [];
    const r = refresher(() => {
      const d = deferred();
      pending.push(d);
      return d.promise;
    });
    r.request();
    for (let i = 0; i < 5; i++) {
      r.request();
      pending[i]!.resolve();
      await flush();
      expect(pending.length).toBe(i + 2);
    }
  });

  it("keeps going after a failed or throwing fetch", async () => {
    let calls = 0;
    const r = refresher(() => {
      calls++;
      if (calls === 1) throw new Error("sync");
      return Promise.reject(new Error("async"));
    });
    r.request();
    await flush();
    r.request();
    await flush();
    r.request();
    expect(calls).toBe(3);
  });

  it("does nothing once disposed", async () => {
    const pending: ReturnType<typeof deferred>[] = [];
    const r = refresher(() => {
      const d = deferred();
      pending.push(d);
      return d.promise;
    });
    r.request();
    r.request();
    r.dispose();
    pending[0]!.resolve();
    await flush();
    r.request();
    expect(pending.length).toBe(1);
  });
});
