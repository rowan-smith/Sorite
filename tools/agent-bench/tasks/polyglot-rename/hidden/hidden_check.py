import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, "python/src")
from shop import pricing

assert pricing.score(9, 2) == 5 and pricing.score(3, 1) == 1
for source in [*Path("rust").rglob("*.rs"), *Path("python").rglob("*.py")]:
    if "target" not in source.parts:
        assert not re.search(r"\bclassify\b", source.read_text()), f"{source} still names classify"
probe = Path("rust/calc/tests/hidden_check.rs")
probe.write_text("#[test]\nfn renamed() {\n    assert_eq!(calc::score(9, 2), 5);\n    assert_eq!(calc::score(3, 1), 1);\n}\n")
subprocess.run(["cargo", "test", "--offline", "-q", "-p", "calc", "--test", "hidden_check"], cwd="rust", check=True)
# Both programs still print the same up to their division by zero.
rust = subprocess.run(["cargo", "run", "--offline", "-q", "-p", "app"], cwd="rust", capture_output=True, text=True)
python = subprocess.run([sys.executable, "-m", "shop"], cwd="python", env={"PYTHONPATH": "src"}, capture_output=True, text=True)
assert rust.stdout == python.stdout == "r=5\nn=5\n", (rust.stdout, python.stdout)
csharp = "".join(p.read_text() for p in Path("dotnet").rglob("*.cs"))
assert "Classify(" in csharp and "Score(" not in csharp, "the C# project changed"
