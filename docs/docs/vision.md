# Vision

Build a reusable, language-independent IDE core with first-class language intelligence, much lower resource use than typical IDEs, fast startup and responsive interaction.

## Goals

- **One core, many languages.** Editing, workspaces, files, search, Git, terminals, debugging and tasks are shared infrastructure. Language modules add semantics; they do not fork the application.
- **Pay for what you use.** Language services start when a document needs them and stop when it no longer does. Memory and CPU are measured across the whole process tree, language servers included.
- **Focused and polyglot sessions.** [Application profiles](./architecture/profiles.md) tune defaults for a language without restricting which files can be opened.
- **Extensible by design.** Themes, decorations, languages and commands come through a versioned [extension contract](./architecture/extensions.md); code-executing extensions will run out of process.
- **AI under user control.** AI features are explicit, show what they send, and never change files without review. Basic editing never depends on AI.
- **Safe by default.** Opening a folder never runs its code. Tools that can execute workspace code need [workspace trust](./architecture/security.md).

## Non-goals for now

The MVP deliberately leaves out full debugging, Git UI, terminals, remote development, collaboration, an extension marketplace and AI agents. The [milestones](./roadmap/milestones.md) describe how they fit the architecture.

:::note

Claims about speed or memory are only made where the [performance baseline](./performance.md) measured them.

:::
