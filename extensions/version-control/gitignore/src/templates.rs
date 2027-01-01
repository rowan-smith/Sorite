//! The templates. Written for Sorite, each after the document that it
//! names: what the tool itself writes and can write again. A rule that
//! could hide somebody's sources says so in its note, and files that may
//! hold secrets are in a template that is never suggested.

use crate::{Group, Mark, Template};
use Mark::{Ends, Inside, Name, Starts};

/// Changes when a template does.
pub const CATALOGUE: &str = "2027.1";

const fn of(
    id: &'static str,
    name: &'static str,
    group: Group,
    marks: &'static [Mark],
    rules: &'static [&'static str],
    source: &'static str,
) -> Template {
    Template {
        id,
        name,
        group,
        marks,
        rules,
        source,
        note: None,
    }
}

const fn noted(mut template: Template, note: &'static str) -> Template {
    template.note = Some(note);
    template
}

pub const TEMPLATES: &[Template] = &[
    of(
        "rust",
        "Rust",
        Group::Languages,
        &[Name("Cargo.toml")],
        &["target/"],
        "https://doc.rust-lang.org/cargo/reference/build-cache.html",
    ),
    noted(
        of(
            "dotnet",
            ".NET",
            Group::Languages,
            &[
                Ends(".csproj"),
                Ends(".fsproj"),
                Ends(".vbproj"),
                Ends(".sln"),
                Ends(".slnx"),
            ],
            &["[Bb]in/", "[Oo]bj/", "[Tt]est[Rr]esults/", "*.user"],
            "https://learn.microsoft.com/dotnet/core/tools/dotnet-build",
        ),
        "Every folder named bin or obj is hidden, those with scripts or sources too.",
    ),
    of(
        "node",
        "Node.js",
        Group::Languages,
        &[Name("package.json")],
        &[
            "node_modules/",
            "npm-debug.log*",
            "yarn-debug.log*",
            "yarn-error.log*",
            ".pnpm-debug.log*",
        ],
        "https://docs.npmjs.com/cli/configuring-npm/folders",
    ),
    of(
        "typescript",
        "TypeScript",
        Group::Languages,
        &[Name("tsconfig.json")],
        &["*.tsbuildinfo"],
        "https://www.typescriptlang.org/tsconfig/#tsBuildInfoFile",
    ),
    of(
        "nextjs",
        "Next.js",
        Group::Languages,
        &[Starts("next.config.")],
        &[".next/", "next-env.d.ts"],
        "https://nextjs.org/docs/app/api-reference/config/typescript",
    ),
    of(
        "vite",
        "Vite",
        Group::Languages,
        &[Starts("vite.config.")],
        &["dist/"],
        "https://vite.dev/config/build-options#build-outdir",
    ),
    noted(
        of(
            "python",
            "Python",
            Group::Languages,
            &[
                Name("pyproject.toml"),
                Name("requirements.txt"),
                Name("setup.py"),
                Name("Pipfile"),
            ],
            &[
                "__pycache__/",
                "*.py[cod]",
                ".venv/",
                "venv/",
                "*.egg-info/",
                "build/",
                "dist/",
                ".pytest_cache/",
                ".mypy_cache/",
                ".ruff_cache/",
                ".coverage",
                ".ipynb_checkpoints/",
            ],
            "https://packaging.python.org/en/latest/tutorials/packaging-projects/",
        ),
        "Every folder named build or dist is hidden, those with sources too.",
    ),
    of(
        "java",
        "Java",
        Group::Languages,
        &[Ends(".java")],
        &["*.class", "hs_err_pid*.log", "replay_pid*.log"],
        "https://docs.oracle.com/en/java/javase/21/troubleshoot/fatal-error-log.html",
    ),
    of(
        "maven",
        "Maven",
        Group::Languages,
        &[Name("pom.xml")],
        &["target/"],
        "https://maven.apache.org/guides/introduction/introduction-to-the-standard-directory-layout.html",
    ),
    noted(
        of(
            "gradle",
            "Gradle",
            Group::Languages,
            &[
                Name("build.gradle"),
                Name("build.gradle.kts"),
                Name("settings.gradle"),
                Name("settings.gradle.kts"),
            ],
            &[".gradle/", ".kotlin/", "build/"],
            "https://docs.gradle.org/current/userguide/directory_layout.html",
        ),
        "Every folder named build is hidden, those with sources too.",
    ),
    of(
        "go",
        "Go",
        Group::Languages,
        &[Name("go.mod"), Name("go.work")],
        &["*.test", "*.out"],
        "https://pkg.go.dev/cmd/go#hdr-Testing_flags",
    ),
    noted(
        of(
            "cmake",
            "CMake",
            Group::Languages,
            &[Name("CMakeLists.txt")],
            &[
                "build/",
                "cmake-build-*/",
                "CMakeCache.txt",
                "CMakeFiles/",
                "cmake_install.cmake",
                "CMakeUserPresets.json",
            ],
            "https://cmake.org/cmake/help/latest/manual/cmake.1.html#generate-a-project-buildsystem",
        ),
        "Every folder named build is hidden, those with sources too.",
    ),
    of(
        "c",
        "C and C++ outputs",
        Group::Languages,
        &[Ends(".c"), Ends(".cc"), Ends(".cpp"), Ends(".cxx")],
        &["*.o", "*.obj", "*.pdb", "*.ilk", "*.gch", "*.pch"],
        "https://gcc.gnu.org/onlinedocs/gcc/Overall-Options.html",
    ),
    of(
        "composer",
        "PHP with Composer",
        Group::Languages,
        &[Name("composer.json")],
        &["/vendor/"],
        "https://getcomposer.org/doc/faqs/should-i-commit-the-dependencies-in-my-vendor-directory.md",
    ),
    of(
        "ruby",
        "Ruby with Bundler",
        Group::Languages,
        &[Name("Gemfile")],
        &[".bundle/", "vendor/bundle/"],
        "https://bundler.io/man/bundle-config.1.html",
    ),
    of(
        "swift",
        "Swift packages",
        Group::Languages,
        &[Name("Package.swift")],
        &[".build/"],
        "https://docs.swift.org/package-manager/",
    ),
    of(
        "dart",
        "Dart and Flutter",
        Group::Languages,
        &[Name("pubspec.yaml")],
        &[".dart_tool/", "build/"],
        "https://dart.dev/tools/pub/private-files",
    ),
    of(
        "terraform",
        "Terraform",
        Group::Languages,
        &[Ends(".tf")],
        &[".terraform/", "*.tfstate", "*.tfstate.*", "crash.log"],
        "https://developer.hashicorp.com/terraform/language/style#gitignore",
    ),
    of(
        "jetbrains",
        "JetBrains IDEs",
        Group::Editors,
        &[Inside(".idea")],
        &[
            ".idea/**/workspace.xml",
            ".idea/**/tasks.xml",
            ".idea/**/usage.statistics.xml",
            ".idea/**/shelf/",
        ],
        "https://intellij-support.jetbrains.com/hc/en-us/articles/206544839",
    ),
    of(
        "vscode",
        "Visual Studio Code",
        Group::Editors,
        &[Inside(".vscode")],
        &[
            ".vscode/*",
            "!.vscode/settings.json",
            "!.vscode/tasks.json",
            "!.vscode/launch.json",
            "!.vscode/extensions.json",
        ],
        "https://code.visualstudio.com/docs/configure/settings#_workspace-settings",
    ),
    of(
        "visual-studio",
        "Visual Studio",
        Group::Editors,
        &[Ends(".sln"), Ends(".slnx"), Ends(".vcxproj")],
        &[".vs/", "*.suo", "*.user"],
        "https://learn.microsoft.com/visualstudio/extensibility/internals/solution-user-options-dot-suo-file",
    ),
    of(
        "vim",
        "Vim",
        Group::Editors,
        &[],
        &["*.sw[a-p]", "*~"],
        "https://vimhelp.org/recover.txt.html",
    ),
    of(
        "macos",
        "macOS",
        Group::Systems,
        &[],
        &[".DS_Store", "._*"],
        "https://support.apple.com/102064",
    ),
    of(
        "windows",
        "Windows",
        Group::Systems,
        &[],
        &["Thumbs.db", "[Dd]esktop.ini", "$RECYCLE.BIN/"],
        "https://learn.microsoft.com/windows/win32/shell/how-to-customize-folders-with-desktop-ini",
    ),
    of(
        "linux",
        "Linux desktops",
        Group::Systems,
        &[],
        &[".directory", ".Trash-*", ".nfs*"],
        "https://specifications.freedesktop.org/trash/latest/",
    ),
    noted(
        of(
            "local-environment",
            "Local environment files",
            Group::Local,
            &[],
            &[".env", ".env.local", ".env.*.local"],
            "https://docs.npmjs.com/cli/using-npm/developers#keeping-files-out-of-your-package",
        ),
        "A file that was committed once stays in the history: change what it holds.",
    ),
];
