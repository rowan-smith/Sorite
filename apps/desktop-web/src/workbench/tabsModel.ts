// Editor tab order: pinned tabs first, drag-and-drop reordering and the
// recently closed list. Pure helpers; the documents themselves stay in the
// core, so a reopened tab is the file opened again, never a stale copy.

/** At most this many closed editors can be reopened. */
export const MAX_CLOSED = 20;

/** Pinned tabs first, each group in its own order. */
export function orderTabs<T extends { doc: string }>(tabs: readonly T[], pinned: ReadonlySet<string>): T[] {
  return [...tabs.filter((t) => pinned.has(t.doc)), ...tabs.filter((t) => !pinned.has(t.doc))];
}

/** Move the tab `doc` to where `target` is (before it when moving left,
 * after it when moving right). A tab never crosses the pinned boundary. */
export function moveTab<T extends { doc: string }>(tabs: readonly T[], pinned: ReadonlySet<string>, doc: string, target: string): T[] {
  const ordered = orderTabs(tabs, pinned);
  const from = ordered.findIndex((t) => t.doc === doc);
  const to = ordered.findIndex((t) => t.doc === target);
  if (from < 0 || to < 0 || from === to || pinned.has(doc) !== pinned.has(target)) return ordered;
  const next = [...ordered];
  const [moved] = next.splice(from, 1);
  if (moved) next.splice(to, 0, moved);
  return next;
}

/** Remember a closed file (most recent last, no duplicates, bounded). */
export function rememberClosed(closed: readonly string[], path: string): string[] {
  return [...closed.filter((p) => p !== path), path].slice(-MAX_CLOSED);
}

/** The file to reopen and the list without it, skipping files open now. */
export function takeClosed(closed: readonly string[], open: ReadonlySet<string>): [string | null, string[]] {
  const rest = [...closed];
  while (rest.length > 0) {
    const path = rest.pop() as string;
    if (!open.has(path)) return [path, rest];
  }
  return [null, rest];
}
