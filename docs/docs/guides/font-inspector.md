---
title: Font Inspector
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Font Inspector

Open a font file in a tab: your own text in it, what it can do, every character that it has, and which ones it lacks. Compare two fonts. This is the bundled extension **Font Inspector** (`sorite.font-inspector`). It is off at first: switch it on in **Extensions**.

<ThemedImage
  alt="The tab of the variable font Inter: its names, axes and styles on the left, sliders for optical size and weight on the right, and below them a text in several sizes"
  sources={{
    light: useBaseUrl('/img/docs/guides/font-inspector/text-light.png'),
    dark: useBaseUrl('/img/docs/guides/font-inspector/text-dark.png'),
  }}
/>

## Open a font

Open the file in the Project window or with **Go to File**. While the extension is off, a font opens as it did before.

| File | Read | Drawn |
|---|---|---|
| TTF, OTF | Yes | Yes |
| TTC, OTC | Yes, each font in it | Yes, the one you choose |
| WOFF | Yes | Yes |
| WOFF2 | Only that it is one, and its size | No: open the TTF, OTF or WOFF file of the same font |

The left side lists the names, weight, heights, axes, styles, features, scripts and tables, and whether the font says that it may be embedded.

Sorite does not install the font. It is drawn from the file alone, and only in this tab.

## Try a text

**Sample Text** shows a text from 12 to 64 points. Write your own in the field above it, up to 1,000 characters.

To see what you are working on, select it in the editor and run **Show Selection in Font**. It opens in the font that you opened last.

- **Axes.** A variable font has a slider for each axis, and a list of the styles that it names.
- **Features.** Open **Features** to switch ligatures, number styles, alternates and others on and off. Features that a script needs to be right are not listed, as they always apply.
- **Reset** goes back to the font as it is.

## What a font lacks

The line under the text names the characters that the font does not have. In the drawing, they are the boxes that the font has for them. No other font steps in, as one would on a page or in the editor.

A font can have every character of a text and still not join or place them well. Look at the drawing too. Other systems can also draw the same font a little differently.

## Characters

<ThemedImage
  alt="The Cyrillic characters of a font in a table. One is chosen, and is shown large below with its code and name"
  sources={{
    light: useBaseUrl('/img/docs/guides/font-inspector/characters-light.png'),
    dark: useBaseUrl('/img/docs/guides/font-inspector/characters-dark.png'),
  }}
/>

**Characters** lists all that the font has. Show one script only, or type a character or its code in **Find**. Click one to see it large, with its name.

After a click, the arrow keys, `Page Up`, `Page Down`, `Home` and `End` move through the table.

## Compare two fonts

Open one font, choose **Compare With…** and name the other.

<ThemedImage
  alt="Two fonts compared: what differs in their facts, which characters of the text one of them lacks, and the text in both, one below the other"
  sources={{
    light: useBaseUrl('/img/docs/guides/font-inspector/compared-light.png'),
    dark: useBaseUrl('/img/docs/guides/font-inspector/compared-dark.png'),
  }}
/>

The text is shown in both, one below the other, with how many characters only one of them has. In **Characters**, choose **Only in …** to list those. The other font is shown with the axes and features that you chose in its own tab.

## Limits

- Files up to 64 MiB, and 64 fonts in a collection.
- Of a font with its own colours, what the editor can draw is shown in colour. Other colour formats may be missing or plain.
- A damaged font says so. If drawing takes more than 10 seconds, it is given up.
- The font must be in an open folder. Nothing is fetched from the web.
