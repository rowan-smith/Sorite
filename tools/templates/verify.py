#!/usr/bin/env python3
"""Build what the templates of Project and File Templates make.

    python3 tools/templates/verify.py FOLDER [PART ...]

Writes every template with every answer to FOLDER/made (the ignored test
`write_all` of ide-scaffolding does that), puts the files into small projects
and builds and tests them with the real tools. Parts: csharp java typescript
python rust cpp; without one, all. It downloads packages into the tools' own
caches, so run it by hand; no test and no CI job does.

Each line is the result, the template with its answers' number, and the
command. A project for a newer JDK or Python than the one here is listed as
"not run".
"""

import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORK = Path(sys.argv[1]).resolve()
MADE = WORK / "made"
PARTS = sys.argv[2:] or ["csharp", "java", "typescript", "python", "rust", "cpp"]
failed = 0


def run(what, command, folder, env=None):
    global failed
    done = subprocess.run(
        command, cwd=folder, env={**os.environ, **(env or {})},
        stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=900, check=False,
    )
    good = done.returncode == 0
    failed += not good
    print("passed" if good else "FAILED", what, "::", " ".join(map(str, command)), flush=True)
    if not good:
        print((done.stdout + done.stderr)[-3000:])


def not_run(what, why):
    print("not run", what, "::", why)


def made(name):
    return sorted(p for p in MADE.glob(f"{name}.*") if p.is_dir())


def answers(folder):
    lines = Path(f"{folder}.answers").read_text().splitlines()
    return dict(line.split("=", 1) for line in lines)


def fresh(name):
    folder = WORK / "projects" / name
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    return folder


def csharp():
    for one in made("csharp-project"):
        project = fresh(one.name)
        shutil.copytree(one, project, dirs_exist_ok=True)
        run(one.name, ["dotnet", "build", "-warnaserror"], project)
        if answers(one)["kind"] == "Console app":
            run(one.name, ["dotnet", "run", "--no-build"], project)
    packages = {
        "xUnit": ("xunit", "2.9.3", "xunit.runner.visualstudio", "3.1.5"),
        "NUnit": ("NUnit", "4.4.0", "NUnit3TestAdapter", "5.2.0"),
        "MSTest": ("MSTest.TestFramework", "4.0.2", "MSTest.TestAdapter", "4.0.2"),
    }
    files = [(one, "Sdk", []) for one in made("csharp-type") + made("csharp-service")]
    files += [(one, "Sdk.Web", []) for one in made("csharp-controller")]
    for one in made("csharp-test"):
        a, av, b, bv = packages[answers(one)["framework"]]
        files.append((one, "Sdk", [(a, av), (b, bv), ("Microsoft.NET.Test.Sdk", "18.0.1")]))
    for one, sdk, uses in files:
        project = fresh(one.name)
        shutil.copytree(one, project, dirs_exist_ok=True)
        if sdk == "Sdk.Web":
            (project / "Program.cs").write_text(
                "var b = WebApplication.CreateBuilder(args); b.Services.AddControllers();"
                " var a = b.Build(); a.MapControllers(); a.Run();\n"
            )
        refs = "".join(f'<PackageReference Include="{n}" Version="{v}" />' for n, v in uses)
        (project / "Shop.csproj").write_text(
            f'<Project Sdk="Microsoft.NET.{sdk}"><PropertyGroup>'
            "<TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable>"
            "<ImplicitUsings>enable</ImplicitUsings></PropertyGroup>"
            f"<ItemGroup>{refs}</ItemGroup></Project>\n"
        )
        command = ["dotnet", "test"] if uses else ["dotnet", "build", "-warnaserror"]
        run(one.name, command, project)


def java():
    said = subprocess.run(["java", "-version"], capture_output=True, text=True, check=True)
    here = int(re.search(r'version "(\d+)', said.stderr)[1])
    for one in made("java-maven"):
        if int(answers(one)["java"]) > here:
            not_run(one.name, f"needs JDK {answers(one)['java']}, this is {here}")
            continue
        project = fresh(one.name)
        shutil.copytree(one, project, dirs_exist_ok=True)
        run(one.name, ["mvn", "-q", "-B", "verify"], project)
    for one in made("java-type"):
        project = fresh(one.name)
        run(one.name, ["javac", "-Xlint:all", "-Werror", "-d", ".", *one.iterdir()], project)
    for one in made("java-test"):
        project = fresh(one.name)
        older = answers(one)["framework"] == "JUnit 4"
        shutil.copytree(made("java-maven")[0], project, dirs_exist_ok=True)
        shutil.rmtree(project / "src")
        source = project / "src/test/java" / answers(one)["package"].replace(".", "/")
        source.mkdir(parents=True)
        for file in one.iterdir():
            shutil.copy(file, source)
        if older:
            pom = (project / "pom.xml").read_text()
            pom = re.sub(
                r"<dependency>.*?</dependency>",
                "<dependency><groupId>junit</groupId><artifactId>junit</artifactId>"
                "<version>4.13.2</version><scope>test</scope></dependency>",
                pom, count=1, flags=re.S,
            )
            (project / "pom.xml").write_text(pom)
        run(one.name, ["mvn", "-q", "-B", "test"], project)


def typescript():
    for one in made("typescript-node"):
        project = fresh(one.name)
        shutil.copytree(one, project, dirs_exist_ok=True)
        run(one.name, ["npm", "install", "--no-audit", "--no-fund", "--ignore-scripts"], project)
        for script in ("build", "start", "test"):
            run(one.name, ["npm", "run", script], project)
    project = fresh("typescript-files")
    (project / "package.json").write_text('{"type":"module","private":true}')
    wanted = ["typescript@7", "@types/node@22", "vitest@5", "jest@30", "@jest/globals@30"]
    run("the test runners", ["npm", "install", "--no-audit", "--no-fund", *wanted], project)
    flags = ["--noEmit", "--strict", "--module", "nodenext", "--target", "es2023", "--types", "node"]
    for one in made("typescript-class") + made("typescript-test"):
        folder = project / one.name
        shutil.copytree(one, folder)
        # A test of the older Jest globals is not a module of its own.
        for file in folder.iterdir():
            if file.suffix == ".ts":
                run(one.name, ["npx", "tsc", *flags, file], project)
        if "framework" not in answers(one):
            continue
        runner = answers(one)["framework"]
        if runner == "Vitest":
            run(one.name, ["npx", "vitest", "run", one.name], project)
        elif runner == "node:test":
            run(one.name, ["node", "--test", *folder.iterdir()], project)
        elif answers(one)["ending"] == "js":
            env = {"NODE_OPTIONS": "--experimental-vm-modules"}
            run(one.name, ["npx", "jest", "--rootDir", folder], project, env)
        else:
            not_run(one.name, "Jest needs a transformer of the project's choice for TypeScript")


def python():
    here = sys.version_info[:2]
    for one in made("python-project"):
        wants = tuple(map(int, answers(one)["python"].split(".")))
        if wants > here:
            not_run(one.name, f"needs Python {answers(one)['python']}")
            continue
        project = fresh(one.name)
        shutil.copytree(one, project, dirs_exist_ok=True)
        run(one.name, [sys.executable, "-m", "venv", "--system-site-packages", ".venv"], project)
        bin_ = project / ".venv/bin"
        run(one.name, [bin_ / "pip", "install", "-q", "-e", ".[test]"], project)
        run(one.name, [bin_ / "my-app"], project)
        run(one.name, [bin_ / "python", "-m", "pytest", "-q"], project)
    for one in made("python-class") + made("python-package"):
        code = "import order_line.order_line"
        if one.name.startswith("python-class"):
            code = "import order_line; print(order_line.OrderLine())"
        run(one.name, [sys.executable, "-W", "error", "-B", "-c", code], one)
    for one in made("python-test"):
        runner = answers(one)["framework"]
        command = ["-m", "pytest", "-q", "-p", "no:cacheprovider"] if runner == "pytest" else ["-m", "unittest"]
        run(one.name, [sys.executable, "-B", *command], one)


def rust():
    for one in made("rust-module") + made("rust-integration-test"):
        project = fresh(one.name)
        (project / "Cargo.toml").write_text('[package]\nname = "shop"\nedition = "2024"\n\n[workspace]\n')
        (project / "src").mkdir()
        tests = one.name.startswith("rust-integration")
        (project / "src/lib.rs").write_text("// Nothing.\n" if tests else "pub mod order_line;\n")
        shutil.copytree(one, project / ("tests" if tests else "src"), dirs_exist_ok=True)
        env = {"RUSTFLAGS": "-D warnings", "CARGO_TARGET_DIR": str(project / "target")}
        run(one.name, ["cargo", "test", "-q"], project, env)
        run(one.name, ["cargo", "fmt", "--check"], project)


def cpp():
    strict = ["-Wall", "-Wextra", "-Wpedantic", "-Werror", "-fsyntax-only"]
    for one in made("c-header"):
        project = fresh(one.name)
        shutil.copytree(one, project, dirs_exist_ok=True)
        # Twice, for the guard.
        twice = '#include "order_line.h"\n' * 2 + "int main(void) { return 0; }\n"
        for compiler, standard, file in (("gcc", "c11", "main.c"), ("g++", "c++17", "main.cpp")):
            (project / file).write_text(twice)
            run(one.name, [compiler, f"-std={standard}", *strict, file], project)
    for one in made("cpp-class"):
        run(one.name, ["g++", "-std=c++17", *strict, "order_line.cpp"], one)
    for one in made("cpp-cmake"):
        project = fresh(one.name)
        shutil.copytree(one, project, dirs_exist_ok=True)
        run(one.name, ["cmake", "-S", ".", "-B", "build", "-DCMAKE_BUILD_TYPE=Release"], project)
        run(one.name, ["cmake", "--build", "build"], project)
        run(one.name, ["ctest", "--test-dir", "build", "--no-tests=error"], project)
        run(one.name, ["build/my-App"], project)


if __name__ == "__main__":
    shutil.rmtree(MADE, ignore_errors=True)
    MADE.mkdir(parents=True)
    subprocess.run(
        ["cargo", "test", "-q", "-p", "ide-scaffolding", "--", "--ignored", "write_all"],
        cwd=ROOT, env={**os.environ, "SORITE_TEMPLATES": str(MADE)}, check=True, stdout=subprocess.DEVNULL,
    )
    for part in PARTS:
        {"csharp": csharp, "java": java, "typescript": typescript, "python": python, "rust": rust, "cpp": cpp}[part]()
    print(f"{failed} failed")
    sys.exit(failed > 0)
