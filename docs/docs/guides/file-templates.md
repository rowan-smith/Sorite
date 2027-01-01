---
title: Project and File Templates
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Project and File Templates

Make a class, a test or a whole project from a template that asks a few questions. Sorite suggests the namespace, the package and the test framework from your project, says where each comes from, and shows every file before it makes one. This is the bundled extension **Project and File Templates** (`sorite.scaffolding`). It is off at first: switch it on in **Extensions**.

<ThemedImage
  alt="New From Template for a folder of C# files: a C# service is chosen, its namespace is taken from Invoice.cs, and the two files it makes are shown below"
  sources={{
    light: useBaseUrl('/img/docs/guides/file-templates/new-light.png'),
    dark: useBaseUrl('/img/docs/guides/file-templates/new-dark.png'),
  }}
/>

## New files

Run **New From Template…** from the Command Palette, or right-click a folder in the Project window. The templates for the languages of the folder come first.

1. Choose a template and answer its questions.
2. Look at the files at the bottom. Choose a name to see its text.
3. Choose **Create**, or press `Enter` in a field.

The files open unsaved. Save them to keep them. **Edit > Undo Last Multi-File Change** takes them back, with the folders that were made for them, as long as you did not edit them since.

Sorite never replaces a file. When a name is taken it says so, and **Create** stays off.

### What is suggested

| Question | Taken from |
|---|---|
| C# namespace | A C# file in the folder, else the project's `RootNamespace` or name and the folders below it |
| Java package | A Java file in the folder, else the folders below `src/main/java` or `src/test/java` |
| Test framework or runner | The nearest `.csproj`, `pom.xml`, Gradle file, `package.json`, `pyproject.toml`, or a test beside the new one |
| TypeScript or JavaScript | The files in the folder, else a `tsconfig.json` |
| How TypeScript files are named | Most of the files in the folder |

The reason is below the answer. Without one, the template's own first answer is there and nothing is claimed. The files are only read as text: no build tool and no language server is asked. A namespace that only a build could work out is left for you to type.

## New projects

**New Project…** has more templates while the extension is on, with their questions in the same dialog.

<ThemedImage
  alt="New Project with the Maven template chosen: it asks for the package and the Java version, and says what it needs"
  sources={{
    light: useBaseUrl('/img/docs/guides/file-templates/project-light.png'),
    dark: useBaseUrl('/img/docs/guides/file-templates/project-dark.png'),
  }}
/>

| Language | Files | Projects |
|---|---|---|
| C# | Type, service with its interface, controller, test | Console app or library |
| Java | Type, JUnit test | Maven application |
| TypeScript, JavaScript | Class, test for Vitest, Jest or Node.js | Node.js application |
| Python | Class, package, test | Package with `src` layout |
| Rust | Module, integration test | In [New Project](./welcome-and-projects.md#new-projects) already |
| C and C++ | Class, header | CMake application |

Nothing is restored, installed, built or put under version control. Some projects download packages when you first build them, and say so.

## Your own templates

Open a file that is the way you like it and run **New Template From This File…**. Its name becomes a question, also where the text says it. **Copy to Your Templates…** begins with one of Sorite's.

<ThemedImage
  alt="A C# file as a template: its name is a question wherever the file says it"
  sources={{
    light: useBaseUrl('/img/docs/guides/file-templates/from-file-light.png'),
    dark: useBaseUrl('/img/docs/guides/file-templates/from-file-dark.png'),
  }}
/>

Each template is one TOML file in the folder `file-templates` of Sorite's settings. **Your Templates…** lists them, says what is wrong with one that cannot be read, and opens it. To share a template, give someone the file. They add it with **Import Template…**, which shows it first.

```toml
format = 1
name = "Command and Handler"
description = "A command, and the class that carries it out."
version = "1.0"
licence = "MIT"
languages = ["csharp"]

[[parameter]]
id = "name"
label = "Name"

[[parameter]]
id = "namespace"
label = "Namespace"
kind = "path"
suggest = "csharp-namespace"

[[parameter]]
id = "logged"
label = "Write a log line"
kind = "switch"
default = "true"

[[file]]
path = "{{name}}Handler.cs"
text = '''
namespace {{namespace}};

public sealed class {{name}}Handler
{
{{#logged}}
    // log here
{{/logged}}
}
'''
```

| Part | Meaning |
|---|---|
| `purpose` | `files` (default) or `project`. A project's `name` is always asked, so leave that parameter out. |
| `needs` | What someone needs to use the result, in words |
| `open` | The file to show first |
| `kind` | `name` (default), `path` (names with dots), `text`, `choice` with `choices`, or `switch` |
| `optional = true` | The answer may be empty |
| `suggest` | `csharp-namespace`, `csharp-test-framework`, `java-package`, `java-test-framework`, `javascript-test-runner`, `javascript-language`, `python-test-framework` or `file-names` |
| `{{name}}` | The answer. Also `{{name\|snake}}`, `camel`, `pascal`, `kebab`, `upper`, `lower`, and `path` for dots as folders |
| `{{#logged}}…{{/logged}}` | Only there when the switch is on. `{{#style=short}}` asks for a choice, `!` before it for the opposite. |
| `when = "logged"` | The same for a whole file |
| `{{open}}` | The two signs `{{` themselves |

A template is only text with questions. It cannot run, read or download anything, whoever wrote it. Its files stay inside the folder you chose.

## Limits

- 32 templates of your own, each up to 1 MiB, with 64 files and 16 questions.
- Links that lead out of the project are not followed.
- Framework templates, such as React components, come with the extensions of those frameworks.
- With the extension off, **New File…** and the plain templates of **New Project…** stay.
