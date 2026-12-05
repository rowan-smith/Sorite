---
name: accessibility-testing
description: Verify keyboard access, readable contrast and accessible interaction.
---
# accessibility testing

- Check keyboard-only operation, logical focus order, visible focus and escape/dismiss behaviour. Verify labels, roles and status announcements.
- Check text scaling, contrast, non-colour cues and reduced-motion preferences. Avoid interaction patterns that require mouse-only input.
- Use automated checks where suitable, but supplement them with manual keyboard and assistive-technology checks; automated scans cannot prove accessibility.
- For native IDE features evaluate platform accessibility APIs once the UI framework is selected. For web pages evaluate axe-core or equivalent before adding dependencies.
- Run targeted checks for affected UI on ready PRs; report defects, manual checks and remaining limitations.
