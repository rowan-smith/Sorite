// Inspection actions for a problem (Problems panel menu). Rules are named
// `source/code`, `code` or `source`, as the core matches them.
import type { WireInspectionAction, WireProblem } from "../bridge/generated/contract";

/** The most specific rule name of a problem (null: nothing to name it by). */
export function ruleOf(p: Pick<WireProblem, "source" | "code">): string | null {
  if (p.source && p.code) return `${p.source}/${p.code}`;
  return p.code ?? p.source ?? null;
}

/** The folder of a workspace-relative path as a glob ("**" at the top). */
function folderGlob(path: string): string {
  const slash = path.lastIndexOf("/");
  return slash < 0 ? "*" : `${path.slice(0, slash)}/**`;
}

export interface InspectionChoice {
  label: string;
  action: WireInspectionAction;
}

/** What the menu offers for a problem in `path`. */
export function inspectionChoices(p: Pick<WireProblem, "source" | "code">, path: string): InspectionChoice[] {
  const rule = ruleOf(p);
  if (!rule) return [];
  const level = (label: string, value: "error" | "warning" | "info" | "hint" | "off" | null): InspectionChoice => ({
    label,
    action: { kind: "level", rule, level: value },
  });
  return [
    { label: `Suppress “${rule}” in This File`, action: { kind: "suppress", rule, path } },
    { label: `Suppress “${rule}” in This Folder`, action: { kind: "suppress", rule, path: folderGlob(path) } },
    level(`Turn Off “${rule}”`, "off"),
    level("Show as Error", "error"),
    level("Show as Warning", "warning"),
    level("Show as Info", "info"),
    level("Show as Hint", "hint"),
    level("Use the Server's Severity", null),
  ];
}
