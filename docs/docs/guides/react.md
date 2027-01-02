---
title: React components
description: See what a React component can be given, which hooks and contexts it uses, who uses it, and its routes and stories, from the source alone.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# React components

**Sorite React Explorer** shows how the components of a React project belong together. It reads the source. It starts neither your application nor Storybook, and it works in a folder that you have not trusted.

<ThemedImage
  alt="The Components window beside App.tsx. The tree begins with App and shows what it uses: Header, Suspense of react, TeaList, which is handed on, with TeaCard for each of several, and Checkout through lazy. OldPrice stands last: nobody was found who uses it."
  sources={{
    light: useBaseUrl('/img/docs/guides/react/tree-light.png'),
    dark: useBaseUrl('/img/docs/guides/react/tree-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Sorite React Explorer** and enable it.

## Open the window

1. Open a file of the project.
2. Run **Show Components** from the command palette (**Ctrl+Shift+P**).

With several projects, choose one at the top. Sorite reads the project when you ask. If you change an open file afterwards, the window says so, and the button with the arrows reads it again.

- **Tree** begins with what the program shows first and with pages. Below a component is what it uses, and whether that is on a condition, for each of several, or through something like `lazy`.
- **All** lists every component. Open one to see all about it. **Only What Nobody Was Found to Use** keeps the unused ones.
- **Contexts** lists who gives each context and who uses it.

Click a line to go to its place in the source.

## Ask about one component

Put the caret on the name of a component and run **Show This Component**.

<ThemedImage
  alt="TeaCard alone in the Components window: what it can be given with types and defaults, the hooks useContext and useState, what it uses, that TeaList uses it for each of several, and two stories."
  sources={{
    light: useBaseUrl('/img/docs/guides/react/component-light.png'),
    dark: useBaseUrl('/img/docs/guides/react/component-dark.png'),
  }}
/>

- **Can Be Given** lists the props with their types, whether they are needed, and what they are otherwise. Props of types in other files of the project are included.
- **Hooks**, with the context that is read.
- **Uses** and **Used By**, with the props that are given there.
- **Routes** of React Router and **Stories** of Storybook that show it.

Where a type cannot be read, such as one of a package or `Omit<…>`, the list names it instead of leaving it out.

## See it as a diagram

With [Sorite Architecture](./architecture.md) switched on, **Show Diagram** draws which component uses which. You can filter it, group it by folder and export it there.

<ThemedImage
  alt="A diagram of nine components. App uses TeaList, Checkout, Header and Spinner; these use TeaCard, Price and Button; OldPrice stands alone."
  sources={{
    light: useBaseUrl('/img/docs/guides/react/diagram-light.png'),
    dark: useBaseUrl('/img/docs/guides/react/diagram-dark.png'),
  }}
/>

## What it understands {#understands}

- Functions, constants, classes, and what `memo`, `forwardRef`, `lazy` or `styled` makes of them, in `.js`, `.jsx`, `.ts` and `.tsx`.
- Imports under other names, files that give on what others have, paths of `tsconfig.json`, and packages of the same workspace.
- Files of the whole project, also beside `src`. Packages in `node_modules` and build output are not read.

## What it cannot tell {#limits}

- **This is what the source says.** Which components are on the screen at one moment depends on data. A component that is chosen when the program runs is marked so.
- "Nobody was found who uses it" is no proof. A component can be used by a name that is made when the program runs, or by another project.
- Routes that a folder stands for, as in Next.js, are not read.
- A hook of your own is listed, but not which contexts it reads.
- There is no preview of a component, and no view into a running application.
