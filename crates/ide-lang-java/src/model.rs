//! What Maven, Gradle and Java source files say, read as text. Nothing
//! is evaluated: a Gradle script is never run and a Maven property is
//! never interpolated, so what only the build knows is reported as
//! unresolved rather than guessed.

use std::sync::OnceLock;

use regex::Regex;

/// XML nodes read from one `pom.xml`.
const MAX_XML_NODES: u32 = 200_000;
/// Modules, includes and dependencies kept per build file.
pub(crate) const MAX_ENTRIES: usize = 256;

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid pattern"))
}

/// A Maven project model, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Pom {
    pub artifact_id: Option<String>,
    pub packaging: String,
    /// `<modules>` (Maven 3) and `<subprojects>` (Maven 4), as written.
    pub modules: Vec<String>,
    /// `maven.compiler.release`, else `source`.
    pub release: Option<String>,
    pub spring_boot: bool,
    /// Artifact ids of direct dependencies.
    pub dependencies: Vec<String>,
    /// `<build><sourceDirectory>` and `<testSourceDirectory>`, when set.
    pub source_dir: Option<String>,
    pub test_source_dir: Option<String>,
    pub unresolved: Vec<String>,
}

pub(crate) fn parse_pom(text: &str) -> Result<Pom, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        entity_resolver: None,
    };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name("project") {
        return Err("the root element is not <project>".into());
    }
    fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
        node.children()
            .find(|n| n.is_element() && n.has_tag_name(tag))
    }
    fn text_of(node: Option<roxmltree::Node<'_, '_>>) -> Option<String> {
        node.and_then(|n| n.text())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    }
    let mut pom = Pom {
        artifact_id: text_of(child(root, "artifactId")),
        packaging: text_of(child(root, "packaging")).unwrap_or_else(|| "jar".into()),
        ..Pom::default()
    };
    for (list, item) in [("modules", "module"), ("subprojects", "subproject")] {
        if let Some(modules) = child(root, list) {
            pom.modules.extend(
                modules
                    .children()
                    .filter(|n| n.has_tag_name(item))
                    .filter_map(|n| text_of(Some(n)))
                    .take(MAX_ENTRIES),
            );
        }
    }
    if let Some(properties) = child(root, "properties") {
        for name in ["maven.compiler.release", "maven.compiler.source"] {
            if let Some(value) = text_of(child(properties, name)) {
                if value.contains("${") {
                    pom.unresolved
                        .push(format!("the Java release is the property `{value}`"));
                } else {
                    pom.release = Some(value.trim_start_matches("1.").to_owned());
                }
                break;
            }
        }
    }
    let parent = child(root, "parent");
    if text_of(parent.and_then(|p| child(p, "artifactId"))).as_deref()
        == Some("spring-boot-starter-parent")
    {
        pom.spring_boot = true;
    }
    if let Some(deps) = child(root, "dependencies") {
        for dep in deps
            .children()
            .filter(|n| n.has_tag_name("dependency"))
            .take(MAX_ENTRIES)
        {
            if let Some(id) = text_of(child(dep, "artifactId")) {
                if id.starts_with("spring-boot-starter") {
                    pom.spring_boot = true;
                }
                pom.dependencies.push(id);
            }
        }
    }
    if let Some(build) = child(root, "build") {
        pom.source_dir = text_of(child(build, "sourceDirectory"));
        pom.test_source_dir = text_of(child(build, "testSourceDirectory"));
        let plugins = child(build, "plugins")
            .into_iter()
            .flat_map(|p| p.children());
        if plugins
            .filter(|n| n.has_tag_name("plugin"))
            .any(|p| text_of(child(p, "artifactId")).as_deref() == Some("spring-boot-maven-plugin"))
        {
            pom.spring_boot = true;
        }
    }
    if child(root, "profiles").is_some() {
        pom.unresolved
            .push("profiles may change the build; they are not evaluated".into());
    }
    Ok(pom)
}

/// What a Gradle settings script includes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GradleSettings {
    pub root_name: Option<String>,
    /// Included project paths as folders (`:libs:core` -> `libs/core`).
    pub includes: Vec<String>,
    pub unresolved: Vec<String>,
}

/// `include("a", ":b:c")`, `include 'x'` and multi-line forms, and
/// `rootProject.name`. A project whose folder is set by the script
/// (`projectDir = ...`) is reported, not followed.
pub(crate) fn parse_settings(text: &str) -> GradleSettings {
    static INCLUDE: OnceLock<Regex> = OnceLock::new();
    static QUOTED: OnceLock<Regex> = OnceLock::new();
    static NAME: OnceLock<Regex> = OnceLock::new();
    let text = strip_comments(text);
    let mut out = GradleSettings::default();
    let quoted = re(&QUOTED, r#"["']([^"'\n]+)["']"#);
    for m in re(&INCLUDE, r"\binclude\b").find_iter(&text) {
        let statement = statement_after(&text[m.end()..]);
        for c in quoted.captures_iter(statement) {
            let path = c[1].trim_start_matches(':').replace(':', "/");
            if !path.is_empty() && !out.includes.contains(&path) && out.includes.len() < MAX_ENTRIES
            {
                out.includes.push(path);
            }
        }
    }
    out.root_name = re(&NAME, r#"rootProject\.name\s*=\s*["']([^"']+)["']"#)
        .captures(&text)
        .map(|c| c[1].to_owned());
    if text.contains("projectDir") {
        out.unresolved
            .push("some project folders are set by the settings script".into());
    }
    if !text.contains("include") && text.contains("fileTree") {
        out.unresolved
            .push("projects are found by the settings script".into());
    }
    out
}

/// The text of one statement: up to a line end outside parentheses that
/// does not follow a comma.
fn statement_after(text: &str) -> &str {
    let mut depth = 0i32;
    let mut last = ' ';
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '\n' if depth <= 0 && last != ',' => return &text[..i],
            _ => {}
        }
        if !c.is_whitespace() {
            last = c;
        }
    }
    text
}

/// `//` line and `/* */` block comments removed (strings are not
/// tracked: a `//` inside a quoted URL ends that line early, which only
/// hides text discovery would not use).
fn strip_comments(text: &str) -> String {
    static BLOCK: OnceLock<Regex> = OnceLock::new();
    static LINE: OnceLock<Regex> = OnceLock::new();
    let without_blocks = re(&BLOCK, r"(?s)/\*.*?\*/").replace_all(text, " ");
    re(&LINE, r"(?m)(^|[^:])//.*$")
        .replace_all(&without_blocks, "$1")
        .into_owned()
}

/// What a Gradle build script declares, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GradleBuild {
    pub application: bool,
    pub spring_boot: bool,
    pub main_class: Option<String>,
    /// Project dependencies as folders (`project(':lib')` -> `lib`).
    pub project_dependencies: Vec<String>,
}

pub(crate) fn parse_gradle_build(text: &str) -> GradleBuild {
    static APPLICATION: OnceLock<Regex> = OnceLock::new();
    static MAIN: OnceLock<Regex> = OnceLock::new();
    static PROJECT: OnceLock<Regex> = OnceLock::new();
    let text = strip_comments(text);
    let mut build = GradleBuild {
        application: re(
            &APPLICATION,
            r#"(?m)(?:plugins\s*\{[^}]*?(?:^|[\s{;])application\s*(?:$|[;}])|id\s*\(?\s*["']application["']|apply\s+plugin\s*:\s*["']application["'])"#,
        )
        .is_match(&text),
        spring_boot: text.contains("org.springframework.boot"),
        main_class: re(
            &MAIN,
            r#"mainClass(?:Name)?\s*(?:=|\.set\s*\()\s*["']([\w.$]+)["']"#,
        )
        .captures(&text)
        .map(|c| c[1].to_owned()),
        ..GradleBuild::default()
    };
    for c in re(
        &PROJECT,
        r#"project\s*\(\s*(?:path\s*:\s*)?["'](:[\w:.\-]*)["']"#,
    )
    .captures_iter(&text)
    .take(MAX_ENTRIES)
    {
        let dir = c[1].trim_start_matches(':').replace(':', "/");
        if !build.project_dependencies.contains(&dir) {
            build.project_dependencies.push(dir);
        }
    }
    build
}

/// What a Java source file declares, from its text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SourceFacts {
    pub package: Option<String>,
    /// A `static void main(String...)` method.
    pub main: bool,
    /// `@SpringBootApplication`.
    pub spring_boot: bool,
}

pub(crate) fn scan_source(text: &str) -> SourceFacts {
    static PACKAGE: OnceLock<Regex> = OnceLock::new();
    static MAIN: OnceLock<Regex> = OnceLock::new();
    let text = strip_comments(text);
    SourceFacts {
        package: re(&PACKAGE, r"(?m)^\s*package\s+([\w.]+)\s*;")
            .captures(&text)
            .map(|c| c[1].to_owned()),
        main: re(
            &MAIN,
            r"\bstatic\s+(?:final\s+)?(?:public\s+)?void\s+main\s*\(\s*(?:final\s+)?String\s*(?:\[\s*\]|\.\.\.)",
        )
        .is_match(&text),
        spring_boot: text.contains("@SpringBootApplication"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pom_gives_its_modules_release_and_spring_boot() {
        let pom = parse_pom(
            r#"<?xml version="1.0"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
  <parent><artifactId>spring-boot-starter-parent</artifactId></parent>
  <artifactId>shop</artifactId>
  <packaging>pom</packaging>
  <modules><module>core</module><module>app</module></modules>
  <properties><maven.compiler.release>17</maven.compiler.release></properties>
  <dependencies><dependency><artifactId>junit-jupiter</artifactId></dependency></dependencies>
  <profiles><profile/></profiles>
</project>"#,
        )
        .unwrap();
        assert_eq!(pom.artifact_id.as_deref(), Some("shop"));
        assert_eq!(pom.packaging, "pom");
        assert_eq!(pom.modules, ["core", "app"]);
        assert_eq!(pom.release.as_deref(), Some("17"));
        assert!(pom.spring_boot);
        assert_eq!(pom.dependencies, ["junit-jupiter"]);
        assert_eq!(pom.unresolved.len(), 1);
    }

    #[test]
    fn a_pom_with_a_doctype_or_property_release_is_not_guessed() {
        assert!(parse_pom("<!DOCTYPE x [<!ENTITY a 'b'>]><project/>").is_err());
        let pom = parse_pom(
            "<project><properties><maven.compiler.release>${java.version}</maven.compiler.release></properties></project>",
        )
        .unwrap();
        assert_eq!(pom.release, None);
        assert!(pom.unresolved[0].contains("${java.version}"));
    }

    #[test]
    fn settings_include_groovy_kotlin_and_multi_line_forms() {
        let s = parse_settings(
            "rootProject.name = 'shop'\n// include 'commented'\ninclude 'app', ':libs:core'\ninclude(\n  \"api\",\n  \"web\"\n)\nincludeBuild('tools')\n",
        );
        assert_eq!(s.root_name.as_deref(), Some("shop"));
        assert_eq!(s.includes, ["app", "libs/core", "api", "web"]);
        assert!(s.unresolved.is_empty());
        let custom = parse_settings("include ':x'\nproject(':x').projectDir = file('elsewhere')\n");
        assert_eq!(custom.unresolved.len(), 1);
    }

    #[test]
    fn a_build_script_gives_plugins_main_class_and_project_dependencies() {
        let groovy = parse_gradle_build(
            "plugins {\n  id 'application'\n}\napplication { mainClass = 'shop.App' }\ndependencies { implementation project(':libs:core') }\n",
        );
        assert!(groovy.application);
        assert_eq!(groovy.main_class.as_deref(), Some("shop.App"));
        assert_eq!(groovy.project_dependencies, ["libs/core"]);
        let kotlin = parse_gradle_build(
            "plugins {\n    application\n    id(\"org.springframework.boot\") version \"3.4.0\"\n}\napplication { mainClass.set(\"a.B\") }\ndependencies { implementation(project(path = \":lib\")) }\n",
        );
        assert!(kotlin.application && kotlin.spring_boot);
        assert_eq!(kotlin.main_class.as_deref(), Some("a.B"));
        let plain = parse_gradle_build("plugins { id 'java-library' }\n");
        assert!(!plain.application && plain.main_class.is_none());
    }

    #[test]
    fn sources_name_their_package_main_method_and_spring_boot() {
        let facts = scan_source(
            "/* package wrong; */\npackage shop.app;\n\n@SpringBootApplication\npublic class App {\n  public static void main(String[] args) {}\n}\n",
        );
        assert_eq!(facts.package.as_deref(), Some("shop.app"));
        assert!(facts.main && facts.spring_boot);
        assert!(scan_source("class A { static public void main(final String... a) {} }").main);
        assert!(
            !scan_source("class A { void main(int x) {} // static void main(String[] a)\n}").main
        );
    }
}
