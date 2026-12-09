// Version control operations (Phase 3 task 008), page side: grouping the
// operations a provider offers, the arguments of a form, an interactive
// rebase plan as items, and the notes a reviewed plan shows. The core
// decides what is risky; nothing here does.
import type { WireOperationSpec, WireOperationRun, WireParam, WirePlan } from "../bridge/protocol";

export interface OperationGroup {
  id: string;
  label: string;
  operations: WireOperationSpec[];
}

/** Operations by group, in the provider's order, filtered by `query`. */
export function groupOperations(operations: WireOperationSpec[], query = ""): OperationGroup[] {
  const q = query.trim().toLowerCase();
  const groups: OperationGroup[] = [];
  for (const op of operations) {
    if (q && !op.label.toLowerCase().includes(q) && !op.group.label.toLowerCase().includes(q)) continue;
    let group = groups.find((g) => g.id === op.group.id);
    if (!group) {
      group = { id: op.group.id, label: op.group.label, operations: [] };
      groups.push(group);
    }
    group.operations.push(op);
  }
  return groups;
}

/** A form's starting values: each parameter's default. */
export function initialArgs(op: WireOperationSpec): Record<string, string> {
  const args: Record<string, string> = {};
  for (const p of op.params) {
    if (p.default !== null) args[p.id] = p.default;
    else if (p.kind.kind === "flag") args[p.id] = "false";
  }
  return args;
}

/** Labels of required parameters without a value. */
export function missingRequired(op: WireOperationSpec, args: Record<string, string>): string[] {
  return op.params.filter((p) => p.required && !(args[p.id] ?? "").trim()).map((p) => p.label);
}

/** Arguments to send: blank values and unchanged off flags are left out. */
export function requestArgs(op: WireOperationSpec, args: Record<string, string>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const p of op.params) {
    const v = args[p.id];
    if (v === undefined) continue;
    if (p.kind.kind === "flag") {
      if (v === "true" || p.default === "true") out[p.id] = v;
      continue;
    }
    if (v.trim()) out[p.id] = p.kind.kind === "multiline" ? v : v.trim();
  }
  return out;
}

/** Parameters whose values come from the provider and depend on `changed`. */
export function dependents(op: WireOperationSpec, changed: string): WireParam[] {
  return op.params.filter((p) => p.dependsOn.includes(changed));
}

export interface PlanItem {
  action: string;
  value: string;
  label: string;
  /** A new message (reword). */
  message: string;
}

/** Items of a plan parameter, each starting with the first action. */
export function planItems(choices: { value: string; label: string }[], actions: string[]): PlanItem[] {
  return choices.map((c) => ({ action: actions[0] ?? "", value: c.value, label: c.label, message: "" }));
}

/** The value of a plan parameter: `action value [message]` per line. */
export function formatPlan(items: PlanItem[]): string {
  return items
    .map((i) => {
      const message = i.message.replace(/\s+/g, " ").trim();
      return message ? `${i.action} ${i.value} ${message}` : `${i.action} ${i.value}`;
    })
    .join("\n");
}

/** Move item `from` up (-1) or down (+1). */
export function moveItem(items: PlanItem[], from: number, by: -1 | 1): PlanItem[] {
  const to = from + by;
  if (to < 0 || to >= items.length) return items;
  const next = items.slice();
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item!);
  return next;
}

/** What a reviewed plan will do, as short notes, most serious first. */
export function planNotes(plan: WirePlan): { text: string; level: "danger" | "warn" | "info" }[] {
  const notes: { text: string; level: "danger" | "warn" | "info" }[] = [];
  if (plan.needsPermission) notes.push({ text: plan.needsPermission, level: "danger" });
  if (plan.impact.destructive) notes.push({ text: "Deletes something that cannot be recovered from the repository alone.", level: "danger" });
  if (plan.impact.rewritesHistory) notes.push({ text: "Rewrites commits.", level: "warn" });
  if (plan.impact.network) notes.push({ text: "Contacts a remote.", level: "warn" });
  for (const w of plan.warnings) notes.push({ text: w, level: "warn" });
  for (const c of plan.repositoryCode) notes.push({ text: c, level: "info" });
  if (plan.impact.changesWorkingTree) notes.push({ text: "Changes files in the working tree; unsaved editors must be saved first.", level: "info" });
  if (plan.needsConfirmation) notes.push({ text: "You will be asked to confirm before it runs.", level: "info" });
  return notes;
}

/** One line for a run. */
export function runSummary(run: WireOperationRun): string {
  switch (run.state.state) {
    case "running":
      return run.state.progress ? `${run.label}: ${run.state.progress}` : `${run.label}…`;
    case "done":
      return run.state.message || `${run.label}: done`;
    case "failed":
      return run.state.message;
    case "cancelled":
      return `${run.label}: cancelled`;
  }
}
