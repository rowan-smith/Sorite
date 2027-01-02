"""Notes which test ran each line, in a coverage run that Sorite started.

pytest loads it from the folder of the run. It switches coverage.py's own
contexts and changes nothing else.
"""

import json
import os

import pytest

MAX_PAIRS = 1_000_000
_state = {"coverage": None}


def _name(item):
    """The test as Sorite lists it: its file below the folder, and its names."""
    path = os.path.relpath(str(item.fspath)).replace(os.sep, "/")
    names = item.nodeid.split("::")[1:]
    if names:
        names[-1] = names[-1].split("[", 1)[0]
    return "::".join([path] + names)


def _switch(name):
    measured = _state["coverage"]
    if measured is not None:
        try:
            measured.switch_context(name)
        except Exception:
            # The project's own settings decide the contexts.
            _state["coverage"] = None


def pytest_sessionstart(session):
    try:
        import coverage

        _state["coverage"] = coverage.Coverage.current()
    except Exception:
        pass


@pytest.hookimpl(hookwrapper=True, tryfirst=True)
def pytest_runtest_protocol(item, nextitem):
    # Nothing but pytest runs between two tests. Each switch takes time.
    _switch(_name(item))
    yield
    if nextitem is None:
        _switch("")


def pytest_sessionfinish(session):
    measured = _state["coverage"]
    if measured is None:
        return
    try:
        data = measured.get_data()
        tests, files, pairs, whole = {}, {}, 0, True
        for path in sorted(data.measured_files()):
            if os.path.abspath(path) == os.path.abspath(__file__):
                continue
            lines = {}
            for line, names in data.contexts_by_lineno(path).items():
                # Before the bar stands a context that the project gave.
                names = {n.rsplit("|", 1)[-1] for n in names}
                ran = sorted(tests.setdefault(n, len(tests)) for n in names if "::" in n)
                if line < 1 or not ran:
                    continue
                pairs += len(ran)
                if pairs > MAX_PAIRS:
                    whole = False
                    break
                lines[line] = ran
            if lines:
                files[path] = lines
            if not whole:
                break
        report = {"version": 1, "whole": whole, "tests": list(tests), "files": files}
        target = os.path.join(os.path.dirname(os.path.abspath(__file__)), "line-tests.json")
        with open(target, "w", encoding="utf-8") as out:
            json.dump(report, out, separators=(",", ":"))
    except Exception:
        # The run and its coverage count without it.
        pass
