import { describe, expect, it } from "vitest";
import type { WireOperationRun, WireOperationSpec, WirePlan } from "../src/bridge/protocol";
import { formatPlan, groupOperations, initialArgs, missingRequired, moveItem, planItems, planNotes, requestArgs, runSummary } from "../src/workbench/vcsOpsModel";

const impact = { network: false, destructive: false, rewritesHistory: false, runsRepositoryCode: false, changesWorkingTree: false, readOnly: false };

const commit: WireOperationSpec = {
  id: "x.commit",
  label: "Commit",
  group: { id: "x.main", label: "Main" },
  impact,
  params: [
    { id: "message", label: "Message", kind: { kind: "multiline" }, required: true, default: null, dependsOn: [] },
    { id: "amend", label: "Amend", kind: { kind: "flag" }, required: false, default: null, dependsOn: [] },
    { id: "switch", label: "Switch", kind: { kind: "flag" }, required: false, default: "true", dependsOn: [] },
    { id: "start", label: "Start", kind: { kind: "choice", source: "x.revs", custom: true }, required: false, default: "HEAD", dependsOn: [] },
  ],
};
const fetch: WireOperationSpec = { ...commit, id: "x.fetch", label: "Fetch", group: { id: "x.remote", label: "Remote" }, params: [] };

describe("version control operations", () => {
  it("groups and filters operations in the provider's order", () => {
    expect(groupOperations([commit, fetch]).map((g) => g.label)).toEqual(["Main", "Remote"]);
    expect(groupOperations([commit, fetch], "fet").map((g) => g.operations.map((o) => o.id))).toEqual([["x.fetch"]]);
    expect(groupOperations([commit, fetch], "remote")[0]!.operations).toHaveLength(1);
  });

  it("starts from defaults and sends only what was given", () => {
    const args = initialArgs(commit);
    expect(args).toEqual({ amend: "false", switch: "true", start: "HEAD" });
    expect(missingRequired(commit, args)).toEqual(["Message"]);
    expect(requestArgs(commit, { ...args, message: "  line one\n\nbody\n" })).toEqual({ message: "  line one\n\nbody\n", switch: "true", start: "HEAD" });
    expect(requestArgs(commit, { ...args, switch: "false", start: " " })).toEqual({ switch: "false" });
  });

  it("turns plan items into lines and moves them", () => {
    const items = planItems(
      [
        { value: "aaaaaaa", label: "aaaaaaa one" },
        { value: "bbbbbbb", label: "bbbbbbb two" },
      ],
      ["pick", "drop"],
    );
    expect(formatPlan(items)).toBe("pick aaaaaaa\npick bbbbbbb");
    const moved = moveItem(items, 1, -1);
    moved[0] = { ...moved[0]!, action: "reword", message: "New\nmessage " };
    expect(formatPlan(moved)).toBe("reword bbbbbbb New message\npick aaaaaaa");
    expect(moveItem(items, 0, -1)).toBe(items);
  });

  it("explains a plan, most serious first", () => {
    const plan: WirePlan = {
      id: "1",
      target: { provider: "x", path: "", repository: true },
      operation: "x.push",
      label: "Push",
      summary: "Push main",
      commands: ["x push"],
      affected: [],
      impact: { ...impact, network: true, runsRepositoryCode: true },
      repositoryCode: ["Hooks may run"],
      warnings: ["Never forces"],
      needsConfirmation: true,
      needsPermission: "restricted",
    };
    expect(planNotes(plan).map((n) => [n.level, n.text])).toEqual([
      ["danger", "restricted"],
      ["warn", "Contacts a remote."],
      ["warn", "Never forces"],
      ["info", "Hooks may run"],
      ["info", "You will be asked to confirm before it runs."],
    ]);
  });

  it("summarises runs", () => {
    const run = (state: WireOperationRun["state"]): WireOperationRun => ({ id: "1", target: { provider: "x", path: "", repository: true }, label: "Fetch", summary: "", state });
    expect(runSummary(run({ state: "running", progress: null }))).toBe("Fetch…");
    expect(runSummary(run({ state: "running", progress: "Receiving 50%" }))).toBe("Fetch: Receiving 50%");
    expect(runSummary(run({ state: "done", message: "", output: [], items: [], interrupted: null, conflicts: [] }))).toBe("Fetch: done");
    expect(runSummary(run({ state: "failed", message: "rejected" }))).toBe("rejected");
    expect(runSummary(run({ state: "cancelled" }))).toBe("Fetch: cancelled");
  });
});
