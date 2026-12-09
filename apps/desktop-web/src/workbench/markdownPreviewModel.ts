// Pure helpers of the Markdown preview (MarkdownPreview.tsx). The preview
// HTML comes from the core (`markdown_preview`): only elements Sorite
// writes, blocks carrying `data-src` (the char offset of their source),
// links carrying `data-href` instead of `href`, images as placeholders.

/** The source offsets of a preview's blocks, ascending, from their
 * `data-src` attributes. */
export function blockOffsets(values: readonly (string | null)[]): number[] {
  const out: number[] = [];
  for (const v of values) {
    const n = v === null ? NaN : Number(v);
    if (Number.isInteger(n) && n >= 0) out.push(n);
  }
  return out.sort((a, b) => a - b);
}

/** The block a caret is in: the last block starting at or before it. */
export function blockAt(offsets: readonly number[], caret: number): number | null {
  let lo = 0;
  let hi = offsets.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((offsets[mid] ?? 0) <= caret) lo = mid + 1;
    else hi = mid;
  }
  return lo === 0 ? null : (offsets[lo - 1] ?? null);
}

export type LinkTarget = { kind: "anchor"; id: string } | { kind: "file"; dest: string } | { kind: "external"; dest: string };

/** What a click on a preview link does: scroll to a heading of the
 * preview, open a local file (through the core, which keeps it inside the
 * workspace folder), or nothing for web links (never opened from here). */
export function linkTarget(dest: string): LinkTarget {
  if (dest.startsWith("#")) {
    let id = dest.slice(1);
    try {
      id = decodeURIComponent(id);
    } catch {
      // keep it as written
    }
    return { kind: "anchor", id: id.toLowerCase() };
  }
  if (/^[a-z][a-z0-9+.-]+:/i.test(dest) || dest.startsWith("//")) return { kind: "external", dest };
  return { kind: "file", dest };
}

/** UTF-16 offset of char offset `chars` in `text` (core offsets count
 * chars; the editor counts UTF-16 units). */
export function charsToUtf16(text: string, chars: number): number {
  let units = 0;
  let seen = 0;
  for (const ch of text) {
    if (seen >= chars) break;
    units += ch.length;
    seen += 1;
  }
  return units;
}

/** Char offset of UTF-16 offset `units` in `text`. */
export function utf16ToChars(text: string, units: number): number {
  let at = 0;
  let chars = 0;
  for (const ch of text) {
    if (at >= units) break;
    at += ch.length;
    chars += 1;
  }
  return chars;
}
