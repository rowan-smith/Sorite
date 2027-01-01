//! What the files of a project say about the answers to a template's
//! questions. Each answer has its evidence, in words; without evidence there
//! is no answer. Files are read through [`Files`] and only as text.

use std::path::{Path, PathBuf};

/// The files of a project, as the host lets them be read.
pub trait Files {
    /// A small text file, or `None`.
    fn text(&self, path: &Path) -> Option<String>;
    /// The names in a folder, in order.
    fn names(&self, folder: &Path) -> Vec<String>;
}

/// An answer and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub answer: String,
    pub why: String,
}

fn say(answer: impl Into<String>, why: impl Into<String>) -> Option<Suggestion> {
    Some(Suggestion {
        answer: answer.into(),
        why: why.into(),
    })
}

/// Files of a folder that are looked into for an example.
const LOOKED_INTO: usize = 8;

/// An answer for `what` (a parameter's `suggest`) in `folder`, within
/// `root`.
pub fn suggest(what: &str, root: &Path, folder: &Path, files: &dyn Files) -> Option<Suggestion> {
    folder.starts_with(root).then_some(())?;
    let at = At {
        root,
        folder,
        files,
    };
    match what {
        "csharp-namespace" => at.csharp_namespace(),
        "csharp-test-framework" => at.csharp_tests(),
        "java-package" => at.java_package(),
        "java-test-framework" => at.java_tests(),
        "javascript-test-runner" => at.javascript_tests(),
        "javascript-language" => at.javascript_language(),
        "python-test-framework" => at.python_tests(),
        "file-names" => at.file_names(),
        _ => None,
    }
}

struct At<'a> {
    root: &'a Path,
    folder: &'a Path,
    files: &'a dyn Files,
}

impl At<'_> {
    /// The folder and those above it, up to the root.
    fn upward(&self) -> impl Iterator<Item = &Path> {
        let root = self.root;
        self.folder
            .ancestors()
            .take_while(move |a| a.starts_with(root))
    }

    /// The nearest file that `fits`, in the folder or above.
    fn nearest(&self, fits: impl Fn(&str) -> bool) -> Option<(PathBuf, String)> {
        self.upward().find_map(|folder| {
            let name = self.files.names(folder).into_iter().find(|n| fits(n))?;
            Some((folder.join(&name), name))
        })
    }

    /// The first answer that `read` finds in a file beside the new one.
    fn beside(&self, ending: &str, read: impl Fn(&str) -> Option<String>) -> Option<Suggestion> {
        let names = self.files.names(self.folder).into_iter();
        names
            .filter(|n| n.ends_with(ending))
            .take(LOOKED_INTO)
            .find_map(|name| {
                let found = read(&self.files.text(&self.folder.join(&name))?)?;
                say(found, format!("as in {name}"))
            })
    }

    fn csharp_namespace(&self) -> Option<Suggestion> {
        let declared = |text: &str| {
            text.lines().find_map(|line| {
                let name = line.strip_prefix("namespace ")?;
                let name = name.trim_end_matches(['{', ' ', ';', '\r']).trim();
                is_path(name).then(|| name.to_owned())
            })
        };
        if let Some(found) = self.beside(".cs", declared) {
            return Some(found);
        }
        let (path, name) = self.nearest(|n| n.ends_with(".csproj"))?;
        let text = self.files.text(&path)?;
        let (base, how) = match element(&text, "RootNamespace") {
            Some(own) if is_path(own) => (own.to_owned(), format!("from RootNamespace in {name}")),
            // Something that only the build can work out.
            Some(_) => return None,
            None => {
                let stem = name.strip_suffix(".csproj")?;
                (
                    stem.split('.')
                        .map(identifier)
                        .collect::<Vec<_>>()
                        .join("."),
                    format!("from the name of {name}"),
                )
            }
        };
        let below = self.folder.strip_prefix(path.parent()?).ok()?;
        let mut all = vec![base];
        all.extend(below.iter().map(|p| identifier(&p.to_string_lossy())));
        let how = match all.len() {
            1 => how,
            _ => format!("{how} and the folder"),
        };
        say(all.join("."), how)
    }

    fn csharp_tests(&self) -> Option<Suggestion> {
        let (path, name) = self.nearest(|n| n.ends_with(".csproj"))?;
        let text = self.files.text(&path)?.to_lowercase();
        let uses = |package: &str| text.contains(&format!("include=\"{package}"));
        let all: Vec<&str> = [("xUnit", "xunit"), ("NUnit", "nunit"), ("MSTest", "mstest")]
            .into_iter()
            .filter(|(_, package)| uses(package) || text.contains(&format!("sdk=\"{package}.sdk")))
            .map(|(name, _)| name)
            .collect();
        match all[..] {
            [one] => say(one, format!("as {name} uses it")),
            _ => None,
        }
    }

    fn java_package(&self) -> Option<Suggestion> {
        let declared = |text: &str| {
            text.lines().find_map(|line| {
                let name = line.strip_prefix("package ")?;
                let name = name.split(';').next()?.trim();
                is_path(name).then(|| name.to_owned())
            })
        };
        if let Some(found) = self.beside(".java", declared) {
            return Some(found);
        }
        // Maven's and Gradle's way: src/NAME/java, and packages below.
        let parts: Vec<String> = (self.folder.strip_prefix(self.root).ok()?.iter())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let source = (0..parts.len()).find(|i| {
            parts[*i] == "src"
                && parts
                    .get(i + 2)
                    .is_some_and(|l| l == "java" || l == "kotlin")
        })?;
        let package = parts[source + 3..].join(".");
        let roots = parts[source..source + 3].join("/");
        (package.is_empty() || is_path(&package)).then_some(())?;
        say(package, format!("from the folder below {roots}"))
    }

    fn java_tests(&self) -> Option<Suggestion> {
        let builds = ["pom.xml", "build.gradle", "build.gradle.kts"];
        let (path, name) = self.nearest(|n| builds.contains(&n))?;
        let text = self.files.text(&path)?;
        let newer = text.contains("junit-jupiter") || text.contains("useJUnitPlatform");
        let older =
            text.contains("<artifactId>junit</artifactId>") || text.contains("junit:junit:4");
        match (newer, older) {
            (true, false) => say("JUnit 5 or later", format!("as {name} uses it")),
            (false, true) => say("JUnit 4", format!("as {name} uses it")),
            _ => None,
        }
    }

    fn javascript_tests(&self) -> Option<Suggestion> {
        let (path, name) = self.nearest(|n| n == "package.json")?;
        let text = self.files.text(&path)?;
        let uses = |package: &str| text.contains(&format!("\"{package}\":"));
        match (uses("vitest"), uses("jest") || uses("@jest/globals")) {
            (true, false) => say("Vitest", format!("as {name} uses it")),
            (false, true) => say("Jest", format!("as {name} uses it")),
            (false, false) if text.contains("node --test") => {
                say("node:test", format!("as {name} runs it"))
            }
            _ => None,
        }
    }

    fn javascript_language(&self) -> Option<Suggestion> {
        let names = self.files.names(self.folder);
        let has = |ending: &str| names.iter().find(|n| n.ends_with(ending));
        match (has(".ts").or(has(".tsx")), has(".js").or(has(".jsx"))) {
            (Some(one), None) => say("ts", format!("like {one}")),
            (None, Some(one)) => say("js", format!("like {one}")),
            _ => {
                let (_, name) = self.nearest(|n| n == "tsconfig.json")?;
                say("ts", format!("as there is a {name}"))
            }
        }
    }

    fn python_tests(&self) -> Option<Suggestion> {
        let here = self.beside(".py", |text| {
            let imports = |module: &str| {
                text.lines().any(|l| {
                    l.trim_end() == format!("import {module}")
                        || l.starts_with(&format!("from {module} "))
                })
            };
            match (imports("pytest"), imports("unittest")) {
                (true, false) => Some("pytest".into()),
                (false, true) => Some("unittest".into()),
                _ => None,
            }
        });
        here.or_else(|| {
            let (_, name) = self.nearest(|n| n == "pytest.ini" || n == "conftest.py")?;
            say("pytest", format!("as there is a {name}"))
        })
        .or_else(|| {
            let (path, name) = self.nearest(|n| n == "pyproject.toml")?;
            let uses = self.files.text(&path)?.contains("pytest");
            uses.then(|| say("pytest", format!("as {name} names it")))?
        })
    }

    /// How most files beside the new one are named. Names of one small word
    /// say nothing.
    fn file_names(&self) -> Option<Suggestion> {
        let mut counts = [0usize; 3];
        let mut example = [None, None, None];
        for name in self.files.names(self.folder) {
            if !(name.ends_with(".ts") || name.ends_with(".tsx")) || name.ends_with(".d.ts") {
                continue;
            }
            let stem = name.split('.').next().unwrap_or_default();
            let capital = stem.starts_with(char::is_uppercase);
            let kind = match stem {
                s if s.contains('-') && !capital => 0,
                s if s.contains(['-', '_']) => continue,
                _ if capital => 2,
                s if s.contains(char::is_uppercase) => 1,
                _ => continue,
            };
            counts[kind] += 1;
            example[kind].get_or_insert(name);
        }
        let most = *counts.iter().max()?;
        let kind = counts.iter().position(|c| *c == most)?;
        let alone = most > 0 && counts.iter().filter(|c| **c == most).count() == 1;
        alone.then_some(())?;
        let answer = ["kebab-case", "camelCase", "PascalCase"][kind];
        say(answer, format!("like {}", example[kind].as_deref()?))
    }
}

/// Names with dots between them.
fn is_path(text: &str) -> bool {
    text.split('.').all(|part| {
        part.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && part.chars().all(|c| c.is_alphanumeric() || c == '_')
    })
}

/// A folder's or file's name as a part of a namespace, as the .NET tools
/// make one.
fn identifier(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    if out.starts_with(|c: char| c.is_numeric()) {
        out.insert(0, '_');
    }
    out
}

/// The text of the first element `name` in a project file.
fn element<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let after = text.split_once(&format!("<{name}>"))?.1;
    Some(after.split_once("</")?.0.trim())
}

/// The languages of the files in the folder, or else in the nearest one above
/// that has any: a C# project inside a Rust one is a C# project.
pub fn languages(root: &Path, folder: &Path, files: &dyn Files) -> Vec<&'static str> {
    let at = At {
        root,
        folder,
        files,
    };
    let mut out = Vec::new();
    for above in at.upward() {
        for name in files.names(above) {
            let name = name.to_lowercase();
            let ending = name.rsplit_once('.').map_or("", |(_, e)| e);
            let found = match (&*name, ending) {
                (_, "cs" | "csproj" | "sln" | "slnx") => "csharp",
                ("pom.xml" | "build.gradle" | "build.gradle.kts", _) | (_, "java") => "java",
                ("package.json" | "tsconfig.json", _) | (_, "ts" | "tsx" | "js" | "jsx") => {
                    "typescript"
                }
                ("pyproject.toml" | "setup.py" | "requirements.txt", _) | (_, "py") => "python",
                ("cargo.toml", _) | (_, "rs") => "rust",
                ("cmakelists.txt", _) | (_, "cpp" | "cc" | "cxx" | "hpp") => "cpp",
                (_, "c" | "h") => "c",
                _ => continue,
            };
            if !out.contains(&found) {
                out.push(found);
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}
