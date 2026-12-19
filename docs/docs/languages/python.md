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

1. Open the project folder and trust it. Packages, tests, the build backend, lock files and dependencies are read from `pyproject.toml` and the layout; backends are never run. **Evaluate Project Model** in the command palette runs the project's environment's interpreter once to read its version and import path, which adds editable installs' source folders.
2. Choose the interpreter: Sorite proposes the project's environment (`.venv`, uv, Poetry, conda); `requires-python` and `.python-version` are checked against it. Tasks, tests and Pyright all use the chosen one.
3. **Run** the current file or a configured entry with **Ctrl+F5**.
4. **Test** from the Testing view: pytest results come from its JUnit report, unittest results from its output.
5. **Debug** with **F9** and **F5**.

![A Python file with Pyright running and a type error from Pyright (reportOperatorIssue) in Problems.](/img/docs/languages/python/editor-dark.png)

## More

- **Coverage** with coverage.py; **CPU profiles** with py-spy.
- **Packages:** graphs from `uv.lock` and `poetry.lock`, checked against the environment; uv, Poetry and requirements changes are previewed; pip-audit and OSV advisories.
- **Bytecode:** view a module's bytecode ([Compiled artifacts](../guides/artifacts.md)).

## Limits

- The evaluated model comes from the first environment found (`.venv`, `venv`, `env`, uv), not yet from the interpreter you chose; dynamic metadata stays unknown because build backends never run.
- One interpreter per project: no test matrix across interpreters (tox, nox).

Detail: [Language compatibility](../roadmap/language-compatibility.md), [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix).
