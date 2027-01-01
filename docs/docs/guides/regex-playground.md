---
title: Regex Playground
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Regex Playground

Try a regular expression on a text, see what it takes and why, and put it back into your code. This is part of the bundled extension **Regular expressions** (`sorite.regex`), which is on at first.

<ThemedImage
  alt="The Regex Playground beside a Python file: a pattern taken from the code, a text with its matches marked, the result of a replacement, and each match with its groups"
  sources={{
    light: useBaseUrl('/img/docs/guides/regex-playground/text-light.png'),
    dark: useBaseUrl('/img/docs/guides/regex-playground/text-dark.png'),
  }}
/>

## Which engine {#engine}

Everything in this window is done by **Rust's `regex` engine**, which is built into Sorite. The window always names it, with its version. For Rust code it is the engine that your program has.

Python, JavaScript, Java, C# and C++ programs use engines of their own, and these can answer differently. When a pattern comes from such a file, the window says so. **Explanation** lists what it knows to differ. Look-around and back references do not exist in Rust's engine, so a pattern with them is refused here although your program takes it.

## Open a pattern from code

Put the caret in the string with the pattern and choose **Open in Regex Playground** in the menu of the editor or in the command palette. JavaScript and TypeScript patterns between slashes work too, and bring their flags `i`, `m` and `s`.

You see the pattern as the program has it, without the escapes of the string: `"\\d+"` in Java is `\d+` here. It works in Rust, Python, JavaScript, TypeScript, Java, C# and C++ files. A string that is put together while the program runs cannot be opened.

When you change the pattern, **Put Back…** shows the change to the file before it is made. The pattern is written the way that its string needs it. If you have edited the file since, open the pattern again from there.

To begin without code, run **Show Regex Playground**.

## Flags

| Flag | Means |
|---|---|
| `i` | Upper and lower case are the same |
| `m` | `^` and `$` stand at each line, not only at the ends of the text |
| `s` | `.` takes line ends too |
| `x` | Blanks and `#` comments in the pattern do not count |
| `u` | `\w`, `\d`, `\s` and `\b` know all scripts. On at first |

## Text

Type or paste a text. Its matches are marked while you write, and listed below with their groups. Choose one to select it in the text.

Turn on **Replace with** to see the text with every match replaced. `$1` or `${name}` stands for a group, and `$0` for the whole match. Write `${1}a` when a letter or a digit follows, and `$$` for a dollar sign.

## Test Cases

<ThemedImage
  alt="Test cases in the Regex Playground: three lines that should match and two that should not, one of them failing"
  sources={{
    light: useBaseUrl('/img/docs/guides/regex-playground/cases-light.png'),
    dark: useBaseUrl('/img/docs/guides/regex-playground/cases-dark.png'),
  }}
/>

Write lines that should match, and lines that should not. Each line is a text of its own. Sorite says how each one goes. A line matches when the pattern is found anywhere in it: use `^` and `$` to ask for the whole line.

**Save…** writes the pattern, its flags, the text, the replacement and the cases to a new file, which you save where you like. To go on with it later, open that file and choose **Load**.

## Explanation

<ThemedImage
  alt="The explanation of a pattern in the Regex Playground: first what other engines do otherwise, then each part of the pattern in words"
  sources={{
    light: useBaseUrl('/img/docs/guides/regex-playground/explanation-light.png'),
    dark: useBaseUrl('/img/docs/guides/regex-playground/explanation-dark.png'),
  }}
/>

Each part of the pattern in words. Above it stands what other engines do otherwise, and a warning about a repetition in a repetition such as `(a+)+`. Rust's engine is never slow with these, but the other ones can need a time that doubles with each character.

These notes come from reading the pattern. They name common differences, not all of them.

## Limits

- A pattern can have 16 KiB and a text 64 KiB. The first 1,000 matches are shown.
- After two seconds no further match is looked for, and the window says that there may be more. A very large pattern on a long text is refused.
- What you type stays on your computer. It is kept until Sorite ends and saved only when you choose **Save…**.
