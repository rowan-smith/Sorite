---
name: visual-testing
description: Check website and IDE rendering, layout, themes and visual regressions.
---
# visual testing

- Inspect actual rendering, not just source or successful compilation. Cover representative viewport sizes, DPI, light/dark themes, text clipping, scrolling and reduced motion.
- Use stable fixtures, controlled fonts and animation state, and deterministic screenshots when automated comparison is appropriate.
- Review visual diffs deliberately; do not blindly regenerate baselines. Keep baseline assets close to tests and raw outputs in CI artifacts.
- For website changes validate the production build, navigation, interactions and responsive layout. Evaluate browser automation such as Playwright when needed.
- Run relevant visual checks on ready PRs; defer broad matrices to scheduled or requested runs. Report what was visually inspected versus automated.
