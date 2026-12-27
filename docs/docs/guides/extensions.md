---
title: Extensions
---

# Extensions

The **Extensions** tool window lists every installed extension, shows what each one does and asks for, and holds its settings. Open it with **Manage Extensions** in the toolbar's settings menu, the application menu or the command palette. It opens in the left dock.

## Finding an extension

- Type in the search field to match names, ids, descriptions, authors, publishers, categories and tags. Terms starting with `@` filter: `@bundled`, `@thirdparty`, `@enabled`, `@disabled`, `@category:editor`, `@author:sorite`, `@sort:status` and so on. A term Sorite does not understand is shown below the field and ignored.
- The chips below the field add or remove those filters for you, with how many extensions each one would list. A chip for a state appears only while something is in it.
- The filter button holds the sort order and the author and publisher pickers. Sorting by activation time lists the slowest first; extensions that have not activated come last. Sorting by memory or CPU lists the extensions whose own processes use most; extensions with no processes of their own come last.
- **Clear filters** (the cross) drops every filter and the sort and keeps what you typed.
- Arrow keys move through the list; the details of the selected extension are shown below it.

![The Extensions view with filter chips (Bundled 14, Enabled 12, Active 5, Inactive 7, Languages 8, Version control 1 and others): Git is active, C and C++ is inactive.](/img/docs/guides/extensions/extensions-view-dark.png)

## Active and inactive

An enabled extension is **Inactive** until something needs it, then **Active**. The bundled language extensions wake when you open one of their files, open a folder with one of their build files at the top (for example `Cargo.toml` or a `.csproj`), or when project discovery finds one of their projects. While inactive, a language extension still recognises and highlights its files and finds its projects, so nothing waits for it. The **Active** and **Inactive** chips list each group; a disabled extension is never woken.

## Turning an extension on or off

Select it and press **Enable** or **Disable**. Disabling stops what the extension contributed at once.

Git is an extension too: **Git** wakes when version control is first used, and disabling it leaves your repositories as plain folders while version control keeps working for any other provider. A running Git operation is listed in the disable prompt and stops.

![Git selected in the Extensions view: Active, version control, five capabilities, activated by the version control window.](/img/docs/guides/extensions/git-extension-dark.png)

Themes and keymaps other than Sorite's own are extensions too. Disabling the one you selected switches to Sorite's theme or keys at once; your choice is kept and comes back when you enable it again.

![Solarized Editor Themes disabled in the Extensions view: the editor is back in Sorite's dark theme.](/img/docs/guides/extensions/theme-pack-disabled-dark.png)

When disabling would do more than that, Sorite asks first, for example *Disable Rust?*. The prompt lists the extensions that need it (they are disabled too), the runs and debug sessions of its languages that stop, and files with unsaved changes, which stay open as plain text with your edits. **Cancel** changes nothing. Settings and permissions are kept either way.

![The Disable Rust? prompt: Cargo Helper is disabled too, and main.rs stays open as plain text.](/img/docs/guides/extensions/disable-prompt-dark.png)

Until the stopped work has ended the extension shows as stopping and cannot be turned on again. If something it started has not ended after 10 seconds it shows **Disable failed** with what is still running; press **Disable** again to retry. Output a stopped run prints afterwards is not kept, so it cannot report problems for an extension that is off.

### Per workspace

An extension can be on in one workspace and off in another. Its details have an **Enablement** section with two choices: **All workspaces** and **This workspace**. Each one is **Not set**, **Enabled** or **Disabled**. The workspace choice wins over the all-workspaces choice. That one wins over the profile's defaults, and those win over Sorite's own defaults. The first line says what decided it, for example *Enabled by this workspace*. When you switch workspaces, the right set applies at once, without a restart. **Enable** and **Disable** change the choice that decides now, so the workspace choice changes if this workspace has one.

![Rainbow Brackets in the Extensions view: enabled by this workspace, not set for all workspaces (disabled by default).](/img/docs/guides/extensions/workspace-enablement-dark.png)

These choices are kept in your own settings under the workspace's path, never in the workspace, so a repository you clone cannot turn anything on. They do not override anything that keeps an extension from running: permissions not allowed in this workspace, an incompatible or broken package, workspace trust, or a required extension that is off. The section then says why it is not running. Turning off an extension that others need, or one with running work, asks first, as **Disable** does. The extensions that need it are then turned off in the same place.

An extension that asks for permissions waits until you allow them in this workspace. Sorite shows its own prompt, for example *Allow Blame Lens?*, with each permission, what it lets the extension do, the reason the extension gives, and any programs it would start. **Allow** grants exactly what the prompt showed; if the extension changed meanwhile, nothing is granted and you are asked again. **Don't Allow** leaves it waiting; **Review Permissions…** in its details asks again.

:::note
The reasons come from the extension itself. Turning the extension off withdraws its permissions.
:::

### Programs a built-in extension can use {#optional-programs}

Some built-in extensions do more with a program you installed yourself. Their page then has a section **Optional Programs**. Nothing starts until you press **Allow…**, and the extension works without it.

![Dockerfiles and Compose files in the Extensions view: its optional program docker-language-server, with Allow….](/img/docs/guides/extensions/optional-program-dark.png)

The prompt names the program, where it is and what it does. It counts for this workspace. **Withdraw** stops the program and asks again next time. If the program changes, for example after an update, you are asked again too.

### Why it runs and what went wrong

The **Diagnostics** section of an extension's details answers four questions:

- **What is it running?** Its runs, debug sessions and version control operations, and the processes its features started. A language server that several extensions use names the others.
- **What do those processes use?** Memory and CPU as the system reports them, refreshed every 2 seconds while you look. A process that several extensions share is marked, and counts towards none of them.
- **How did its programs fare?** How often each language server was started, could not start or ended badly.
- **What happened to it?** Its last 16 events, newest first: what woke it and how long registering it took, when it was turned on or off, and errors such as a language server that crashed. The same error in a row is shown once, with a count.

![The Rust extension's Diagnostics: its rust-analyzer process with its memory and CPU, and that a Cargo.toml in the workspace activated it.](/img/docs/guides/extensions/diagnostics-dark.png)

Extensions registered in one go share one time, and the entry says how many there were. The history starts when Sorite starts and is not saved.

An extension's data and work inside Sorite share Sorite's own memory and CPU. Those are not measured for each extension, and the section says so instead of giving an estimate.

## Extension profiles {#profiles}

A profile is a named set of extensions for a kind of project, such as Python, Spring Boot or a Minecraft plugin. When you open a folder, Sorite looks at which profiles fit it. If one names an extension that is off, you get one quiet notice, and a line above the extension list says so.

Press **Review** on that line, the **Extension profiles** button beside the search field, or run **Show Extension Profiles** from the command palette.

![The Profiles page: SQL is suggested because the project uses Entity Framework Core, with what was found and the list of all profiles.](/img/docs/guides/extensions/profiles-dark.png)

- **For this workspace** lists what is worth turning on and why. **What was found** shows which project matched and what in it said so. **Not known** says what Sorite could not read, for example a Gradle script that computes its dependencies.
- Tick what you want, choose **This workspace** or **All workspaces**, and press **Turn On Selected**. Nothing is ticked or turned on for you. If an extension asks for permissions, its usual prompt follows.
- The **More** button of a suggestion has two choices. **Dismiss** puts it away until another profile names it. **Don't Suggest Here Again** puts it away for this workspace. Both are under **Put away**, where you can bring them back.
- When a project no longer uses what a suggestion was for, the suggestion goes. An extension you turned on stays on.

Below that is every profile, with how many of its extensions are on. The [profile reference](../reference/extension-profiles.md) lists them too.

Sorite reads the project's own files for this. It runs nothing and uses no network. A match by file name alone, such as a `pyproject.toml` while the Python extension is off, is marked as such and gives no notice.

### Share a profile

**Export…** writes the names of the extensions you turned on to a file. It holds no settings and no permissions. **Import…** reads such a file, shows what it names, and adds it under **Your profile** when you press **Add**. Importing turns nothing on and downloads nothing.

A repository can name what suits it in `.sorite/extensions.toml`:

```toml
format = 1
profiles = ["sorite.efcore"]          # profiles that fit this repository
recommend = ["sorite.todo-highlights"] # extensions its authors recommend
exclude = ["sorite.rainbow-indents"]  # do not suggest these here
```

Sorite shows these as the repository's advice. The file cannot turn anything on, and a file with anything else in it is not used at all.

## Installing from a file

Extensions made by others come as a file that ends in `.sorite-extension`. Press **Install extension from file** (the plus) beside the search field, or run **Install Extension from File** from the command palette, and choose the file.

![The Install Release Notes? prompt: what the package adds, and that it is not signed.](/img/docs/guides/extensions/install-package-dark.png)

Sorite reads the file first and shows what it would add, the permissions it will ask for, programs it would start and extensions it needs. Nothing is installed until you press **Install**, and no restart is needed. A file that is damaged, too large or made for another version of Sorite is refused with the reason.

:::note
Sorite checks that the file is complete. It cannot tell who made it, because extensions are not signed. Install files only from people you trust.
:::

If the extension is installed already, the button reads **Replace** and the prompt names the version you have. Its running work stops first, as with **Disable**. A replacement asks for its permissions again, even for the same ones, because Sorite cannot know that it comes from the same author.

### Removing an extension

Select it and press **Remove…**. The prompt lists what stops and which extensions need it. Its files and permissions go; your settings for it stay for the next time. If you made the extension's folder yourself, or changed files in it, Sorite moves the folder to `removed-extensions` in its configuration instead of deleting it. Extensions that are part of Sorite cannot be removed, only disabled.

To make one yourself, see [Write an extension](./extension-authoring.md).

## Colour themes {#colour-themes}

An extension can bring colours for the code only, or for the whole window. Choose a theme in **Settings > Appearance > Colour theme**.

![The Harbour Night example theme: blue tool windows and orange accents. The Restricted mode banner and the trust and sharing items in the status bar keep Sorite's own colours and a border.](/img/docs/guides/extensions/color-theme-dark.png)

- Whatever the theme, Sorite's own colours are kept for every question Sorite asks, the banners, the trust and sharing items in the status bar, agent approvals and where an extension comes from. A theme cannot disguise them.

![The question Trust this folder? in Sorite's own colours over the Harbour Morning example theme.](/img/docs/guides/extensions/color-theme-question-light.png)

- A colour that could not be read on what lies below it is replaced by Sorite's. The extension's **Diagnostics** list which ones, and why. Syntax colours are not checked.
- If you turn the extension off, Sorite's theme returns and your choice is kept for when the extension is back.

To make a theme, see [Write an extension](./extension-authoring.md#colour-themes).

## Fonts and bundles {#bundles}

An extension can bring a **font profile**, which names fonts and sizes, and a **bundle**, which chooses a theme, icons and fonts together. Choose them in **Settings > Appearance** as **Font profile** and **Look**.

![The Harbour example bundle: a dark blue theme, another font in the window, and an editor font without ligatures.](/img/docs/guides/extensions/appearance-bundle-dark.png)

- A bundle is a one-time choice. Change any part of it afterwards, or choose the look **Sorite** to put everything back.
- Extensions cannot bring font files. A font that is not installed is not used, and Sorite says so.
- If a bundle names something from an extension you do not have, that part stays as it was and Settings tells you.

## Icon packs {#icon-packs}

An extension can bring its own icons for files and folders, for project items or for Sorite's buttons. Installing it changes nothing yet: you choose the pack in **Settings > Appearance**, separately for **File icons**, **Project icons**, **Workbench icons** and **Symbol icons**.

![The Paper example pack: its own icons for Rust files, the manifest, the lockfile, the README and folders, in the project tree and in the tabs.](/img/docs/guides/extensions/icon-pack-dark.png)

- An item the pack has no icon for keeps Sorite's own. So does every item for the short moment before its icon has been read.
- Icons for trust, warnings, sharing and AI approval are always Sorite's, so that a pack cannot disguise them.
- With high contrast on, only icons the pack made for high contrast are used.
- If you turn the extension off or remove it, Sorite's icons return and your choice is kept. The pack is used again when the extension is back.
- A pack with a mistake in it is not used at all, and a notification says what is wrong.

No view shows symbol icons from a pack yet. To make a pack, see [Write an extension](./extension-authoring.md#icon-packs).

## Settings

An extension that has settings shows a settings button (the cog) beside **Enable** or **Disable**, also while it is off. The settings replace the list in the same tool window, and the header reads *Extensions > Name > Settings*. Choose **Extensions** in the header to go back: the search, filters, selection and scroll position are as you left them.

- **Search settings** narrows the page.
- **Scope** chooses where new values are written: each setting's own scope (normally your user settings), or one scope such as the workspace or a language.
- Each setting shows where its value comes from, for example *(Default)* or *(User)*, and **Reset** removes your value. **Reset All Settings…** removes every value of that extension after asking.
- Colours have a swatch that opens a picker and a text field for `#rrggbb` values. Move Up and Move Down reorder colour sequences from the keyboard. The contrast against the editor background is in each swatch's tooltip, and a warning appears below 3:1.
- Extensions that draw decorations show a **Preview** of a fixed sample with your settings.

Changes apply straight away. Settings of a disabled extension are kept and apply when it is turned on.
