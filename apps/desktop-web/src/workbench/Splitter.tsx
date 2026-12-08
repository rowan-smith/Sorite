// A resize handle between two areas: drag with the pointer, or focus it and
// use the arrow keys (16 px a step, Home/End for the limits). Exposed as an
// ARIA separator with its current size.
import { useRef } from "react";

interface Props {
  label: string;
  /** "vertical": a vertical bar that resizes widths. */
  orientation: "vertical" | "horizontal";
  value: number;
  min: number;
  max: number;
  /** +1 when dragging right/down grows the area, -1 when it shrinks it. */
  direction: 1 | -1;
  onChange(value: number): void;
  /** The drag or key press ended: save it. */
  onCommit(value: number): void;
}

const STEP = 16;

export function Splitter({ label, orientation, value, min, max, direction, onChange, onCommit }: Props) {
  const drag = useRef<{ start: number; value: number; last: number } | null>(null);
  const clamp = (v: number) => Math.round(Math.min(max, Math.max(min, v)));
  const axis = (e: { clientX: number; clientY: number }) => (orientation === "vertical" ? e.clientX : e.clientY);
  const [back, forward] = orientation === "vertical" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
  return (
    <div
      className={`splitter ${orientation}`}
      role="separator"
      aria-label={label}
      aria-orientation={orientation}
      aria-valuenow={value}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { start: axis(e), value, last: value };
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d) return;
        d.last = clamp(d.value + (axis(e) - d.start) * direction);
        onChange(d.last);
      }}
      onPointerUp={() => {
        const d = drag.current;
        drag.current = null;
        if (d && d.last !== d.value) onCommit(d.last);
      }}
      onKeyDown={(e) => {
        let next: number | null = null;
        if (e.key === back) next = value - STEP * direction;
        else if (e.key === forward) next = value + STEP * direction;
        else if (e.key === "Home") next = min;
        else if (e.key === "End") next = max;
        if (next === null) return;
        e.preventDefault();
        const v = clamp(next);
        onChange(v);
        onCommit(v);
      }}
    />
  );
}
