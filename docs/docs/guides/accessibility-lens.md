---
title: Accessibility
description: See missing names, labels and texts, wrong ARIA and weak contrast while you write HTML, Vue, Svelte and React, and look at a whole folder.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Accessibility

**Sorite Accessibility Lens** tells you while you write what people who use a screen reader, the keyboard or larger text would miss. It reads the source of HTML, Vue, Svelte and React files. It opens no page, starts no browser, and works in a folder that you have not trusted.

<ThemedImage
  alt="index.html of a tea shop with marks at an image and a link, and the Accessibility window below it: findings in groups by rule, such as images without a text."
  sources={{
    light: useBaseUrl('/img/docs/guides/accessibility-lens/folder-light.png'),
    dark: useBaseUrl('/img/docs/guides/accessibility-lens/folder-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Sorite Accessibility Lens** and enable it.

## While you write

Findings of open files are marked in the editor and listed in **Problems**, beside those of other tools. Their source is **Accessibility**.

- A **warning** is wrong as it is written.
- An **information** is something that the source alone does not tell. Have a look.

Some findings have a fix. Put the caret on the finding and press **Ctrl+.** for **Quick Fix**, as for other problems. You see the change before it is made.

## Look at a whole folder

Run **Show Accessibility** from the command palette (**Ctrl+Shift+P**). Sorite looks at every file of the open folders and lists what it found, by rule. Choose a finding to see why it matters and what helps.

<ThemedImage
  alt="A finding is chosen: the image of the tea has no alt text. Beside the list are its line, buttons to go there, to fix it and to allow it, why it matters, and a link to the rule of the W3C."
  sources={{
    light: useBaseUrl('/img/docs/guides/accessibility-lens/finding-light.png'),
    dark: useBaseUrl('/img/docs/guides/accessibility-lens/finding-dark.png'),
  }}
/>

- The button with the arrows looks again. The window then says how many findings are new and how many are gone. A line that only moved is neither.
- **Open as Text** makes a new text with all findings, the files that were looked at and the version of the rules. Save it to compare it with a later one.

## When a finding may stay {#allow}

Put the caret on it and run **Allow Accessibility Finding…**, or choose **Allow…** in the window. Say why. Sorite writes a comment at the element, after you have seen the change:

```html
<!-- a11y-ignore image-alt: The caption says the same -->
<img src="scale.svg">
```

In React files the comment is in the element: `<img /* a11y-ignore image-alt: … */ src={scale} />`. It counts for this element and this rule only. Without a reason it does not count. The window keeps these findings under **Allowed**.

To switch a rule off for a folder, or to make it an error, use the [inspection settings](./inspections.md) with names such as `Accessibility/image-alt`.

## What it reads {#reads}

| Files | |
|---|---|
| `.html`, `.htm`, `.xhtml` | Pages and parts of pages. In a template, such as `{{ name }}` or `<?php … ?>`, what the template puts there is not known. |
| `.vue`, `.svelte` | The template. |
| `.jsx`, `.tsx`, `.js` with elements | The elements of React and libraries like it. |

Files that your version control ignores, packages, generated files and files over 2 MiB are not looked at with the folder.

## What it cannot tell {#limits}

- **No finding does not mean that a page is accessible.** Many things can only be found by using it: with a keyboard, with a screen reader, and with people who do. Sorite gives no score and no certificate.
- What an expression, a component or a template gives is not known. Then nothing is said, or that you should have a look.
- The outermost element of a Vue component gets what is written where the component is used. There you are only asked to have a look.
- **Contrast** is only known when both colours are in the `style` of the elements. Colours of a style sheet are not looked up, because the page decides which rule wins.
- A part with `aria-hidden` and a class, such as a closed dialog, is taken to be out of sight.
- Things that a style sheet hides, and things that a program does, such as moving the focus, are not seen.
- It is no check of a running page.

## The rules {#rules}

They are written for Sorite. Most follow a rule that the W3C publishes, and were tried with the W3C's own examples.

### Image without a text {#image-alt}

`image-alt`. WCAG 2.2, 1.1.1; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/23a2a8/).

Somebody who cannot see the image is told nothing, or its file name. Say with alt what it shows, or write `alt=""` if it is only decoration.

### Button without a name {#button-name}

`button-name`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/97a4e1/).

A screen reader says only “button”. Put text in it, or `aria-label` if it only has an icon.

### Link without a name {#link-name}

`link-name`. WCAG 2.2, 2.4.4; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/c487ae/).

A screen reader says only “link”, or reads the address. Put text in it, or a text for its image.

### Field without a label {#field-label}

`field-label`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/e086e5/).

Nobody who hears the page knows what to put in. Use a label element for it, or `aria-label`.

### Frame without a title {#frame-title}

`frame-title`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/cae760/).

A frame is told by its title. Without one nobody knows if it is worth going into.

### Heading without text {#empty-heading}

`empty-heading`. WCAG 2.2, 1.3.1; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/ffd0e9/).

Many people move through a page by its headings. An empty one leads nowhere.

### Heading leaves out a level {#heading-order}

`heading-order`. Good practice, no criterion of WCAG.

People who move by headings think that a part is missing. Use the next level, and change its size with a style.

### Page without a language {#page-language}

`page-language`. WCAG 2.2, 3.1.1; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/b5c3f8/).

A screen reader needs the language to speak it rightly. Write it on the html element, such as `lang="en"`.

### Language that is none {#language-tag}

`language-tag`. WCAG 2.2, 3.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/de46e4/).

A screen reader goes on with the wrong voice. A language is written as en, de or pt-BR.

### Page without a title {#page-title}

`page-title`. WCAG 2.2, 2.4.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/2779a5/).

The title is what is told first, and the name of the tab. Put a title element in the head.

### Page that cannot be made larger {#page-zoom}

`page-zoom`. WCAG 2.2, 1.4.4; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/b4f0c3/).

People who do not see well enlarge a page. Leave out `user-scalable=no`, and a maximum-scale under 2.

### Page that goes away by itself {#page-refresh}

`page-refresh`. WCAG 2.2, 2.2.1; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/bc659a/).

Somebody who reads slowly loses the place. Let people do it by themselves.

### Role that there is not {#aria-role}

`aria-role`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/674b10/).

A role that is not known does nothing, so the element is told as something else than it is.

### ARIA attribute that there is not {#aria-attribute}

`aria-attribute`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/5f99a7/).

An attribute that is not known does nothing. Mostly its name is written wrongly.

### ARIA value that there is not {#aria-value}

`aria-value`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/6a7281/).

With a value that is not known the attribute does nothing.

### Role without what it needs {#aria-needed}

`aria-needed`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/4e8ab6/).

An element with this role has to tell its state as well. An element of HTML does so by itself.

### Hidden, but the keyboard goes there {#hidden-focus}

`hidden-focus`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/6cfa84/).

The keyboard stops where a screen reader has nothing to say. Hide it from both, or from neither.

### Something to use inside of a button or image {#focus-inside}

`focus-inside`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/307n5z/).

What is in there is told as one thing, so nobody hears of the inner one.

### Menu entry without a name {#menu-item-name}

`menu-item-name`. WCAG 2.2, 4.1.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/m6b1q3/).

A screen reader says only “menu item”.

### Value of autocomplete that there is not {#autocomplete}

`autocomplete`. WCAG 2.2, 1.3.5; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/73f2c2/).

A browser can help people to fill in their own data only when it knows what a field is for.

### Text that hardly stands out {#contrast}

`contrast`. WCAG 2.2, 1.4.3; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/afw4f7/).

Text needs a contrast of 4.5 to 1 to what is behind it, and large text of 3 to 1.

### Only the mouse can use it {#click-only}

`click-only`. WCAG 2.2, 2.1.1.

The keyboard does not reach it, and nobody is told that it does something. Use a button element.

### Order of the Tab key is changed {#tab-order}

`tab-order`. WCAG 2.2, 2.4.3.

A `tabindex` over 0 comes before everything else on the page. Use 0, and put the element where it belongs.

### Names an element that there is not {#missing-id}

`missing-id`. WCAG 2.2, 1.3.1.

A label or description is lost when the element that it names is not there.

### Two elements with one id {#duplicate-id}

`duplicate-id`. WCAG 2.2, 4.1.2.

A label that names this id goes to the first of them only.

### Video without captions {#captions}

`captions`. WCAG 2.2, 1.2.2; [rule of the W3C](https://www.w3.org/WAI/standards-guidelines/act/rules/f51b46/).

Somebody who cannot hear needs captions. Give them with a track element, unless there is nothing to hear or the player has them.
