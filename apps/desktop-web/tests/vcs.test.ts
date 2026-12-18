import { describe, expect, it } from "vitest";
import type { WireRepository, WireVcsState } from "../src/bridge/protocol";
import { badgeTitle, canIgnore, changeMark, explainIgnore, owningRepository, repositorySummary } from "../src/workbench/vcs";

const repo = (over: Partial<WireRepository>): WireRepository => ({
  id: "git-1",
  provider: "git",
  providerLabel: "Git",
  name: "ws",
  path: "",
  labels: [],
  revision: "main",
  readOnly: false,
  initialised: true,
  workingTree: true,
  capabilities: ["status", "ignore"],
  providerCapabilities: [{ id: "git.index", label: "Staging area" }],
  status: { state: "ready", changes: 2, truncated: false, details: [] },
  refreshing: false,
  ...over,
});

const state = (...repositories: WireRepository[]): WireVcsState => ({ discovering: false, providers: [], refused: [], repositories });

describe("version control in the workbench", () => {
  it("finds the deepest repository across providers", () => {
    const outer = repo({});
    const depot = repo({ id: "s-1", provider: "synthetic", providerLabel: "Synthetic", name: "depot", path: "depot", capabilities: ["status"], providerCapabilities: [] });
    const bare = repo({ id: "git-2", name: "archive.git", path: "depot/archive.git", workingTree: false });
    const s = state(outer, depot, bare);
    expect(owningRepository(s, "src/a.rs")?.id).toBe("git-1");
    expect(owningRepository(s, "depot/asset.bin")?.id).toBe("s-1");
    expect(owningRepository(s, "depot")?.id).toBe("s-1");
    expect(owningRepository(s, "depotx/a")?.id).toBe("git-1");
    // A repository without a working tree owns no files.
    expect(owningRepository(s, "depot/archive.git/HEAD")?.id).toBe("s-1");
    // Only a provider with ignore rules offers to ignore.
    expect(canIgnore(s, "src/a.rs")).toBe(true);
    expect(canIgnore(s, "depot/asset.bin")).toBe(false);
    expect(owningRepository(null, "a")).toBeNull();
  });

  it("summarises status for the status bar and badges", () => {
    expect(repositorySummary(repo({})).text).toBe("⎇ main · 2 changed");
    expect(repositorySummary(repo({ status: { state: "failed", message: "Git was not found on PATH" } })).title).toContain("Git was not found");
    expect(repositorySummary(repo({ status: { state: "loading" } })).text).toBe("⎇ main …");
    expect(changeMark("conflicted").letter).toBe("!");
    expect(badgeTitle({ change: "modified", inherited: false, provider: "git", states: [{ id: "git.staged", label: "Staged" }] })).toBe("Modified (Staged)");
    expect(badgeTitle({ change: "added", inherited: true, provider: "git", states: [] })).toBe("Contains added files");
  });

  it("explains ignore decisions in one line", () => {
    expect(explainIgnore("a.log", null)).toBe("a.log is not matched by any ignore rule.");
    const why = { source: ".gitignore", display: "/ws/.gitignore", line: 2, pattern: "*.log", negated: false, viaParent: null, tracked: false };
    expect(explainIgnore("a.log", why)).toBe("a.log is ignored by “*.log” in .gitignore line 2.");
    expect(explainIgnore("a.log", { ...why, tracked: true })).toContain("tracked, so it is not ignored");
    expect(explainIgnore("keep.log", { ...why, pattern: "!keep.log", negated: true })).toContain("re-included");
    expect(explainIgnore("build/x", { ...why, pattern: "build/", source: null, display: "/home/u/.config/git/ignore", viaParent: "build" })).toBe(
      "build/x is ignored by “build/” in /home/u/.config/git/ignore line 2 (it applies to the folder build).",
    );
  });
});
