---
title: Translations
description: See translation files side by side, find what is missing or does not fit, go from a key in the program to its texts and back, and change them after a review.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Translations

**Sorite Localization** puts the files of each language beside another. It shows which texts are missing, which have a wrong placeholder, and where the program uses a key. All of it happens on your computer: no text is sent to a translation service, and nothing of your project runs.

<ThemedImage
  alt="The Translations window lists the keys of a shop with the English and the German text. One key has no German text yet, and a field to write it is open beside the table."
  sources={{
    light: useBaseUrl('/img/docs/guides/localization/table-light.png'),
    dark: useBaseUrl('/img/docs/guides/localization/table-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Sorite Localization** and enable it.

## Files that are read {#files}

| Format | Found by |
|---|---|
| .NET resources | `Texts.resx` with `Texts.de.resx` beside it |
| JSON, also nested, and `.arb` of Flutter | `locales/de.json`, `locales/de/shop.json`, `_locales/de/messages.json`, `app_de.arb` |
| gettext | `locale/de/LC_MESSAGES/shop.po`, `po/de.po` and the template `shop.pot` |
| Java | `messages.properties` with `messages_de.properties` beside it |
| Android | `res/values/strings.xml` with `res/values-de/strings.xml` |

Files that your version control ignores, packages such as `node_modules`, and files over 4 MiB are not read.

Each language is compared with the file that has no language in its name. Where there is none, it is compared with English. Choose another language under **Language to compare with** in the settings of the extension. gettext files are compared with their template, and without one each file is looked at by itself, because it holds the text of the source too.

## The Translations window {#window}

Run **Show Translations** from the command palette (**Ctrl+Shift+P**). When a translation file is open, the window starts with it.

- **All**: every key with both texts.
- **Missing**: keys that the chosen language has no text for.
- **Problems**: what does not fit, in every language.
- **No Use Found**: keys that no source was found to ask for.
- **Not in a File**: keys that a source asks for and no file has.

Choose a row to see the text in all languages and the places that use it. Write into the field and choose **Save Text…**. What you write stays there while you look at other keys. **Accept the Guess…** takes the `fuzzy` mark off a gettext text.

You can also add, rename and remove a key and add a language. Sorite shows each change before it is made, and you can undo it. Comments, order and line ends of the files stay as they are.

**Rename Key…** changes the key in every language and in the sources that ask for it. It is refused when that would not be safe: a file cannot be read as a whole, two sets of files have the same key, or a tool of .NET writes a class after the keys.

## From the program to the text, and back {#navigation}

- Put the caret in a key between quotes, such as `t("basket.title")`, and use **Go to Definition** (**F12**).
- For a name such as `Texts.Title` or `R.string.title`, **Go to Definition** goes where your language server says. **Go to Translation** goes to the text.
- In a translation file, **Find References** lists the places that ask for the key.

Sources in JavaScript, TypeScript, Vue, Svelte, C#, Visual Basic, Razor, XAML, Java, Kotlin, Python, C, C++, PHP, Dart and HTML templates are read. Sorite looks for the usual ways to ask for a text. It finds them in the text of the source and not by a compiler, so a way of your own may be missed.

## What is marked in the editor {#marks}

<ThemedImage
  alt="A German JSON file in the editor with a mark at a text that uses another placeholder than the English one."
  sources={{
    light: useBaseUrl('/img/docs/guides/localization/editor-light.png'),
    dark: useBaseUrl('/img/docs/guides/localization/editor-dark.png'),
  }}
/>

### There is no text {#missing-text}

`missing-text`. In the file that all are compared with, the mark names the languages without a text. Where a wider language has one, such as `de` for `de-AT`, that text is used and nothing is marked. Switch **Mark keys without a text** off in the settings if your translators do this at the end.

### Somebody has to look at the text {#unsure-text}

`unsure-text`. gettext marked it as `fuzzy`: it was guessed from a text that was like it.

### The text is empty {#empty-text}

`empty-text`. The key is there and its text is not.

### Only this language has the key {#extra-key}

`extra-key`. The key may have been removed or renamed in the other file.

### The key is there twice {#duplicate-key}

`duplicate-key`. Only one of the texts is used.

### The placeholders are not the same {#placeholders}

`placeholders`. The text lacks a place such as `{0}`, `{{name}}`, `%1$s` or `%(name)s`, or has one that the program does not fill. Each format is read by its own rules. Where a text for one thing says "one" in words, no number is asked for.

### The plural forms are not complete {#plural-forms}

`plural-forms`. Polish needs other forms than English. Sorite knows them for the languages of the Unicode plural rules.

### The message cannot be read {#broken-message}

`broken-message`. The file or a message with `{count, plural, …}` is not written as it should be. Texts after such a place may be missing in the window.

To switch a mark off or make it an error, use the [inspection settings](./inspections.md) with names such as `Translations/extra-key`.

## Limits {#limits}

- Keys that are put together while the program runs, such as ``t(`kind.${name}`)``, are counted but not known. So a key under **No Use Found** may still be used.
- **Not in a File** can list words that only look like a key, such as the names of values in Java's `bundle.getString("name")`.
- Texts with tags in them are shown, and changed in the file.
- With gettext a new text begins in the source. Its own tools put it into these files.
- Sorite reads up to 5,000 translation files and 64 MiB of them, and says so when there are more.
- Translations in PHP arrays, YAML, XLIFF and iOS files are not read yet.
