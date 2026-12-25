---
title: Python
---

# Python

Edit, run, test and debug Python with Pyright, Ruff and debugpy, using the interpreter or environment you choose per project.

## Install

| Tool | Needed for | How Sorite finds it |
|---|---|---|
| Python 3 | everything | system interpreters, pyenv, conda, uv and project environments (`.venv`, Poetry's named environments) |
| Pyright (`pyright-langserver`) | completion, diagnostics, navigation | PATH and npm prefixes; its Node.js runtime is resolved for the server only |
| Ruff | lint diagnostics and fixes (optional) | the chosen environment, then PATH |
| debugpy (`pip install debugpy` in the environment) | debugging | the chosen interpreter |
| pytest | tests (unittest needs nothing extra) | the chosen interpreter |
| coverage.py, py-spy, pip-audit | coverage, CPU profiling, audits (optional) | the chosen environment, then PATH |

## Work with a project

1. Open the project folder and trust it. Packages, tests, the build backend, lock files and dependencies are read from `pyproject.toml` and the layout; backends are never run. A folder with only `setup.py`, `Pipfile`, Django's `manage.py`, or a top-level `requirements.txt` beside Python files is a project too. **Evaluate Project Model** in the command palette runs the project's interpreter once to read its version and import path, which adds editable installs' source folders.
2. [Choose the interpreter](#interpreter), or keep the project's own environment. `requires-python` and `.python-version` are checked against it.
3. **Run** the current file or a configured entry with **Ctrl+F5**.
4. **Test** from the Testing view: pytest results come from its JUnit report, unittest results from its output.
5. **Debug** with **F9** and **F5**.

![A Python file with Pyright running and a type error from Pyright (reportOperatorIssue) in Problems.](/img/docs/languages/python/editor-dark.png)

## Choose the interpreter {#interpreter}

Open **Run** (**Ctrl+Shift+U**), pick a task of the project and use the list beside **Use:**. The same choice is in **Settings, Build, Development Environment**.

![The Run window with an interpreter chosen for the project, and one line that says where it is in use.](/img/docs/languages/python/choose-interpreter-dark.png)

- **One interpreter everywhere.** Runs, tests, debugging, profiling, package operations, Pyright and the evaluated project model all use it. Programs your code starts find the same `python`, because the environment's folder comes first on `PATH`.
- **Automatic** means the project's own environment: the first healthy one of `.venv`, `venv`, `env` and `UV_PROJECT_ENVIRONMENT`. With none, it is the Python that `PATH` and your version files give. Poetry and conda environments are listed, and used once you choose them.
- **Changing it** restarts Pyright for this project only; unsaved text is kept. An evaluated project model goes out of date until you evaluate it again, and previewed package changes are dropped, because they name the old interpreter.
- **If the chosen environment is moved, deleted or broken**, nothing of the project starts with another one. Sorite says so and waits for you to choose again.
- **Conda** environments get the folders and names that activation sets (`PATH`, `CONDA_PREFIX`). Their activation scripts are not run, so variables that a package sets there are missing; add them as [project variables](../guides/setup-and-capabilities.md#project-variables).

Sorite never creates an environment or installs a package for this, and only runs an interpreter in a folder you trust.

## More

- **Coverage** with coverage.py; **CPU profiles** with py-spy.
- **Packages:** graphs from `uv.lock` and `poetry.lock`, checked against the environment; uv, Poetry and requirements changes are previewed; pip-audit and OSV advisories.
- **Bytecode:** view a module's bytecode ([Compiled artifacts](../guides/artifacts.md)).

## Limits

- Dynamic metadata stays unknown because build backends never run.
- An environment created while Pyright runs is used by it after a restart of the language service or a choice in the list.
- One interpreter per project: no test matrix across interpreters (tox, nox).

Detail: [Language compatibility](../roadmap/language-compatibility.md), [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix).
