// The explorer: the core's file tree, read one folder at a time when it is
// expanded (`list_folder`). Expansion is kept here by path; on
// `explorerChanged` (a folder was read, or files changed) every shown
// folder is asked again. Keyboard: Up/Down move, Right expands, Left
// collapses or goes to the parent, Enter opens, the menu key opens the
// context menu.
import { useCallback, useEffect, useRef, useState } from "react";
import type { FolderReply, WireEntry } from "../bridge/protocol";
import { countRender } from "../bridge/metering";
import { badgeTitle, changeMark } from "./vcs";

export interface ExplorerSource {
  listFolder(path: string): Promise<FolderReply>;
}

interface Row {
  entry: WireEntry;
  depth: number;
}

/** Rows to show: listed folders' entries, depth first, expanded ones open. */
export function visibleRows(folders: ReadonlyMap<string, FolderReply>, expanded: ReadonlySet<string>, dir = "", depth = 0, out: Row[] = []): Row[] {
  const reply = folders.get(dir);
  if (reply?.status !== "listed") return out;
  for (const entry of reply.entries) {
    out.push({ entry, depth });
    if (entry.folder && expanded.has(entry.path)) visibleRows(folders, expanded, entry.path, depth + 1, out);
  }
  return out;
}

/** Parent folder of a workspace-relative path ("" for the root). */
export function parentOf(path: string): string {
  const i = path.lastIndexOf("/");
  return i < 0 ? "" : path.slice(0, i);
}

export function Explorer({
  source,
  name,
  badge,
  tick,
  active,
  open,
  menu,
}: {
  source: ExplorerSource;
  /** The open folder's (or saved workspace's) name. */
  name: string;
  /** A short state shown after a top-level row (a workspace folder's trust). */
  badge?(path: string): string;
  /** Moves on `explorerChanged`. */
  tick: number;
  /** Path of the active document. */
  active: string | null;
  open(path: string): void;
  /** Context menu for an entry (null: the folder itself). */
  menu(event: React.MouseEvent | React.KeyboardEvent, entry: WireEntry | null): void;
}) {
  countRender("Explorer");
  const [folders, setFolders] = useState<ReadonlyMap<string, FolderReply>>(new Map());
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const expandedRef = useRef(expanded);
  expandedRef.current = expanded;
  const [focus, setFocus] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);

  const load = useCallback(
    (path: string) => {
      void source.listFolder(path).then(
        (reply) => setFolders((f) => new Map(f).set(path, reply)),
        // Gone (renamed or deleted): forget it and its expansion.
        () => {
          setFolders((f) => {
            const next = new Map(f);
            next.delete(path);
            return next;
          });
          setExpanded((e) => (e.has(path) ? new Set([...e].filter((p) => p !== path)) : e));
        },
      );
    },
    [source],
  );

  useEffect(() => {
    load("");
    for (const path of expandedRef.current) load(path);
  }, [load, tick]);

  const toggle = (path: string, open?: boolean) => {
    const isOpen = expanded.has(path);
    const want = open ?? !isOpen;
    if (want === isOpen) return;
    setExpanded((e) => {
      const next = new Set(e);
      if (want) next.add(path);
      else for (const p of e) if (p === path || p.startsWith(`${path}/`)) next.delete(p);
      return next;
    });
    if (want) load(path);
  };

  const rows = visibleRows(folders, expanded);
  const root = folders.get("");

  const focusRow = (path: string | undefined) => {
    if (path === undefined) return;
    setFocus(path);
    list.current?.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"]`)?.focus();
  };

  const onKey = (e: React.KeyboardEvent, row: Row, index: number) => {
    const { entry } = row;
    switch (e.key) {
      case "ArrowDown":
        focusRow(rows[index + 1]?.entry.path);
        break;
      case "ArrowUp":
        focusRow(rows[index - 1]?.entry.path);
        break;
      case "ArrowRight":
        if (entry.folder) {
          if (!expanded.has(entry.path)) toggle(entry.path, true);
          else focusRow(rows[index + 1]?.entry.path);
        }
        break;
      case "ArrowLeft":
        if (entry.folder && expanded.has(entry.path)) toggle(entry.path, false);
        else if (parentOf(entry.path)) focusRow(parentOf(entry.path));
        break;
      case "Enter":
        if (entry.folder) toggle(entry.path);
        else open(entry.path);
        break;
      case "ContextMenu":
        menu(e, entry);
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  return (
    <div className="explorer" ref={list}>
      <h2
        onContextMenu={(e) => {
          e.preventDefault();
          menu(e, null);
        }}
      >
        {name}
      </h2>
      <div role="tree" aria-label="Files">
        {rows.map((row, i) => {
          const { entry, depth } = row;
          const isOpen = expanded.has(entry.path);
          const reply = entry.folder && isOpen ? folders.get(entry.path) : undefined;
          return (
            <button
              key={entry.path}
              type="button"
              role="treeitem"
              data-path={entry.path}
              aria-level={depth + 1}
              aria-expanded={entry.folder ? isOpen : undefined}
              aria-current={!entry.folder && entry.path === active}
              aria-busy={reply?.status === "loading" || undefined}
              tabIndex={(focus ?? rows[0]?.entry.path) === entry.path ? 0 : -1}
              className={`${entry.folder ? "tree-row folder" : "tree-row"}${entry.ignored ? " ignored" : ""}`}
              style={{ paddingLeft: 12 + depth * 14 }}
              title={`${entry.path}${entry.symlink ? " (link)" : ""}${entry.ignored ? " (ignored)" : ""}${entry.vcs ? ` (${badgeTitle(entry.vcs)})` : ""}`}
              onFocus={() => setFocus(entry.path)}
              onClick={() => (entry.folder ? toggle(entry.path) : open(entry.path))}
              onKeyDown={(e) => onKey(e, row, i)}
              onContextMenu={(e) => {
                e.preventDefault();
                menu(e, entry);
              }}
            >
              <span className="twisty" aria-hidden="true">
                {entry.folder ? (isOpen ? "▾" : "▸") : ""}
              </span>
              {entry.name}
              {entry.symlink && <span className="muted"> ↗</span>}
              {depth === 0 && badge?.(entry.path) && <span className="muted"> ({badge(entry.path)})</span>}
              {entry.vcs && (
                <span className={`vcs-badge vcs-${entry.vcs.change}${entry.vcs.inherited ? " inherited" : ""}`} aria-label={badgeTitle(entry.vcs)}>
                  {entry.vcs.inherited ? "•" : changeMark(entry.vcs.change).letter}
                </span>
              )}
            </button>
          );
        })}
      </div>
      {root?.status === "listed" && root.omitted > 0 && <p className="muted tree-note">{root.omitted} more not shown</p>}
      {root?.status === "listed" && root.error && <p className="muted tree-note">{root.error}</p>}
      {root?.status === "loading" && <p className="muted tree-note">Loading…</p>}
    </div>
  );
}
