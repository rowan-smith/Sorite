//! Phase 3 028: Maven and Gradle dependency graphs from fixtures: the same
//! two-module build (an app using a library, a version from a property or
//! a version catalog, a test dependency) as Maven and as Gradle with
//! dependency locking. Reading is pure; `ide-core`'s `dependencies_real.rs`
//! compares with what Maven and Gradle resolve.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_language_api::dependencies::{
    DependencyGraph, DependencySource, Facts, FileRole, Place, ResolvedOutput,
};
use ide_language_api::prelude::{
    CancelToken, LanguageId, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId,
    SnapshotLimits, WorkspaceSnapshot,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/dependencies")
        .join(name)
}

fn provider() -> Arc<dyn LanguageProvider> {
    ide_lang_java::providers()
        .into_iter()
        .find(|p| p.id().as_str() == "sorite.java/dependencies")
        .expect("the JVM dependencies provider")
}

fn project(root: &Path) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.java/project#.".into(),
        provider: ProviderId::parse("sorite.java/project").unwrap(),
        root: root.to_path_buf(),
        language: LanguageId::new("java"),
        targets: Vec::new(),
        model: Default::default(),
        toolchain: None,
    }
}

fn texts(root: &Path) -> Vec<(String, FileRole, String)> {
    let snapshot =
        WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap();
    provider()
        .dependency_files(&project(root), &snapshot)
        .iter()
        .map(|f| {
            (
                f.path.clone(),
                f.role,
                std::fs::read_to_string(root.join(&f.path)).unwrap(),
            )
        })
        .collect()
}

fn sources(texts: &[(String, FileRole, String)]) -> Vec<DependencySource<'_>> {
    texts
        .iter()
        .map(|(path, role, text)| DependencySource {
            path,
            role: *role,
            text,
        })
        .collect()
}

fn read_at(root: &Path) -> Result<DependencyGraph, ProviderError> {
    let t = texts(root);
    provider().read_dependencies(&project(root), &sources(&t))
}

fn edges(g: &DependencyGraph) -> Vec<String> {
    let mut out: Vec<String> = g
        .edges
        .iter()
        .map(|e| {
            format!(
                "{} -> {} {:?}{}",
                g.packages[e.from].id,
                g.packages[e.to].id,
                e.kind,
                if e.indirect { " indirect" } else { "" }
            )
        })
        .collect();
    out.sort();
    out
}

fn copy(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn the_poms_declare_the_build_graph() {
    let g = read_at(&fixture("maven")).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert_eq!(
        edges(&g),
        [
            "com.example:app@1.0.0 -> com.example:lib@1.0.0 Normal",
            "com.example:app@1.0.0 -> junit:junit@4.13.2 Dev",
            "com.example:app@1.0.0 -> org.apache.commons:commons-lang3@3.17.0 Normal",
            "com.example:lib@1.0.0 -> org.apache.commons:commons-text@1.12.0 Normal",
        ]
    );
    // The managed version came through a property of the parent; the
    // place is the <dependency> element.
    let app = g.find("com.example:app@1.0.0").unwrap();
    let lang = g.find("org.apache.commons:commons-lang3@3.17.0").unwrap();
    let e = g
        .edges
        .iter()
        .find(|e| e.from == app && e.to == lang)
        .unwrap();
    let text = std::fs::read_to_string(fixture("maven/app/pom.xml")).unwrap();
    let Place::Bytes(r) = &e.location.as_ref().unwrap().place else {
        panic!("a byte range")
    };
    assert!(text[r.clone()].starts_with("<dependency>"));
    assert!(text[r.clone()].contains("commons-lang3"));
}

#[test]
fn the_gradle_lockfiles_pin_the_build_graph() {
    let g = read_at(&fixture("gradle")).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Locked, "{:?}", g.notes);
    assert_eq!(
        edges(&g),
        [
            ":app -> :lib Normal",
            ":app -> junit:junit@4.13.2 Dev",
            ":app -> org.apache.commons:commons-lang3@3.17.0 Normal",
            ":app -> org.apache.commons:commons-text@1.12.0 Normal indirect",
            ":app -> org.hamcrest:hamcrest-core@1.3 Dev indirect",
            ":lib -> org.apache.commons:commons-lang3@3.14.0 Normal indirect",
            ":lib -> org.apache.commons:commons-text@1.12.0 Normal",
        ]
    );
    // Two versions of commons-lang3: the library's own lock and the app's.
    assert_eq!(
        g.packages
            .iter()
            .filter(|p| p.name == "commons-lang3")
            .count(),
        2
    );
    // The catalog accessor is placed where the script uses it.
    let app = g.find(":app").unwrap();
    let junit = g.find("junit:junit@4.13.2").unwrap();
    let e = g
        .edges
        .iter()
        .find(|e| e.from == app && e.to == junit)
        .unwrap();
    let text = std::fs::read_to_string(fixture("gradle/app/build.gradle")).unwrap();
    let Place::Bytes(r) = &e.location.as_ref().unwrap().place else {
        panic!("a byte range")
    };
    assert_eq!(&text[r.clone()], "testImplementation libs.junit");
}

#[test]
fn without_every_lockfile_the_scripts_declare_and_gaps_are_missing() {
    let dir = tempfile::tempdir().unwrap();
    copy(&fixture("gradle"), dir.path());
    std::fs::remove_file(dir.path().join("lib/gradle.lockfile")).unwrap();
    let g = read_at(dir.path()).unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert!(
        g.notes
            .iter()
            .any(|n| n.contains(":lib has no gradle.lockfile")),
        "{:?}",
        g.notes
    );

    copy(&fixture("gradle"), dir.path());
    let script = dir.path().join("app/build.gradle");
    let text = std::fs::read_to_string(&script).unwrap().replace(
        "testImplementation libs.junit",
        "testImplementation libs.junit\n    implementation 'org.slf4j:slf4j-api:2.0.13'",
    );
    std::fs::write(&script, text).unwrap();
    let g = read_at(dir.path()).unwrap();
    let missing: Vec<_> = g.missing.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(missing, ["org.slf4j:slf4j-api"]);

    std::fs::write(dir.path().join("pom.xml"), "<project").unwrap();
    let err = read_at(dir.path()).unwrap_err().to_string();
    assert!(err.contains("pom.xml is not valid XML"), "{err}");
}

#[test]
fn maven_and_gradle_resolve_with_their_own_tools() {
    let folder = Path::new("/host/folder");
    let cmd = provider()
        .resolve_dependencies(&project(&fixture("maven")), folder)
        .unwrap();
    assert_eq!(cmd.invocation.program, PathBuf::from("mvn"));
    assert!(
        cmd.invocation
            .args
            .iter()
            .any(|a| a.ends_with(":maven-dependency-plugin:3.8.1:tree"))
    );
    assert_eq!(cmd.output_file.as_deref(), Some("dependency-tree.json"));
    let cmd = provider()
        .resolve_dependencies(&project(&fixture("gradle")), folder)
        .unwrap();
    assert_eq!(cmd.invocation.program, PathBuf::from("gradle"));
    // `dependencies` is a help task: each included project is named.
    let tasks: Vec<&str> = cmd
        .invocation
        .args
        .iter()
        .map(String::as_str)
        .filter(|a| a.ends_with("dependencies"))
        .collect();
    assert_eq!(
        tasks,
        ["dependencies", ":lib:dependencies", ":app:dependencies"]
    );
    assert!(
        cmd.invocation
            .args
            .contains(&"--project-cache-dir".to_owned())
    );
}

/// Gradle on Windows cannot delete its own lock file below a short name
/// such as `RUNNER~1`, so it gets the folder's real path. A link shows the
/// same on Unix.
#[cfg(unix)]
#[test]
fn gradles_cache_is_named_by_its_real_path() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().canonicalize().unwrap().join("a long name");
    std::fs::create_dir(&real).unwrap();
    let short = dir.path().join("SHORT~1");
    std::os::unix::fs::symlink(&real, &short).unwrap();
    let cmd = provider()
        .resolve_dependencies(&project(&fixture("gradle")), &short)
        .unwrap();
    let args = cmd.invocation.args;
    let at = args
        .iter()
        .position(|a| a == "--project-cache-dir")
        .unwrap();
    assert_eq!(Path::new(&args[at + 1]), real.join("gradle-cache"));
}

/// Output as Gradle 8 prints it for the fixture.
const GRADLE_OUTPUT: &str = "
------------------------------------------------------------
Root project 'shop'
------------------------------------------------------------

No configurations

------------------------------------------------------------
Project ':lib'
------------------------------------------------------------

compileClasspath - Compile classpath for source set 'main'.
\\--- org.apache.commons:commons-text:1.12.0
     \\--- org.apache.commons:commons-lang3:3.14.0

runtimeClasspath - Runtime classpath of source set 'main'.
\\--- org.apache.commons:commons-text:1.12.0
     \\--- org.apache.commons:commons-lang3:3.14.0

------------------------------------------------------------
Project ':app'
------------------------------------------------------------

runtimeClasspath - Runtime classpath of source set 'main'.
+--- project :lib
|    \\--- org.apache.commons:commons-text:1.12.0
|         \\--- org.apache.commons:commons-lang3:3.14.0 -> 3.17.0
\\--- org.apache.commons:commons-lang3:3.17.0

testRuntimeClasspath - Runtime classpath of source set 'test'.
+--- project :lib
|    \\--- org.apache.commons:commons-text:1.12.0
|         \\--- org.apache.commons:commons-lang3:3.14.0 -> 3.17.0
+--- org.apache.commons:commons-lang3:3.17.0
\\--- junit:junit:4.13.2
     \\--- org.hamcrest:hamcrest-core:1.3
";

#[test]
fn gradle_dependencies_reads_as_the_resolved_graph() {
    let root = fixture("gradle");
    let t = texts(&root);
    let g = provider()
        .read_resolved(
            &project(&root),
            &ResolvedOutput {
                text: GRADLE_OUTPUT,
                files: &sources(&t),
                folder: Path::new("/tmp"),
            },
        )
        .unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Resolved);
    assert_eq!(
        edges(&g),
        [
            ":app -> :lib Normal",
            ":app -> junit:junit@4.13.2 Dev",
            ":app -> org.apache.commons:commons-lang3@3.17.0 Normal",
            ":lib -> org.apache.commons:commons-text@1.12.0 Normal",
            "junit:junit@4.13.2 -> org.hamcrest:hamcrest-core@1.3 Dev",
            // The library on its own gets 3.14.0; in the app, Gradle picks
            // 3.17.0 for the same edge: both are kept, so the conflict shows.
            "org.apache.commons:commons-text@1.12.0 -> org.apache.commons:commons-lang3@3.14.0 Normal",
            "org.apache.commons:commons-text@1.12.0 -> org.apache.commons:commons-lang3@3.17.0 Normal",
        ]
    );
}
