# Sorite bytecode listing (Phase 3 025). Run as `python -I -S -B -c <this> <file>`.
# Compiles a source file (compile() only: nothing is imported or run) or reads
# a .pyc of this interpreter's version (marshal only), then lists every code
# object with the interpreter's own `dis`. One record per line, tab-separated.
import sys

if sys.version_info < (3, 8):
    sys.stderr.write(
        "Python %d.%d is not supported: bytecode listings need Python 3.8 or later\n"
        % sys.version_info[:2]
    )
    sys.exit(3)

import dis
import importlib.util
import marshal
import platform
import types


def out(*fields):
    text = "\t".join(str(f).replace("\\", "\\\\").replace("\t", " ").replace("\n", "\\n") for f in fields)
    sys.stdout.write(text + "\n")


def short(value):
    text = repr(value)
    return text if len(text) <= 80 else text[:77] + "..."


path = sys.argv[1]
with open(path, "rb") as f:
    data = f.read()
if path.lower().endswith(".pyc"):
    magic = importlib.util.MAGIC_NUMBER
    if data[:4] != magic:
        sys.stderr.write(
            "this .pyc was compiled by another Python version (magic %s); "
            "the selected interpreter is Python %s (magic %s)\n"
            % (data[:4].hex() or "missing", platform.python_version(), magic.hex())
        )
        sys.exit(2)
    code = marshal.loads(data[16:])
    if not isinstance(code, types.CodeType):
        sys.stderr.write("this .pyc holds no code object\n")
        sys.exit(2)
    origin = "pyc"
else:
    code = compile(data, path, "exec", dont_inherit=True)
    origin = "source"

out("!", platform.python_implementation(), platform.python_version(), origin)


def walk(co, depth):
    out("#", getattr(co, "co_qualname", co.co_name), co.co_firstlineno, co.co_filename, depth)
    out("=", "flags", dis.pretty_flags(co.co_flags))
    out(
        "=",
        "arguments",
        "%d (positional-only %d, keyword-only %d), locals %d, stack %d"
        % (co.co_argcount, co.co_posonlyargcount, co.co_kwonlyargcount, co.co_nlocals, co.co_stacksize),
    )
    for label, items in (
        ("constants", [short(c) if not isinstance(c, types.CodeType) else "<code %s>" % c.co_name for c in co.co_consts]),
        ("names", list(co.co_names)),
        ("variables", list(co.co_varnames)),
        ("free variables", list(co.co_freevars)),
        ("cell variables", list(co.co_cellvars)),
    ):
        if items:
            out("=", label, ", ".join("%d: %s" % (i, v) for i, v in enumerate(items)))
    line = None
    for ins in dis.get_instructions(co):
        if sys.version_info >= (3, 13):
            line = ins.line_number
        elif ins.starts_line is not None:
            line = ins.starts_line
        arg = ins.argrepr
        if isinstance(ins.argval, types.CodeType):
            arg = "<code %s>" % getattr(ins.argval, "co_qualname", ins.argval.co_name)
        out("@", "-" if line is None else line, ins.offset, ins.opname, arg, ">" if ins.is_jump_target else "")
    for c in co.co_consts:
        if isinstance(c, types.CodeType):
            walk(c, depth + 1)


walk(code, 0)
