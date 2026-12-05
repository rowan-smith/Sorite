# Provisional website identity

Axiom is a temporary working name, not a final naming decision or a trademark clearance. The identity lives in src/brand.json, static/img/mark.svg and src/css/custom.css. Replace those and review homepage copy when the permanent brand is selected.

The homepage pointer effect is decorative: a soft spotlight and dot lattice follow mouse or pen input. It uses requestAnimationFrame only when input occurs, no React state updates per movement, no external animation library, no custom cursor, and is disabled for reduced motion and touch-only devices. Check mouse, keyboard, touch, both themes and reduced-motion behaviour when changing it. No performance measurements have been made.

The homepage now uses full-width editorial sections, a hero-local pointer spotlight and grid, an illustrative editor showcase with manual feature navigation, and progressive scroll reveals. The product homepage has an intentional dark presentation in either documentation theme. All editor examples are design concepts, not implemented features. Scroll effects use IntersectionObserver and event-driven frame scheduling; content remains visible without JavaScript or with reduced motion. Verify keyboard controls, responsive layout, scroll transitions and pointer coordinates before claiming production readiness.
