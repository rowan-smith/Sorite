---
title: Entity Framework Core
description: See migrations and what they can lose, explore the model, and add, compare and script migrations with the framework's own tool.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Entity Framework Core

**Sorite EF Core** shows the migrations and the model of your data contexts from the source. When you ask, it runs the framework's own tool, `dotnet ef`, after you have read what will run.

**It changes no database.** There is no command for it.

<ThemedImage
  alt="The Migrations window beside the code of a migration. The migration NotesInsteadOfPrices is open and lists two steps: Remove column Teas.Price, which removes stored data, and Add column OrderLine.Note. The editor shows the line of the first step."
  sources={{
    light: useBaseUrl('/img/docs/guides/entity-framework/migrations-light.png'),
    dark: useBaseUrl('/img/docs/guides/entity-framework/migrations-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Sorite EF Core** and enable it.

## See the migrations

Run **Show Migrations** from the command palette (**Ctrl+Shift+P**). The projects of the open folder are read. Nothing is built or run, so this works without an SDK and in a folder that you do not trust. Text that you have not saved counts as you see it.

- **Context** chooses between the contexts of all projects. A context with migrations in several projects is listed once for each.
- **Started with** is the project that the tool starts. Only projects that use the one with the migrations are offered.
- The newest migration is on top. Open one to see its steps, and click a step to go to its line.

| Beside a step | What it means |
|---|---|
| removes stored data | It removes a table, a column, a schema, a sequence or rows |
| can lose data or fail | It changes the type of a column, or values that are there |
| own statements, not read | It runs SQL or code that somebody wrote by hand. Read it yourself |

**Which migrations a database has is not shown.** Sorite asks no database.

Press **Read Again** after the source has changed.

## See the model

**Model** lists the entities with their properties, keys, indexes and relations. It is the model that the tool wrote down with the last migration, not the source as it is now. To see whether the two differ, press **Model Changed?**.

**Diagram** draws it, when [Sorite Architecture](./architecture.md) is on. There you can filter it, follow the relations of one entity, and export it.

<ThemedImage
  alt="The model as a diagram: OrderLine leads to Order and Tea, GreenTea and Origin lead to Tea, and TagTea leads to Tag and Tea. The list on the right says of each relation whether it is many to one, part of, or extends."
  sources={{
    light: useBaseUrl('/img/docs/guides/entity-framework/model-light.png'),
    dark: useBaseUrl('/img/docs/guides/entity-framework/model-dark.png'),
  }}
/>

## Use the tool

These need the .NET SDK, a folder that you trust, and the tool. Sorite finds it in `.config/dotnet-tools.json` of the folder, or among your own .NET tools. When there is none, it tells you how to install it, and installs nothing.

| Button | What it does | From version |
|---|---|---|
| **Add…** | Writes a migration for what changed in the model | every one |
| **Model Changed?** | Compares the model of the source with the last migration | 8 |
| **SQL…** | Writes the statements between two migrations into a new document. For a database in any state, each migration is checked first; SQLite does not support that | every one |
| **Remove Last…** | Takes the last migration out of the source | every one |
| **Build Program…** | Builds a program that applies the migrations where you start it, in `bin` of the project | 6 |
| **Connects To…** | Says which provider and database the context is set up with, without passwords | every one |

<ThemedImage
  alt="The dialog Add a Migration. Under the name it shows the two commands that will run, whose code runs, that the network can be used, and that the tool works in a temporary copy that is no sandbox."
  sources={{
    light: useBaseUrl('/img/docs/guides/entity-framework/add-light.png'),
    dark: useBaseUrl('/img/docs/guides/entity-framework/add-dark.png'),
  }}
/>

The dialog shows the commands before they run. They build your projects and start code of them, as `dotnet ef` always does. Save your files first: the tool reads the files and not the editor.

**Add** and **Remove Last** work in a temporary copy of the projects. What the tool wrote there opens for review, and only what you accept comes into your files. New text is not saved until you save it. The copy protects your source from a run that fails. It does not contain the code that runs in it.

**Remove Last** asks the database of the context whether it has the migration, because the tool refuses to remove one that was applied. The dialog says so. Without a connection the tool can fail.

<ThemedImage
  alt="The review of the new migration: three files are listed on the left with a tick each, and on the right is the text that the tool wrote."
  sources={{
    light: useBaseUrl('/img/docs/guides/entity-framework/review-light.png'),
    dark: useBaseUrl('/img/docs/guides/entity-framework/review-dark.png'),
  }}
/>

## Setting

**Environment** is the name that your program is told when the tool starts it, such as `Staging`. Empty leaves it to the tool, which takes `Development`. It belongs to the folder.

## Limits

- It does not apply migrations, go back, compare with a database or make classes from one.
- Names that the code puts together at run time are not known to the lists. A migration without an id is counted and named as such.
- The diagram has no properties in its boxes. They are in the list.
- Which versions were tried is in the [compatibility matrix](../roadmap/language-compatibility.md#entity-framework-core).
