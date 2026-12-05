import React, {useEffect, useRef} from 'react';

// Decoration only. One scheduled update per frame, no React state or idle loop.
export default function PointerField({children}) {
  const root = useRef(null);
  const glow = useRef(null);
  const grid = useRef(null);

  useEffect(() => {
    const el = root.current;
    const light = glow.current;
    const lattice = grid.current;
    if (!el || !light || !lattice) return;
    const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
    const pointer = window.matchMedia('(any-hover: hover) and (any-pointer: fine)');
    let frame = null;
    let x = 0;
    let y = 0;
    let active = false;
    const cancel = () => {
      if (frame !== null) window.cancelAnimationFrame(frame);
      frame = null;
      light.style.opacity = '0';
      lattice.style.opacity = '0';
    };
    const paint = () => {
      frame = null;
      if (!active || motion.matches || !pointer.matches) return;
      const bounds = el.getBoundingClientRect();
      const localX = x - bounds.left;
      const localY = y - bounds.top;
      light.style.transform = `translate3d(${localX}px, ${localY}px, 0) translate(-50%, -50%)`;
      lattice.style.setProperty('--pointer-x', `${localX}px`);
      lattice.style.setProperty('--pointer-y', `${localY}px`);
      light.style.opacity = '1';
      lattice.style.opacity = '1';
    };
    const move = event => {
      if (motion.matches || !pointer.matches || event.pointerType === 'touch') return;
      // Convert viewport coordinates to hero-local coordinates once per frame.
      x = event.clientX;
      y = event.clientY;
      active = true;
      if (frame === null) frame = window.requestAnimationFrame(paint);
    };
    const leave = () => { active = false; cancel(); };
    const visibility = () => { if (document.hidden) leave(); };
    el.addEventListener('pointermove', move, {passive: true});
    el.addEventListener('pointerleave', leave);
    el.addEventListener('pointercancel', leave);
    window.addEventListener('blur', leave);
    document.addEventListener('visibilitychange', visibility);
    motion.addEventListener('change', leave);
    pointer.addEventListener('change', leave);
    return () => {
      leave();
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerleave', leave);
      el.removeEventListener('pointercancel', leave);
      window.removeEventListener('blur', leave);
      document.removeEventListener('visibilitychange', visibility);
      motion.removeEventListener('change', leave);
      pointer.removeEventListener('change', leave);
    };
  }, []);

  return (
    <div ref={root} className="pointer-field">
      <div className="pointer-decoration" aria-hidden="true">
        <div ref={glow} className="pointer-glow"/>
        <div ref={grid} className="pointer-lattice"/>
      </div>
      <div className="pointer-content">{children}</div>
    </div>
  );
}
