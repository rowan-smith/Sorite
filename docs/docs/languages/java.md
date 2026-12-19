---
title: Java
---

# Java

Edit, build, run and test Maven and Gradle projects with Eclipse JDT LS. Java debugging is not available yet.

## Install

| Tool | Needed for | How Sorite finds it |
|---|---|---|
| A JDK (not a JRE) | everything | SDKMAN, jenv, asdf, mise, `/usr/lib/jvm`, `java_home` on macOS and the Windows registry; `.java-version`, `.sdkmanrc`, Maven toolchains and the Gradle language version say which one |
| Maven or Gradle | builds and tests | the project's wrapper first (`mvnw`, `gradlew`), then installed tools |
| Eclipse JDT LS | completion, diagnostics, navigation, rename, formatting | its install folder (`JDTLS_HOME`) and PATH. It needs JDK 21 or newer to run; JDK 25 is recommended |
| Vineflower | decompiling classes (optional) | its install folder |

## Work with a project

1. Open the folder with `pom.xml`, `build.gradle(.kts)` or loose sources and trust it. Reactors, modules, main classes, Spring Boot applications and test sources are found from the files. For the build's exact model (source sets, annotation-processor output, language level per module), run **Evaluate Project Model** from the command palette: Sorite runs Maven's offline effective POM or Gradle offline with an init script, after showing what will run. Nothing is built and nothing is downloaded.
2. Open a `.java` file: JDT LS compiles with the JDK the project resolved, across modules.
3. **Build** with **Ctrl+Shift+B** (compile, test, package); tasks get `JAVA_HOME` for that JDK.
4. **Run** a main class or `bootRun` with **Ctrl+F5**.
5. **Test** from the Testing view: JUnit results with their locations.

![A Java file in a Maven project with JDT LS running and an unused-variable warning in Problems.](/img/docs/languages/java/editor-dark.png)

## More

- **Coverage** through JaCoCo (Maven and Gradle); **CPU profiles** with Java Flight Recorder.
- **Dependencies:** Maven and Gradle graphs resolved on request; Maven changes edit the `pom.xml` (previewed first); Gradle scripts are edited as text.
- **Bytecode and decompiled source** for classes ([Compiled artifacts](../guides/artifacts.md)).

## Limits

- The evaluated Maven model needs the plugins already in the local repository (Maven runs offline); a fresh machine fails the step with Maven's message. Gradle evaluation runs offline too.

:::note[No Java debugging yet]

The only published java-debug build (0.53.1) listens on all network interfaces, which Sorite refuses. Real Java debugging is planned in Phase 4 (P4-026).

:::

- One JDK per project. Audits run only where the build configures them.
- JDT LS 1.64 started with JDK 21 can fail (a JDK warning printed on its output breaks the protocol); use JDK 25 for the server.

Detail: [Language compatibility](../roadmap/language-compatibility.md), [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix).
