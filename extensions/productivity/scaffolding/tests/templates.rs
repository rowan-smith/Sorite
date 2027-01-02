//! The catalogue, templates as files, and what a project suggests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_language_api::blueprints::{Answers, Blueprint, ParameterKind, Purpose};
use ide_language_api::project_templates::{MAX_TEMPLATES, TemplateProvider};
use ide_scaffolding::suggest::{Files, languages, suggest};
use ide_scaffolding::{Catalogue, from_file, parse};

/// Every set of answers to the questions with few answers.
fn all_answers(b: &Blueprint) -> Vec<Answers> {
    let mut sets = vec![Answers::new()];
    if b.purpose == Purpose::Project {
        sets[0].insert("name".into(), "my-App".into());
    }
    for p in &b.parameters {
        let choices: Vec<String> = match p.kind {
            ParameterKind::Choice => p.choices.clone(),
            ParameterKind::Switch => vec!["true".into(), "false".into()],
            ParameterKind::Name => vec!["OrderLine".into()],
            ParameterKind::Path => vec!["shop.orders".into()],
            ParameterKind::Text => vec!["order line".into()],
        };
        let empty = p.optional.then(String::new);
        sets = (choices.into_iter().chain(empty))
            .flat_map(|c| {
                sets.iter().map(move |s| {
                    let mut s = s.clone();
                    s.insert(p.id.clone(), c.clone());
                    s
                })
            })
            .collect();
    }
    sets
}

#[test]
fn every_template_of_the_catalogue_can_be_filled() {
    let all = Catalogue.blueprints();
    assert_eq!(all.len(), 20);
    assert!(all.len() <= MAX_TEMPLATES);
    for b in &all {
        for p in &b.parameters {
            let asked = p.default.is_empty() && !p.optional && p.kind != ParameterKind::Switch;
            assert!(!p.label.is_empty() && (!asked || p.id != "x"), "{}", b.id);
        }
        for answers in all_answers(b) {
            let made = b
                .fill(&answers)
                .unwrap_or_else(|e| panic!("{} {answers:?}: {e}", b.id));
            assert!(made.open.is_some(), "{} {answers:?}", b.id);
            for f in &made.files {
                let at = format!("{} {} {answers:?}\n{}", b.id, f.path, f.text);
                assert!(
                    !f.text.contains("{{") && !f.text.contains("\n\n\n\n"),
                    "{at}"
                );
                assert!(
                    !f.text.starts_with('\n') && !f.text.ends_with("\n\n"),
                    "{at}"
                );
                assert!(f.text.is_empty() || f.text.ends_with('\n'), "{at}");
                assert!(f.text.lines().all(|l| l.trim_end() == l), "{at}");
            }
        }
    }
}

/// Writes every template with every answer, for the real tools. See
/// `verify.py`.
#[test]
#[ignore = "run by verify.py, with SORITE_TEMPLATES naming an empty folder"]
fn write_all() {
    let out = PathBuf::from(std::env::var("SORITE_TEMPLATES").unwrap());
    for b in Catalogue.blueprints() {
        for (i, answers) in all_answers(&b).into_iter().enumerate() {
            let folder = out.join(format!("{}.{i}", b.id));
            for f in b.fill(&answers).unwrap().files {
                let path = folder.join(f.path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, f.text).unwrap();
            }
            let said: String = answers.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
            std::fs::write(folder.with_extension(format!("{i}.answers")), said).unwrap();
        }
    }
}

#[derive(Default)]
struct Tree(BTreeMap<PathBuf, String>);

impl Tree {
    fn new(all: &[(&str, &str)]) -> Self {
        let own = |(p, t): &(&str, &str)| (Path::new("/w").join(p), (*t).to_owned());
        Self(all.iter().map(own).collect())
    }

    fn ask(&self, what: &str, folder: &str) -> Option<(String, String)> {
        let root = Path::new("/w");
        let found = suggest(what, root, &root.join(folder), self)?;
        Some((found.answer, found.why))
    }
}

impl Files for Tree {
    fn text(&self, path: &Path) -> Option<String> {
        self.0.get(path).cloned()
    }
    fn names(&self, folder: &Path) -> Vec<String> {
        let below = self.0.keys().filter_map(|p| p.strip_prefix(folder).ok());
        let mut names: Vec<String> = below
            .filter_map(|p| Some(p.iter().next()?.to_string_lossy().into_owned()))
            .collect();
        names.dedup();
        names
    }
}

fn said(answer: &str, why: &str) -> Option<(String, String)> {
    Some((answer.into(), why.into()))
}

#[test]
fn a_namespace_comes_from_the_project() {
    let ask = |all: &[(&str, &str)], folder: &str| Tree::new(all).ask("csharp-namespace", folder);
    let plain = ("src/My-Shop.Api/My-Shop.Api.csproj", "<Project/>");
    assert_eq!(
        ask(&[plain], "src/My-Shop.Api/Orders/2024 old"),
        said(
            "My_Shop.Api.Orders._2024_old",
            "from the name of My-Shop.Api.csproj and the folder"
        )
    );
    assert_eq!(
        ask(&[plain], "src/My-Shop.Api"),
        said("My_Shop.Api", "from the name of My-Shop.Api.csproj")
    );
    let own = ("a/a.csproj", "<RootNamespace>Shop.Core</RootNamespace>");
    assert_eq!(
        ask(&[own], "a/Orders"),
        said(
            "Shop.Core.Orders",
            "from RootNamespace in a.csproj and the folder"
        )
    );
    // A file beside it knows better.
    for (text, name) in [
        ("using X;\n\nnamespace Other.Place;\n", "Other.Place"),
        ("namespace Old.Way\r\n{\r\n}\r\n", "Old.Way"),
        ("namespace Old.Way {\n}\n", "Old.Way"),
    ] {
        assert_eq!(
            ask(&[own, ("a/Orders/B.cs", text)], "a/Orders"),
            said(name, "as in B.cs")
        );
    }
    // No evidence, no answer.
    let built = ("a/a.csproj", "<RootNamespace>$(Name).X</RootNamespace>");
    assert_eq!(ask(&[built], "a"), None);
    assert_eq!(ask(&[("x.txt", "")], ""), None);
}

#[test]
fn a_package_comes_from_the_folder_or_a_file_beside() {
    let ask = |all: &[(&str, &str)], folder: &str| Tree::new(all).ask("java-package", folder);
    let below = "from the folder below src/test/java";
    assert_eq!(
        ask(&[], "app/src/test/java/org/shop"),
        said("org.shop", below)
    );
    assert_eq!(ask(&[], "app/src/test/java"), said("", below));
    assert_eq!(ask(&[], "app/src/test/java/no-name"), None);
    assert_eq!(ask(&[], "lib/org/shop"), None);
    let file = (
        "lib/org/shop/A.java",
        "// x\npackage org.shop; // y\nclass A {}\n",
    );
    assert_eq!(
        ask(&[file], "lib/org/shop"),
        said("org.shop", "as in A.java")
    );
}

#[test]
fn test_frameworks_are_those_the_project_uses() {
    for (what, file, text, found) in [
        (
            "csharp-test-framework",
            "t/t.csproj",
            r#"<PackageReference Include="xunit.v3" />"#,
            Some("xUnit"),
        ),
        (
            "csharp-test-framework",
            "t/t.csproj",
            r#"<PackageReference Include="NUnit" />"#,
            Some("NUnit"),
        ),
        (
            "csharp-test-framework",
            "t/t.csproj",
            r#"<Project Sdk="MSTest.Sdk/4.0.2">"#,
            Some("MSTest"),
        ),
        (
            "csharp-test-framework",
            "t/t.csproj",
            r#"Include="xunit" Include="NUnit""#,
            None,
        ),
        (
            "java-test-framework",
            "pom.xml",
            "<artifactId>junit-jupiter</artifactId>",
            Some("JUnit 5 or later"),
        ),
        (
            "java-test-framework",
            "build.gradle.kts",
            r#"("junit:junit:4.13.2")"#,
            Some("JUnit 4"),
        ),
        ("java-test-framework", "build.gradle", "", None),
        (
            "javascript-test-runner",
            "package.json",
            r#"{"devDependencies":{"vitest":"^5"}}"#,
            Some("Vitest"),
        ),
        (
            "javascript-test-runner",
            "package.json",
            r#"{"devDependencies":{"jest":"^30"}}"#,
            Some("Jest"),
        ),
        (
            "javascript-test-runner",
            "package.json",
            r#"{"scripts":{"test":"node --test"}}"#,
            Some("node:test"),
        ),
        ("javascript-test-runner", "package.json", "{}", None),
        (
            "python-test-framework",
            "t/test_a.py",
            "import unittest\n",
            Some("unittest"),
        ),
        (
            "python-test-framework",
            "t/test_a.py",
            "from pytest import fixture\n",
            Some("pytest"),
        ),
        ("python-test-framework", "conftest.py", "", Some("pytest")),
        (
            "python-test-framework",
            "pyproject.toml",
            "test = [\"pytest\"]",
            Some("pytest"),
        ),
        ("python-test-framework", "pyproject.toml", "", None),
    ] {
        let found_here = Tree::new(&[(file, text)]).ask(what, "t").map(|f| f.0);
        assert_eq!(found_here.as_deref(), found, "{what} {file} {text}");
    }
}

#[test]
fn files_are_named_as_most_beside_them() {
    let ask = |names: &[&str]| {
        let all: Vec<(&str, &str)> = names.iter().map(|n| (*n, "")).collect();
        Tree::new(&all).ask("file-names", "")
    };
    assert_eq!(
        ask(&["a-b.ts", "c-d.ts", "EfGh.ts"]),
        said("kebab-case", "like a-b.ts")
    );
    assert_eq!(
        ask(&["orderLine.ts"]),
        said("camelCase", "like orderLine.ts")
    );
    assert_eq!(
        ask(&["App.tsx", "index.ts"]),
        said("PascalCase", "like App.tsx")
    );
    assert_eq!(ask(&["index.ts", "main.ts"]), None);
    assert_eq!(ask(&["a-b.ts", "aB.ts"]), None);
    let t = Tree::new(&[("tsconfig.json", ""), ("s/a.js", ""), ("n/x.md", "")]);
    assert_eq!(t.ask("javascript-language", "s"), said("js", "like a.js"));
    assert_eq!(
        t.ask("javascript-language", "n"),
        said("ts", "as there is a tsconfig.json")
    );
    assert_eq!(t.ask("nothing-known", "n"), None);
}

#[test]
fn a_file_becomes_a_template_that_makes_it_again() {
    let text =
        "class Order {\n  OrderLine x = {{1}, {2}};\n  Order() {} // Order, reOrder\n}\n'''\n";
    let made = from_file("Order.cs", text, Some("csharp")).unwrap();
    let read = parse(&made).unwrap();
    assert_eq!(read.languages, ["csharp"]);
    let fill = |name: &str| {
        read.fill(&[("name".to_owned(), name.to_owned())].into())
            .unwrap()
    };
    let again = fill("Order");
    assert_eq!(
        (again.files[0].path.as_str(), again.files[0].text.as_str()),
        ("Order.cs", text)
    );
    let other = fill("Bill");
    assert_eq!(other.files[0].path, "Bill.cs");
    assert_eq!(
        other.files[0].text,
        "class Bill {\n  OrderLine x = {{1}, {2}};\n  Bill() {} // Bill, reOrder\n}\n'''\n"
    );
    // A name that is none in code is asked for as text.
    let made = parse(&from_file("order-line.test.ts", "order-line", None).unwrap()).unwrap();
    assert_eq!(made.parameters[0].kind, ParameterKind::Text);
    assert!(from_file(".env", "A=1", None).is_err());
}

#[test]
fn a_wrong_file_says_where() {
    let good = from_file("A.cs", "class A {}\n", None).unwrap();
    assert!(parse(&good).is_ok());
    let said = parse(&good.replace("format = 1", "format = 1\nruns = \"rm\"")).unwrap_err();
    assert!(said.contains("line 2") && said.contains("runs"), "{said}");
    assert!(parse("").unwrap_err().contains("format 0"));
    assert!(parse(&good.replace("{{name}}.cs", "../{{name}}.cs")).is_ok());
    let b = parse(&good.replace("{{name}}.cs", "../{{name}}.cs")).unwrap();
    assert!(
        b.fill(&[("name".to_owned(), "A".to_owned())].into())
            .is_err()
    );
}

#[test]
fn the_nearest_project_says_the_languages() {
    let t = Tree::new(&[
        ("Cargo.toml", ""),
        ("web/package.json", ""),
        ("web/gen/a.py", ""),
    ]);
    let of = |folder: &str| languages(Path::new("/w"), &Path::new("/w").join(folder), &t);
    assert_eq!(of(""), ["rust"]);
    assert_eq!(of("src/deep"), ["rust"]);
    assert_eq!(of("web/src"), ["typescript"]);
    assert_eq!(of("web/gen"), ["python"]);
}

#[test]
fn the_template_of_the_guide_is_one() {
    let guide = include_str!("../../../../docs/docs/guides/file-templates.md").replace('\r', "");
    let text = guide.split("```toml\n").nth(1).unwrap();
    let b = parse(text.split("```").next().unwrap()).unwrap();
    for answers in all_answers(&b) {
        let made = b.fill(&answers).unwrap();
        assert_eq!(made.files[0].path, "OrderLineHandler.cs");
        let logs = made.files[0].text.contains("\n    // log here\n}");
        assert_eq!(logs, answers["logged"] == "true");
    }
}

/// Git on Windows checks templates out with `\r\n`. The new files are the
/// same as elsewhere.
#[test]
fn line_ends_of_the_template_do_not_reach_the_file() {
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/templates")).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let unix = text.replace("\r\n", "\n");
        let windows = unix.replace('\n', "\r\n");
        let (a, b) = (parse(&unix).unwrap(), parse(&windows).unwrap());
        assert_eq!(a.files, b.files);
        assert_eq!(a, b);
    }
}
