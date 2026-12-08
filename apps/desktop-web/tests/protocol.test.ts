import { describe, expect, it } from "vitest";
import { isBridgeError } from "../src/bridge/protocol";

describe("bridge errors", () => {
  it("recognises structured errors from the host", () => {
    expect(isBridgeError({ kind: "staleSession" })).toBe(true);
    expect(isBridgeError({ kind: "invalid", detail: "x" })).toBe(true);
    expect(isBridgeError("boom")).toBe(false);
    expect(isBridgeError(null)).toBe(false);
  });
});
