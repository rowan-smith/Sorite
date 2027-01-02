---
title: Architecture and boundary rules
description: See how projects and packages depend on each other, trace why a package is there, find cycles, compare with an older revision, and declare which layers may use which, with violations shown in Problems and in the manifest.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Architecture and boundary rules

**Show Architecture** draws how the projects of a workspace depend on each other. The same window draws the packages of a project, and the callers or types of a symbol. You can follow who uses what, trace the ways between two packages, find cycles, compare with an older revision and export the picture. With a rules file you can say which layers may use which. Sorite then reports every reference that breaks a rule in **Problems** and on the manifest line that declares it.

Everything comes from files that Sorite has read already. Nothing is built, run or downloaded.

<ThemedImage
  alt="The Architecture diagram tab with seven layers of a shop. The web member is selected and its reference to storage is drawn in the warning colour. On the right, the Architecture window has facts about web and lists the units by group, each with what it uses."
  sources={{
    light: useBaseUrl('/img/docs/guides/architecture/architecture-light.png'),
    dark: useBaseUrl('/img/docs/guides/architecture/architecture-dark.png'),
  }}
/>

## Where to find it

| To draw | Use |
|---|---|
| The projects of the workspace | **Show Architecture** in the command palette (**Ctrl+Shift+P**) |
| The packages of a project | **Show Dependency Graph** in the command palette, or **Show Graph** in the [Dependencies](./dependencies.md) window |
| Callers, callees or types | **Show as Graph** in the Hierarchy window |
| Who asks for whom in dependency injection | **Show Diagram** in the [Dependency Injection](./dependency-injection.md) window |

The diagram opens as an editor tab, and the **Architecture** window opens on the right. The first choice in either changes what both of them show.

## The diagram

Each box is a project, a workspace member, a package, or a symbol. An arrow goes from a box to what it uses, so what uses others stands above them. Lines go around the boxes in between. The members of a cycle share a row.

- **Red and dashed** arrows are part of a cycle.
- **Amber** arrows break a boundary rule. The box that declares them has a warning sign.
- Click a box to choose it. Its arrows are highlighted, and the window says how many others it uses and is used by, directly and in all.
- Double-click a box, or press **Enter**, to go to where it is declared.
- Right-click a box for what else can be done with it. **Actions** in the window has the same.
- Zoom with the buttons above the diagram. **Fit** shows all of it. Drag to move.
- With the keyboard, move to the diagram with **Tab** and between boxes with the arrow keys.

## The list

The **Architecture** window shows the same as a list, by group. Each entry says what it is, how many use it, and what it uses. Click a name to go to its declaration, or a name after **uses** to go to the line that asks for it. Broken rules come first. Everything in the diagram is in this list too, and every entry can be reached with the keyboard.

## Show less

- **Filter by name or group** keeps what matches.
- **Problems Only** keeps cycles, broken rules and packages in several versions.
- **Packages** adds the packages that projects use directly to the graph of the workspace.
- **Own Only** leaves packages from outside out of the graph of a project.
- **Relations** hides kinds of relations, such as those for development, where there is more than one.
- **Groups** shows each group as one box, or some of them. An arrow between two groups stands for all between their members.

## Follow who uses what

Choose a box and open **Actions**:

- **Show What It Uses**, **Show What Uses It** and **Show What Is Near It** keep only its neighbours. **More** and **Less** change how many steps away. **Show All** goes back.
- **Trace From Here**, then **Trace To Here** on another box, shows the ways from the first to the second, the shortest first. This answers why a package is there at all.

<ThemedImage
  alt="The ways from the app member to the package bytes: through api or web, then hyper, http and http-body. Nothing else is drawn."
  sources={{
    light: useBaseUrl('/img/docs/guides/architecture/ways-light.png'),
    dark: useBaseUrl('/img/docs/guides/architecture/ways-dark.png'),
  }}
/>

## Compare with an older revision

In the graph of a project, **Compare** reads the dependency files of the last commit, or of a revision that you type, and lists what changed: new and removed packages, other versions, new and removed relations, and cycles that came or went. The files are read from Git. Nothing is checked out.

<ThemedImage
  alt="The packages of a project as a diagram. The window on the right lists what changed since the last commit: two new packages, another version of bytes, two new relations and one that is gone."
  sources={{
    light: useBaseUrl('/img/docs/guides/architecture/packages-light.png'),
    dark: useBaseUrl('/img/docs/guides/architecture/packages-dark.png'),
  }}
/>

## Export

**Export** writes what is shown into a new, unsaved document: a picture (SVG), data (JSON) or a graph for Graphviz (DOT). A message says what is in it, such as the names and versions of your packages. Nothing is written to disk until you save it.

## How sure it is

The summary says where the relations come from:

| Word | Meaning |
|---|---|
| declared | Written in a manifest or project file |
| locked | From a lock file |
| resolved | From what a package tool worked out when you asked it to |
| inferred | Concluded and not written anywhere |

What a source cannot tell is said in the window, for example that no lock file was read.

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

To allow no cycles between projects either, put `cycles = "error"` (or `"warning"`, `"info"`) above `[groups]`. Without it cycles are drawn but not reported.

- **Groups** list unit names: a member's package name, a project's folder or project-file name, or a package id. `*` and `?` match any characters. A unit belongs to the first group that matches.
- **`forbid`** lists groups `from` must not use. **`allow`** lists the only groups `from` may use; every other group is forbidden. A reference inside one group is always allowed.
- **`severity`** is `error`, `warning` (the default) or `info`. **`reason`** is shown with each violation.

Sorite checks the rules on a background thread when the rules file or the project model changes, and when you run **Check Architecture Boundaries** (or press **Check Boundaries**). Each violation appears:

- in **Problems**, on the manifest of the unit that declares the reference, with the source `architecture` and a code such as `presentation->infrastructure`;
- in the editor, on the line of that manifest naming the forbidden unit, when the manifest is open.

Fix the reference or change the rules and the violation disappears. A rules file that cannot be read (a TOML error, an unknown group, a rule with neither `forbid` nor `allow`) is reported in the window; it is never silently ignored.

## Turn it off

It is the bundled extension **Sorite Architecture**. Turn it off in **Extensions**: its window, diagram and commands go, and what they held is let go of. Boundary rules are still checked and reported.

## Limits

| What | Limit |
|---|---|
| Boxes drawn at once | 2,000, and 100 to 10,000 with the setting **Most nodes drawn at once**. Of more, those closest to your own projects are drawn, and the window says so. |
| Ways shown between two | 20, the shortest first |
| Projects of the workspace, references | 5,000 and 50,000; the summary says when there are more |
| Broken rules reported | 2,000 |
| Rules file | 64 KiB, 200 groups, 500 rules |
| Arrows drawn at once | 4,000 in view; the rest are counted |

- **Projects and packages, not modules.** Sorite does not know yet which module imports which, so there is no graph of modules.
- **Members** inside one project are shown for Cargo workspaces.
- **The packages of a project** need a lock file or a resolved graph to be complete. [Dependencies](./dependencies.md) says what is read for each language.
- Only the packages of a project can be compared with a revision, not the projects of a workspace.
- There is no export as PNG, and no editing in the diagram.
