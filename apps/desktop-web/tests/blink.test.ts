import { describe, expect, it } from "vitest";
import { BLINK_IDLE_MS, blinkIdleMs } from "../src/editor/blink";

describe("blinkIdleMs", () => {
  it("defaults to GTK's blink timeout", () => {
    expect(blinkIdleMs([])).toBe(BLINK_IDLE_MS);
    expect(BLINK_IDLE_MS).toBe(10_000);
  });
  it("takes a diagnostic override, 0 meaning blink forever", () => {
    expect(blinkIdleMs(["no-gutter", "blink-idle-2500"])).toBe(2500);
    expect(blinkIdleMs(["blink-idle-0"])).toBe(0);
  });
});
