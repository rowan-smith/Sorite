// Version control in the workbench: provider-neutral badges, the
// repository that owns a path, and the status bar text. Only what a
// provider offers is shown; nothing here knows about Git.
import type { WireIgnoreExplanation, WireRepository, WireVcsBadge, WireVcsState } from "../bridge/protocol";

/** Letter and words for a change. */
export function changeMark(change: string): { letter: string; words: string } {
  switch (change) {
    case "modified":
      return { letter: "M", words: "Modified" };
    case "added":
      return { letter: "A", words: "Added" };
    case "deleted":
      return { letter: "D", words: "Deleted" };
    case "renamed":
      return { letter: "R", words: "Renamed" };
    case "copied":
      return { letter: "C", words: "Copied" };
    case "typechanged":
      return { letter: "T", words: "Type changed" };
    case "untracked":
      return { letter: "U", words: "Untracked" };
    case "ignored":
      return { letter: "I", words: "Ignored" };
    case "conflicted":
      return { letter: "!", words: "Conflicted" };
    default:
      return { letter: "?", words: change };
  }
}

/** Tooltip of an explorer badge. */
export function badgeTitle(badge: WireVcsBadge): string {
  const { words } = changeMark(badge.change);
  const states = badge.states.map((s) => s.label).join(", ");
  if (badge.inherited) return `Contains ${words.toLowerCase()} files`;
  return states ? `${words} (${states})` : words;
}

/** The repository that owns a workspace-relative path: the deepest one
 * whose folder contains it (a repository enclosing the workspace has path
 * "" and contains everything). */
export function owningRepository(state: WireVcsState | null, path: string | null): WireRepository | null {
  if (!state) return null;
  let best: WireRepository | null = null;
  for (const repo of state.repositories) {
    if (!repo.workingTree) continue;
    const inside = repo.path === "" || path === repo.path || (path ?? "").startsWith(`${repo.path}/`);
    if (inside && (!best || repo.path.length >= best.path.length)) best = repo;
  }
  return best;
}

/** Status bar text and tooltip for a repository. */
export function repositorySummary(repo: WireRepository): { text: string; title: string } {
  const revision = repo.revision ?? repo.name;
  const kinds = repo.labels.map((l) => l.label);
  const where = `${repo.providerLabel} repository ${repo.name}${kinds.length ? ` (${kinds.join(", ")})` : ""}`;
  switch (repo.status.state) {
    case "loading":
      return { text: `⎇ ${revision} …`, title: `${where}: reading status` };
    case "ready": {
      const details = repo.status.details.map((d) => d.label).join(", ");
      const changes = `${repo.status.changes}${repo.status.truncated ? "+" : ""} changed`;
      return {
        text: `⎇ ${revision}${repo.status.changes ? ` · ${changes}` : ""}${repo.refreshing ? " …" : ""}`,
        title: `${where}: ${changes}${details ? `; ${details}` : ""}. Click to refresh.`,
      };
    }
    case "failed":
      return { text: `⎇ ${revision} ⚠`, title: `${where}: ${repo.status.message}. Click to try again.` };
    case "unavailable":
      return { text: `⎇ ${revision}`, title: `${where}: ${repo.status.reason}` };
  }
}

/** Whether the provider of the repository owning `path` can ignore it. */
export function canIgnore(state: WireVcsState | null, path: string): boolean {
  return owningRepository(state, path)?.capabilities.includes("ignore") ?? false;
}

/** One line explaining an ignore decision. */
export function explainIgnore(path: string, why: WireIgnoreExplanation | null): string {
  if (!why) return `${path} is not matched by any ignore rule.`;
  const rule = `“${why.pattern}” in ${why.source ?? why.display}${why.line ? ` line ${why.line}` : ""}`;
  const via = why.viaParent ? ` (it applies to the folder ${why.viaParent})` : "";
  if (why.negated) return `${path} is re-included by ${rule}${via}.`;
  if (why.tracked) return `${path} matches ${rule}${via}, but it is tracked, so it is not ignored.`;
  return `${path} is ignored by ${rule}${via}.`;
}
