# 0127: Schema migrations of a framework

- Status: **Proposed**, 2027-01-02. Decisions 1 to 6 are built with package P4E-015, in an extension that is off until it is switched on. Decision 7 is not built. All of it waits for the owner's acceptance together with that package.
- Date: 2027-01-02
- Builds on [0058](./0058-unified-proposals.md) (reviewed changes), [0086](./0086-package-operations.md) (package operations in a copy), [0123](./0123-graph-contract.md) (one form for graphs).

## Context

Entity Framework Core keeps migrations in the source and has a tool that writes, scripts and applies them. Alembic, Prisma, Diesel, SQLx, Flyway and Liquibase do the same in their own ways. The package asks for a small contract that others can fill later, and for no design ahead of a second one.

To answer anything, the tool builds the projects and starts code of them. Some of its orders also connect to a database, and one of them changes it.

## Decision

1. **A provisional contract, `ide_language_api::migrations` 0.1.** A `MigrationProvider` reads one source file at a time, says what the tool is to be called with, and reads what it printed. It opens, runs and asks nothing. It stays at 0.x until a second framework has a provider and the two were compared.
2. **The framework does the work.** Sorite writes no migration, no SQL and no order of its own.
3. **What is read and what was run are kept apart.** Contexts, migrations, their steps and the model of the last migration come from the source, and nothing runs for them. Every view says which of the two it shows. Which migrations a database has is *unknown* until a database was asked.
4. **A person reads what will run before it runs:** the whole command, whose code runs, whether the network is used and whether a database is asked. Nothing runs by itself, nothing in a folder that may not run code, and one operation at a time. Agents have no way to it.
5. **Source changes are reviewed.** An order that writes source runs in a private copy of the projects. Only source files of the project with the migrations become a proposal. The copy is not a sandbox, and the window says so.
6. **Passwords are taken out** of everything that is shown or kept, by the function that does it for other tools.
7. **Before an operation may change a database** (proposed, not built), all of this has to hold:
   - The target is named by what the context itself says: provider, server or file, and database.
   - It is asked again immediately before the run, and a different answer stops it.
   - The SQL of the range was shown, with the steps that can lose data first. It is a preview and no promise.
   - The person confirms the named target. A target that is not known to be for development takes a second confirmation, by typing its name.
   - One operation at a time for a target.
   - After a failure, a stop or an unclear end the history of the database is read again. Until then its state is *unknown*. Nothing is repeated by itself.

## Alternatives

| | Why not |
|---|---|
| A general contract for all migration tools now | It would be made from one example. The owner asked not to |
| Work out the model by running the program | It runs code for something that the source already says. It can be added as its own question |
| Let the tool write into the folder, and use version control to go back | A failed run leaves half of it behind, and not every folder is under version control |

## Consequences

- The lists work without an SDK, without a restore and in a folder that is not trusted.
- The model is as old as the last migration. What changed in the source since then shows only when the tool is asked.
- A run copies the projects and builds them anew, which takes some seconds longer than the tool alone.
- Graphs got three relations and one kind of node (`ide_contracts::graph` 1.1), for everybody.

## Questions for the owner {#questions}

1. Are decisions 1 to 6 accepted?
2. May applying and going back use the connection of the project itself, under the rules of decision 7, before Sorite has database services?
