---
title: Style sheets
description: See the variables, classes, imports and layers of your CSS, SCSS and Less files, where each is used, and rename a variable everywhere.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Style sheets

**Sorite CSS Explorer** brings the CSS, SCSS and Less files of a folder together: which variables there are, what they are worth, who reads them, and which classes nobody seems to use. It reads the source. It compiles nothing, starts no browser, and works in a folder that you have not trusted.

<ThemedImage
  alt="The Style Sheets window beside tokens.css. Variables are in groups: six colours with a sample of each, sizes, fonts, shadows and times. Behind old-width it says that no use was found."
  sources={{
    light: useBaseUrl('/img/docs/guides/css-explorer/variables-light.png'),
    dark: useBaseUrl('/img/docs/guides/css-explorer/variables-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Sorite CSS Explorer** and enable it.

## Open the window

Run **Show Style Sheets** from the command palette (**Ctrl+Shift+P**). Sorite reads the files when you ask. If you change an open file afterwards, the window says so, and the button with the arrows reads them again.

- **Variables** are custom properties, SCSS variables and Less variables, in groups: colours, sizes, fonts, shadows, times and numbers. A colour has a sample beside it, also when it comes through other variables.
- **Classes** says how many rules a class has and how often pages and code name it.
- **Sheets** lists what each file brings in and who loads it.
- **Conditions** lists the layers, and the `@media`, `@supports` and `@container` conditions, with their places.

The filter also finds variables by their value, so `#3b82f6` shows who has this colour. **Problems Only** keeps variables that are read and have no value here, variables that are made of themselves, and imports whose file is missing.

Click a line to go to its place.

## Ask about one name

Put the caret on a variable or class and run **Show This Variable or Class**.

<ThemedImage
  alt="Only the variable accent: two values with samples, one of them for dark mode, two places that read it, and shop.js, which gives it a value."
  sources={{
    light: useBaseUrl('/img/docs/guides/css-explorer/variable-light.png'),
    dark: useBaseUrl('/img/docs/guides/css-explorer/variable-dark.png'),
  }}
/>

You see every value with the selector and the condition it holds for, everybody who reads it, and the pages and code that give it a value.

## Rename a variable

1. Right-click the variable and choose **Rename…**.
2. Type the new name and choose **Show Changes**.
3. Look through the changes and apply them.

The rename covers style sheets, pages and code of the open folders. It is refused when the new name is taken, when a mixin has an argument with this name, or when a file changed since it was read.

## Find classes that nobody uses

On **Classes**, tick **Only What Nobody Was Found to Use**.

<ThemedImage
  alt="Five classes beside shop.css. Card, no-print and price are named once. For badge-new it says that code may make this name, and for ribbon that no use was found."
  sources={{
    light: useBaseUrl('/img/docs/guides/css-explorer/classes-light.png'),
    dark: useBaseUrl('/img/docs/guides/css-explorer/classes-dark.png'),
  }}
/>

A class whose name code can put together, such as `` `badge-${kind}` ``, is not in this list. It says **code may make this name** instead.

## What it reads {#reads}

- `.css`, `.scss` and `.less` files, and the `<style>` parts of HTML, Vue and Svelte files.
- Names in pages, templates and JavaScript or TypeScript: `class`, `className`, `classList`, CSS modules, `var(…)` in `style`, and `setProperty`.
- `@import`, `@use` and `@forward`, with the partial files of SCSS.
- The `@theme` part of Tailwind CSS 4, with the classes that are made of its variables.

Files that your version control ignores, packages and files over 2 MiB are not read.

## What it cannot tell {#limits}

- **It does not know what a browser shows.** Which rule wins for an element depends on the page. The window gives all values with their conditions and does not choose one.
- "No use found" is no proof. Other projects, pages on a server and names that a program makes are not seen. If an import is missing, what stands behind it is not known either.
- "No value was found here" can mean that a package gives it.
- Mixins and loops of SCSS and Less are not run, so classes that they make are listed by how they begin, or not at all.
- A `tailwind.config.js` is a program. It is not run, and its names are not known.
- Classes cannot be renamed.
