// Multi-root workspaces in the workbench: which folder a wire path belongs
// to, the explorer's title, and the menu of a folder row. The core decides
// ownership and permissions; this only names them. With one folder, wire
// paths are relative to it; with several, the first segment is the
// folder's label (see session-host roots.rs).
import type { RootInfo, WorkspaceInfo } from "../bridge/protocol";
import type { MenuItem } from "./ContextMenu";

export function isMultiRoot(workspace: WorkspaceInfo | null): boolean {
  return (workspace?.roots.length ?? 0) > 1;
}

/** The folder a wire path belongs to (null with one folder or no match). */
export function rootOfPath(workspace: WorkspaceInfo | null, path: string): RootInfo | null {
  if (!workspace || !isMultiRoot(workspace)) return null;
  const label = path.split("/", 1)[0];
  return workspace.roots.find((r) => r.label === label) ?? null;
}

/** Whether an explorer row is a folder of the workspace itself. */
export function isRootRow(workspace: WorkspaceInfo | null, path: string): boolean {
  return !path.includes("/") && rootOfPath(workspace, path) !== null;
}

/** The explorer's heading: the saved workspace's name, or the folder's. */
export function workspaceTitle(workspace: WorkspaceInfo): string {
  if (workspace.definition) return workspace.definition.replace(/\.sorite-workspace$/, "");
  if (isMultiRoot(workspace)) return `${workspace.name} + ${workspace.roots.length - 1}`;
  return workspace.name;
}

export interface RootActions {
  remove(root: RootInfo): void;
  move(root: RootInfo, index: number): void;
  setPermission(root: RootInfo, permission: "trust" | "sharing", granted: boolean): void;
}

/** Menu items of a folder row: its own trust and sharing, order and removal. */
export function rootMenu(workspace: WorkspaceInfo, root: RootInfo, actions: RootActions): MenuItem[] {
  const index = workspace.roots.findIndex((r) => r.id === root.id);
  return [
    root.trusted
      ? { label: `Restrict ${root.label}`, run: () => actions.setPermission(root, "trust", false) }
      : { label: `Trust ${root.label}…`, run: () => actions.setPermission(root, "trust", true) },
    root.sharing
      ? { label: "Turn Off Sharing", run: () => actions.setPermission(root, "sharing", false) }
      : { label: "Allow Sharing…", run: () => actions.setPermission(root, "sharing", true) },
    { label: "Move Up", run: () => actions.move(root, index - 1), disabled: index <= 0 },
    { label: "Move Down", run: () => actions.move(root, index + 1), disabled: index >= workspace.roots.length - 1 },
    { label: "Remove Folder from Workspace", run: () => actions.remove(root) },
  ];
}

/** A short state shown next to a folder row's name ("" when trusted and sharing). */
export function rootBadge(root: RootInfo): string {
  const parts = [root.trusted ? "" : "restricted", root.sharing ? "" : "sharing off"].filter(Boolean);
  return parts.join(", ");
}
