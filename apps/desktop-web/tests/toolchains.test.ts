import { describe, expect, it } from "vitest";
import type { WireCatalogueTool, WireManaged, WireManagedJob } from "../src/bridge/protocol";
import { installedOf, jobText, offerFor, runningJobs } from "../src/workbench/toolchainsModel";

const tool = (over: Partial<WireCatalogueTool>): WireCatalogueTool => ({
  tool: "node",
  ecosystem: "javascript",
  class: "download",
  versions: ["26.15.0"],
  licence: "MIT",
  source: "nodejs",
  guide: null,
  ...over,
});

const managed = (over: Partial<WireManaged> = {}): WireManaged => ({
  root: "/c/toolchains",
  installed: [],
  jobs: [],
  enabledSources: [],
  rememberedSources: [],
  catalogue: [],
  ...over,
});

const job = (over: Partial<WireManagedJob>): WireManagedJob => ({
  id: 1n,
  action: "install",
  tool: "node",
  version: "26.15.0",
  stage: null,
  bytes: 0n,
  total: 0n,
  done: false,
  message: null,
  failed: false,
  ...over,
});

describe("toolchains view model", () => {
  it("offers installs only from enabled sources", () => {
    expect(offerFor(tool({}), managed())).toEqual({ kind: "sourceOff", source: "nodejs" });
    expect(offerFor(tool({}), managed({ enabledSources: ["nodejs"] }))).toEqual({ kind: "install", version: "26.15.0" });
  });

  it("guides to vendor installers and never offers discover-only tools", () => {
    expect(offerFor(tool({ class: "guided", guide: "https://rustup.rs/", source: null, versions: [] }), managed())).toEqual({
      kind: "guided",
      url: "https://rustup.rs/",
    });
    expect(offerFor(tool({ class: "discover-only", source: null, versions: [] }), managed({ enabledSources: ["nodejs"] }))).toEqual({
      kind: "discoverOnly",
    });
  });

  it("describes jobs in words", () => {
    expect(jobText(job({ stage: "downloading", bytes: 12_000_000n, total: 63_900_000n }))).toBe(
      "install node 26.15.0: downloading 12.0 MB of 63.9 MB",
    );
    expect(jobText(job({ stage: "unpacking" }))).toBe("install node 26.15.0: unpacking…");
    expect(jobText(job({ done: true, failed: true, message: "offline: no route" }))).toBe(
      "install node 26.15.0 failed: offline: no route",
    );
    expect(runningJobs(managed({ jobs: [job({}), job({ id: 2n, done: true })] }))).toHaveLength(1);
  });

  it("finds installations per tool", () => {
    const m = managed({
      installed: [
        {
          tool: "node",
          version: "26.15.0",
          arch: "26.15.0-x86_64-gnu",
          folder: "/c/toolchains/node/26.15.0-x86_64-gnu",
          source: "nodejs",
          url: "https://nodejs.org/x",
          sha256: "a",
          licence: "MIT",
          verification: "pinned",
          installedAt: 1n,
          files: 10n,
          bytes: 100n,
        },
      ],
    });
    expect(installedOf("node", m)).toHaveLength(1);
    expect(installedOf("dotnet-sdk", m)).toHaveLength(0);
  });
});
