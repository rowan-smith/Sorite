use super::*;
use ide_language_api::prelude::SnapshotLimits;

pub(crate) fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

pub(crate) fn discover(root: &Path) -> Vec<ProjectDescriptor> {
    let snapshot =
        WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap();
    JavaProjects::new()
        .discover_projects(&snapshot, &CancelToken::new())
        .unwrap()
}

pub(crate) fn shape(project: &ProjectDescriptor) -> Vec<(TargetKind, String, String)> {
    project
        .targets
        .iter()
        .map(|t| {
            (
                t.kind,
                t.name.clone(),
                t.package.clone().unwrap_or_default(),
            )
        })
        .collect()
}

/// A Maven reactor: aggregator, a library and a Spring Boot application
/// with tests.
pub(crate) fn maven_shop(root: &Path) {
    write(
        root,
        "pom.xml",
        "<project><artifactId>shop</artifactId><packaging>pom</packaging>\
         <modules><module>core</module><module>app</module></modules>\
         <properties><maven.compiler.release>17</maven.compiler.release></properties></project>",
    );
    write(
        root,
        "core/pom.xml",
        "<project><artifactId>core</artifactId></project>",
    );
    write(
        root,
        "core/src/main/java/shop/core/Prices.java",
        "package shop.core;\npublic class Prices {}\n",
    );
    write(
        root,
        "app/pom.xml",
        "<project><artifactId>app</artifactId><dependencies>\
         <dependency><artifactId>core</artifactId></dependency>\
         <dependency><artifactId>spring-boot-starter-web</artifactId></dependency>\
         </dependencies></project>",
    );
    write(
        root,
        "app/src/main/java/shop/app/App.java",
        "package shop.app;\n@SpringBootApplication\npublic class App {\n  public static void main(String[] args) {}\n}\n",
    );
    write(
        root,
        "app/src/main/java/shop/app/Tool.java",
        "package shop.app;\nclass Tool { public static void main(String... a) {} }\n",
    );
    write(
        root,
        "app/src/test/java/shop/app/AppTest.java",
        "package shop.app;\nclass AppTest {}\n",
    );
}

#[test]
fn a_maven_reactor_is_one_project_with_its_modules_mains_and_tests() {
    let dir = tempfile::tempdir().unwrap();
    maven_shop(dir.path());
    let projects = discover(dir.path());
    assert_eq!(projects.len(), 1, "{projects:?}");
    let p = &projects[0];
    assert_eq!(p.id, "sorite.java/project#.");
    assert_eq!(p.language.as_str(), "java");
    let expected: Vec<(TargetKind, String, String)> = [
        (TargetKind::Package, "shop", "."),
        (TargetKind::Package, "core", "core"),
        (TargetKind::Package, "app", "app"),
        (TargetKind::Binary, "shop.app.App", "app"),
        (TargetKind::Binary, "shop.app.Tool", "app"),
        (TargetKind::Test, "app tests", "app"),
    ]
    .iter()
    .map(|(k, n, d)| (*k, (*n).to_owned(), (*d).to_owned()))
    .collect();
    assert_eq!(shape(p), expected);
    assert_eq!(p.targets[0].frameworks, ["java17"]);
    assert_eq!(p.targets[2].references, ["core"]);
    assert_eq!(p.targets[3].frameworks, ["spring-boot"]);
    assert!(p.targets[4].frameworks.is_empty());
}

#[test]
fn a_gradle_build_follows_its_settings_and_application_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "settings.gradle.kts",
        "rootProject.name = \"store\"\ninclude(\"app\", \"libs:core\")\n",
    );
    write(
        root,
        "app/build.gradle.kts",
        "plugins { application }\napplication { mainClass.set(\"store.Main\") }\ndependencies { implementation(project(\":libs:core\")) }\n",
    );
    write(
        root,
        "app/src/main/java/store/Main.java",
        "package store;\npublic class Main { public static void main(String[] a) {} }\n",
    );
    write(
        root,
        "app/src/test/java/store/MainTest.java",
        "package store;\nclass MainTest {}\n",
    );
    write(
        root,
        "libs/core/build.gradle.kts",
        "plugins { `java-library` }\n",
    );
    write(
        root,
        "libs/core/src/main/java/store/core/Core.java",
        "package store.core;\nclass Core {}\n",
    );
    // A lone build elsewhere is its own project.
    write(root, "tools/gen/build.gradle", "apply plugin: 'java'\n");
    write(root, "tools/gen/src/main/java/Gen.java", "class Gen {}\n");
    let projects = discover(root);
    let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["sorite.java/project#.", "sorite.java/project#tools/gen"]
    );
    let p = &projects[0];
    let names: Vec<(TargetKind, String, String)> = shape(p);
    assert_eq!(names[0], (TargetKind::Package, "store".into(), ".".into()));
    assert_eq!(names[1], (TargetKind::Package, "app".into(), "app".into()));
    assert_eq!(
        names[2],
        (TargetKind::Package, "core".into(), "libs/core".into())
    );
    assert_eq!(
        names[3],
        (TargetKind::Binary, "store.Main".into(), "app".into())
    );
    assert_eq!(
        names[4],
        (TargetKind::Test, "app tests".into(), "app".into())
    );
    assert_eq!(p.targets[1].references, ["core"]);
    assert_eq!(p.targets[3].frameworks, ["application"]);
}

#[test]
fn loose_sources_outside_any_build_are_a_standalone_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "scripts/Hello.java",
        "public class Hello { public static void main(String[] a) {} }\n",
    );
    write(
        root,
        "scripts/util/Util.java",
        "package util;\npublic class Util {}\n",
    );
    maven_shop(&root.join("shop"));
    let projects = discover(root);
    let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["sorite.java/project#scripts", "sorite.java/project#shop"]
    );
    let loose = &projects[0];
    assert_eq!(
        shape(loose),
        [
            (TargetKind::Package, "scripts".into(), ".".into()),
            (TargetKind::Binary, "Hello".into(), ".".into()),
        ]
    );
    assert!(loose.targets[0].unresolved[0].contains("no build file"));
}

#[test]
fn a_broken_pom_is_reported_not_guessed() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "pom.xml", "<project><artifactId>x</artifactId>");
    let projects = discover(dir.path());
    assert!(projects[0].targets[0].unresolved[0].contains("pom.xml could not be read"));
}

/// A JDK laid out as installed: `bin/java`, `bin/javac` and `release`.
pub(crate) fn fake_jdk(root: &Path, version: &str, with_javac: bool) -> PathBuf {
    let exe = |n: &str| {
        if cfg!(windows) {
            format!("{n}.exe")
        } else {
            n.to_owned()
        }
    };
    write(root, &format!("bin/{}", exe("java")), "");
    if with_javac {
        write(root, &format!("bin/{}", exe("javac")), "");
    }
    write(root, "release", &format!("JAVA_VERSION=\"{version}\"\n"));
    root.join("bin").join(exe("java"))
}

fn project_at(root: &Path) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.java/project#.".into(),
        provider: id("sorite.java/project"),
        root: root.to_path_buf(),
        language: LanguageId::new("java"),
        model: Default::default(),
        toolchain: None,
        targets: Vec::new(),
    }
}

#[test]
fn a_jdk_is_accepted_by_its_java_or_its_folder_and_a_jre_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let jdk = dir.path().join("jdk-17");
    let java = fake_jdk(&jdk, "17.0.9", true);
    let jre = dir.path().join("jre-17");
    let jre_java = fake_jdk(&jre, "17.0.9", false);
    let project = project_at(dir.path());
    let tc = JavaToolchain::new();
    assert_eq!(tc.validate_toolchain(&project, &java).unwrap(), java);
    assert_eq!(
        tc.validate_toolchain(&project, &jdk).unwrap(),
        jdk.join("bin").join(java.file_name().unwrap())
    );
    let err = tc.validate_toolchain(&project, &jre_java).unwrap_err();
    assert!(err.to_string().contains("without javac"), "{err}");
    assert!(
        tc.validate_toolchain(&project, &jdk.join("release"))
            .is_err()
    );
    assert_eq!(jdk_version(&jdk).as_deref(), Some("17.0.9"));
    assert_eq!(major("1.8.0_402"), Some(8));
    assert_eq!(major("21.0.2+13"), Some(21));
}

#[test]
fn a_missing_jdk_gives_guidance_and_a_selected_one_its_version() {
    let dir = tempfile::tempdir().unwrap();
    let tc = JavaToolchain::new();
    let mut project = project_at(dir.path());
    let status = tc
        .discover_toolchain(
            &ToolchainRequest {
                project: Some(project.clone()),
                tools: ResolvedTools::new(),
            },
            &CancelToken::new(),
        )
        .unwrap();
    match status {
        ToolchainStatus::Missing { guidance, .. } => assert!(guidance.contains("No JDK was found")),
        other => panic!("{other:?}"),
    }
    project.toolchain = Some(fake_jdk(&dir.path().join("jdk"), "21.0.2", true));
    let status = tc
        .discover_toolchain(
            &ToolchainRequest {
                project: Some(project),
                tools: ResolvedTools::new(),
            },
            &CancelToken::new(),
        )
        .unwrap();
    match status {
        ToolchainStatus::Found { version, .. } => {
            assert_eq!(version.as_deref(), Some("21.0.2 (selected)"))
        }
        other => panic!("{other:?}"),
    }
}

/// A project's JDK is saved as its `java` program. Debugging took it for
/// the JDK's folder, found nothing there and used another JDK than Run.
#[test]
fn debugging_starts_the_java_of_the_chosen_jdk() {
    let dir = tempfile::tempdir().unwrap();
    let java = fake_jdk(&dir.path().join("jdk-17"), "17.0.9", true);
    let chosen = JavaToolchain::new()
        .validate_toolchain(&project_at(dir.path()), &java)
        .unwrap();
    let used = crate::debug::project_java(&chosen).unwrap();
    assert_eq!(used, std::fs::canonicalize(&java).unwrap());
    assert_eq!(crate::debug::project_java(&dir.path().join("gone")), None);
}

#[test]
fn jdtls_compiles_the_project_with_its_own_jdk_not_the_servers() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = project_at(dir.path());
    let plain = jdtls_settings(&project);
    assert!(plain["java"]["configuration"].get("runtimes").is_none());
    let java = fake_jdk(&dir.path().join("jdk-17"), "17.0.9", true);
    project.toolchain = Some(java);
    let settings = jdtls_settings(&project);
    let runtime = &settings["java"]["configuration"]["runtimes"][0];
    assert_eq!(runtime["name"], "JavaSE-17");
    assert_eq!(runtime["default"], true);
    let home = std::fs::canonicalize(dir.path().join("jdk-17")).unwrap();
    assert_eq!(runtime["path"], serde_json::json!(home));
    assert_eq!(
        settings["java"]["import"]["gradle"]["java"]["home"],
        serde_json::json!(home)
    );
    // Nothing points the server's own runtime anywhere.
    assert!(settings["java"].get("jdt").is_none());
}
