// The command palette: every command the workbench or the core can run
// now, from the core's registry, filtered as you type (all words must
// match the title or id, in any order). Arrow keys move, Enter runs,
// Escape closes.
import { useMemo, useState } from "react";
import type { CommandInfo } from "../bridge/generated/contract";
import { chordLabel } from "./keys";

export function filterCommands(commands: readonly CommandInfo[], query: string): CommandInfo[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return commands.filter((c) => {
    const text = `${c.title} ${c.id}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
}

export function CommandPalette({
  commands,
  run,
  close,
  label = "Command palette",
  placeholder = "Type a command",
}: {
  commands: readonly CommandInfo[];
  run(id: string): void;
  close(): void;
  /** For other pickers built on the palette (themes). */
  label?: string;
  placeholder?: string;
}) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const shown = useMemo(() => filterCommands(commands, query), [commands, query]);
  const choose = (c: CommandInfo | undefined) => {
    if (!c) return;
    close();
    run(c.id);
  };
  return (
    <div className="palette" role="dialog" aria-modal="true" aria-label={label}>
      <input
        autoFocus
        role="combobox"
        aria-label={label}
        aria-expanded="true"
        aria-controls="palette-list"
        aria-activedescendant={shown[index] ? `palette-${index}` : undefined}
        placeholder={placeholder}
        spellCheck={false}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          setIndex(0);
        }}
        onBlur={close}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") setIndex((i) => Math.min(i + 1, shown.length - 1));
          else if (e.key === "ArrowUp") setIndex((i) => Math.max(i - 1, 0));
          else if (e.key === "Enter") choose(shown[index]);
          else if (e.key === "Escape") close();
          else return;
          e.preventDefault();
        }}
      />
      <ul id="palette-list" role="listbox">
        {shown.slice(0, 200).map((c, i) => (
          <li
            key={c.id}
            id={`palette-${i}`}
            role="option"
            aria-selected={i === index}
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => choose(c)}
          >
            <span>{c.title}</span>
            {c.chord && <kbd>{chordLabel(c.chord)}</kbd>}
          </li>
        ))}
        {shown.length === 0 && <li className="none">No matching commands</li>}
      </ul>
    </div>
  );
}
