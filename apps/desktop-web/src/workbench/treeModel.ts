// Declarative tree views (PF-010): pure functions over a page of rows the
// core already bounded and cleaned. Keyboard navigation follows the WAI-ARIA
// tree pattern; every string a contributor sent is text, never markup.
import type { WireCell, WireTreePage, WireTreeRow } from "../bridge/generated/contract";

/** A row as drawn: its path of ids, depth (1-based) and place among its
 * siblings, for `aria-level`, `aria-setsize` and `aria-posinset`. */
export interface VisibleRow {
  key: string;
  row: WireTreeRow;
  level: number;
  setSize: number;
  posInSet: number;
  parent: string | null;
  expandable: boolean;
}

/** Rows on screen: children only under expanded rows. */
export function visibleRows(rows: readonly WireTreeRow[], expanded: ReadonlySet<string>): VisibleRow[] {
  const out: VisibleRow[] = [];
  const walk = (list: readonly WireTreeRow[], level: number, parent: string | null) => {
    list.forEach((row, i) => {
      const key = parent === null ? row.id : `${parent}/${row.id}`;
      const expandable = row.children.length > 0;
      out.push({ key, row, level, setSize: list.length, posInSet: i + 1, parent, expandable });
      if (expandable && expanded.has(key)) walk(row.children, level + 1, key);
    });
  };
  walk(rows, 1, null);
  return out;
}

export function cellText(cell: WireCell): string {
  switch (cell.kind) {
    case "number":
      return Number.isFinite(cell.value) ? String(cell.value) : "";
    case "timestamp":
      return new Date(cell.value).toISOString();
    case "icon":
      return "";
    default:
      return cell.value;
  }
}

/** The accessible name: the label and its cells' text. */
export function accessibleName(row: WireTreeRow): string {
  return [row.label, ...row.cells.map(cellText)].filter((t) => t !== "").join(", ");
}

export interface TreeKeyResult {
  focus?: string;
  expand?: string;
  collapse?: string;
  /** Run the row's first action. */
  activate?: string;
}

/** What a key does on the focused row (WAI-ARIA tree view pattern). */
export function treeKey(rows: readonly VisibleRow[], focused: string | null, key: string, expanded: ReadonlySet<string>): TreeKeyResult | null {
  const first = rows[0];
  const last = rows[rows.length - 1];
  if (!first || !last) return null;
  const at = Math.max(
    0,
    rows.findIndex((r) => r.key === focused),
  );
  const row = rows[at] ?? first;
  const keyAt = (i: number) => rows[Math.min(Math.max(i, 0), rows.length - 1)]?.key ?? row.key;
  switch (key) {
    case "ArrowDown":
      return { focus: keyAt(at + 1) };
    case "ArrowUp":
      return { focus: keyAt(at - 1) };
    case "Home":
      return { focus: first.key };
    case "End":
      return { focus: last.key };
    case "ArrowRight":
      if (!row.expandable) return null;
      if (!expanded.has(row.key)) return { expand: row.key };
      return { focus: keyAt(at + 1) };
    case "ArrowLeft":
      if (row.expandable && expanded.has(row.key)) return { collapse: row.key };
      return row.parent ? { focus: row.parent } : null;
    case "Enter":
      return row.row.actions.length > 0 ? { activate: row.key } : null;
    default:
      return null;
  }
}

/** A line saying the page was cut to fit, or `null`. */
export function truncationNote(page: WireTreePage): string | null {
  return page.truncated ? "Some of this view's data was cut or cleaned to fit Sorite's limits." : null;
}
