// Every DocumentSync in the page, by core document. A document can be shown
// in several views (each its own replica); host events about it (backend
// changes, saves) go to all of them.
import type { DocumentSync } from "./sync";

export class SyncRegistry {
  private readonly byDoc = new Map<string, Set<DocumentSync>>();

  add(sync: DocumentSync): () => void {
    let set = this.byDoc.get(sync.doc);
    if (!set) {
      set = new Set();
      this.byDoc.set(sync.doc, set);
    }
    set.add(sync);
    return () => {
      set.delete(sync);
      if (set.size === 0) this.byDoc.delete(sync.doc);
    };
  }

  forDoc(doc: string): DocumentSync[] {
    return [...(this.byDoc.get(doc) ?? [])];
  }

  /** Views of `doc` currently open. */
  count(doc: string): number {
    return this.byDoc.get(doc)?.size ?? 0;
  }
}
