import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type {
  WireCatalogueTool,
  WireInstallation,
  WireManaged,
  WireManagedJob,
  WireProjectToolchains,
  WireRequirement,
} from "../src/bridge/protocol";
import { ProblemsView } from "../src/workbench/Problems";
import { ProjectSection } from "../src/workbench/Toolchains";
import {
  byEcosystem,
  installedOf,
  jobText,
  offerFor,
  requirementStatus,
  runningJobs,
  toolProblems,
} from "../src/workbench/toolchainsModel";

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

const req = (over: Partial<WireRequirement>): WireRequirement => ({
  tool: "node",
  role: "project",
  file: "app/.nvmrc",
  line: 1,
  text: "22",
  wanted: "22",
  outcome: "chosen",
  chosen: { executable: "/n/22/bin/node", version: "22.4.0", origin: "nvm" },
  explanation: "node 22.4.0 from nvm, because it is the newest that fits.",
  problems: [],
  candidates: [
    { executable: "/n/22/bin/node", version: "22.4.0", origin: "nvm" },
    { executable: "/usr/bin/node", version: "22.1.0", origin: "PATH" },
  ],
  deciding: true,
  ...over,
});

const project = (requirements: WireRequirement[]): WireProjectToolchains => ({
  project: "js#app",
  language: "javascript",
  root: "app",
  requirements,
  fileProblems: [],
});

const installation = (over: Partial<WireInstallation>): WireInstallation => ({
  tool: "rustc",
  ecosystem: "rust",
  kind: "Compiler",
  version: "1.97.0",
  versionFrom: "reported by the tool",
  archs: ["x86_64"],
  root: "/r",
  executable: "/r/bin/rustc",
  origin: "rustup",
  health: "ok",
  healthDetail: null,
  shim: false,
  preferred: true,
  ...over,
});

describe("development environment view model", () => {
  it("states each requirement with the text notices and Problems share", () => {
    expect(requirementStatus(req({})).state).toBe("ok");
    const missing = requirementStatus(req({ outcome: "none", chosen: null, explanation: "Nothing fits." }));
    expect(missing).toEqual({ state: "missing", text: "node 22 was not found. Nothing fits." });
    expect(requirementStatus(req({ outcome: "ambiguous" })).state).toBe("ambiguous");
    expect(requirementStatus(req({ problems: ["built for arm64"] }))).toEqual({ state: "problem", text: "built for arm64" });
  });

  it("lists one problem per project and tool, deciding requirements only, bounded", () => {
    const none = req({ outcome: "none", chosen: null });
    const projects = [project([none, { ...none, deciding: false }, req({})])];
    const m = managed({ catalogue: [tool({})] });
    const issues = toolProblems(projects, m);
    expect(issues).toHaveLength(1);
    expect(issues[0]).toMatchObject({ project: "js#app", tool: "node", state: "missing", file: "app/.nvmrc", installable: true });
    expect(toolProblems(projects, null)[0]?.installable).toBe(false);
    expect(toolProblems([project(Array.from({ length: 5 }, () => none))], m, 3)).toHaveLength(3);
  });

  it("groups preferred and unhealthy installations by ecosystem", () => {
    const groups = byEcosystem([
      installation({}),
      installation({ preferred: false }),
      installation({ tool: "python3", ecosystem: "python", preferred: false, health: "broken" }),
    ]);
    expect(groups.map(([e, l]) => [e, l.length])).toEqual([
      ["python", 1],
      ["rust", 1],
    ]);
  });

  it("renders a project's requirements with labelled, keyboard-reachable controls", () => {
    const actions = { select() {}, install() {}, override() {}, environment() {} };
    const html = renderToStaticMarkup(
      createElement(ProjectSection, {
        project: project([req({}), req({ tool: "npm", outcome: "none", chosen: null, candidates: [] })]),
        managed: managed({ catalogue: [tool({ tool: "npm" })] }),
        env: { toolDirs: [{ tool: "node", dir: "/n/22/bin" }], path: ["/n/22/bin", "/usr/bin"], quick: false },
        actions,
      }),
    );
    expect(html).toContain('aria-label="Installation of node for this project"');
    expect(html).toContain("Automatic");
    expect(html).toContain("node 22.4.0 · nvm");
    expect(html).toContain("Install npm…");
    expect(html).toContain("Override…");
    expect(html).toContain('aria-expanded="true"');
    expect(html).toContain("PATH (2 folders)");
    // Every control is a native button or select (focusable by keyboard).
    expect(html).not.toMatch(/<div[^>]*onclick/i);
  });

  it("shows tool problems in the Problems view with their actions", () => {
    const issue = toolProblems([project([req({ outcome: "none", chosen: null, explanation: "Nothing fits." })])], null)[0]!;
    const html = renderToStaticMarkup(
      createElement(ProblemsView, {
        problems: null,
        trusted: true,
        tools: [issue],
        toolActions: () => [{ label: "Override…", run() {} }],
        reveal() {},
      }),
    );
    expect(html).toContain("Development environment");
    expect(html).toContain("node 22 was not found. Nothing fits.");
    expect(html).toContain("Override…");
  });
});
