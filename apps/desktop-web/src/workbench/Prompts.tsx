// Questions about unsaved changes and the conflict comparison, shown as
// banners in the workbench.
import type { DiffBlock } from "../editor/reconcile";

/** A question about unsaved changes, asked in the workbench. */
export type Prompt =
  | { kind: "close"; doc: string; path: string }
  | { kind: "reload"; doc: string; path: string }
  | { kind: "switch"; paths: string[]; recent: number | null; file?: boolean }
  | { kind: "quit"; paths: string[]; unconfirmed: boolean }
  | { kind: "saveAs"; path: string }
  | { kind: "create"; dir: string; folder: boolean }
  | { kind: "rename"; path: string; name: string }
  | { kind: "moveTo"; path: string; copy: boolean }
  | { kind: "delete"; path: string; unsaved: string | null }
  | { kind: "goToLine" }
  | { kind: "compareRevision"; path: string }
  | { kind: "aiInstruction"; doc: string };

export interface PromptActions {
  saveAndClose(): void;
  closeWithoutSaving(): void;
  reloadDiscarding(): void;
  switchDiscarding(): void;
  saveAllAndQuit(): void;
  quitWithoutSaving(): void;
  saveAs(path: string): void;
  goToLine(text: string): void;
  compareRevision(revision: string): void;
  editSelection(instruction: string): void;
  create(name: string): void;
  rename(name: string): void;
  moveTo(target: string): void;
  delete(discard: boolean): void;
}

/** A one-field form banner (Save As, new file, rename). */
function NameForm({ label, initial, submit, button, cancel }: { label: string; initial: string; submit(value: string): void; button: string; cancel: React.ReactNode }) {
  return (
    <form
      className="banner"
      aria-label={label}
      onSubmit={(e) => {
        e.preventDefault();
        const value = new FormData(e.currentTarget).get("name");
        if (typeof value === "string" && value.trim()) submit(value.trim());
      }}
    >
      <label>
        {label}: <input name="name" defaultValue={initial} autoFocus spellCheck={false} />
      </label>{" "}
      <button type="submit">{button}</button> {cancel}
    </form>
  );
}

/** Questions about unsaved changes. The safe choice (Cancel) is always
 * offered; nothing is discarded without an explicit button. */
export function PromptBanner({ prompt, cancel, actions }: { prompt: Prompt; cancel: () => void; actions: PromptActions }) {
  const cancelButton = (
    <button type="button" onClick={cancel}>
      Cancel
    </button>
  );
  switch (prompt.kind) {
    case "close":
      return (
        <div className="banner" role="alertdialog" aria-label="Unsaved changes">
          {prompt.path} has unsaved changes.{" "}
          <button type="button" onClick={actions.saveAndClose}>Save and close</button>{" "}
          <button type="button" onClick={actions.closeWithoutSaving}>Close without saving</button> {cancelButton}
        </div>
      );
    case "reload":
      return (
        <div className="banner" role="alertdialog" aria-label="Unsaved changes">
          Reloading {prompt.path} discards its unsaved changes.{" "}
          <button type="button" onClick={actions.reloadDiscarding}>Discard and reload</button> {cancelButton}
        </div>
      );
    case "switch":
      return (
        <div className="banner" role="alertdialog" aria-label="Unsaved changes">
          Unsaved changes in {prompt.paths.join(", ")}. Save them first, or discard them to open another {prompt.file ? "workspace" : "folder"}.{" "}
          <button type="button" onClick={actions.switchDiscarding}>Discard and open another {prompt.file ? "workspace" : "folder"}</button> {cancelButton}
        </div>
      );
    case "quit":
      return (
        <div className="banner" role="alertdialog" aria-label="Unsaved changes">
          {prompt.unconfirmed
            ? "Some edits have not reached the core yet and would be lost."
            : `Unsaved changes in ${prompt.paths.join(", ")}.`}{" "}
          {!prompt.unconfirmed && (
            <>
              <button type="button" onClick={actions.saveAllAndQuit}>Save all and quit</button>{" "}
            </>
          )}
          <button type="button" onClick={actions.quitWithoutSaving}>Quit without saving</button> {cancelButton}
        </div>
      );
    case "goToLine":
      return <NameForm label="Go to line (line or line:column)" initial="" submit={actions.goToLine} button="Go" cancel={cancelButton} />;
    case "compareRevision":
      return <NameForm label={`Compare ${prompt.path} on disk with revision (branch, tag or commit)`} initial="HEAD" submit={actions.compareRevision} button="Compare" cancel={cancelButton} />;
    case "aiInstruction":
      return <NameForm label="Change the selection with AI (instruction)" initial="" submit={actions.editSelection} button="Preview…" cancel={cancelButton} />;
    case "create":
      return (
        <NameForm
          label={`New ${prompt.folder ? "folder" : "file"} in ${prompt.dir || "the folder"}`}
          initial=""
          submit={actions.create}
          button="Create"
          cancel={cancelButton}
        />
      );
    case "rename":
      return <NameForm label={`Rename ${prompt.path}`} initial={prompt.name} submit={actions.rename} button="Rename" cancel={cancelButton} />;
    case "moveTo":
      return (
        <NameForm
          label={`${prompt.copy ? "Copy" : "Move"} ${prompt.path} to`}
          initial={prompt.path}
          submit={actions.moveTo}
          button={prompt.copy ? "Copy" : "Move"}
          cancel={cancelButton}
        />
      );
    case "delete":
      return (
        <div className="banner" role="alertdialog" aria-label="Delete">
          {prompt.unsaved
            ? `${prompt.unsaved} in ${prompt.path} has unsaved changes.`
            : `Delete ${prompt.path} permanently? This cannot be undone.`}{" "}
          <button type="button" onClick={() => actions.delete(prompt.unsaved !== null)}>
            {prompt.unsaved ? "Discard and delete" : "Delete"}
          </button>{" "}
          {cancelButton}
        </div>
      );
    case "saveAs":
      return (
        <form
          className="banner"
          aria-label="Save As"
          onSubmit={(e) => {
            e.preventDefault();
            const value = new FormData(e.currentTarget).get("path");
            if (typeof value === "string" && value.trim()) actions.saveAs(value.trim());
          }}
        >
          <label>
            Save as (in the folder):{" "}
            <input name="path" defaultValue={prompt.path} autoFocus spellCheck={false} />
          </label>{" "}
          <button type="submit">Save</button> {cancelButton}
        </form>
      );
  }
}

/** The differing lines of the core's text and the user's version. */
export function ConflictCompare({ block }: { block: DiffBlock }) {
  const side = (title: string, lines: string[], omitted: number) => (
    <figure className="compare-side">
      <figcaption>{title}</figcaption>
      <pre>
        {lines.join("\n")}
        {omitted > 0 ? `\n… ${omitted} more lines` : ""}
      </pre>
    </figure>
  );
  return (
    <div className="compare" aria-label={`Differences from line ${block.line}`}>
      <p>From line {block.line}:</p>
      {side("Now in the editor (the core's text)", block.core, block.omitted.core)}
      {side("Your version", block.mine, block.omitted.mine)}
    </div>
  );
}
