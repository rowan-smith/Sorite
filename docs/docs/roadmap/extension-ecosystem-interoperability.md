---
title: Extensions of other editors (assessment)
sidebar_label: Extensions of other editors
---

# What Sorite could use from VS Code, Open VSX and IntelliJ

:::info[Status]

Phase 4 package P4-036A, 2026-12-26. **An assessment. Nothing here is in the product and nothing is decided.** The owner asked for it on 2026-12-26, with two limits: no compatibility with the whole IntelliJ Platform, and no other IDE platform inside Sorite. Facts about other products were read from their own pages on that day. Remarks on licences are engineering notes, not legal advice.

**Owner decision, 2026-12-27:** converters and a shared snippet engine are approved for Phase 5; hosting VS Code extensions and Open VSX are put off, and running IntelliJ plugins stays excluded ([record](./phase-4-validation.md#p4-036a-owner)).

:::

## Answer first

| What | Recommendation |
|---|---|
| Colour themes, file icons, key bindings, snippets from a file the person has | **Yes, by converting them once.** No code runs. Icons are planned already; the others are small, except that snippets need an engine Sorite lacks |
| Language servers and debug adapters behind VS Code extensions | **Already possible** through [declared adapters](../architecture/platform/extension-platform.md). Worth a guide, not new code |
| TextMate grammars | **Evaluate separately.** Most data-only extensions are grammars, but they need a second highlighter beside Tree-sitter |
| Running VS Code extensions in a JavaScript host | **Not now.** It is what most popular extensions need, and it cannot keep the rule that no third-party code runs without verified containment |
| Open VSX as a source to install from | **Not now.** Useful only once there is something to run, and it needs its own approval |
| Microsoft's Marketplace | **No.** Its terms exclude other products |
| IntelliJ themes, keymaps and live templates | **Possible the same way as VS Code's.** Plugins with code: no |

No decision record is proposed: nothing here changes the architecture. If the owner approves a JavaScript host or a registry, each needs one.

## What popular extensions are made of {#sample}

The manifests of the 300 most downloaded extensions on Open VSX were read on 2026-12-26 (26,137 were listed). Only `package.json` was read; no extension was downloaded or run. An extension **has code** when it names a `main` or `browser` entry.

| | Extensions | Share of the sample's downloads |
|---|---|---|
| With code | 253 (84%) | 95% |
| Data only | 47 (16%) | 5% |

Of the 47, 9 translate VS Code itself and are of no use elsewhere. 27 bring a grammar, 12 snippets, 4 a colour theme, 1 file icons, 1 key bindings. 22 of the 47 are languages that VS Code has built in, listed there for editors that do not.

| Of the 253 with code | Extensions |
|---|---|
| Also hold data that could be used without the code (languages, grammars, snippets, themes, keys, JSON schemas) | 178 |
| Name `vscode-languageclient`, so a language server does much of the work. A lower bound: not every manifest lists it | 79 |
| Show a view of their own | 109, of which 61 a web page |
| Bring a debugger | 35 |
| Bring an editor of their own, usually a web page | 30 |
| Offer chat or tools for language models | 29 |

So converting data helps with looks and habits. It does not bring the extensions people name first, such as GitLens, Docker, Jupyter or the AI assistants.

**Limits of the sample.** Downloads on Open VSX come partly from products that install extensions by themselves, and it is a different selection from Microsoft's store. "Useful data" was judged from the names of the contribution points, not by trying each.

## Data that can be converted {#data}

[VS Code's contribution points](https://code.visualstudio.com/api/references/contribution-points.md) are JSON in `package.json`; a `.vsix` is a ZIP file. Sorite already reads one kind by plan: `sorite pack import` for [file icons](../architecture/appearance-packs.md#11-offline-importer) (P5-010).

| VS Code | In Sorite today | What a converter needs | Loss |
|---|---|---|---|
| `themes` | `color_themes`, with contrast checked | A table from VS Code's colour names and TextMate scopes to Sorite's roles | Sorite has fewer roles. Scopes without a match take the nearest. Safety colours are never taken over |
| `iconThemes` | `icon_packs` | Planned | Fonts and PNG files are dropped and reported |
| `keybindings`, or the person's `keybindings.json` | `keymaps` | A table of command names, and the `when` conditions Sorite knows | Keys for commands of other extensions are dropped and reported |
| `snippets` | **Nothing.** Snippets from language servers lose their placeholders | An engine for placeholders first, then a contribution point | Variables of VS Code that have no meaning here |
| `jsonValidation` | `schemas` | A copy | Addresses instead of files are refused: Sorite does not fetch them |
| `languages` | `languages` | Names, endings, comments and brackets | Without a grammar there is no colour |
| `grammars` | **Nothing.** Sorite uses Tree-sitter | See below | |
| `problemMatchers` | **Nothing** as data | A contribution point | |
| `configuration`, `commands`, `menus`, `views` | Points of the same name | Of no use without the code behind them | |

A converter must hold to what the icon importer already promises: it works on a file the person chose, runs nothing, fetches nothing, bounds what it reads, passes the ordinary checks of a package, reports everything it dropped, and records source and licence. The result is for the person's own use. Sorite does not hand it on, and nothing is bundled.

**Grammars.** TextMate grammars would give colour to many small languages at once. Against that stand a second highlighter with its own regular expressions, which can be slow on hostile input, and no structure for folding or outlines. The [runtime evaluation](./extension-runtime-evaluation.md) noted the same. This belongs to P4H-012 (packaged grammars), where the alternative, Tree-sitter grammars as WebAssembly, is compared with it.

## Language servers and debug adapters {#servers}

For many languages the extension is a thin layer over a server that also exists alone. Sorite starts such a server today when an extension declares it as an adapter, the person has it installed, and agrees to the program. Sorite's own languages use rust-analyzer, clangd, js-debug and others alone as well.

Taking the server **out of a VSIX** is not recommended. Where it lies differs in each extension, the layer in front often passes settings and commands the server needs, and some licences allow it only inside Microsoft's products. A guide that lists servers which can be installed on their own, and how to declare them, gives most of the benefit without new code.

## A JavaScript host {#host}

This would be a process with Node.js that offers the `vscode` module, as Eclipse Theia does.

| Question | Finding |
|---|---|
| How much interface? | The types of VS Code 1.150 ([`@types/vscode`](https://www.npmjs.com/package/@types/vscode), MIT) have 21,523 lines: 15 namespaces, 156 functions, 123 classes, 306 interfaces, 65 enumerations. New versions came about weekly this autumn |
| Does anyone have it? | [Theia](https://theia-ide.org/docs/faq/) supports most extensions and publishes a [comparison for each version](https://eclipse-theia.github.io/vscode-theia-comparator/status.html). Its plugin package alone is 10 MB unpacked and needs 31 other packages of Theia, its editor among them, so it is not a part one can simply take out |
| A useful subset? | Languages, diagnostics, commands, settings and output would serve the 79 or more extensions built on a language server, which Sorite can mostly start directly. The others need views, web pages and custom editors, so the subset with the best cost helps least |
| Cost at run time? | In the [prototypes](./extension-runtime-prototypes.md) one small JavaScript extension took 35 MiB and 22 ms to start. The host, and Node.js itself, come on top |
| Web pages of extensions? | 61 of the 300 show one beside their views. The preview host could draw them, but each is a page by a third party with its own messages to the code |
| Licence? | VS Code's source is MIT. Theia is EPL-2.0 or GPL-2.0 with an exception; whether parts may go into an AGPL product is a legal question to ask before any use |

**Security is the reason to wait.** VS Code says its extension host ["has the same permissions as VS Code itself"](https://code.visualstudio.com/docs/configure/extensions/extension-runtime-security.md). Existing extensions rely on that: they open files, start programs and use the network directly through Node.js. A host that takes these away breaks most of them, and one that leaves them is what the owner ruled out on 2026-12-26: third-party code without verified containment. An operating system can restrict such a process, which was tried here on Linux only.

**If it is wanted later**, it would be a third carrier behind the interface of [ADR 0116](../adr/0116-executable-extension-runtime.md): a supervised process for each extension, the same checked host calls, grants, deadlines and lifecycle, off by default, and only on systems whose restriction was verified. The shared contracts need nothing for this today. One thing keeps the door open at no cost: they must not name WebAssembly types, and they do not.

## Registries {#registries}

**Microsoft's Marketplace** is for Microsoft's products. Its [terms](https://www-1.nuget.org/policies/Terms) (December 2026) allow its offerings to be installed and used only with Visual Studio, VS Code, GitHub Codespaces, Azure DevOps and their successors, and forbid automated collection. Sorite should neither connect to it nor show people how to.

**Open VSX** is run by the Eclipse Foundation and open to other editors.

- **Free or paid.** It stays [free for individual developers and open source projects](https://newsroom.eclipse.org/node/43804). Since 21 April 2026 there is a paid service for products that build on it at scale; the page gives no prices. [Limits by tier](https://blogs.eclipse.org/node/8762) are being introduced; no numbers were published on that page. Sorite would have to ask which it is.
- **Licences** differ for each extension. The [FAQ](https://www.eclipse.org/legal/open-vsx-registry-faq/) says that all must have one, not that it must be open source. In the sample 39 manifests named none and 82 only point to a file.
- **Malicious extensions** were found there in several waves since late 2025. [Checks before publication](https://socket.dev/blog/open-vsx-begins-implementing-pre-publish-security-checks) began in 2026. By their own account they cannot reliably catch an update from a stolen account.

Sorite has no registry of its own and installs from files after a review ([ADR 0113](../adr/0113-local-extension-packages.md)). A connection to Open VSX would need, besides approval: consent before the first request, no request in the background, a fixed version with its checksum, the same review as a file, and a way to act on a withdrawn extension. For data alone that is a lot; a person can download a `.vsix` and convert it.

## IntelliJ {#intellij}

| What | Form | In Sorite | Recommendation |
|---|---|---|---|
| Themes | [`.theme.json`](https://plugins.jetbrains.com/docs/intellij/theme-structure.html.md) for the window, XML for the editor's colours | `color_themes` | Convert the editor's colours; the window's keys name parts of a Swing interface, so only a few carry over |
| Keymaps | XML, with IntelliJ's names of actions | `keymaps`; an IntelliJ keymap is bundled already | Convert the person's own changes on top of it |
| Live templates | [XML](https://www.jetbrains.com/help/idea/sharing-live-templates.html.md), with variables that call functions | Nothing | With the snippet engine; templates that use functions of the platform are reported and dropped |
| Tools a plugin starts, such as linters and servers | Programs of their own | Adapters, tasks | As with VS Code: declare the tool, not the plugin |
| Plugins with code | Java classes against the IntelliJ Platform | Nothing | **No.** Excluded by the owner, and it would need that platform |

JetBrains' [Marketplace agreement](https://jetbrains.com/legal/docs/plugins_site/terms-of-use) (2.0, February 2024) describes plugins as made for JetBrains products. No sentence was found that allows or forbids use elsewhere, so this stays an open question. Converting files the person exported from their own IDE does not touch it.

## What it would cost {#cost}

Rough sizes to compare the options, not promises.

| Option | Size | New risk | Helps |
|---|---|---|---|
| Convert colour themes and key bindings (VS Code, IntelliJ) | Small: two tables and a report each, on top of the icon importer | Reading an untrusted file, already bounded for packages | People who move to Sorite |
| Snippets with placeholders, then their conversion | Medium: the engine is an editor feature that language servers would use too | None beyond the above | Everybody, not only people who move |
| Guide to declaring a server that exists alone | Small, documents only | None | Languages Sorite does not bring |
| TextMate grammars | Medium | Slow expressions; two highlighters | Many small languages |
| Open VSX | Medium, and running duties | Supply chain, availability, terms | Little without a host |
| JavaScript host | Very large, and it never ends: the interface changes all the time | Third-party code with wide rights | Most popular extensions, partly |

## Questions for the owner {#questions}

1. **Converters.** Add colour themes and key bindings of VS Code and IntelliJ to the importer of P5-010? *Recommended.*
2. **Snippets.** Plan placeholders in the editor as a feature of its own, with conversion after it? *Recommended, in Phase 5.*
3. **JavaScript host and Open VSX.** Leave both closed until third-party code runs in Sorite's own runtime with verified containment, and decide then with what people ask for? *Recommended.*
