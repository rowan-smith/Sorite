// The Markdown preview view: the active Markdown document rendered by the
// core as inert HTML (no script, nothing fetched), kept in step with the
// editor. The caret's block is marked and scrolled into view; clicking a
// block moves the caret to its source; clicking a link scrolls to the
// heading or opens the local file through the core.
import { useEffect, useMemo, useRef, useState } from "react";
import type { WireMarkdownPreview } from "../bridge/protocol";
import type { EditorHandle } from "../editor/Editor";
import { blockAt, blockOffsets, charsToUtf16, linkTarget, utf16ToChars } from "./markdownPreviewModel";

export interface PreviewSource {
  markdownPreview(doc: string): Promise<WireMarkdownPreview | null>;
  markdownFollowLink(doc: string, dest: string): Promise<void>;
}

interface Props {
  source: PreviewSource;
  doc: string | null;
  handle: EditorHandle | null;
  /** Changes with the caret (and so with typing): refresh and follow. */
  caret: readonly [number, number];
  fail: (what: string, err: unknown) => void;
  say: (kind: "info" | "error", text: string) => void;
}

/** Wait after the last change before asking for a new preview. */
const REFRESH_MS = 150;

export function MarkdownPreview({ source, doc, handle, caret, fail, say }: Props) {
  const [preview, setPreview] = useState<WireMarkdownPreview | null>(null);
  const [none, setNone] = useState(false);
  const box = useRef<HTMLDivElement | null>(null);
  const version = handle?.view.state.doc;

  // Refresh after edits (debounced); stale answers are dropped.
  useEffect(() => {
    if (!doc) return;
    let live = true;
    const timer = window.setTimeout(() => {
      source
        .markdownPreview(doc)
        .then((p) => {
          if (!live) return;
          setNone(p === null);
          setPreview((old) => (p && old && old.revision === p.revision && old.html === p.html ? old : p));
        })
        .catch((err) => live && fail("Markdown preview", err));
    }, REFRESH_MS);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [doc, version, source, fail]);

  const html = useMemo(() => ({ __html: preview?.html ?? "" }), [preview]);

  // Mark and reveal the block of the caret.
  useEffect(() => {
    const el = box.current;
    if (!el || !handle || !preview) return;
    const text = handle.view.state.doc.toString();
    const at = utf16ToChars(text, handle.view.state.selection.main.head);
    const blocks = Array.from(el.querySelectorAll<HTMLElement>("[data-src]"));
    const target = blockAt(
      blockOffsets(blocks.map((b) => b.getAttribute("data-src"))),
      at,
    );
    for (const b of el.querySelectorAll(".md-current")) b.classList.remove("md-current");
    if (target === null) return;
    const found = blocks.filter((b) => Number(b.getAttribute("data-src")) === target).pop();
    if (found) {
      found.classList.add("md-current");
      found.scrollIntoView?.({ block: "nearest" });
    }
  }, [caret, preview, handle]);

  const onClick = (event: React.MouseEvent<HTMLDivElement>) => {
    const t = event.target as HTMLElement;
    const link = t.closest<HTMLElement>("[data-href]");
    if (link && doc) {
      event.preventDefault();
      const dest = link.getAttribute("data-href") ?? "";
      const where = linkTarget(dest);
      if (where.kind === "anchor") {
        const heading = box.current?.querySelector(`[id="${CSS.escape(where.id)}"]`);
        if (heading) heading.scrollIntoView({ block: "start" });
        else say("error", `No heading #${where.id}`);
      } else if (where.kind === "file") {
        source.markdownFollowLink(doc, dest).catch((err) => fail("Open link", err));
      } else {
        say("info", `Web links are not opened from the preview: ${where.dest}`);
      }
      return;
    }
    const block = t.closest<HTMLElement>("[data-src]");
    if (block && handle) {
      const text = handle.view.state.doc.toString();
      const at = charsToUtf16(text, Number(block.getAttribute("data-src")));
      handle.view.dispatch({ selection: { anchor: Math.min(at, handle.view.state.doc.length) }, scrollIntoView: true });
      handle.view.focus();
    }
  };

  if (!doc || none) {
    return (
      <div className="md-preview">
        <div className="empty">Open a Markdown file to preview it.</div>
      </div>
    );
  }
  return (
    <div className="md-preview" aria-label="Markdown preview">
      {preview?.truncated && <div className="empty">Only the start of this large file is shown.</div>}
      {/* Inert HTML written by the core: every source character is escaped. */}
      <div className="md-body" ref={box} onClick={onClick} dangerouslySetInnerHTML={html} />
    </div>
  );
}
