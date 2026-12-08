import { describe, expect, it } from "vitest";
import { languageBadge } from "../src/workbench/languageStatus";
import type { WireLanguageStatus, WireService } from "../src/bridge/protocol";

const status = (service: WireService): WireLanguageStatus => ({ language: "rust", parsed: true, syntaxTooLarge: false, service });

describe("language status badge", () => {
  it("is hidden without a server", () => {
    expect(languageBadge(status({ state: "noServer" }))).toBeNull();
    expect(languageBadge(status({ state: "outside" }))).toBeNull();
  });
  it("shows lazy and idle servers as normal states", () => {
    expect(languageBadge(status({ state: "stopped", server: "rust-analyzer" }))).toMatchObject({ text: "rust-analyzer: idle", problem: false });
    expect(languageBadge(status({ state: "running", server: "rust-analyzer" }))).toMatchObject({ text: "rust-analyzer: running", problem: false });
    expect(languageBadge(status({ state: "restricted", server: "pyright" }))?.title).toContain("Trust this folder");
  });
  it("flags failures with the message", () => {
    expect(languageBadge(status({ state: "failed", server: "csharp-ls", message: "not found" }))).toEqual({ text: "csharp-ls: failed", title: "not found", problem: true });
    expect(languageBadge(status({ state: "crashed", server: "x", message: "boom" }))?.problem).toBe(true);
  });
});
