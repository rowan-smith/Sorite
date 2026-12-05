# Provisional website identity

Axiom is a temporary working name, not a final naming decision or a trademark clearance. The identity lives in src/brand.json, static/img/mark.svg and src/css/custom.css. Replace those and review homepage copy when the permanent brand is selected.

The homepage pointer effect is decorative: a soft spotlight and dot lattice follow mouse or pen input. It uses requestAnimationFrame only when input occurs, no React state updates per movement, no external animation library, no custom cursor, and is disabled for reduced motion and touch-only devices. Check mouse, keyboard, touch, both themes and reduced-motion behaviour when changing it. No performance measurements have been made.
