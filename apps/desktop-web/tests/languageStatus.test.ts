import { describe, expect, it } from "vitest";
import { languageBadge, schemaBadge } from "../src/workbench/languageStatus";
import type { WireLanguageStatus, WireSchemaStatus, WireService } from "../src/bridge/protocol";

const status = (service: WireService): WireLanguageStatus => ({ language: "rust", parsed: true, syntaxTooLarge: false, service, schema: null });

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

describe("schema badge", () => {
  const withSchema = (schema: WireSchemaStatus | null): WireLanguageStatus => ({ ...status({ state: "noServer" }), schema });
  const base = { name: "Cargo manifest", provenance: "built in for `Cargo.toml`", problem: null, downloadable: null, downloading: false };
  it("names the schema and why it applies", () => {
    expect(schemaBadge(withSchema(null))).toBeNull();
    expect(schemaBadge(withSchema(base))).toMatchObject({ text: "Schema: Cargo manifest", download: false, problem: false });
    expect(schemaBadge(withSchema(base))?.title).toContain("built in for");
  });
  it("offers a download only for a remote schema that is not downloaded", () => {
    const remote = { ...base, name: "https://h.test/s.json", problem: "not downloaded", downloadable: "https://h.test/s.json", provenance: "referenced by the file" };
    expect(schemaBadge(withSchema(remote))).toMatchObject({ text: "Schema: download", download: true, problem: false });
    expect(schemaBadge(withSchema({ ...remote, downloading: true }))?.text).toBe("Schema: downloading…");
    const outside = { ...base, problem: "/x.json is outside the workspace folders" };
    expect(schemaBadge(withSchema(outside))).toMatchObject({ text: "Schema: unavailable", download: false, problem: true });
  });
});
