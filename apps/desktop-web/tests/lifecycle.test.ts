import { describe, expect, it } from "vitest";
import { liveViewLimit, type ParkableEditor, ViewLru } from "../src/editor/lifecycle";

function editor(name: string, log: string[], opts: { visible?: boolean; pinned?: boolean } = {}) {
  const e = {
    shown: opts.visible ?? false,
    isLive: true,
    visible: () => e.shown,
    live: () => e.isLive,
    park: () => {
      if (opts.pinned) return false;
      e.isLive = false;
      log.push(name);
      return true;
    },
  };
  return e satisfies ParkableEditor;
}

describe("ViewLru", () => {
  it("parks the least recently used hidden views beyond the limit", () => {
    const log: string[] = [];
    const lru = new ViewLru(2);
    const [a, b, c] = [editor("a", log), editor("b", log), editor("c", log)];
    lru.add(a);
    lru.add(b);
    lru.touch(a);
    lru.add(c);
    expect(log).toEqual(["b"]);
    expect(lru.liveCount()).toBe(2);
  });

  it("never parks a shown editor or a pinned one", () => {
    const log: string[] = [];
    const lru = new ViewLru(1);
    const shown = editor("shown", log, { visible: true });
    const pinned = editor("pinned", log, { pinned: true });
    lru.add(shown);
    lru.add(pinned);
    const other = editor("other", log);
    lru.add(other);
    expect(log).toEqual(["other"]);
    expect(shown.live() && pinned.live()).toBe(true);
  });

  it("forgets removed editors", () => {
    const log: string[] = [];
    const lru = new ViewLru(1);
    const a = editor("a", log);
    const remove = lru.add(a);
    remove();
    lru.add(editor("b", log));
    expect(log).toEqual([]);
  });

  it("reads the limit from diag switches", () => {
    expect(liveViewLimit([])).toBe(4);
    expect(liveViewLimit(["views-all"])).toBe(Number.POSITIVE_INFINITY);
    expect(liveViewLimit(["no-blink", "views-1"])).toBe(1);
    expect(liveViewLimit(["views-0"])).toBe(1);
  });
});
