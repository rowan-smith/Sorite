---
title: Architecture and boundary rules
description: See how the projects and packages of a workspace depend on each other, find reference cycles, and declare which layers may use which, with violations shown in Problems and in the manifest.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Architecture and boundary rules

**Show Architecture** draws how the projects of a workspace, and the members of a workspace such as a Cargo workspace, depend on each other. It marks reference cycles. With a rules file you can name layers and say which may use which. Sorite then reports every reference that breaks a rule in **Problems** and on the manifest line that declares it.

It reads the project model Sorite already has and the rules file. Nothing is built or run.

<ThemedImage
  alt="The Architecture diagram tab with seven layers of a shop. The web member is selected and its reference to storage is drawn in the warning colour. On the right, the Architecture window lists the units by group, each with what it uses."
  sources={{
    light: useBaseUrl('/img/docs/guides/architecture/architecture-light.png'),
    dark: useBaseUrl('/img/docs/guides/architecture/architecture-dark.png'),
  }}
/>

## Where to find it

1. Open a folder with more than one project, or a workspace with several members.
2. Run **Show Architecture** from the command palette (**Ctrl+Shift+P**).
3. The **Architecture** diagram opens as an editor tab, and the **Architecture** window opens on the right. The window is offered only while the workspace has more than one unit or a boundary check found something.

## The diagram

Each box is a unit: a project, a workspace member or, with **Packages** on, an external package from a resolved dependency graph. An arrow goes from a unit to what it uses, so dependents sit above what they depend on. The units of a cycle share a row.

- **Red** boxes and arrows are part of a reference cycle.
- **Amber** arrows break a boundary rule; the box that declares them is outlined in amber.
- Click a box to select it; its references are highlighted. Double-click it to open its manifest.
- **Filter units or groups** narrows the diagram; **Cycles and violations only** keeps the units that need attention.

Keyboard: click the diagram (or move focus to it with **Tab**), then use the arrow keys to move between boxes and **Enter** to open the selected unit's manifest.

## The list

The **Architecture** window shows the same graph as a list, grouped by the rules' groups. Each unit says its kind and how many units use it, then what it uses. Click a unit to open its manifest, or a name after **uses** to open the line of the manifest that declares that reference. Violations come first and are drawn in amber. This list is the accessible alternative to the diagram: every entry is a focusable link.

## Boundary rules

Put the rules in `.sorite/architecture.toml` in a workspace folder. Sorite validates the file and offers completion (schema **Sorite boundary rules**).

```toml
# Which layers of the shop may use which.
[groups]
presentation = ["app", "web", "api"]
domain = ["domain", "billing"]
infrastructure = ["storage"]
shared = ["shared"]

[[rules]]
from = "presentation"
forbid = ["infrastructure"]
reason = "pages and endpoints reach storage through the domain"
severity = "error"

[[rules]]
from = "domain"
allow = ["shared"]
```

- **Groups** list unit names: a member's package name, a project's folder or project-file name, or a package id. `*` and `?` match any characters. A unit belongs to the first group that matches.
- **`forbid`** lists groups `from` must not use. **`allow`** lists the only groups `from` may use; every other group is forbidden. A reference inside one group is always allowed.
- **`severity`** is `error`, `warning` (the default) or `info`. **`reason`** is shown with each violation.

Sorite checks the rules on a background thread when the rules file or the project model changes, and when you run **Check Architecture Boundaries** (or press **Check Boundaries**). Each violation appears:

- in **Problems**, on the manifest of the unit that declares the reference, with the source `architecture` and a code such as `presentation->infrastructure`;
- in the editor, on the line of that manifest naming the forbidden unit, when the manifest is open.

Fix the reference or change the rules and the violation disappears. A rules file that cannot be read (a TOML error, an unknown group, a rule with neither `forbid` nor `allow`) is reported in the window; it is never silently ignored.

## Limits

| What | Limit |
|---|---|
| Units | 5,000; more are left out and the summary says the graph was truncated |
| References | 50,000 |
| Violations reported | 2,000 |
| Rules file | 64 KiB, 200 groups, 500 rules |
| Arrows drawn per frame | 4,000 in view; the rest are counted on screen |

- **Project and package level only.** No provider supplies import relations between modules yet, so there is no module view.
- Projects are linked by the references in the project model. Members inside one project are shown where the language provider lists them as package targets with their references; today that is Cargo workspaces.
- **Packages** needs a resolved dependency graph for each project (**Resolve Dependency Graph**); the window says how many projects have none.
- No diagram editing, no code generation and no UML.
