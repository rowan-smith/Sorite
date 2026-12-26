//! Java facts for the logical project model (P4-009, ADR 0103/0104).
//!
//! **Static** facts come from the build files discovery already read:
//! the Maven reactor or Gradle build as the group, each module's source,
//! test and resource folders, annotation-processor output as generated,
//! `target/` or `build/` excluded, module dependencies as variants per
//! module with the module's language level. Gradle facts are always
//! partial (build scripts are programs); Maven facts are partial when a
//! property or profile is involved.
//!
//! **Evaluated** facts, only when the person evaluates the model in a
//! trusted folder:
//! - Maven: `mvn -B -o help:effective-pom` (offline: nothing is
//!   downloaded; the help plugin must be in the local repository), read
//!   from the effective POM printed to standard output.
//! - Gradle: the build's own wrapper (or `gradle`) with `--offline
//!   --no-daemon -q` and a Sorite init script that prints each project's
//!   source sets, generated-source folder, language level and project
//!   dependencies after configuration. No build task runs (only `help`);
//!   Gradle's project cache goes to Sorite's private temporary folder
//!   (`--project-cache-dir`), so nothing is written into the project. The
//!   build scripts themselves run, which is why it needs the permission.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ide_language_api::prelude::{Invocation, ProjectDescriptor};
use ide_language_api::project_model::{
    EvaluatedModel, Evaluation, EvaluationOutput, EvaluationStep, FactOrigin, GroupKind,
    MAX_VARIANTS, ProjectFacts, ProjectGroup, REPORTED_TOOLCHAIN, ReferenceKind, SourceSet,
    SourceSetKind, Variant,
};
use ide_language_api::support::private_temp_dir;
use serde_json::Value;

use crate::providers::BuildKind;

/// Prefix of the init script's lines.
const MODEL_LINE: &str = "SORITE-MODEL ";
const VERSION_LINE: &str = "SORITE-GRADLE ";
const JAVA_LINE: &str = "SORITE-JAVA ";
const INCLUDED_LINE: &str = "SORITE-INCLUDED ";
/// The init script; a new version gets a new file name.
const INIT_SCRIPT_NAME: &str = "sorite-gradle-model-v2.gradle";
const INIT_SCRIPT: &str = r#"// Written by Sorite (P4-009): prints the project model; changes nothing.
import groovy.json.JsonOutput
gradle.projectsEvaluated { g ->
  println('SORITE-GRADLE ' + g.gradleVersion)
  println('SORITE-JAVA ' + System.getProperty('java.home'))
  g.rootProject.allprojects.each { p ->
    def m = [path: p.path, name: p.name, dir: p.projectDir.absolutePath,
             buildDir: p.layout.buildDirectory.get().asFile.absolutePath,
             sourceSets: [], deps: [], release: null]
    def ss = p.extensions.findByName('sourceSets')
    if (ss != null) {
      ss.each { s ->
        def gen = null
        try {
          gen = p.tasks.findByName(s.compileJavaTaskName)?.options?.generatedSourceOutputDirectory?.get()?.asFile?.absolutePath
        } catch (ignored) {}
        m.sourceSets << [name: s.name,
                         java: s.java.srcDirs.collect { it.absolutePath },
                         resources: s.resources.srcDirs.collect { it.absolutePath },
                         generated: gen]
      }
    }
    def java = p.extensions.findByName('java')
    if (java != null) {
      try { m.release = java.toolchain.languageVersion.getOrNull()?.toString() } catch (ignored) {}
      if (m.release == null) { try { m.release = java.targetCompatibility?.toString() } catch (ignored) {} }
    }
    p.configurations.each { c ->
      c.dependencies.withType(org.gradle.api.artifacts.ProjectDependency).each { d ->
        def dp = null
        try { dp = d.path } catch (ignored) {
          try { dp = d.dependencyProject.path } catch (ignored2) {}
        }
        if (dp != null) { m.deps << [configuration: c.name, path: dp] }
      }
    }
    println('SORITE-MODEL ' + JsonOutput.toJson(m))
  }
  g.includedBuilds.each { b ->
    println('SORITE-INCLUDED ' + JsonOutput.toJson([name: b.name, dir: b.projectDir.absolutePath]))
  }
}
"#;

/// One module as discovery read it (absolute paths).
#[derive(Debug, Clone, Default)]
pub(crate) struct ModuleInfo {
    pub dir: PathBuf,
    pub name: String,
    pub source_root: PathBuf,
    pub test_root: Option<PathBuf>,
    pub release: Option<String>,
    pub depends_on: Vec<PathBuf>,
    pub unresolved: Vec<String>,
}

fn push_set(sets: &mut Vec<SourceSet>, kind: SourceSetKind, path: PathBuf, target: &str) {
    if !sets.iter().any(|s| s.path == path) {
        sets.push(SourceSet {
            kind,
            path,
            target: Some(target.to_owned()),
        });
    }
}

fn build_dir(kind: BuildKind) -> &'static str {
    match kind {
        BuildKind::Gradle => "build",
        _ => "target",
    }
}

/// The static facts of one build.
pub(crate) fn static_facts(root: &Path, kind: BuildKind, modules: &[ModuleInfo]) -> ProjectFacts {
    let group = match kind {
        BuildKind::Maven if modules.len() > 1 => Some(ProjectGroup {
            kind: GroupKind::MavenReactor,
            name: modules[0].name.clone(),
            file: root.join("pom.xml"),
        }),
        BuildKind::Gradle => {
            let file = ["settings.gradle.kts", "settings.gradle"]
                .iter()
                .map(|f| root.join(f))
                .find(|f| f.is_file());
            file.map(|file| ProjectGroup {
                kind: GroupKind::GradleBuild,
                name: modules
                    .first()
                    .map_or_else(|| "build".into(), |m| m.name.clone()),
                file,
            })
        }
        _ => None,
    };
    let mut facts = ProjectFacts {
        group,
        ..ProjectFacts::default()
    };
    for m in modules {
        push_set(
            &mut facts.source_sets,
            SourceSetKind::Main,
            m.source_root.clone(),
            &m.name,
        );
        if let Some(test) = &m.test_root {
            push_set(
                &mut facts.source_sets,
                SourceSetKind::Test,
                test.clone(),
                &m.name,
            );
        }
        if kind != BuildKind::Standalone {
            for (rel, set) in [
                ("src/main/resources", SourceSetKind::Resources),
                ("src/test/resources", SourceSetKind::Resources),
            ] {
                let dir = m.dir.join(rel);
                if dir.is_dir() {
                    push_set(&mut facts.source_sets, set, dir, &m.name);
                }
            }
            let generated = match kind {
                BuildKind::Gradle => "build/generated/sources/annotationProcessor/java/main",
                _ => "target/generated-sources/annotations",
            };
            push_set(
                &mut facts.source_sets,
                SourceSetKind::Generated,
                m.dir.join(generated),
                &m.name,
            );
            facts.exclusions.push(m.dir.join(build_dir(kind)));
        }
        for d in &m.depends_on {
            facts.add_reference(ReferenceKind::Project, d.clone());
        }
        if facts.variants.len() < MAX_VARIANTS {
            facts.variants.push(Variant {
                name: m.name.clone(),
                target: Some(m.name.clone()),
                references: m.depends_on.clone(),
                packages: Vec::new(),
                defines: m
                    .release
                    .iter()
                    .map(|r| format!("java.release={r}"))
                    .collect(),
            });
        }
        for u in &m.unresolved {
            facts.unresolved.push(format!("{}: {u}", m.name));
        }
    }
    facts.origin = if kind == BuildKind::Gradle || !facts.unresolved.is_empty() {
        FactOrigin::Partial
    } else {
        FactOrigin::Static
    };
    if kind == BuildKind::Gradle {
        facts.unresolved.insert(
            0,
            "build scripts are programs: source sets and dependencies are as conventional, until evaluated"
                .into(),
        );
    }
    facts.metadata.push((
        "java.build".into(),
        match kind {
            BuildKind::Maven => "maven",
            BuildKind::Gradle => "gradle",
            BuildKind::Standalone => "standalone",
        }
        .into(),
    ));
    facts
}

/// What the person is told before evaluating; `None` for loose sources.
pub(crate) fn consent(project: &ProjectDescriptor) -> Option<String> {
    match BuildKind::of(&project.root) {
        BuildKind::Maven => Some(format!(
            "Sorite will run Maven offline (`mvn -B -o help:effective-pom`, or the project's \
             Maven wrapper) in {}. Maven reads the project's POM files and extensions, which the \
             project controls. Nothing is built or downloaded; the help plugin must already be in \
             your local Maven repository.",
            project.root.display()
        )),
        BuildKind::Gradle => Some(format!(
            "Sorite will run Gradle offline (the project's wrapper, else `gradle`) in {} with a \
             Sorite init script that prints each project's source sets and dependencies. Gradle \
             runs the project's build scripts, which the project controls. No task runs and \
             nothing is downloaded.",
            project.root.display()
        )),
        BuildKind::Standalone => None,
    }
}

fn wrapper(root: &Path, unix: &str, windows: &str, fallback: &str) -> PathBuf {
    let name = if cfg!(windows) { windows } else { unix };
    let local = root.join(name);
    if local.is_file() {
        local
    } else {
        PathBuf::from(fallback)
    }
}

/// A per-build folder for Gradle's project cache, in Sorite's private
/// temporary folder.
fn project_cache(root: &Path) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root.to_string_lossy().bytes() {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    long_path(&private_temp_dir()).join(format!("sorite-gradle-cache-{hash:016x}"))
}

/// `path` with links and Windows 8.3 short names resolved (the temporary
/// folder is `C:\Users\RUNNER~1\…` on some machines). Under the short
/// name, Gradle on a Windows CI runner failed to delete its own lock file
/// in the project cache. A verbatim `\\?\C:\` prefix is dropped
/// again, since Java tools do not all accept it.
pub(crate) fn long_path(path: &Path) -> PathBuf {
    let Ok(resolved) = std::fs::canonicalize(path) else {
        return path.to_path_buf();
    };
    let text = resolved.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return PathBuf::from(rest);
    }
    resolved
}

fn init_script() -> Option<PathBuf> {
    let path = private_temp_dir().join(INIT_SCRIPT_NAME);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(INIT_SCRIPT) {
        let aside = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&aside, INIT_SCRIPT).ok()?;
        std::fs::rename(&aside, &path).ok()?;
    }
    Some(path)
}

pub(crate) fn next_step(
    project: &ProjectDescriptor,
    done: &[EvaluationOutput],
) -> Option<EvaluationStep> {
    if !done.is_empty() {
        return None;
    }
    let env = Default::default();
    match BuildKind::of(&project.root) {
        BuildKind::Maven => Some(EvaluationStep {
            invocation: Invocation {
                program: wrapper(&project.root, "mvnw", "mvnw.cmd", "mvn"),
                args: ["-B", "-o", "help:effective-pom"]
                    .map(str::to_owned)
                    .to_vec(),
                cwd: project.root.clone(),
                env,
            },
            label: "mvn help:effective-pom".into(),
        }),
        BuildKind::Gradle => {
            let script = init_script()?;
            Some(EvaluationStep {
                invocation: Invocation {
                    program: wrapper(&project.root, "gradlew", "gradlew.bat", "gradle"),
                    args: vec![
                        "--offline".into(),
                        "--no-daemon".into(),
                        "-q".into(),
                        // Gradle's own cache outside the project, so the
                        // evaluation writes nothing there.
                        "--project-cache-dir".into(),
                        project_cache(&project.root).to_string_lossy().into_owned(),
                        "-I".into(),
                        script.to_string_lossy().into_owned(),
                        "help".into(),
                    ],
                    cwd: project.root.clone(),
                    env,
                },
                label: "gradle model".into(),
            })
        }
        BuildKind::Standalone => None,
    }
}

fn first_error(output: &EvaluationOutput) -> String {
    // Gradle: "FAILURE: …" is only the headline; the reason follows
    // "* What went wrong:" (up to the next "* " section).
    let lines: Vec<&str> = output
        .stdout
        .lines()
        .chain(output.stderr_tail.iter().map(String::as_str))
        .map(str::trim)
        .collect();
    if let Some(at) = lines.iter().position(|l| *l == "* What went wrong:") {
        let reason: Vec<&str> = lines[at + 1..]
            .iter()
            .take_while(|l| !l.starts_with("* "))
            .filter(|l| !l.is_empty())
            .take(4)
            .copied()
            .collect();
        if !reason.is_empty() {
            return reason.join(" ");
        }
    }
    output
        .stdout
        .lines()
        .chain(output.stderr_tail.iter().map(String::as_str))
        .map(str::trim)
        .find(|l| l.starts_with("[ERROR]") || l.contains("FAILURE") || l.contains("error"))
        .or_else(|| {
            output
                .stderr_tail
                .iter()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
        })
        .unwrap_or("no message")
        .trim_start_matches("[ERROR]")
        .trim()
        .to_owned()
}

pub(crate) fn read_evaluation(
    project: &ProjectDescriptor,
    outputs: &[EvaluationOutput],
) -> Result<EvaluatedModel, String> {
    if matches!(BuildKind::of(&project.root), BuildKind::Gradle) {
        // Gradle's project cache is not kept: nothing accumulates in the
        // temporary folder, and the next evaluation starts clean.
        let _ = std::fs::remove_dir_all(project_cache(&project.root));
    }
    let output = outputs.first().ok_or("the evaluation ran nothing")?;
    if !output.success {
        return Err(format!(
            "{} failed ({}): {}",
            output.label,
            output.status,
            first_error(output)
        ));
    }
    match output.label.as_str() {
        "mvn help:effective-pom" => read_maven(project, &output.stdout),
        _ => read_gradle(project, &output.stdout),
    }
}

/// The effective POM(s) printed between Maven's log lines.
fn effective_pom(stdout: &str) -> Option<&str> {
    let start = stdout
        .find("<projects")
        .or_else(|| stdout.find("<project "))
        .or_else(|| stdout.find("<project>"))?;
    let rest = &stdout[start..];
    let end = rest
        .rfind("</projects>")
        .map(|i| i + "</projects>".len())
        .or_else(|| rest.rfind("</project>").map(|i| i + "</project>".len()))?;
    Some(&rest[..end])
}

fn read_maven(project: &ProjectDescriptor, stdout: &str) -> Result<EvaluatedModel, String> {
    let xml = effective_pom(stdout).ok_or("Maven printed no effective POM")?;
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 2_000_000,
        entity_resolver: None,
    };
    let doc = roxmltree::Document::parse_with_options(xml, options)
        .map_err(|e| format!("the effective POM is not valid XML: {e}"))?;
    fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
        n.children()
            .find(|c| c.is_element() && c.tag_name().name() == tag)
    }
    let text = |n: Option<roxmltree::Node<'_, '_>>| {
        n.and_then(|n| n.text())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    let projects: Vec<roxmltree::Node<'_, '_>> = doc
        .root_element()
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "project")
        .collect();
    struct Module {
        artifact: String,
        dir: PathBuf,
        source: Option<PathBuf>,
        test: Option<PathBuf>,
        output: Option<PathBuf>,
        generated: Option<PathBuf>,
        release: Option<String>,
        deps: Vec<String>,
    }
    let mut modules = Vec::new();
    for p in &projects {
        let artifact = text(child(*p, "artifactId")).unwrap_or_default();
        let build = child(*p, "build");
        let path = |tag: &str| text(build.and_then(|b| child(b, tag))).map(PathBuf::from);
        let directory = path("directory");
        let Some(dir) = directory
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
        else {
            continue;
        };
        let properties = child(*p, "properties");
        let prop = |name: &str| text(properties.and_then(|ps| child(ps, name)));
        let deps = child(*p, "dependencies")
            .into_iter()
            .flat_map(|d| d.children().filter(|c| c.is_element()))
            .filter_map(|d| text(child(d, "artifactId")))
            .collect();
        modules.push(Module {
            artifact,
            source: path("sourceDirectory"),
            test: path("testSourceDirectory"),
            output: directory.clone(),
            generated: directory.map(|d| d.join("generated-sources").join("annotations")),
            release: prop("maven.compiler.release").or_else(|| prop("maven.compiler.source")),
            deps,
            dir,
        });
    }
    if modules.is_empty() {
        return Err("the effective POM names no module with a build folder".into());
    }
    let mut facts = ProjectFacts {
        group: project.model.group.clone(),
        origin: FactOrigin::Evaluated(Evaluation {
            tool: "Maven".into(),
            version: None,
            command: "mvn -B -o help:effective-pom".into(),
        }),
        ..ProjectFacts::default()
    };
    let by_artifact: Vec<(String, PathBuf)> = modules
        .iter()
        .map(|m| (m.artifact.clone(), m.dir.clone()))
        .collect();
    let mut inputs = Vec::new();
    for m in &modules {
        inputs.push(m.dir.join("pom.xml"));
        if let Some(s) = &m.source {
            push_set(
                &mut facts.source_sets,
                SourceSetKind::Main,
                s.clone(),
                &m.artifact,
            );
        }
        if let Some(t) = &m.test {
            push_set(
                &mut facts.source_sets,
                SourceSetKind::Test,
                t.clone(),
                &m.artifact,
            );
        }
        if let Some(g) = &m.generated {
            push_set(
                &mut facts.source_sets,
                SourceSetKind::Generated,
                g.clone(),
                &m.artifact,
            );
        }
        if let Some(o) = &m.output {
            facts.exclusions.push(o.clone());
        }
        let references: Vec<PathBuf> = m
            .deps
            .iter()
            .filter_map(|a| {
                by_artifact
                    .iter()
                    .find(|(n, _)| n == a)
                    .map(|(_, d)| d.clone())
            })
            .filter(|d| *d != m.dir)
            .collect();
        for r in &references {
            facts.add_reference(ReferenceKind::Project, r.clone());
        }
        if facts.variants.len() < MAX_VARIANTS {
            facts.variants.push(Variant {
                name: m.artifact.clone(),
                target: Some(m.artifact.clone()),
                references,
                packages: m
                    .deps
                    .iter()
                    .filter(|a| !by_artifact.iter().any(|(n, _)| n == *a))
                    .cloned()
                    .collect(),
                defines: m
                    .release
                    .iter()
                    .map(|r| format!("java.release={r}"))
                    .collect(),
            });
        }
    }
    inputs.push(project.root.join(".mvn/maven.config"));
    inputs.push(project.root.join(".mvn/extensions.xml"));
    facts.metadata.push(("java.build".into(), "maven".into()));
    facts
        .metadata
        .push(("java.modules".into(), modules.len().to_string()));
    Ok(EvaluatedModel { facts, inputs })
}

fn read_gradle(project: &ProjectDescriptor, stdout: &str) -> Result<EvaluatedModel, String> {
    let projects: Vec<Value> = stdout
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix(MODEL_LINE))
        .filter_map(|j| serde_json::from_str(j).ok())
        .collect();
    if projects.is_empty() {
        return Err("Gradle printed no project model (was the init script applied?)".into());
    }
    let version = stdout
        .lines()
        .find_map(|l| l.trim_start().strip_prefix(VERSION_LINE))
        .map(|v| v.trim().to_owned());
    let mut facts = ProjectFacts {
        group: project.model.group.clone(),
        origin: FactOrigin::Evaluated(Evaluation {
            tool: "Gradle".into(),
            version,
            command: "gradle --offline --no-daemon -q -I <sorite init script> help".into(),
        }),
        ..ProjectFacts::default()
    };
    // The JDK that answered, by its `java` program: what a choice names.
    if let Some(home) = stdout
        .lines()
        .find_map(|l| l.trim_start().strip_prefix(JAVA_LINE))
    {
        let java = Path::new(home.trim())
            .join("bin")
            .join(format!("java{}", std::env::consts::EXE_SUFFIX));
        facts.metadata.push((
            REPORTED_TOOLCHAIN.into(),
            java.to_string_lossy().into_owned(),
        ));
    }
    let dir_of_path: Vec<(String, PathBuf)> = projects
        .iter()
        .filter_map(|p| {
            Some((
                p["path"].as_str()?.to_owned(),
                PathBuf::from(p["dir"].as_str()?),
            ))
        })
        .collect();
    let mut inputs: Vec<PathBuf> = [
        "settings.gradle",
        "settings.gradle.kts",
        "gradle.properties",
    ]
    .iter()
    .map(|f| project.root.join(f))
    .collect();
    inputs.push(project.root.join("gradle/libs.versions.toml"));
    for p in &projects {
        let name = p["name"].as_str().unwrap_or_default().to_owned();
        let dir = PathBuf::from(p["dir"].as_str().unwrap_or_default());
        inputs.push(dir.join("build.gradle"));
        inputs.push(dir.join("build.gradle.kts"));
        for s in p["sourceSets"].as_array().into_iter().flatten() {
            let set = s["name"].as_str().unwrap_or_default();
            let kind = if set.to_ascii_lowercase().contains("test") {
                SourceSetKind::Test
            } else {
                SourceSetKind::Main
            };
            for d in s["java"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let path = PathBuf::from(d);
                if path.is_dir() {
                    push_set(&mut facts.source_sets, kind, path, &name);
                }
            }
            for d in s["resources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let path = PathBuf::from(d);
                if path.is_dir() {
                    push_set(
                        &mut facts.source_sets,
                        SourceSetKind::Resources,
                        path,
                        &name,
                    );
                }
            }
            if let Some(g) = s["generated"].as_str() {
                push_set(
                    &mut facts.source_sets,
                    SourceSetKind::Generated,
                    PathBuf::from(g),
                    &name,
                );
            }
        }
        if let Some(b) = p["buildDir"].as_str() {
            facts.exclusions.push(PathBuf::from(b));
        }
        let references: Vec<PathBuf> = p["deps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d["path"].as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|path| {
                dir_of_path
                    .iter()
                    .find(|(p, _)| p == path)
                    .map(|(_, d)| d.clone())
            })
            .filter(|d| *d != dir)
            .collect();
        for r in &references {
            facts.add_reference(ReferenceKind::Project, r.clone());
        }
        if facts.variants.len() < MAX_VARIANTS {
            facts.variants.push(Variant {
                name: name.clone(),
                target: Some(name),
                references,
                packages: Vec::new(),
                defines: p["release"]
                    .as_str()
                    .map(|r| format!("java.release={r}"))
                    .into_iter()
                    .collect(),
            });
        }
    }
    for line in stdout
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix(INCLUDED_LINE))
    {
        if let Ok(b) = serde_json::from_str::<Value>(line)
            && let Some(dir) = b["dir"].as_str()
        {
            facts.add_reference(ReferenceKind::Build, PathBuf::from(dir));
        }
    }
    facts.metadata.push(("java.build".into(), "gradle".into()));
    facts
        .metadata
        .push(("java.modules".into(), projects.len().to_string()));
    Ok(EvaluatedModel { facts, inputs })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gradle_failure_reports_what_went_wrong() {
        let output = EvaluationOutput {
            label: "gradle model".into(),
            success: false,
            status: "exit code 1".into(),
            stdout: String::new(),
            stderr_tail: [
                "FAILURE: Build failed with an exception.",
                "",
                "* What went wrong:",
                "Could not resolve all dependencies.",
                "> No cached version available for offline mode",
                "",
                "* Try:",
                "> Run with --stacktrace option to get the stack trace.",
            ]
            .map(str::to_owned)
            .to_vec(),
        };
        assert_eq!(
            first_error(&output),
            "Could not resolve all dependencies. > No cached version available for offline mode"
        );
    }

    fn project(root: &Path) -> ProjectDescriptor {
        ProjectDescriptor {
            id: "sorite.java/project#.".into(),
            provider: ide_language_api::prelude::ProviderId::parse("sorite.java/project").unwrap(),
            root: root.to_path_buf(),
            language: ide_language_api::LanguageId::new("java"),
            model: Default::default(),
            toolchain: None,
            targets: Vec::new(),
        }
    }

    fn ok(label: &str, stdout: &str) -> EvaluationOutput {
        EvaluationOutput {
            label: label.into(),
            success: true,
            status: "exit status 0".into(),
            stdout: stdout.into(),
            stderr_tail: Vec::new(),
        }
    }

    #[test]
    fn maven_effective_pom_gives_modules_folders_and_edges() {
        let stdout = r#"[INFO] Scanning for projects...
[INFO] Effective POMs, after inheritance, interpolation, and profiles are applied:

<?xml version="1.0" encoding="UTF-8"?>
<projects>
  <project>
    <artifactId>parent</artifactId>
    <build><directory>/w/target</directory><sourceDirectory>/w/src/main/java</sourceDirectory><testSourceDirectory>/w/src/test/java</testSourceDirectory></build>
  </project>
  <project>
    <artifactId>core</artifactId>
    <properties><maven.compiler.release>17</maven.compiler.release></properties>
    <build><directory>/w/core/target</directory><sourceDirectory>/w/core/src/main/java</sourceDirectory><testSourceDirectory>/w/core/src/test/java</testSourceDirectory></build>
  </project>
  <project>
    <artifactId>app</artifactId>
    <dependencies><dependency><artifactId>core</artifactId></dependency><dependency><artifactId>guava</artifactId></dependency></dependencies>
    <build><directory>/w/app/target</directory><sourceDirectory>/w/app/src/main/java</sourceDirectory><testSourceDirectory>/w/app/src/test/java</testSourceDirectory></build>
  </project>
</projects>
[INFO] BUILD SUCCESS
"#;
        let p = project(Path::new("/w"));
        let model = read_evaluation(&p, &[ok("mvn help:effective-pom", stdout)]).unwrap();
        let f = &model.facts;
        assert!(f.origin.is_evaluated());
        assert!(
            f.source_sets
                .iter()
                .any(|s| s.path == Path::new("/w/core/src/main/java"))
        );
        assert!(
            f.source_sets
                .iter()
                .any(|s| s.path == Path::new("/w/app/src/test/java")
                    && s.kind == SourceSetKind::Test)
        );
        assert!(
            f.source_sets
                .iter()
                .any(|s| s.kind == SourceSetKind::Generated
                    && s.path == Path::new("/w/core/target/generated-sources/annotations"))
        );
        assert!(f.exclusions.contains(&PathBuf::from("/w/app/target")));
        let app = f.variants.iter().find(|v| v.name == "app").unwrap();
        assert_eq!(app.references, [PathBuf::from("/w/core")]);
        assert_eq!(app.packages, ["guava"]);
        let core = f.variants.iter().find(|v| v.name == "core").unwrap();
        assert_eq!(core.defines, ["java.release=17"]);
        assert!(model.inputs.contains(&PathBuf::from("/w/core/pom.xml")));
    }

    #[test]
    fn gradle_lines_give_source_sets_generated_output_and_edges() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for d in [
            "app/src/main/java",
            "app/src/test/java",
            "lib/src/main/java",
        ] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let line = |v: Value| format!("{MODEL_LINE}{v}");
        let r = |p: &str| root.join(p).to_string_lossy().into_owned();
        let stdout = [
            format!("{VERSION_LINE}8.14.3"),
            format!("{JAVA_LINE}/opt/jdk"),
            line(serde_json::json!({"path": ":", "name": "demo", "dir": r(""), "buildDir": r("build"), "sourceSets": [], "deps": []})),
            line(serde_json::json!({"path": ":app", "name": "app", "dir": r("app"), "buildDir": r("app/build"), "release": "21",
                "sourceSets": [
                    {"name": "main", "java": [r("app/src/main/java")], "resources": [r("app/src/main/resources")], "generated": r("app/build/generated/sources/annotationProcessor/java/main")},
                    {"name": "test", "java": [r("app/src/test/java")], "resources": [], "generated": null}
                ],
                "deps": [{"configuration": "implementation", "path": ":lib"}]})),
            line(serde_json::json!({"path": ":lib", "name": "lib", "dir": r("lib"), "buildDir": r("lib/build"),
                "sourceSets": [{"name": "main", "java": [r("lib/src/main/java")], "resources": [], "generated": null}], "deps": []})),
            format!("{INCLUDED_LINE}{}", serde_json::json!({"name": "tools", "dir": r("tools")})),
        ]
        .join("\n");
        let model = read_evaluation(&project(root), &[ok("gradle model", &stdout)]).unwrap();
        let f = &model.facts;
        assert!(
            matches!(&f.origin, FactOrigin::Evaluated(e) if e.version.as_deref() == Some("8.14.3"))
        );
        assert!(
            f.source_sets
                .iter()
                .any(|s| s.path == root.join("app/src/test/java") && s.kind == SourceSetKind::Test)
        );
        assert!(
            f.source_sets
                .iter()
                .any(|s| s.kind == SourceSetKind::Generated)
        );
        // Missing folders (resources) are left out.
        assert!(
            !f.source_sets
                .iter()
                .any(|s| s.kind == SourceSetKind::Resources)
        );
        let java = f.metadata.iter().find(|(k, _)| k == REPORTED_TOOLCHAIN);
        assert!(java.unwrap().1.contains("jdk"), "the JDK that ran it");
        let app = f.variants.iter().find(|v| v.name == "app").unwrap();
        assert_eq!(app.references, [root.join("lib")]);
        assert_eq!(app.defines, ["java.release=21"]);
        assert!(
            f.references
                .iter()
                .any(|r| r.kind == ReferenceKind::Build && r.path == root.join("tools"))
        );
    }

    #[test]
    fn failures_name_the_error() {
        let out = EvaluationOutput {
            label: "mvn help:effective-pom".into(),
            success: false,
            status: "exit status 1".into(),
            stdout: "[INFO] Scanning\n[ERROR] Plugin org.apache.maven.plugins:maven-help-plugin could not be resolved: offline\n".into(),
            stderr_tail: Vec::new(),
        };
        let err = read_evaluation(&project(Path::new("/w")), &[out]).unwrap_err();
        assert!(err.contains("maven-help-plugin"), "{err}");
    }
}
