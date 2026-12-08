// A small context menu: opens at the pointer (or under the focused element
// for the keyboard's menu key), moves with the arrow keys, runs with Enter
// and closes with Escape or a click elsewhere. Focus returns to the element
// that opened it.
import { useEffect, useRef, useState } from "react";

export interface MenuItem {
  label: string;
  run(): void;
  disabled?: boolean;
}

export interface MenuState {
  x: number;
  y: number;
  items: MenuItem[];
  /** Focus goes back here when the menu closes. */
  returnFocus: HTMLElement | null;
}

/** Position for a menu opened by `event` (pointer or keyboard). */
export function menuAt(event: React.MouseEvent | React.KeyboardEvent, items: MenuItem[]): MenuState {
  const target = event.currentTarget as HTMLElement;
  if ("clientX" in event && (event.clientX || event.clientY)) {
    return { x: event.clientX, y: event.clientY, items, returnFocus: target };
  }
  const r = target.getBoundingClientRect();
  return { x: r.left + 8, y: r.bottom, items, returnFocus: target };
}

export function ContextMenu({ menu, close }: { menu: MenuState; close: () => void }) {
  const ref = useRef<HTMLUListElement>(null);
  const [index, setIndex] = useState(() => menu.items.findIndex((i) => !i.disabled));
  const done = (run?: () => void) => {
    close();
    menu.returnFocus?.focus();
    run?.();
  };
  useEffect(() => {
    ref.current?.focus();
    const away = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) close();
    };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  }, [close]);
  const step = (delta: number) => {
    const n = menu.items.length;
    for (let i = 1; i <= n; i++) {
      const next = (index + delta * i + n * n) % n;
      if (!menu.items[next]?.disabled) {
        setIndex(next);
        return;
      }
    }
  };
  // Keep the menu inside the window.
  const left = Math.min(menu.x, window.innerWidth - 220);
  const top = Math.min(menu.y, window.innerHeight - 28 * menu.items.length - 8);
  return (
    <ul
      ref={ref}
      className="context-menu"
      role="menu"
      tabIndex={-1}
      style={{ left, top }}
      aria-activedescendant={index >= 0 ? `menu-item-${index}` : undefined}
      onKeyDown={(e) => {
        if (e.key === "ArrowDown") step(1);
        else if (e.key === "ArrowUp") step(-1);
        else if (e.key === "Escape") done();
        else if (e.key === "Enter" || e.key === " ") {
          const item = menu.items[index];
          if (item && !item.disabled) done(item.run);
        } else return;
        e.preventDefault();
        e.stopPropagation();
      }}
    >
      {menu.items.map((item, i) => (
        <li
          key={item.label}
          id={`menu-item-${i}`}
          role="menuitem"
          aria-disabled={item.disabled || undefined}
          className={i === index ? "active" : undefined}
          onPointerEnter={() => !item.disabled && setIndex(i)}
          onClick={() => !item.disabled && done(item.run)}
        >
          {item.label}
        </li>
      ))}
    </ul>
  );
}
